use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
    CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, REG_VALUE_TYPE, RegCloseKey,
    RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::Shell::{
    QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// Reclaim cold startup/UI pages back to Windows so idle Working Set stays minimal.
pub fn trim_working_set() {
    // SAFETY: safe documented Win32 working-set hint on the current process.
    let _ = unsafe { K32EmptyWorkingSet(GetCurrentProcess()) };
}

/// Lazy Core Audio wrapper: avoids loading `AUDIOSES.DLL` and spawning COM RPC threads while idle.
struct LazyCoreAudio {
    inner: Mutex<Option<Arc<CoreAudioVolume>>>,
}

impl LazyCoreAudio {
    fn new() -> Self {
        Self {
            inner: Mutex::new(None),
        }
    }

    fn peek(&self) -> Option<Arc<CoreAudioVolume>> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn get_or_init(&self) -> Result<Arc<CoreAudioVolume>, crate::events::BackendError> {
        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(v) = guard.as_ref() {
            return Ok(Arc::clone(v));
        }
        let created = Arc::new(CoreAudioVolume::new()?);
        *guard = Some(Arc::clone(&created));
        Ok(created)
    }
}

impl VolumeControl for LazyCoreAudio {
    fn get_scalar(&self) -> Result<f32, crate::events::BackendError> {
        self.get_or_init()?.get_scalar()
    }
    fn set_scalar(&self, value: f32) -> Result<(), crate::events::BackendError> {
        self.get_or_init()?.set_scalar(value)
    }
    fn is_muted(&self) -> Result<bool, crate::events::BackendError> {
        self.get_or_init()?.is_muted()
    }
    fn set_muted(&self, muted: bool) -> Result<(), crate::events::BackendError> {
        self.get_or_init()?.set_muted(muted)
    }
    fn toggle_mute(&self) -> Result<bool, crate::events::BackendError> {
        self.get_or_init()?.toggle_mute()
    }
    fn toggle_mic_mute(&self) -> Result<bool, crate::events::BackendError> {
        self.get_or_init()?.toggle_mic_mute()
    }
    fn endpoint_name(&self) -> Result<String, crate::events::BackendError> {
        self.get_or_init()?.endpoint_name()
    }
    fn refresh_endpoint(&self) -> Result<(), crate::events::BackendError> {
        if let Some(v) = self.peek() {
            v.refresh_endpoint()
        } else {
            Ok(())
        }
    }
}

/// Lazy WMI internal brightness wrapper: avoids loading `fastprox.dll`/`wbem*` COM pools while idle.
struct LazyWmiBrightness {
    inner: Mutex<Option<Arc<WmiBrightness>>>,
}

impl LazyWmiBrightness {
    fn new() -> Self {
        Self {
            inner: Mutex::new(None),
        }
    }

    fn peek(&self) -> Option<Arc<WmiBrightness>> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn get_or_init(&self) -> Result<Arc<WmiBrightness>, crate::events::BackendError> {
        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(b) = guard.as_ref() {
            return Ok(Arc::clone(b));
        }
        let created = Arc::new(WmiBrightness::new()?);
        *guard = Some(Arc::clone(&created));
        Ok(created)
    }
}

impl BrightnessControl for LazyWmiBrightness {
    fn discover_targets(
        &self,
    ) -> Result<Vec<crate::actions::brightness::BrightnessTarget>, crate::events::BackendError>
    {
        self.get_or_init()?.discover_targets()
    }
    fn get_current(&self) -> Result<u8, crate::events::BackendError> {
        self.get_or_init()?.get_current()
    }
    fn set_percent(&self, value: u8) -> Result<u8, crate::events::BackendError> {
        self.get_or_init()?.set_percent(value)
    }
    fn capabilities(&self) -> crate::actions::brightness::BrightnessCapabilities {
        if let Some(b) = self.peek() {
            b.capabilities()
        } else {
            match self.get_or_init() {
                Ok(b) => b.capabilities(),
                Err(e) => crate::actions::brightness::BrightnessCapabilities {
                    readable: false,
                    writable: false,
                    supported_levels: Vec::new(),
                    active_target: None,
                    status_message: e.to_string(),
                },
            }
        }
    }
    fn refresh_targets(&self) -> Result<(), crate::events::BackendError> {
        if let Some(b) = self.peek() {
            b.refresh_targets()
        } else {
            Ok(())
        }
    }
}
use windows::core::{GUID, HRESULT, IUnknown, Interface, PCWSTR};

use crate::actions::brightness::{BrightnessControl, WmiBrightness};
use crate::actions::launch::{
    SafeActionExecutor, send_media_seek, send_scroll_notches, send_tab_switch, send_volume_step_key,
};
use crate::actions::volume::{CoreAudioVolume, VolumeControl};
use crate::config::{
    ActionConfig, ActivationModifier, BrightnessBackendKind, ConfigLoadReport, EdgeAction,
    EdgeTapConfig, InputMode, save_config_atomic,
};
use crate::diagnostics::{DiagnosticsInput, build_diagnostics_markdown, write_diagnostics_file};
use crate::events::{
    ActionResult, Corner, EdgeStepKind, GestureCommand, InputEvent, ResetReason, ShapeKind,
    SystemSnapshot, TapCount,
};
use crate::gesture::GestureEngine;
use crate::input::adapter::InputAdapter;
use crate::input::mouse_hook::MouseHookScreenEdgeAdapter;
use crate::input::ptp::ActiveInputStatus;
use crate::input::ptp_raw_input::RawInputPtpAdapter;
use crate::input::ptp_wm_pointer::WmPointerPtpAdapter;
use crate::logging::LocalLogger;

const RUN_REG_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE_NAME: &str = "EdgeTap";
const EVENT_CHANNEL_BOUND: usize = 256;
const ACTION_CHANNEL_BOUND: usize = 32;

/// User-scoped single-instance mutex guard (`Local\EdgeTap_SingleInstance_<username>`).
pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl SingleInstanceGuard {
    pub fn acquire() -> Result<Self, String> {
        let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".to_string());
        let safe_user: String = user
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        let name = format!("Local\\EdgeTap_SingleInstance_{safe_user}\0");
        let wide: Vec<u16> = name.encode_utf16().collect();
        // SAFETY: `wide` is NUL-terminated UTF-16 valid for the call duration.
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }
            .map_err(|e| format!("CreateMutexW failed: {e}"))?;
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            let _ = unsafe { CloseHandle(handle) };
            return Err("EdgeTap is already running for this user session.".to_string());
        }
        Ok(Self { handle })
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            let _ = unsafe { CloseHandle(self.handle) };
        }
    }
}

/// Check if per-user autostart entry exists in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn is_autostart_enabled() -> bool {
    let subkey: Vec<u16> = RUN_REG_SUBKEY.encode_utf16().chain(Some(0)).collect();
    let valname: Vec<u16> = RUN_VALUE_NAME.encode_utf16().chain(Some(0)).collect();
    let mut hkey = Default::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_QUERY_VALUE,
            &mut hkey,
        )
    }
    .is_err()
    {
        return false;
    }
    let mut size = 0u32;
    let mut reg_type = REG_VALUE_TYPE(0);
    let exists = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(valname.as_ptr()),
            None,
            Some(&mut reg_type),
            None,
            Some(&mut size),
        )
    }
    .is_ok()
        && reg_type == REG_SZ
        && size >= 4;
    let valid = if exists {
        let mut buf = vec![0u8; size as usize];
        if unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(valname.as_ptr()),
                None,
                Some(&mut reg_type),
                Some(buf.as_mut_ptr()),
                Some(&mut size),
            )
        }
        .is_ok()
        {
            let words: Vec<u16> = buf
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let raw = String::from_utf16_lossy(&words);
            let s = raw.trim_end_matches('\0').trim();
            // Handle quoted executables with trailing arguments such as `"C:\...\edgetap.exe" --background`.
            let exe_part = if let Some(after_q) = s.strip_prefix('"') {
                after_q.split('"').next().unwrap_or("")
            } else {
                s.split_whitespace().next().unwrap_or("")
            };
            !exe_part.is_empty() && Path::new(exe_part).exists()
        } else {
            false
        }
    } else {
        false
    };
    let _ = unsafe { RegCloseKey(hkey) };
    valid
}

/// Enable or disable per-user autostart by writing/removing ONLY the `EdgeTap` value.
pub fn set_autostart_enabled(enabled: bool, exe_path: &Path) -> Result<(), String> {
    let subkey: Vec<u16> = RUN_REG_SUBKEY.encode_utf16().chain(Some(0)).collect();
    let valname: Vec<u16> = RUN_VALUE_NAME.encode_utf16().chain(Some(0)).collect();
    let mut hkey = Default::default();
    unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        )
    }
    .ok()
    .map_err(|e| format!("RegOpenKeyExW(Run) failed: {e}"))?;

    let result = if enabled {
        let quoted = format!("\"{}\" --background", exe_path.display());
        let data_w: Vec<u16> = quoted.encode_utf16().chain(Some(0)).collect();
        let bytes =
            unsafe { std::slice::from_raw_parts(data_w.as_ptr().cast::<u8>(), data_w.len() * 2) };
        unsafe { RegSetValueExW(hkey, PCWSTR(valname.as_ptr()), Some(0), REG_SZ, Some(bytes)) }
            .ok()
            .map_err(|e| format!("RegSetValueExW failed: {e}"))
    } else {
        let res = unsafe { RegDeleteValueW(hkey, PCWSTR(valname.as_ptr())) };
        // Ignore ERROR_FILE_NOT_FOUND (already removed).
        if res.is_ok() || res.0 == 2 {
            Ok(())
        } else {
            Err(format!("RegDeleteValueW failed: {res:?}"))
        }
    };
    let _ = unsafe { RegCloseKey(hkey) };
    result
}

/// Lightweight OSD notification pushed from worker threads without touching UI locks.
#[derive(Debug, Clone)]
pub struct OsdEvent {
    pub label: String,
    pub percent: Option<u8>,
    /// COLORREF (0x00BBGGRR)
    pub accent_rgb: u32,
}

type OsdHook = Arc<dyn Fn(OsdEvent) + Send + Sync>;
type UpdateListener = Arc<Mutex<Option<fn()>>>;

enum ActionJob {
    SetVolume(f32),
    SetBrightness(u8),
    StepEdge { kind: EdgeStepKind, steps: i32 },
    CornerTap { corner: Corner, tap_count: TapCount },
    ShapeDrawn { shape: ShapeKind },
    RefreshDevices,
    ReloadExecutor(Box<EdgeTapConfig>),
    Shutdown,
}

/// Zero-polling physical modifier check (`GetAsyncKeyState`, zero keyboard hook / idle CPU).
fn is_activation_modifier_held(modifier: ActivationModifier) -> bool {
    let vk = match modifier {
        ActivationModifier::None => return true,
        ActivationModifier::Alt => {
            if crate::actions::launch::is_synthetic_alt_release() {
                return true;
            }
            VK_MENU.0 as i32
        }
        ActivationModifier::Ctrl => VK_CONTROL.0 as i32,
        ActivationModifier::Shift => VK_SHIFT.0 as i32,
    };
    (unsafe { GetAsyncKeyState(vk) } as u16) & 0x8000 != 0
}

/// Zero-polling check for fullscreen games/presentations or user-excluded foreground executables.
/// Never logs process names or window titles (strictly compares basename in memory).
fn is_suppressed_by_foreground(cfg: &EdgeTapConfig) -> bool {
    if cfg.app.pause_in_fullscreen {
        if let Ok(state) = unsafe { SHQueryUserNotificationState() } {
            if matches!(
                state,
                QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_BUSY | QUNS_PRESENTATION_MODE
            ) {
                return true;
            }
        }
    }
    if cfg.app.excluded_apps.is_empty() {
        return false;
    }
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return false;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return false;
    }
    let Ok(proc_h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return false;
    };
    let mut buf = [0u16; 260];
    let mut size = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            proc_h,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
    }
    .is_ok();
    let _ = unsafe { CloseHandle(proc_h) };
    if !ok || size == 0 {
        return false;
    }
    let full = String::from_utf16_lossy(&buf[..size as usize]);
    let base = Path::new(&full)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&full)
        .to_ascii_lowercase();
    cfg.app
        .excluded_apps
        .iter()
        .any(|ex| ex.trim().eq_ignore_ascii_case(&base))
}

/// Runtime controller coordinating adapters, pure gesture engine, backend workers, config, and logs.
pub struct AppController {
    config_path: PathBuf,
    config_dir: PathBuf,
    config_report: Mutex<ConfigLoadReport>,
    config: Mutex<EdgeTapConfig>,
    shared_engine_cfg: Arc<Mutex<(EdgeTapConfig, bool)>>,
    logger: LocalLogger,
    epoch: Instant,
    enabled: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    dropped_counter: Arc<AtomicU64>,
    dropped_actions: Arc<AtomicU64>,
    input_status: Mutex<ActiveInputStatus>,
    adapter: Mutex<Option<Box<dyn InputAdapter>>>,
    event_tx: SyncSender<InputEvent>,
    action_tx: SyncSender<ActionJob>,
    volume: Option<Arc<dyn VolumeControl>>,
    brightness: Option<Arc<dyn BrightnessControl>>,
    audio_lazy: Option<Arc<LazyCoreAudio>>,
    brightness_lazy: Option<Arc<LazyWmiBrightness>>,
    osd_hook: Arc<Mutex<Option<OsdHook>>>,
    update_status: Arc<Mutex<crate::updater::UpdateStatus>>,
    update_busy: Arc<AtomicBool>,
    update_listener: UpdateListener,
    update_init_stop: Arc<(Mutex<bool>, Condvar)>,
    engine_thread: Option<JoinHandle<()>>,
    action_thread: Option<JoinHandle<()>>,
}

impl AppController {
    pub fn start(config_path: PathBuf) -> Result<Arc<Self>, String> {
        let config_dir = config_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(EdgeTapConfig::default_config_dir);
        let logger = LocalLogger::new(Some(&config_dir));
        let report = EdgeTapConfig::load_or_create(&config_path);
        let cfg = report.config.clone();
        logger.set_file_logging(cfg.app.enable_logging);

        logger.info(
            "app",
            &format!(
                "Starting EdgeTap v{} (config={}, created_default={}, fallback={})",
                env!("CARGO_PKG_VERSION"),
                report.path.display(),
                report.created_default,
                report.used_fallback_defaults
            ),
        );
        for issue in &report.issues {
            logger.warn("config", &format!("{}: {}", issue.key, issue.message));
        }

        // Lazy on-demand backends: keep AUDIOSES/fastprox/COM RPC pools unloaded during idle startup.
        // Keep brightness_lazy allocated even if currently disabled so enabling it in Settings works live.
        let audio_lazy = Arc::new(LazyCoreAudio::new());
        let volume: Option<Arc<dyn VolumeControl>> = Some(audio_lazy.clone());
        let brightness_lazy = Arc::new(LazyWmiBrightness::new());
        let brightness: Option<Arc<dyn BrightnessControl>> = Some(brightness_lazy.clone());

        let epoch = Instant::now();
        let enabled = Arc::new(AtomicBool::new(cfg.app.start_enabled));
        let paused = Arc::new(AtomicBool::new(false));
        let dropped_counter = Arc::new(AtomicU64::new(0));
        let dropped_actions = Arc::new(AtomicU64::new(0));

        let (event_tx, event_rx) = mpsc::sync_channel::<InputEvent>(EVENT_CHANNEL_BOUND);
        let (action_tx, action_rx) = mpsc::sync_channel::<ActionJob>(ACTION_CHANNEL_BOUND);

        // Dedicated action worker thread (128 KB stack, bounded channel).
        let osd_hook: Arc<Mutex<Option<OsdHook>>> = Arc::new(Mutex::new(None));
        let act_vol = volume.clone();
        let act_bri = brightness.clone();
        let act_cfg = cfg.clone();
        let act_log = logger.clone();
        let act_osd = Arc::clone(&osd_hook);
        let action_thread = thread::Builder::new()
            .name("edgetap-actions".to_string())
            .stack_size(128 * 1024)
            .spawn(move || {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    action_worker_loop(action_rx, act_vol, act_bri, act_cfg, act_log, act_osd);
                }));
            })
            .map_err(|e| format!("failed to spawn action worker: {e}"))?;

        // Dedicated event-driven gesture engine thread (128 KB stack, 0% CPU idle).
        let eng_enabled = Arc::clone(&enabled);
        let eng_paused = Arc::clone(&paused);
        let eng_vol = volume.clone();
        let eng_bri = brightness.clone();
        let eng_action_tx = action_tx.clone();
        let eng_dropped_actions = Arc::clone(&dropped_actions);
        let eng_cfg = cfg.clone();
        let eng_log = logger.clone();
        let allow_screen_edge = cfg.app.input_mode == InputMode::ScreenEdgeFallback
            || cfg.app.allow_screen_edge_auto_fallback;
        let shared_engine_cfg = Arc::new(Mutex::new((eng_cfg, allow_screen_edge)));
        let engine_cfg_ref = Arc::clone(&shared_engine_cfg);

        let engine_thread = thread::Builder::new()
            .name("edgetap-gesture-engine".to_string())
            .stack_size(128 * 1024)
            .spawn(move || {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    gesture_worker_loop(
                        event_rx,
                        engine_cfg_ref,
                        epoch,
                        eng_enabled,
                        eng_paused,
                        eng_vol,
                        eng_bri,
                        eng_action_tx,
                        eng_dropped_actions,
                        eng_log,
                    );
                }));
            })
            .map_err(|e| format!("failed to spawn gesture engine worker: {e}"))?;

        let controller = Arc::new(Self {
            config_path,
            config_dir,
            config_report: Mutex::new(report),
            config: Mutex::new(cfg.clone()),
            shared_engine_cfg,
            logger,
            epoch,
            enabled,
            paused,
            dropped_counter,
            dropped_actions,
            input_status: Mutex::new(ActiveInputStatus::disabled("Initializing...")),
            adapter: Mutex::new(None),
            event_tx,
            action_tx,
            volume,
            brightness,
            audio_lazy: Some(audio_lazy),
            brightness_lazy: Some(brightness_lazy),
            osd_hook,
            update_status: Arc::new(Mutex::new(crate::updater::UpdateStatus::NotChecked)),
            update_busy: Arc::new(AtomicBool::new(false)),
            update_listener: Arc::new(Mutex::new(None)),
            update_init_stop: Arc::new((Mutex::new(false), Condvar::new())),
            engine_thread: Some(engine_thread),
            action_thread: Some(action_thread),
        });

        controller.apply_input_mode(cfg.app.input_mode, cfg.app.allow_screen_edge_auto_fallback);
        controller.maybe_schedule_auto_update_check();
        trim_working_set();
        Ok(controller)
    }

    pub fn config(&self) -> EdgeTapConfig {
        match self.config.lock() {
            Ok(g) => g.clone(),
            Err(p) => p.into_inner().clone(),
        }
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    pub fn input_status(&self) -> ActiveInputStatus {
        match self.input_status.lock() {
            Ok(g) => g.clone(),
            Err(p) => p.into_inner().clone(),
        }
    }

    pub fn set_osd_hook(&self, hook: Option<OsdHook>) {
        *self.osd_hook.lock().unwrap_or_else(|p| p.into_inner()) = hook;
    }

    pub fn emit_osd(&self, event: OsdEvent) {
        if !self.config().app.show_osd {
            return;
        }
        let cb = self
            .osd_hook
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some(f) = cb {
            f(event);
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    pub fn set_enabled(&self, val: bool) {
        self.enabled.store(val, Ordering::Release);
        if !val {
            let _ = self
                .event_tx
                .try_send(InputEvent::Reset(ResetReason::Disabled));
        }
        self.logger.info("app", &format!("Gestures enabled={val}"));
    }

    pub fn set_paused(&self, val: bool) {
        self.paused.store(val, Ordering::Release);
        if val {
            let _ = self
                .event_tx
                .try_send(InputEvent::Reset(ResetReason::Paused));
        }
        self.logger.info("app", &format!("Gestures paused={val}"));
    }

    /// Non-waking status label for the tray context menu (avoids loading COM DLLs on right-click).
    pub fn audio_menu_status(&self) -> &'static str {
        match &self.audio_lazy {
            Some(l) if l.peek().is_some() => "Ready",
            Some(_) => "On-demand",
            None => "Unavail",
        }
    }

    /// Non-waking status label for the tray context menu (avoids loading WMI DLLs on right-click).
    pub fn brightness_menu_status(&self) -> &'static str {
        if self.config().brightness.backend == BrightnessBackendKind::Disabled {
            return "Disabled";
        }
        match &self.brightness_lazy {
            Some(l) => match l.peek() {
                Some(b) if b.capabilities().writable => "Ready",
                Some(_) => "Unavail",
                None => "On-demand",
            },
            None => "Disabled",
        }
    }

    pub fn audio_status_text(&self) -> String {
        match &self.volume {
            Some(v) => match (v.endpoint_name(), v.get_scalar(), v.is_muted()) {
                (Ok(name), Ok(s), Ok(m)) => {
                    format!(
                        "Ready: {name} ({:.0}%{})",
                        s * 100.0,
                        if m { ", muted" } else { "" }
                    )
                }
                (Ok(name), _, _) => format!("Endpoint found: {name}"),
                (Err(e), _, _) => format!("Unavailable: {e}"),
            },
            None => "Unavailable (Core Audio init failed)".to_string(),
        }
    }

    pub fn brightness_status_text(&self) -> String {
        if self.config().brightness.backend == BrightnessBackendKind::Disabled {
            return "Disabled in configuration.".to_string();
        }
        match &self.brightness {
            Some(b) => b.capabilities().status_message,
            None => "Brightness control unavailable for this panel/driver; volume gestures remain enabled.".to_string(),
        }
    }

    pub fn notify_power_event(&self) {
        let _ = self
            .event_tx
            .try_send(InputEvent::Reset(ResetReason::PowerSuspendOrResume));
        let _ = self.action_tx.try_send(ActionJob::RefreshDevices);
        self.logger.info(
            "lifecycle",
            "Power event received; gesture state reset and backends refreshed",
        );
    }

    pub fn notify_display_change(&self) {
        let _ = self
            .event_tx
            .try_send(InputEvent::Reset(ResetReason::DisplayChanged));
        let _ = self.action_tx.try_send(ActionJob::RefreshDevices);
        self.logger.info(
            "lifecycle",
            "Display topology changed; gesture state reset and brightness targets refreshed",
        );
    }

    pub fn set_input_mode(&self, mode: InputMode) -> Result<(), String> {
        let mut cfg = self.config();
        cfg.app.input_mode = mode;
        save_config_atomic(&self.config_path, &cfg).map_err(|e| e.to_string())?;
        let auto = cfg.app.allow_screen_edge_auto_fallback;
        let allow_screen_edge = mode == InputMode::ScreenEdgeFallback || auto;
        *self.config.lock().unwrap_or_else(|p| p.into_inner()) = cfg.clone();
        if let Ok(mut rep) = self.config_report.lock() {
            rep.config = cfg.clone();
        }
        *self
            .shared_engine_cfg
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = (cfg.clone(), allow_screen_edge);
        let _ = self
            .action_tx
            .try_send(ActionJob::ReloadExecutor(Box::new(cfg)));
        let _ = self
            .event_tx
            .try_send(InputEvent::Reset(ResetReason::ConfigReloaded));
        self.apply_input_mode(mode, auto);
        Ok(())
    }

    pub fn set_update_listener(&self, cb: Option<fn()>) {
        *self
            .update_listener
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = cb;
    }

    pub fn update_status(&self) -> crate::updater::UpdateStatus {
        self.update_status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn set_update_status(&self, next: crate::updater::UpdateStatus) {
        *self.update_status.lock().unwrap_or_else(|p| p.into_inner()) = next;
        let cb = *self
            .update_listener
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if let Some(f) = cb {
            f();
        }
    }

    pub fn set_file_logging(&self, enabled: bool) {
        self.logger.set_file_logging(enabled);
    }

    fn maybe_schedule_auto_update_check(self: &Arc<Self>) {
        let cfg = self.config();
        if !cfg.app.check_updates {
            return;
        }
        let now = crate::updater::current_unix_secs();
        if cfg.app.last_update_check_unix > 0
            && now.saturating_sub(cfg.app.last_update_check_unix)
                < crate::updater::UPDATE_CHECK_INTERVAL_SECS
        {
            return;
        }
        let weak = Arc::downgrade(self);
        let stop = Arc::clone(&self.update_init_stop);
        let _ = thread::Builder::new()
            .name("edgetap-update-init".to_string())
            .stack_size(128 * 1024)
            .spawn(move || {
                // Keep cold startup instant and idle RAM minimal before a single background check.
                // Hold only a Weak ref so exiting within 10s still runs AppController::shutdown().
                let (lock, cvar) = &*stop;
                let guard = lock.lock().unwrap_or_else(|p| p.into_inner());
                let (guard, _) = cvar
                    .wait_timeout_while(guard, Duration::from_secs(10), |stopped| !*stopped)
                    .unwrap_or_else(|p| p.into_inner());
                if *guard {
                    return;
                }
                drop(guard);
                if let Some(me) = weak.upgrade() {
                    if me.config().app.check_updates {
                        me.start_update_check(false);
                    }
                }
            });
    }

    pub fn start_update_check(self: &Arc<Self>, force: bool) {
        let cfg = self.config();
        if !force && !cfg.app.check_updates {
            return;
        }
        if self
            .update_busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        self.set_update_status(crate::updater::UpdateStatus::Checking);
        let me = Arc::clone(self);
        let spawned = thread::Builder::new()
            .name("edgetap-update-check".to_string())
            .stack_size(256 * 1024)
            .spawn(move || {
                let res = crate::updater::check_latest_release();
                let checked_at = crate::updater::format_local_clock_now();
                match res {
                    Ok(Some(info)) => {
                        let mut updated = me.config();
                        updated.app.last_update_check_unix = crate::updater::current_unix_secs();
                        let _ = me.save_config_quiet(updated);
                        if crate::updater::is_newer_version(
                            &info.version,
                            env!("CARGO_PKG_VERSION"),
                        ) {
                            me.logger.info(
                                "updater",
                                &format!("New version available: {}", info.tag_name),
                            );
                            me.set_update_status(crate::updater::UpdateStatus::UpdateAvailable {
                                info,
                                checked_at,
                            });
                        } else {
                            me.set_update_status(crate::updater::UpdateStatus::UpToDate {
                                checked_at,
                            });
                        }
                    }
                    Ok(None) => {
                        me.set_update_status(crate::updater::UpdateStatus::UpToDate { checked_at });
                    }
                    Err(message) => {
                        me.logger.warn("updater", &message);
                        me.set_update_status(crate::updater::UpdateStatus::Error { message });
                    }
                }
                me.update_busy.store(false, Ordering::Release);
            });
        if spawned.is_err() {
            self.update_busy.store(false, Ordering::Release);
            self.set_update_status(crate::updater::UpdateStatus::Error {
                message: "Could not start update checker thread.".to_string(),
            });
        }
    }

    pub fn start_update_download(self: &Arc<Self>, info: crate::updater::ReleaseInfo) {
        if self
            .update_busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let ver = info.version.clone();
        self.set_update_status(crate::updater::UpdateStatus::Downloading {
            version: ver.clone(),
            percent: 0,
        });
        let me = Arc::clone(self);
        let dest_dir = self.config_dir.join("updates");
        let spawned = thread::Builder::new()
            .name("edgetap-update-dl".to_string())
            .stack_size(256 * 1024)
            .spawn(move || {
                let ver_cb = ver.clone();
                let me_cb = Arc::clone(&me);
                let res = crate::updater::download_and_verify_installer(&info, &dest_dir, |pct| {
                    me_cb.set_update_status(crate::updater::UpdateStatus::Downloading {
                        version: ver_cb.clone(),
                        percent: pct,
                    });
                });
                match res {
                    Ok(path) => {
                        me.logger.info(
                            "updater",
                            &format!("Verified update installer ready for v{ver}"),
                        );
                        me.set_update_status(crate::updater::UpdateStatus::ReadyToInstall {
                            version: ver,
                            path,
                        });
                    }
                    Err(message) => {
                        me.logger.warn("updater", &message);
                        me.set_update_status(crate::updater::UpdateStatus::Error { message });
                    }
                }
                me.update_busy.store(false, Ordering::Release);
            });
        if spawned.is_err() {
            self.update_busy.store(false, Ordering::Release);
            self.set_update_status(crate::updater::UpdateStatus::Error {
                message: "Could not start update download thread.".to_string(),
            });
        }
    }

    pub fn save_config_quiet(&self, new_cfg: EdgeTapConfig) -> Result<(), String> {
        let prev_mode = self.config().app.input_mode;
        let prev_auto = self.config().app.allow_screen_edge_auto_fallback;
        save_config_atomic(&self.config_path, &new_cfg).map_err(|e| e.to_string())?;
        self.logger.set_file_logging(new_cfg.app.enable_logging);
        let mode = new_cfg.app.input_mode;
        let auto = new_cfg.app.allow_screen_edge_auto_fallback;
        let allow_screen_edge = mode == InputMode::ScreenEdgeFallback || auto;
        *self.config.lock().unwrap_or_else(|p| p.into_inner()) = new_cfg.clone();
        if let Ok(mut rep) = self.config_report.lock() {
            rep.config = new_cfg.clone();
            rep.issues.clear();
            rep.used_fallback_defaults = false;
        }
        *self
            .shared_engine_cfg
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = (new_cfg.clone(), allow_screen_edge);
        let _ = self
            .action_tx
            .try_send(ActionJob::ReloadExecutor(Box::new(new_cfg)));
        let _ = self
            .event_tx
            .try_send(InputEvent::Reset(ResetReason::ConfigReloaded));
        if mode != prev_mode || auto != prev_auto {
            self.apply_input_mode(mode, auto);
        }
        Ok(())
    }

    pub fn save_and_reload_config(&self, new_cfg: EdgeTapConfig) -> Result<(), String> {
        save_config_atomic(&self.config_path, &new_cfg).map_err(|e| e.to_string())?;
        self.logger.set_file_logging(new_cfg.app.enable_logging);
        let mode = new_cfg.app.input_mode;
        let auto = new_cfg.app.allow_screen_edge_auto_fallback;
        let allow_screen_edge = mode == InputMode::ScreenEdgeFallback || auto;
        *self.config.lock().unwrap_or_else(|p| p.into_inner()) = new_cfg.clone();
        if let Ok(mut rep) = self.config_report.lock() {
            rep.config = new_cfg.clone();
            rep.issues.clear();
            rep.used_fallback_defaults = false;
        }
        *self
            .shared_engine_cfg
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = (new_cfg.clone(), allow_screen_edge);
        let _ = self
            .action_tx
            .try_send(ActionJob::ReloadExecutor(Box::new(new_cfg)));
        let _ = self
            .event_tx
            .try_send(InputEvent::Reset(ResetReason::ConfigReloaded));
        self.apply_input_mode(mode, auto);
        self.logger
            .info("config", "Configuration saved atomically and reloaded");
        Ok(())
    }

    pub fn toggle_speaker_mute(&self) -> Result<bool, String> {
        let vol = self
            .volume
            .as_ref()
            .ok_or_else(|| "Audio backend unavailable".to_string())?;
        vol.toggle_mute().map_err(|e| e.to_string())
    }

    pub fn toggle_mic_mute(&self) -> Result<bool, String> {
        let vol = self
            .volume
            .as_ref()
            .ok_or_else(|| "Audio backend unavailable".to_string())?;
        vol.toggle_mic_mute().map_err(|e| e.to_string())
    }

    pub fn log_warn(&self, component: &str, msg: &str) {
        self.logger.warn(component, msg);
    }

    pub fn dropped_counts(&self) -> (u64, u64) {
        let dropped_in = self
            .adapter
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .map(|a| a.dropped_events())
            .unwrap_or(0)
            + self.dropped_counter.load(Ordering::Relaxed);
        (dropped_in, self.dropped_actions.load(Ordering::Relaxed))
    }

    pub fn export_diagnostics(&self, include_dxva2: bool) -> Result<PathBuf, String> {
        let status = self.input_status();
        let audio = self.audio_status_text();
        let bri_caps = self.brightness.as_ref().map(|b| b.capabilities());
        let report = self
            .config_report
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let dropped = self
            .adapter
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .map(|a| a.dropped_events())
            .unwrap_or(0)
            + self.dropped_counter.load(Ordering::Relaxed);

        let dropped_actions = self.dropped_actions.load(Ordering::Relaxed);
        let md = build_diagnostics_markdown(&DiagnosticsInput {
            input_status: &status,
            audio_status: &audio,
            brightness_caps: bri_caps.as_ref(),
            config_report: &report,
            dropped_events: dropped,
            dropped_actions,
            include_dxva2_probe: include_dxva2,
            logger: &self.logger,
        });
        write_diagnostics_file(&self.config_dir, &md)
    }

    fn apply_input_mode(&self, mode: InputMode, allow_screen_edge_auto_fallback: bool) {
        // Stop any existing adapter first so hooks/registrations never stack.
        if let Some(mut prev) = self
            .adapter
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
        {
            self.dropped_counter
                .fetch_add(prev.dropped_events(), Ordering::Relaxed);
            let _ = prev.stop();
        }
        let _ = self
            .event_tx
            .try_send(InputEvent::Reset(ResetReason::AdapterRestart));

        let (maybe_adapter, status): (Option<Box<dyn InputAdapter>>, ActiveInputStatus) = match mode
        {
            InputMode::Disabled => (None, ActiveInputStatus::disabled("Disabled in settings")),
            InputMode::PtpRawInput => {
                let mut a = RawInputPtpAdapter::with_epoch(self.epoch);
                match a.start(self.event_tx.clone()) {
                    Ok(()) => {
                        let caps = a.capabilities();
                        let st = ActiveInputStatus {
                            label: "Touchpad mode available (RawInput PTP)".to_string(),
                            detail: caps.notes.clone(),
                            coordinate_space: Some(caps.coordinate_space),
                            source: Some(caps.source),
                            global_single_finger: caps.single_finger_contacts,
                            is_screen_edge_fallback: false,
                            physical_rect: caps.physical_rect,
                            capabilities: Some(caps),
                        };
                        (Some(Box::new(a)), st)
                    }
                    Err(e) => (None, ActiveInputStatus::unavailable(e)),
                }
            }
            InputMode::PtpWmPointer => {
                let mut a = WmPointerPtpAdapter::with_epoch(self.epoch);
                match a.start(self.event_tx.clone()) {
                    Ok(()) => {
                        let caps = a.capabilities();
                        let st = ActiveInputStatus {
                            label: "Touchpad scoped mode (WM_POINTER)".to_string(),
                            detail: caps.notes.clone(),
                            coordinate_space: Some(caps.coordinate_space),
                            source: Some(caps.source),
                            global_single_finger: false,
                            is_screen_edge_fallback: false,
                            physical_rect: caps.physical_rect,
                            capabilities: Some(caps),
                        };
                        (Some(Box::new(a)), st)
                    }
                    Err(e) => (None, ActiveInputStatus::unavailable(e)),
                }
            }
            InputMode::ScreenEdgeFallback => {
                let mut a = MouseHookScreenEdgeAdapter::with_epoch(self.epoch);
                match a.start(self.event_tx.clone()) {
                    Ok(()) => {
                        let caps = a.capabilities();
                        let st = ActiveInputStatus {
                            label: "Screen-edge fallback active (display edges)".to_string(),
                            detail: caps.notes.clone(),
                            coordinate_space: Some(caps.coordinate_space),
                            source: Some(caps.source),
                            global_single_finger: false,
                            is_screen_edge_fallback: true,
                            physical_rect: None,
                            capabilities: Some(caps),
                        };
                        (Some(Box::new(a)), st)
                    }
                    Err(e) => (None, ActiveInputStatus::unavailable(e)),
                }
            }
            InputMode::PtpPreferred => {
                let mut raw = RawInputPtpAdapter::with_epoch(self.epoch);
                let raw_err = if raw.has_device() {
                    match raw.start(self.event_tx.clone()) {
                        Ok(()) => {
                            let caps = raw.capabilities();
                            let st = ActiveInputStatus {
                                label: "Touchpad mode available (RawInput PTP)".to_string(),
                                detail: caps.notes.clone(),
                                coordinate_space: Some(caps.coordinate_space),
                                source: Some(caps.source),
                                global_single_finger: caps.single_finger_contacts,
                                is_screen_edge_fallback: false,
                                physical_rect: caps.physical_rect,
                                capabilities: Some(caps),
                            };
                            *self.input_status.lock().unwrap_or_else(|p| p.into_inner()) = st;
                            *self.adapter.lock().unwrap_or_else(|p| p.into_inner()) =
                                Some(Box::new(raw));
                            self.logger
                                .info("input", "Touchpad mode available (RawInput PTP)");
                            return;
                        }
                        Err(e) => Some(e),
                    }
                } else {
                    None
                };
                if allow_screen_edge_auto_fallback {
                    let mut fallback = MouseHookScreenEdgeAdapter::with_epoch(self.epoch);
                    match fallback.start(self.event_tx.clone()) {
                        Ok(()) => {
                            let caps = fallback.capabilities();
                            let st = ActiveInputStatus {
                                label: "Screen-edge fallback active (display edges)".to_string(),
                                detail:
                                    "No RawInput PTP device available; explicit auto-fallback enabled."
                                        .to_string(),
                                coordinate_space: Some(caps.coordinate_space),
                                source: Some(caps.source),
                                global_single_finger: false,
                                is_screen_edge_fallback: true,
                                physical_rect: None,
                                capabilities: Some(caps),
                            };
                            (Some(Box::new(fallback)), st)
                        }
                        Err(e) => (None, ActiveInputStatus::unavailable(e)),
                    }
                } else {
                    let detail = match raw_err {
                        Some(err) => format!(
                            "Precision Touchpad found, but RawInput registration failed: {err}. Select Screen-Edge Fallback explicitly if needed."
                        ),
                        None => "Physical touchpad mode unavailable (no 0x0D/0x05 PTP device). Select Screen-Edge Fallback explicitly if you want display-edge controls.".to_string(),
                    };
                    (None, ActiveInputStatus::unavailable(detail))
                }
            }
        };

        self.logger
            .info("input", &format!("{} -- {}", status.label, status.detail));
        *self.input_status.lock().unwrap_or_else(|p| p.into_inner()) = status;
        *self.adapter.lock().unwrap_or_else(|p| p.into_inner()) = maybe_adapter;
    }

    pub fn shutdown(&mut self) {
        self.logger.info("app", "Shutting down EdgeTap cleanly");
        {
            let (lock, cvar) = &*self.update_init_stop;
            *lock.lock().unwrap_or_else(|p| p.into_inner()) = true;
            cvar.notify_all();
        }
        if let Some(mut adapter) = self
            .adapter
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
        {
            let _ = adapter.stop();
        }
        let _ = self
            .event_tx
            .try_send(InputEvent::Reset(ResetReason::Shutdown));
        let _ = self.action_tx.try_send(ActionJob::Shutdown);
        if let Some(h) = self.engine_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.action_thread.take() {
            let _ = h.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn gesture_worker_loop(
    rx: mpsc::Receiver<InputEvent>,
    cfg_state: Arc<Mutex<(EdgeTapConfig, bool)>>,
    epoch: Instant,
    enabled: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    volume: Option<Arc<dyn VolumeControl>>,
    brightness: Option<Arc<dyn BrightnessControl>>,
    action_tx: SyncSender<ActionJob>,
    dropped_actions: Arc<AtomicU64>,
    logger: LocalLogger,
) {
    let (mut cur_cfg, init_screen) = cfg_state.lock().unwrap_or_else(|p| p.into_inner()).clone();
    let mut zones = crate::gesture::ZoneMap::from(&cur_cfg.zones);
    let mut engine = GestureEngine::new(cur_cfg.clone(), init_screen);
    let mut cached_snapshot = SystemSnapshot::default();
    let mut last_vol_refresh: Option<Instant> = None;
    let mut last_bri_refresh: Option<Instant> = None;

    let refresh_for_edge = |edge: crate::config::Edge,
                            cfg: &EdgeTapConfig,
                            snap: &mut SystemSnapshot,
                            last_vol: &mut Option<Instant>,
                            last_bri: &mut Option<Instant>| {
        let extra = match edge {
            crate::config::Edge::Left => cfg.extra_edges.left_action,
            crate::config::Edge::Top => cfg.extra_edges.top_action,
            crate::config::Edge::Bottom => cfg.extra_edges.bottom_action,
            _ => EdgeAction::None,
        };
        let wants_vol =
            cfg.volume.enabled && (cfg.volume.edge == edge || extra == EdgeAction::Volume);
        let wants_bri = cfg.brightness.enabled
            && cfg.brightness.backend != BrightnessBackendKind::Disabled
            && (cfg.brightness.edge == edge || extra == EdgeAction::Brightness);
        // Only wake lazy Core Audio / WMI backends when a finger actually begins inside that strip!
        if wants_vol && !last_vol.is_some_and(|t| t.elapsed() < Duration::from_millis(400)) {
            if let Some(v) = &volume {
                snap.volume_percent = v.get_scalar().ok().map(|s| s * 100.0);
            }
            *last_vol = Some(Instant::now());
        }
        if wants_bri && !last_bri.is_some_and(|t| t.elapsed() < Duration::from_millis(400)) {
            if let Some(b) = &brightness {
                snap.brightness_percent = b.get_current().ok().map(f32::from);
            }
            *last_bri = Some(Instant::now());
        }
    };

    loop {
        let now_ms = epoch.elapsed().as_millis() as u64;
        // Event-driven wait: block indefinitely when no corner tap window is pending.
        let recv_res = match engine.next_deadline_ms() {
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(deadline_ms) => {
                let wait_ms = deadline_ms.saturating_sub(now_ms);
                rx.recv_timeout(Duration::from_millis(wait_ms))
            }
        };

        match recv_res {
            Ok(InputEvent::Reset(ResetReason::Shutdown)) => break,
            Ok(InputEvent::Reset(ResetReason::ConfigReloaded)) => {
                let (new_cfg, allow_screen) =
                    cfg_state.lock().unwrap_or_else(|p| p.into_inner()).clone();
                zones = crate::gesture::ZoneMap::from(&new_cfg.zones);
                cur_cfg = new_cfg.clone();
                engine.update_config(new_cfg, allow_screen);
                last_vol_refresh = None;
                last_bri_refresh = None;
            }
            Ok(ev) => {
                if !enabled.load(Ordering::Acquire) || paused.load(Ordering::Acquire) {
                    engine.reset();
                    continue;
                }
                let gate_event = match &ev {
                    InputEvent::Contact(_) => true,
                    InputEvent::ScreenPointer {
                        button_down: true, ..
                    } => {
                        cur_cfg.app.input_mode == InputMode::ScreenEdgeFallback
                            || cur_cfg.app.allow_screen_edge_auto_fallback
                    }
                    _ => false,
                };
                if gate_event && !is_activation_modifier_held(cur_cfg.app.activation_modifier) {
                    engine.reset();
                    continue;
                }
                match &ev {
                    InputEvent::Contact(c) if c.phase == crate::events::ContactPhase::Down => {
                        if is_suppressed_by_foreground(&cur_cfg) {
                            engine.reset();
                            continue;
                        }
                        if let Some((nx, ny)) = c.as_touchpad_normalized() {
                            if let crate::gesture::Zone::Edge(edge) = zones.classify(nx, ny) {
                                refresh_for_edge(
                                    edge,
                                    &cur_cfg,
                                    &mut cached_snapshot,
                                    &mut last_vol_refresh,
                                    &mut last_bri_refresh,
                                );
                            }
                        }
                    }
                    InputEvent::ScreenPointer {
                        x,
                        y,
                        screen_width,
                        screen_height,
                        button_down: true,
                        ..
                    } if cur_cfg.app.input_mode == InputMode::ScreenEdgeFallback
                        || cur_cfg.app.allow_screen_edge_auto_fallback =>
                    {
                        if is_suppressed_by_foreground(&cur_cfg) {
                            engine.reset();
                            continue;
                        }
                        if let crate::gesture::Zone::Edge(edge) =
                            zones.classify_screen_edge(*x, *y, *screen_width, *screen_height)
                        {
                            refresh_for_edge(
                                edge,
                                &cur_cfg,
                                &mut cached_snapshot,
                                &mut last_vol_refresh,
                                &mut last_bri_refresh,
                            );
                        }
                    }
                    _ => {}
                }

                // Coalesce burst `Move` events if more are already waiting in the channel? Keep order safe
                // for Down/Up/Cancel/FrameSync; feed directly since channel bound is 256 and engine is O(1).
                let cmds = engine.on_event(ev, cached_snapshot);
                dispatch_commands(
                    cmds,
                    &action_tx,
                    &dropped_actions,
                    &mut cached_snapshot,
                    &logger,
                );
            }
            Err(RecvTimeoutError::Timeout) => {
                let tick_ms = epoch.elapsed().as_millis() as u64;
                let cmds = engine.on_tick(tick_ms);
                dispatch_commands(
                    cmds,
                    &action_tx,
                    &dropped_actions,
                    &mut cached_snapshot,
                    &logger,
                );
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn dispatch_commands(
    cmds: Vec<GestureCommand>,
    action_tx: &SyncSender<ActionJob>,
    dropped_actions: &AtomicU64,
    cached: &mut SystemSnapshot,
    logger: &LocalLogger,
) {
    for cmd in cmds {
        match cmd {
            GestureCommand::SetVolumePercent { percent, .. } => {
                cached.volume_percent = Some(percent);
                if action_tx
                    .try_send(ActionJob::SetVolume(percent / 100.0))
                    .is_err()
                {
                    dropped_actions.fetch_add(1, Ordering::Relaxed);
                }
            }
            GestureCommand::SetBrightnessPercent { percent, .. } => {
                cached.brightness_percent = Some(percent);
                if action_tx
                    .try_send(ActionJob::SetBrightness(percent.round() as u8))
                    .is_err()
                {
                    dropped_actions.fetch_add(1, Ordering::Relaxed);
                }
            }
            GestureCommand::StepEdge { kind, steps, .. } => {
                if action_tx
                    .try_send(ActionJob::StepEdge { kind, steps })
                    .is_err()
                {
                    dropped_actions.fetch_add(1, Ordering::Relaxed);
                }
            }
            GestureCommand::CornerTap {
                corner, tap_count, ..
            } => {
                logger.info(
                    "gesture",
                    &format!("Corner tap dispatched: {:?} {:?}", corner, tap_count),
                );
                if action_tx
                    .try_send(ActionJob::CornerTap { corner, tap_count })
                    .is_err()
                {
                    dropped_actions.fetch_add(1, Ordering::Relaxed);
                }
            }
            GestureCommand::ShapeDrawn { shape, score, .. } => {
                logger.info(
                    "gesture",
                    &format!(
                        "Shape matched: {} ({:.0}%)",
                        shape.display_name(),
                        (score * 100.0).round()
                    ),
                );
                if action_tx.try_send(ActionJob::ShapeDrawn { shape }).is_err() {
                    dropped_actions.fetch_add(1, Ordering::Relaxed);
                }
            }
            GestureCommand::StateChanged { .. } => {}
        }
    }
}

/// Trigger Windows 11's real built-in bottom-center Brightness slider bar via ImmersiveShell COM.
/// Verified returning `S_OK` on Windows 11 Pro Build 26320; returns `false` on unsupported builds so
/// callers fall back cleanly to EdgeTap's own slider pill.
fn show_native_brightness_osd() -> bool {
    const CLSID_IMMERSIVE_SHELL: GUID = GUID::from_u128(0xC2F03A33_21F5_47FA_B4BB_156362A2F239);
    const IID_ISERVICE_PROVIDER: GUID = GUID::from_u128(0x6D5140C1_7436_11CE_8034_00AA006009FA);
    const SID_IMMERSIVE_FLYOUT: GUID = GUID::from_u128(0x41F9D2FB_7834_4AB6_8B1B_73E74064B465);

    type QueryServiceFn = unsafe extern "system" fn(
        *mut c_void,
        *const GUID,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT;
    type ShowFlyoutFn = unsafe extern "system" fn(*mut c_void, i32, u32) -> HRESULT;
    type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;

    unsafe {
        let Ok(shell): Result<IUnknown, _> =
            CoCreateInstance(&CLSID_IMMERSIVE_SHELL, None, CLSCTX_LOCAL_SERVER)
        else {
            return false;
        };
        let mut sp_ptr: *mut c_void = std::ptr::null_mut();
        if shell.query(&IID_ISERVICE_PROVIDER, &mut sp_ptr).is_err() || sp_ptr.is_null() {
            return false;
        }
        let sp_vtbl = *(sp_ptr as *const *const usize);
        let query_service: QueryServiceFn = std::mem::transmute(*sp_vtbl.add(3));
        let sp_release: ReleaseFn = std::mem::transmute(*sp_vtbl.add(2));

        let mut flyout_ptr: *mut c_void = std::ptr::null_mut();
        let qs_hr = query_service(
            sp_ptr,
            &SID_IMMERSIVE_FLYOUT,
            &SID_IMMERSIVE_FLYOUT,
            &mut flyout_ptr,
        );
        sp_release(sp_ptr);

        if qs_hr.is_err() || flyout_ptr.is_null() {
            return false;
        }
        let fl_vtbl = *(flyout_ptr as *const *const usize);
        let show_flyout: ShowFlyoutFn = std::mem::transmute(*fl_vtbl.add(3));
        let fl_release: ReleaseFn = std::mem::transmute(*fl_vtbl.add(2));
        // kind = 3 targets the native Windows 11 Display Brightness OSD flyout.
        let show_hr = show_flyout(flyout_ptr, 3, 0);
        fl_release(flyout_ptr);
        show_hr.is_ok()
    }
}

fn action_worker_loop(
    rx: mpsc::Receiver<ActionJob>,
    volume: Option<Arc<dyn VolumeControl>>,
    brightness: Option<Arc<dyn BrightnessControl>>,
    mut cfg: EdgeTapConfig,
    logger: LocalLogger,
    osd_hook: Arc<Mutex<Option<OsdHook>>>,
) {
    // Initialize STA COM on the action worker so ShellExecuteW URL/protocol actions succeed reliably.
    let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    let need_com_uninit = com_hr.is_ok();
    let send_osd = |cfg: &EdgeTapConfig, label: String, percent: Option<u8>, accent_rgb: u32| {
        if !cfg.app.show_osd {
            return;
        }
        let cb = osd_hook.lock().unwrap_or_else(|p| p.into_inner()).clone();
        if let Some(f) = cb {
            f(OsdEvent {
                label,
                percent,
                accent_rgb,
            });
        }
    };
    let mut executor = SafeActionExecutor::new(
        cfg.recognition.action_debounce_ms,
        &cfg.recognition.allowed_url_schemes,
        volume.clone(),
    );
    let mut pending_next: Option<ActionJob> = None;

    loop {
        let job = match pending_next.take() {
            Some(j) => j,
            None => match rx.recv() {
                Ok(j) => j,
                Err(_) => break,
            },
        };

        match job {
            ActionJob::Shutdown => break,
            ActionJob::ReloadExecutor(new_cfg) => {
                let new_cfg = *new_cfg;
                executor = SafeActionExecutor::new(
                    new_cfg.recognition.action_debounce_ms,
                    &new_cfg.recognition.allowed_url_schemes,
                    volume.clone(),
                );
                cfg = new_cfg;
            }
            ActionJob::RefreshDevices => {
                if let Some(v) = &volume {
                    if let Err(e) = v.refresh_endpoint() {
                        logger.warn("audio", &format!("Refresh failed: {e}"));
                    }
                }
                if let Some(b) = &brightness {
                    if let Err(e) = b.refresh_targets() {
                        logger.warn("brightness", &format!("Refresh failed: {e}"));
                    }
                }
            }
            ActionJob::SetVolume(mut scalar) => {
                // Coalesce stale intermediate volume values queued behind slower COM calls.
                while let Ok(next) = rx.try_recv() {
                    if let ActionJob::SetVolume(newer) = next {
                        scalar = newer;
                    } else {
                        pending_next = Some(next);
                        break;
                    }
                }
                if let Some(v) = &volume {
                    let target_pct = (scalar.clamp(0.0, 1.0) * 100.0).round() as i32;
                    if cfg.app.use_system_osd {
                        // Drive Windows 11's native bottom-center Volume flyout by pre-positioning
                        // Core Audio 2% behind the even step and emitting one VK_VOLUME_UP/DOWN tap.
                        let target_even = ((target_pct + 1) / 2 * 2).clamp(0, 100);
                        let prev_pct = v
                            .get_scalar()
                            .ok()
                            .map(|s| (s.clamp(0.0, 1.0) * 100.0).round() as i32)
                            .unwrap_or(target_pct);
                        let prev_even = ((prev_pct + 1) / 2 * 2).clamp(0, 100);
                        if target_even == prev_even && target_pct != 0 && target_pct != 100 {
                            continue;
                        }
                        let (going_up, pre_pct) = if target_pct == 100 && prev_pct < 100 {
                            (true, 98)
                        } else if target_pct == 0 && prev_pct > 0 {
                            (false, 2)
                        } else if target_even > prev_pct {
                            (true, (target_even - 2).clamp(0, 98))
                        } else if target_even < prev_pct {
                            (false, (target_even + 2).clamp(2, 100))
                        } else {
                            continue;
                        };
                        let pre_ok = v.set_scalar(pre_pct as f32 / 100.0).is_ok();
                        if pre_ok && send_volume_step_key(going_up) {
                            // Native Windows 11 volume slider bar is now visible; skip duplicate pill.
                            continue;
                        }
                        if let Err(e) = v.set_scalar(scalar) {
                            logger.warn("audio", &format!("SetVolume fallback failed: {e}"));
                            continue;
                        }
                    } else if let Err(e) = v.set_scalar(scalar) {
                        logger.warn("audio", &format!("SetVolume failed: {e}"));
                        continue;
                    }
                    send_osd(
                        &cfg,
                        "Volume".to_string(),
                        Some(target_pct as u8),
                        if cfg.app.use_system_osd {
                            0x00FF_CD60 // Win11 accent #60CDFF
                        } else {
                            0x00F8_BD38 // cyan #38BDF8
                        },
                    );
                }
            }
            ActionJob::SetBrightness(mut pct) => {
                // Coalesce stale intermediate brightness values queued behind WMI latency.
                while let Ok(next) = rx.try_recv() {
                    if let ActionJob::SetBrightness(newer) = next {
                        pct = newer;
                    } else {
                        pending_next = Some(next);
                        break;
                    }
                }
                if let Some(b) = &brightness {
                    match b.set_percent(pct) {
                        Ok(rb) => {
                            if cfg.app.use_system_osd && show_native_brightness_osd() {
                                // Native Windows 11 brightness slider bar is now visible; skip duplicate pill.
                                continue;
                            }
                            send_osd(
                                &cfg,
                                "Brightness".to_string(),
                                Some(rb),
                                if cfg.app.use_system_osd {
                                    0x00FF_CD60 // Win11 slider accent #60CDFF
                                } else {
                                    0x000B_9EF5 // amber #F59E0B
                                },
                            );
                        }
                        Err(e) => logger.warn("brightness", &format!("SetBrightness failed: {e}")),
                    }
                }
            }
            ActionJob::StepEdge { kind, steps } => match kind {
                EdgeStepKind::ScrollVertical => {
                    let _ = send_scroll_notches(true, steps);
                }
                EdgeStepKind::ScrollHorizontal => {
                    let _ = send_scroll_notches(false, steps);
                }
                EdgeStepKind::TabSwitch => {
                    let _ = send_tab_switch(steps);
                }
                EdgeStepKind::MediaSeek => {
                    let _ = send_media_seek(steps);
                }
            },
            ActionJob::CornerTap { corner, tap_count } => {
                let action: ActionConfig = cfg.actions.get(corner, tap_count).clone();
                let res = executor.execute(&action);
                match res {
                    ActionResult::Executed { action } => {
                        logger.info("action", &format!("Executed {action}"));
                    }
                    ActionResult::Skipped { reason } => {
                        logger.info("action", &format!("Skipped ({reason})"));
                    }
                    ActionResult::Unavailable { reason } => {
                        logger.warn("action", &format!("Unavailable: {reason}"));
                    }
                    ActionResult::Rejected { reason } => {
                        logger.warn("action", &format!("Rejected by policy: {reason}"));
                    }
                }
            }
            ActionJob::ShapeDrawn { shape } => {
                let action: ActionConfig = cfg.shapes.actions.get(shape).clone();
                if action == ActionConfig::None {
                    continue;
                }
                let res = executor.execute(&action);
                match res {
                    ActionResult::Executed { action } => {
                        logger.info(
                            "action",
                            &format!("Shape {} executed {action}", shape.display_name()),
                        );
                    }
                    ActionResult::Skipped { reason } => {
                        logger.info("action", &format!("Shape skipped ({reason})"));
                    }
                    ActionResult::Unavailable { reason } => {
                        logger.warn("action", &format!("Shape unavailable: {reason}"));
                    }
                    ActionResult::Rejected { reason } => {
                        logger.warn("action", &format!("Shape rejected by policy: {reason}"));
                    }
                }
            }
        }
    }
    if need_com_uninit {
        unsafe { CoUninitialize() };
    }
}
