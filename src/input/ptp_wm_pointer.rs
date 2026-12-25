use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Controls::{POINTER_DEVICE_INFO, POINTER_DEVICE_TYPE_TOUCH_PAD};
use windows::Win32::UI::Input::Pointer::{
    GetPointerDeviceRects, GetPointerDevices, POINTER_FLAG_DOWN, POINTER_FLAG_UP,
    POINTER_TOUCH_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, MSG,
    PostMessageW, PostQuitMessage, RegisterClassW, TranslateMessage, WM_APP, WM_DESTROY,
    WM_POINTERCAPTURECHANGED, WM_POINTERDOWN, WM_POINTERUP, WM_POINTERUPDATE, WNDCLASSW,
};
use windows::core::{BOOL, PCSTR, PCWSTR};

use crate::events::{
    ContactPhase, ContactSample, CoordinateSpace, InputCapabilities, InputEvent, InputSource,
    PhysicalRect,
};
use crate::input::adapter::{InputAdapter, try_send_nonblocking};

const WM_STOP_PTR_THREAD: u32 = WM_APP + 43;

type RegisterTouchpadCapableWindowFn = unsafe extern "system" fn(HWND, BOOL) -> BOOL;
type RegisterTouchpadCapableThreadFn = unsafe extern "system" fn(BOOL) -> BOOL;
type GetPointerTouchpadInfoFn = unsafe extern "system" fn(u32, *mut POINTER_TOUCH_INFO) -> BOOL;

/// Runtime-resolved Precision Touchpad `WM_POINTER` API availability.
/// Loading via `GetProcAddress` prevents startup failures on Windows builds that omit these exports.
#[derive(Clone, Copy)]
pub struct WmPointerApi {
    pub register_window: Option<RegisterTouchpadCapableWindowFn>,
    pub register_thread: Option<RegisterTouchpadCapableThreadFn>,
    pub get_touchpad_info: Option<GetPointerTouchpadInfoFn>,
}

impl WmPointerApi {
    pub fn resolve() -> Self {
        let user32_name: Vec<u16> = "user32.dll\0".encode_utf16().collect();
        let hmod = match unsafe { GetModuleHandleW(PCWSTR(user32_name.as_ptr())) } {
            Ok(h) => h,
            Err(_) => {
                return Self {
                    register_window: None,
                    register_thread: None,
                    get_touchpad_info: None,
                };
            }
        };
        // SAFETY: exact Win32 ABI signatures for Windows 11 Precision Touchpad exports.
        let register_window = unsafe {
            GetProcAddress(
                hmod,
                PCSTR(c"RegisterTouchpadCapableWindow".as_ptr().cast()),
            )
            .map(|p| std::mem::transmute::<_, RegisterTouchpadCapableWindowFn>(p))
        };
        let register_thread = unsafe {
            GetProcAddress(
                hmod,
                PCSTR(c"RegisterTouchpadCapableThread".as_ptr().cast()),
            )
            .map(|p| std::mem::transmute::<_, RegisterTouchpadCapableThreadFn>(p))
        };
        let get_touchpad_info = unsafe {
            GetProcAddress(hmod, PCSTR(c"GetPointerTouchpadInfo".as_ptr().cast()))
                .map(|p| std::mem::transmute::<_, GetPointerTouchpadInfoFn>(p))
        };
        Self {
            register_window,
            register_thread,
            get_touchpad_info,
        }
    }

    pub fn is_supported(self) -> bool {
        self.register_window.is_some() && self.get_touchpad_info.is_some()
    }
}

/// Probe result of `GetPointerDevices` for touchpad entries (when thread is registered touchpad-capable).
#[derive(Debug, Clone)]
pub struct PointerTouchpadProbe {
    pub has_register_window: bool,
    pub has_register_thread: bool,
    pub has_get_pointer_touchpad_info: bool,
    pub touchpad_devices: Vec<String>,
    pub total_pointer_devices: usize,
    pub physical_rect: Option<PhysicalRect>,
}

pub fn probe_wm_pointer_support() -> PointerTouchpadProbe {
    let api = WmPointerApi::resolve();
    if let Some(reg_thread) = api.register_thread {
        let _ = unsafe { reg_thread(BOOL(1)) };
    }
    let mut count = 0u32;
    let _ = unsafe { GetPointerDevices(&mut count, None) };
    let mut devices = vec![POINTER_DEVICE_INFO::default(); count as usize];
    let mut tp_names = Vec::new();
    let mut rect = None;
    if count > 0 && unsafe { GetPointerDevices(&mut count, Some(devices.as_mut_ptr())) }.is_ok() {
        for dev in &devices[..count as usize] {
            let end = dev
                .productString
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(dev.productString.len());
            let name = String::from_utf16_lossy(&dev.productString[..end]);
            if dev.pointerDeviceType == POINTER_DEVICE_TYPE_TOUCH_PAD {
                let mut pd_rect = RECT::default();
                let mut disp_rect = RECT::default();
                let _ = unsafe { GetPointerDeviceRects(dev.device, &mut pd_rect, &mut disp_rect) };
                tp_names.push(format!(
                    "{name} (maxContacts={}, ptrRect={}x{}..{}x{})",
                    dev.maxActiveContacts, pd_rect.left, pd_rect.top, pd_rect.right, pd_rect.bottom
                ));
                if rect.is_none() && pd_rect.right > pd_rect.left && pd_rect.bottom > pd_rect.top {
                    // Pointer device rect is in Himetric (0.01 mm) on PTP when available; mark cleanly.
                    let w_mm = (pd_rect.right - pd_rect.left) as f32 / 100.0;
                    let h_mm = (pd_rect.bottom - pd_rect.top) as f32 / 100.0;
                    let candidate = PhysicalRect {
                        width_mm: w_mm,
                        height_mm: h_mm,
                    };
                    if candidate.is_valid() && w_mm < 500.0 && h_mm < 500.0 {
                        rect = Some(candidate);
                    }
                }
            }
        }
    }
    if let Some(reg_thread) = api.register_thread {
        let _ = unsafe { reg_thread(BOOL(0)) };
    }
    PointerTouchpadProbe {
        has_register_window: api.register_window.is_some(),
        has_register_thread: api.register_thread.is_some(),
        has_get_pointer_touchpad_info: api.get_touchpad_info.is_some(),
        touchpad_devices: tp_names,
        total_pointer_devices: count as usize,
        physical_rect: rect,
    }
}

struct PtrCtx {
    api: WmPointerApi,
    tx: SyncSender<InputEvent>,
    dropped: Arc<AtomicU64>,
    epoch: Instant,
    device_rects: Vec<(isize, RECT)>,
}

thread_local! {
    static PTR_CTX: std::cell::RefCell<Option<PtrCtx>> = const { std::cell::RefCell::new(None) };
}

fn ptr_class_name() -> &'static [u16] {
    static NAME: OnceLock<Vec<u16>> = OnceLock::new();
    NAME.get_or_init(|| {
        "EdgeTapWmPointerPtpWindow\0"
            .encode_utf16()
            .collect::<Vec<u16>>()
    })
}

fn resolve_device_rect(
    ctx: &mut PtrCtx,
    device: windows::Win32::Foundation::HANDLE,
) -> Option<RECT> {
    let key = device.0 as isize;
    if let Some((_, rc)) = ctx.device_rects.iter().find(|(k, _)| *k == key) {
        return Some(*rc);
    }
    let mut pd_rect = RECT::default();
    let mut disp_rect = RECT::default();
    if unsafe { GetPointerDeviceRects(device, &mut pd_rect, &mut disp_rect) }.is_ok()
        && pd_rect.right > pd_rect.left
        && pd_rect.bottom > pd_rect.top
    {
        ctx.device_rects.push((key, pd_rect));
        return Some(pd_rect);
    }
    None
}

unsafe extern "system" fn ptr_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP | WM_POINTERCAPTURECHANGED => {
            PTR_CTX.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ctx) = guard.as_mut() {
                        if let Some(get_tp) = ctx.api.get_touchpad_info {
                            let pointer_id = (wparam.0 & 0xFFFF) as u32;
                            let mut info = POINTER_TOUCH_INFO::default();
                            // Call GetPointerTouchpadInfo ONLY inside WM_POINTER* message handling.
                            if unsafe { get_tp(pointer_id, &mut info) }.as_bool() {
                                let p = info.pointerInfo;
                                let Some(rc) = resolve_device_rect(ctx, p.sourceDevice) else {
                                    return;
                                };
                                let w = (rc.right - rc.left) as f32;
                                let h = (rc.bottom - rc.top) as f32;
                                if w <= 0.0 || h <= 0.0 {
                                    return;
                                }
                                let nx = ((p.ptHimetricLocationRaw.x - rc.left) as f32 / w)
                                    .clamp(0.0, 1.0);
                                let ny = ((p.ptHimetricLocationRaw.y - rc.top) as f32 / h)
                                    .clamp(0.0, 1.0);
                                let phase = if msg == WM_POINTERCAPTURECHANGED {
                                    ContactPhase::Cancel
                                } else if p.pointerFlags.0 & POINTER_FLAG_DOWN.0 != 0
                                    || msg == WM_POINTERDOWN
                                {
                                    ContactPhase::Down
                                } else if p.pointerFlags.0 & POINTER_FLAG_UP.0 != 0
                                    || msg == WM_POINTERUP
                                {
                                    ContactPhase::Up
                                } else {
                                    ContactPhase::Move
                                };
                                let sample = ContactSample {
                                    source: InputSource::WmPointerPtp,
                                    device_id: Some(format!(
                                        "ptr:{:#x}",
                                        p.sourceDevice.0 as usize
                                    )),
                                    contact_id: p.pointerId,
                                    x: nx,
                                    y: ny,
                                    coordinate_space: CoordinateSpace::TouchpadNormalized,
                                    device_rect: None,
                                    contact_count: 2, // Scoped WM_POINTER touchpad stream delivers multi-finger gestures.
                                    confidence: true,
                                    button_pressed: false,
                                    phase,
                                    timestamp_ms: ctx.epoch.elapsed().as_millis() as u64,
                                };
                                if !try_send_nonblocking(&ctx.tx, InputEvent::Contact(sample)) {
                                    ctx.dropped.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_STOP_PTR_THREAD => {
            PTR_CTX.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(ctx) = guard.as_ref() {
                        if let Some(reg_win) = ctx.api.register_window {
                            let _ = unsafe { reg_win(hwnd, BOOL(0)) };
                        }
                    }
                }
            });
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Scoped `RegisterTouchpadCapableWindow` + `WM_POINTER` + `GetPointerTouchpadInfo` adapter.
/// Honestly declares `global_background_delivery = false` and `single_finger_contacts = false`
/// per Microsoft Precision Touchpad documentation.
pub struct WmPointerPtpAdapter {
    running: Arc<AtomicBool>,
    hwnd_raw: Arc<AtomicU64>,
    dropped: Arc<AtomicU64>,
    epoch: Instant,
    thread: Option<JoinHandle<()>>,
    caps: InputCapabilities,
}

impl WmPointerPtpAdapter {
    pub fn new() -> Self {
        Self::with_epoch(Instant::now())
    }

    pub fn with_epoch(epoch: Instant) -> Self {
        let probe = probe_wm_pointer_support();
        let supported = probe.has_register_window && probe.has_get_pointer_touchpad_info;
        let _ = size_of::<POINTER_TOUCH_INFO>();
        let caps = InputCapabilities {
            source: InputSource::WmPointerPtp,
            coordinate_space: CoordinateSpace::TouchpadNormalized,
            global_background_delivery: false,
            single_finger_contacts: false,
            multi_finger_contacts: supported && !probe.touchpad_devices.is_empty(),
            confidence_palm_bit: false,
            physical_rect: probe.physical_rect,
            device_count: probe.touchpad_devices.len(),
            device_summary: probe.touchpad_devices,
            notes: if supported {
                "Scoped to this window only; per Microsoft docs, WM_POINTER touchpad opt-in delivers two-finger pan/zoom gestures, NOT global one-finger contacts.".to_string()
            } else {
                "RegisterTouchpadCapableWindow / GetPointerTouchpadInfo exports unavailable on this Windows build.".to_string()
            },
        };
        Self {
            running: Arc::new(AtomicBool::new(false)),
            hwnd_raw: Arc::new(AtomicU64::new(0)),
            dropped: Arc::new(AtomicU64::new(0)),
            epoch,
            thread: None,
            caps,
        }
    }
}

impl Default for WmPointerPtpAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl InputAdapter for WmPointerPtpAdapter {
    fn start(&mut self, tx: SyncSender<InputEvent>) -> Result<(), String> {
        let api = WmPointerApi::resolve();
        if !api.is_supported() {
            return Err(
                "RegisterTouchpadCapableWindow / GetPointerTouchpadInfo unavailable on this OS build"
                    .to_string(),
            );
        }
        if self.running.load(Ordering::Acquire) {
            return Ok(());
        }

        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<u64, String>>(1);
        let running = Arc::clone(&self.running);
        let hwnd_raw = Arc::clone(&self.hwnd_raw);
        let dropped = Arc::clone(&self.dropped);
        let epoch = self.epoch;

        let handle = thread::Builder::new()
            .name("edgetap-wm-pointer".to_string())
            .stack_size(128 * 1024)
            .spawn(move || {
                let hinstance = match unsafe { GetModuleHandleW(None) } {
                    Ok(h) => h,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("GetModuleHandleW failed: {e}")));
                        return;
                    }
                };
                let cname = PCWSTR(ptr_class_name().as_ptr());
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(ptr_wnd_proc),
                    hInstance: hinstance.into(),
                    lpszClassName: cname,
                    ..Default::default()
                };
                unsafe { RegisterClassW(&wc) };

                let hwnd = match unsafe {
                    CreateWindowExW(
                        Default::default(),
                        cname,
                        PCWSTR::null(),
                        Default::default(),
                        0,
                        0,
                        0,
                        0,
                        None,
                        None,
                        Some(hinstance.into()),
                        None,
                    )
                } {
                    Ok(h) => h,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("CreateWindowExW failed: {e}")));
                        return;
                    }
                };

                if let Some(reg_win) = api.register_window {
                    let ok = unsafe { reg_win(hwnd, BOOL(1)) }.as_bool();
                    if !ok {
                        let _ = unsafe { DestroyWindow(hwnd) };
                        let _ = ready_tx.send(Err(
                            "RegisterTouchpadCapableWindow returned FALSE".to_string()
                        ));
                        return;
                    }
                }

                PTR_CTX.with(|cell| {
                    *cell.borrow_mut() = Some(PtrCtx {
                        api,
                        tx,
                        dropped,
                        epoch,
                        device_rects: Vec::new(),
                    });
                });

                hwnd_raw.store(hwnd.0 as usize as u64, Ordering::Release);
                running.store(true, Ordering::Release);
                let _ = ready_tx.send(Ok(hwnd.0 as usize as u64));

                let mut msg = MSG::default();
                while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                    let _ = unsafe { TranslateMessage(&msg) };
                    unsafe { DispatchMessageW(&msg) };
                }

                PTR_CTX.with(|cell| {
                    *cell.borrow_mut() = None;
                });
                hwnd_raw.store(0, Ordering::Release);
                running.store(false, Ordering::Release);
            })
            .map_err(|e| format!("failed to spawn wm_pointer thread: {e}"))?;

        match ready_rx.recv() {
            Ok(Ok(_)) => {
                self.thread = Some(handle);
                Ok(())
            }
            Ok(Err(e)) => {
                let _ = handle.join();
                Err(e)
            }
            Err(_) => {
                let _ = handle.join();
                Err("wm_pointer thread exited before ready".to_string())
            }
        }
    }

    fn stop(&mut self) -> Result<(), String> {
        let hwnd_val = self.hwnd_raw.swap(0, Ordering::AcqRel);
        if hwnd_val != 0 {
            let hwnd = HWND(hwnd_val as usize as *mut c_void);
            let _ = unsafe { PostMessageW(Some(hwnd), WM_STOP_PTR_THREAD, WPARAM(0), LPARAM(0)) };
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        self.running.store(false, Ordering::Release);
        Ok(())
    }

    fn capabilities(&self) -> InputCapabilities {
        self.caps.clone()
    }

    fn dropped_events(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

impl Drop for WmPointerPtpAdapter {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
