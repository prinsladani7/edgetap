use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use serde::{Deserialize, Serialize};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoInitializeSecurity, CoSetProxyBlanket, CoUninitialize, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_AUTHN_LEVEL_DEFAULT, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Ole::SafeArrayGetElement;
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{VARIANT, VT_I4, VT_UI1, VT_UI4};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE, WbemLocator,
};
use windows::core::BSTR;

use crate::events::BackendError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrightnessTarget {
    pub instance_name: String,
    pub active: bool,
    pub current_percent: u8,
    pub supported_levels: Vec<u8>,
    pub backend: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrightnessCapabilities {
    pub readable: bool,
    pub writable: bool,
    pub supported_levels: Vec<u8>,
    pub active_target: Option<String>,
    pub status_message: String,
}

/// Abstract brightness backend contract (mockable for unit/rate-limit tests).
pub trait BrightnessControl: Send + Sync {
    fn discover_targets(&self) -> Result<Vec<BrightnessTarget>, BackendError>;
    fn get_current(&self) -> Result<u8, BackendError>;
    /// Sets target brightness (clamped and snapped to supported levels) and returns readback value.
    fn set_percent(&self, value: u8) -> Result<u8, BackendError>;
    fn capabilities(&self) -> BrightnessCapabilities;
    fn refresh_targets(&self) -> Result<(), BackendError> {
        Ok(())
    }
}

/// Clamp and snap a requested brightness percentage to the panel's supported WMI `Level` array.
pub fn snap_to_supported_level(requested: u8, levels: &[u8]) -> u8 {
    let clamped = requested.min(100);
    if levels.is_empty() {
        return clamped;
    }
    levels
        .iter()
        .copied()
        .min_by_key(|&lvl| (lvl as i16 - clamped as i16).abs())
        .unwrap_or(clamped)
}

enum BrightReq {
    Discover(Sender<Result<Vec<BrightnessTarget>, BackendError>>),
    GetCurrent(Sender<Result<u8, BackendError>>),
    SetPercent(u8, Sender<Result<u8, BackendError>>),
    Capabilities(Sender<BrightnessCapabilities>),
    Refresh(Sender<Result<(), BackendError>>),
    Shutdown,
}

/// Direct COM WMI internal laptop brightness backend (`root\WMI`).
/// Uses `WmiMonitorBrightness` and `WmiMonitorBrightnessMethods::WmiSetBrightness` on a dedicated
/// MTA COM worker thread. Never uses DXVA2 for internal laptop panels by default.
pub struct WmiBrightness {
    tx: Sender<BrightReq>,
    thread: Option<JoinHandle<()>>,
}

impl WmiBrightness {
    pub fn new() -> Result<Self, BackendError> {
        let (tx, rx) = mpsc::channel();
        let (init_tx, init_rx) = mpsc::sync_channel::<Result<(), BackendError>>(1);
        let handle = thread::Builder::new()
            .name("edgetap-wmi-brightness".to_string())
            .stack_size(128 * 1024)
            .spawn(move || brightness_worker_loop(rx, init_tx))
            .map_err(|e| {
                BackendError::Unavailable(format!("failed to spawn brightness worker: {e}"))
            })?;

        match init_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                tx,
                thread: Some(handle),
            }),
            Ok(Err(e)) => {
                let _ = handle.join();
                Err(e)
            }
            Err(_) => {
                let _ = handle.join();
                Err(BackendError::WorkerClosed)
            }
        }
    }
}

impl BrightnessControl for WmiBrightness {
    fn discover_targets(&self) -> Result<Vec<BrightnessTarget>, BackendError> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(BrightReq::Discover(rtx))
            .map_err(|_| BackendError::WorkerClosed)?;
        rrx.recv().map_err(|_| BackendError::WorkerClosed)?
    }

    fn get_current(&self) -> Result<u8, BackendError> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(BrightReq::GetCurrent(rtx))
            .map_err(|_| BackendError::WorkerClosed)?;
        rrx.recv().map_err(|_| BackendError::WorkerClosed)?
    }

    fn set_percent(&self, value: u8) -> Result<u8, BackendError> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(BrightReq::SetPercent(value.min(100), rtx))
            .map_err(|_| BackendError::WorkerClosed)?;
        rrx.recv().map_err(|_| BackendError::WorkerClosed)?
    }

    fn capabilities(&self) -> BrightnessCapabilities {
        let (rtx, rrx) = mpsc::channel();
        if self.tx.send(BrightReq::Capabilities(rtx)).is_err() {
            return BrightnessCapabilities {
                readable: false,
                writable: false,
                supported_levels: Vec::new(),
                active_target: None,
                status_message: "Brightness worker stopped".to_string(),
            };
        }
        rrx.recv().unwrap_or_else(|_| BrightnessCapabilities {
            readable: false,
            writable: false,
            supported_levels: Vec::new(),
            active_target: None,
            status_message: "Brightness worker channel closed".to_string(),
        })
    }

    fn refresh_targets(&self) -> Result<(), BackendError> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(BrightReq::Refresh(rtx))
            .map_err(|_| BackendError::WorkerClosed)?;
        rrx.recv().map_err(|_| BackendError::WorkerClosed)?
    }
}

impl Drop for WmiBrightness {
    fn drop(&mut self) {
        let _ = self.tx.send(BrightReq::Shutdown);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

struct ComWmiState {
    services: Option<IWbemServices>,
    cached_target: Option<BrightnessTarget>,
    last_error: Option<String>,
}

impl ComWmiState {
    fn connect() -> Result<IWbemServices, BackendError> {
        let locator: IWbemLocator = unsafe {
            CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)
        }
        .map_err(|e| BackendError::Platform {
            code: e.code().0,
            context: format!("CoCreateInstance(WbemLocator): {e}"),
        })?;

        let namespace = BSTR::from(r"root\WMI");
        let services = unsafe {
            locator.ConnectServer(
                &namespace,
                &BSTR::new(),
                &BSTR::new(),
                &BSTR::new(),
                0,
                &BSTR::new(),
                None,
            )
        }
        .map_err(|e| {
            BackendError::Unavailable(format!("WMI root\\WMI connection unavailable: {e}"))
        })?;

        // Set proxy blanket so standard non-elevated users can query & invoke WMI methods cleanly.
        let _ = unsafe {
            CoSetProxyBlanket(
                &services,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                None,
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )
        };
        Ok(services)
    }

    fn new() -> Self {
        match Self::connect() {
            Ok(svc) => {
                let mut s = Self {
                    services: Some(svc),
                    cached_target: None,
                    last_error: None,
                };
                let _ = s.refresh();
                s
            }
            Err(e) => Self {
                services: None,
                cached_target: None,
                last_error: Some(e.to_string()),
            },
        }
    }

    fn query_targets(&mut self) -> Result<Vec<BrightnessTarget>, BackendError> {
        let svc = match self.services.clone() {
            Some(s) => s,
            None => {
                let s = Self::connect()?;
                self.services = Some(s.clone());
                s
            }
        };

        let wql = BSTR::from("WQL");
        let query = BSTR::from(
            "SELECT InstanceName, Active, CurrentBrightness, Level FROM WmiMonitorBrightness",
        );
        let enumerator = unsafe {
            svc.ExecQuery(
                &wql,
                &query,
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
        }
        .map_err(|e| {
            BackendError::Unavailable(format!("WmiMonitorBrightness query unavailable: {e}"))
        })?;

        let mut targets = Vec::new();
        loop {
            let mut objects = [None; 1];
            let mut returned = 0u32;
            let hr = unsafe { enumerator.Next(WBEM_INFINITE, &mut objects, &mut returned) };
            if hr.is_err() || returned == 0 {
                break;
            }
            if let Some(obj) = objects[0].take() {
                if let Some(t) = read_brightness_object(&obj) {
                    targets.push(t);
                }
            }
        }
        Ok(targets)
    }

    fn refresh(&mut self) -> Result<(), BackendError> {
        match self.query_targets() {
            Ok(targets) => {
                self.cached_target = targets.into_iter().find(|t| t.active);
                if self.cached_target.is_none() {
                    self.last_error = Some(
                        "No active internal panel exposing WmiMonitorBrightness was found."
                            .to_string(),
                    );
                    Err(BackendError::Unavailable(
                        self.last_error.clone().unwrap_or_default(),
                    ))
                } else {
                    self.last_error = None;
                    Ok(())
                }
            }
            Err(e) => {
                self.cached_target = None;
                self.last_error = Some(e.to_string());
                Err(e)
            }
        }
    }

    fn get_current(&mut self) -> Result<u8, BackendError> {
        let had_svc = self.services.is_some();
        let targets = match self.query_targets() {
            Ok(t) => t,
            Err(_) if had_svc => {
                // Reconnect WMI session once if invalidated after sleep/resume.
                self.services = None;
                self.cached_target = None;
                self.query_targets()?
            }
            Err(e) => return Err(e),
        };
        let active = targets.into_iter().find(|t| t.active).ok_or_else(|| {
            BackendError::Unavailable("no active internal panel brightness target".to_string())
        })?;
        let val = active.current_percent;
        self.cached_target = Some(active);
        self.last_error = None;
        Ok(val)
    }

    fn set_percent(&mut self, requested: u8) -> Result<u8, BackendError> {
        let had_svc = self.services.is_some();
        match self.set_percent_once(requested) {
            Ok(v) => Ok(v),
            Err(BackendError::Platform { .. }) | Err(BackendError::Unavailable(_)) if had_svc => {
                // Reconnect WMI session once after sleep/display topology invalidation.
                self.services = None;
                self.cached_target = None;
                self.refresh()?;
                self.set_percent_once(requested)
            }
            Err(e) => Err(e),
        }
    }

    fn set_percent_once(&mut self, requested: u8) -> Result<u8, BackendError> {
        if self.cached_target.is_none() {
            self.refresh()?;
        }
        let target = self
            .cached_target
            .clone()
            .ok_or_else(|| BackendError::Unavailable("internal brightness unsupported".into()))?;
        let snapped = snap_to_supported_level(requested, &target.supported_levels);

        let svc = self
            .services
            .clone()
            .ok_or_else(|| BackendError::Unavailable("WMI connection unavailable".into()))?;

        // Obtain WmiMonitorBrightnessMethods class and input parameter definition.
        let class_name = BSTR::from("WmiMonitorBrightnessMethods");
        let method_name = BSTR::from("WmiSetBrightness");
        let mut class_obj: Option<IWbemClassObject> = None;
        unsafe {
            svc.GetObject(
                &class_name,
                Default::default(),
                None,
                Some(&mut class_obj),
                None,
            )
        }
        .map_err(|e| {
            BackendError::Unavailable(format!("WmiMonitorBrightnessMethods unavailable: {e}"))
        })?;
        let class_obj = class_obj.ok_or_else(|| {
            BackendError::Unavailable("WmiMonitorBrightnessMethods returned null".to_string())
        })?;

        let mut in_params_def: Option<IWbemClassObject> = None;
        unsafe { class_obj.GetMethod(&method_name, 0, &mut in_params_def, std::ptr::null_mut()) }
            .map_err(|e| BackendError::Platform {
            code: e.code().0,
            context: format!("GetMethod(WmiSetBrightness): {e}"),
        })?;
        let in_params_def = in_params_def.ok_or_else(|| {
            BackendError::Unavailable("WmiSetBrightness input schema missing".to_string())
        })?;

        let in_params =
            unsafe { in_params_def.SpawnInstance(0) }.map_err(|e| BackendError::Platform {
                code: e.code().0,
                context: format!("SpawnInstance(WmiSetBrightness): {e}"),
            })?;

        // Set Timeout (uint32, passed as VT_I4/VT_UI4 seconds = 1) and Brightness (uint8 = VT_UI1).
        let mut timeout_var = VARIANT::default();
        unsafe {
            (*timeout_var.Anonymous.Anonymous).vt = VT_I4;
            (*timeout_var.Anonymous.Anonymous).Anonymous.lVal = 1;
            in_params.Put(windows::core::w!("Timeout"), 0, &timeout_var, 0)
        }
        .map_err(|e| BackendError::Platform {
            code: e.code().0,
            context: format!("Put(Timeout): {e}"),
        })?;

        let mut bright_var = VARIANT::default();
        unsafe {
            (*bright_var.Anonymous.Anonymous).vt = VT_UI1;
            (*bright_var.Anonymous.Anonymous).Anonymous.bVal = snapped;
            in_params.Put(windows::core::w!("Brightness"), 0, &bright_var, 0)
        }
        .map_err(|e| BackendError::Platform {
            code: e.code().0,
            context: format!("Put(Brightness): {e}"),
        })?;

        // Resolve exact __RELPATH from WmiMonitorBrightnessMethods matching our active panel.
        let method_relpath = self
            .resolve_method_relpath(&target.instance_name)
            .unwrap_or_else(|| {
                let escaped = target
                    .instance_name
                    .replace('\\', "\\\\")
                    .replace('"', "\\\"");
                format!("WmiMonitorBrightnessMethods.InstanceName=\"{escaped}\"")
            });
        let object_path = BSTR::from(method_relpath);

        let mut out_params: Option<IWbemClassObject> = None;
        unsafe {
            svc.ExecMethod(
                &object_path,
                &method_name,
                Default::default(),
                None,
                &in_params,
                Some(&mut out_params),
                None,
            )
        }
        .map_err(|e| BackendError::Platform {
            code: e.code().0,
            context: format!("ExecMethod(WmiSetBrightness, path={object_path}): {e}"),
        })?;

        // Verify readback cleanly; retry briefly if panel firmware updates CurrentBrightness asynchronously.
        let mut readback = self.get_current().unwrap_or(snapped);
        for _ in 0..4 {
            if readback == snapped {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
            if let Ok(cur) = self.get_current() {
                readback = cur;
            } else {
                break;
            }
        }
        Ok(readback)
    }

    fn resolve_method_relpath(&self, instance_name: &str) -> Option<String> {
        let svc = self.services.clone()?;
        let wql = BSTR::from("WQL");
        let query = BSTR::from("SELECT __RELPATH, InstanceName FROM WmiMonitorBrightnessMethods");
        let enumerator = unsafe {
            svc.ExecQuery(
                &wql,
                &query,
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
        }
        .ok()?;
        loop {
            let mut objects = [None; 1];
            let mut returned = 0u32;
            let hr = unsafe { enumerator.Next(WBEM_INFINITE, &mut objects, &mut returned) };
            if hr.is_err() || returned == 0 {
                break;
            }
            if let Some(obj) = objects[0].take() {
                if let Some(name) = get_bstr_prop(&obj, windows::core::w!("InstanceName")) {
                    if name.eq_ignore_ascii_case(instance_name) {
                        if let Some(rel) = get_bstr_prop(&obj, windows::core::w!("__RELPATH")) {
                            return Some(rel);
                        }
                    }
                }
            }
        }
        None
    }

    fn capabilities(&self) -> BrightnessCapabilities {
        if let Some(t) = &self.cached_target {
            BrightnessCapabilities {
                readable: true,
                writable: !t.supported_levels.is_empty(),
                supported_levels: t.supported_levels.clone(),
                active_target: Some(t.instance_name.clone()),
                status_message: format!(
                    "Ready via root\\WMI ({} levels, current {}%)",
                    t.supported_levels.len(),
                    t.current_percent
                ),
            }
        } else {
            BrightnessCapabilities {
                readable: false,
                writable: false,
                supported_levels: Vec::new(),
                active_target: None,
                status_message: self.last_error.clone().unwrap_or_else(|| {
                    "Brightness control unavailable for this panel/driver.".to_string()
                }),
            }
        }
    }
}

fn read_brightness_object(obj: &IWbemClassObject) -> Option<BrightnessTarget> {
    let instance_name = get_bstr_prop(obj, windows::core::w!("InstanceName"))?;
    let active = get_bool_prop(obj, windows::core::w!("Active")).unwrap_or(false);
    let current_percent = get_u8_prop(obj, windows::core::w!("CurrentBrightness"))?;
    let supported_levels = get_u8_array_prop(obj, windows::core::w!("Level"));
    Some(BrightnessTarget {
        instance_name,
        active,
        current_percent,
        supported_levels,
        backend: "root\\WMI".to_string(),
    })
}

fn get_bstr_prop(obj: &IWbemClassObject, name: windows::core::PCWSTR) -> Option<String> {
    let mut var = VARIANT::default();
    unsafe { obj.Get(name, 0, &mut var, None, None) }.ok()?;
    let res = unsafe {
        let inner = &(*var.Anonymous.Anonymous);
        // VT_BSTR = 8
        if inner.vt.0 == 8 {
            Some(inner.Anonymous.bstrVal.to_string())
        } else {
            None
        }
    };
    let _ = unsafe { windows::Win32::System::Variant::VariantClear(&mut var) };
    res
}

fn get_bool_prop(obj: &IWbemClassObject, name: windows::core::PCWSTR) -> Option<bool> {
    let mut var = VARIANT::default();
    unsafe { obj.Get(name, 0, &mut var, None, None) }.ok()?;
    let res = unsafe {
        let inner = &(*var.Anonymous.Anonymous);
        // VT_BOOL = 11
        if inner.vt.0 == 11 {
            Some(inner.Anonymous.boolVal.as_bool())
        } else {
            None
        }
    };
    let _ = unsafe { windows::Win32::System::Variant::VariantClear(&mut var) };
    res
}

fn get_u8_prop(obj: &IWbemClassObject, name: windows::core::PCWSTR) -> Option<u8> {
    let mut var = VARIANT::default();
    unsafe { obj.Get(name, 0, &mut var, None, None) }.ok()?;
    let res = unsafe {
        let inner = &(*var.Anonymous.Anonymous);
        match inner.vt {
            VT_UI1 => Some(inner.Anonymous.bVal),
            VT_I4 => Some(inner.Anonymous.lVal.clamp(0, 100) as u8),
            VT_UI4 => Some(inner.Anonymous.ulVal.min(100) as u8),
            _ => None,
        }
    };
    let _ = unsafe { windows::Win32::System::Variant::VariantClear(&mut var) };
    res
}

fn get_u8_array_prop(obj: &IWbemClassObject, name: windows::core::PCWSTR) -> Vec<u8> {
    let mut var = VARIANT::default();
    if unsafe { obj.Get(name, 0, &mut var, None, None) }.is_err() {
        return Vec::new();
    }
    let mut out = Vec::new();
    unsafe {
        let inner = &(*var.Anonymous.Anonymous);
        // VT_ARRAY (0x2000) | VT_UI1 (0x11)
        if inner.vt.0 == (0x2000 | 0x11) {
            let psa = inner.Anonymous.parray;
            if !psa.is_null() {
                if let (Ok(lbound), Ok(ubound)) = (
                    windows::Win32::System::Ole::SafeArrayGetLBound(psa, 1),
                    windows::Win32::System::Ole::SafeArrayGetUBound(psa, 1),
                ) {
                    if ubound >= lbound {
                        for idx in lbound..=ubound {
                            let mut elem = 0u8;
                            if SafeArrayGetElement(psa, &idx, (&mut elem as *mut u8).cast()).is_ok()
                            {
                                out.push(elem);
                            }
                        }
                    }
                }
            }
        }
        let _ = windows::Win32::System::Variant::VariantClear(&mut var);
    }
    out
}

fn brightness_worker_loop(
    rx: Receiver<BrightReq>,
    init_tx: mpsc::SyncSender<Result<(), BackendError>>,
) {
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let need_uninit = hr.is_ok();
    if hr.is_err() && hr.0 != -2147417850 {
        let _ = init_tx.send(Err(BackendError::Platform {
            code: hr.0,
            context: "CoInitializeEx failed on brightness worker".to_string(),
        }));
        return;
    }

    // Best-effort process COM security init; ignore RPC_E_TOO_LATE if already initialized.
    let _ = unsafe {
        CoInitializeSecurity(
            None,
            -1,
            None,
            None,
            RPC_C_AUTHN_LEVEL_DEFAULT,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
            None,
        )
    };

    let mut state = ComWmiState::new();
    let _ = init_tx.send(Ok(()));

    while let Ok(req) = rx.recv() {
        match req {
            BrightReq::Discover(reply) => {
                let _ = reply.send(state.query_targets());
            }
            BrightReq::GetCurrent(reply) => {
                let _ = reply.send(state.get_current());
            }
            BrightReq::SetPercent(val, reply) => {
                let _ = reply.send(state.set_percent(val));
            }
            BrightReq::Capabilities(reply) => {
                let _ = reply.send(state.capabilities());
            }
            BrightReq::Refresh(reply) => {
                let _ = reply.send(state.refresh());
            }
            BrightReq::Shutdown => break,
        }
    }

    drop(state);
    if need_uninit {
        unsafe { CoUninitialize() };
    }
}

/// Optional read-only probe summary for external monitors using DXVA2 MCCS/DDC-CI.
/// Loads `dxva2.dll` dynamically via `LoadLibraryW` so normal background runs never pull it into memory.
pub fn probe_dxva2_external_summary() -> Vec<String> {
    use windows::Win32::Devices::Display::PHYSICAL_MONITOR;
    use windows::Win32::Foundation::{FreeLibrary, HANDLE, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::core::{BOOL, PCSTR, PCWSTR};

    type GetNumFn = unsafe extern "system" fn(HMONITOR, *mut u32) -> BOOL;
    type GetPhysFn = unsafe extern "system" fn(HMONITOR, u32, *mut PHYSICAL_MONITOR) -> BOOL;
    type DestroyPhysFn = unsafe extern "system" fn(u32, *mut PHYSICAL_MONITOR) -> BOOL;
    type GetBriFn = unsafe extern "system" fn(HANDLE, *mut u32, *mut u32, *mut u32) -> i32;

    let dll_name: Vec<u16> = "dxva2.dll\0".encode_utf16().collect();
    let Ok(hmod) = (unsafe { LoadLibraryW(PCWSTR(dll_name.as_ptr())) }) else {
        return vec!["dxva2.dll unavailable on this system".to_string()];
    };

    let get_num: Option<GetNumFn> = unsafe {
        GetProcAddress(
            hmod,
            PCSTR(c"GetNumberOfPhysicalMonitorsFromHMONITOR".as_ptr().cast()),
        )
        .map(|p| std::mem::transmute::<_, GetNumFn>(p))
    };
    let get_phys: Option<GetPhysFn> = unsafe {
        GetProcAddress(
            hmod,
            PCSTR(c"GetPhysicalMonitorsFromHMONITOR".as_ptr().cast()),
        )
        .map(|p| std::mem::transmute::<_, GetPhysFn>(p))
    };
    let destroy_phys: Option<DestroyPhysFn> = unsafe {
        GetProcAddress(hmod, PCSTR(c"DestroyPhysicalMonitors".as_ptr().cast()))
            .map(|p| std::mem::transmute::<_, DestroyPhysFn>(p))
    };
    let get_bri: Option<GetBriFn> = unsafe {
        GetProcAddress(hmod, PCSTR(c"GetMonitorBrightness".as_ptr().cast()))
            .map(|p| std::mem::transmute::<_, GetBriFn>(p))
    };

    struct DxvaCtx<'a> {
        get_num: GetNumFn,
        get_phys: GetPhysFn,
        destroy_phys: DestroyPhysFn,
        get_bri: GetBriFn,
        out: &'a mut Vec<String>,
    }

    let (Some(get_num), Some(get_phys), Some(destroy_phys), Some(get_bri)) =
        (get_num, get_phys, destroy_phys, get_bri)
    else {
        let _ = unsafe { FreeLibrary(hmod) };
        return vec!["dxva2.dll exports unavailable".to_string()];
    };

    unsafe extern "system" fn cb(hmon: HMONITOR, _hdc: HDC, _rc: *mut RECT, data: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(data.0 as *mut DxvaCtx<'_>) };
        let mut count = 0u32;
        if unsafe { (ctx.get_num)(hmon, &mut count) }.as_bool() && count > 0 {
            let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
            if unsafe { (ctx.get_phys)(hmon, count, monitors.as_mut_ptr()) }.as_bool() {
                for m in &monitors {
                    let desc_buf = m.szPhysicalMonitorDescription;
                    let end = desc_buf
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(desc_buf.len());
                    let desc = String::from_utf16_lossy(&desc_buf[..end]);
                    let mut min_b = 0u32;
                    let mut cur_b = 0u32;
                    let mut max_b = 0u32;
                    let supported = unsafe {
                        (ctx.get_bri)(m.hPhysicalMonitor, &mut min_b, &mut cur_b, &mut max_b)
                    } != 0;
                    if supported {
                        ctx.out.push(format!(
                            "{desc}: MCCS readable ({cur_b} in {min_b}..={max_b})"
                        ));
                    } else {
                        ctx.out.push(format!(
                            "{desc}: external brightness not supported or not validated"
                        ));
                    }
                }
                let _ = unsafe { (ctx.destroy_phys)(count, monitors.as_mut_ptr()) };
            }
        }
        BOOL(1)
    }

    let mut summary = Vec::new();
    let mut ctx = DxvaCtx {
        get_num,
        get_phys,
        destroy_phys,
        get_bri,
        out: &mut summary,
    };
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(cb),
            LPARAM((&mut ctx as *mut DxvaCtx<'_>).cast::<()>() as isize),
        )
    };
    let _ = unsafe { FreeLibrary(hmod) };
    summary
}
