use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::SyncSender;
use std::thread::{self, JoinHandle};
use std::time::Instant;

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, GetSystemMetrics, HHOOK, MSG, MSLLHOOKSTRUCT,
    PostThreadMessageW, SM_CXSCREEN, SM_CYSCREEN, SetWindowsHookExW, TranslateMessage,
    UnhookWindowsHookEx, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_QUIT,
};

use crate::events::{CoordinateSpace, InputCapabilities, InputEvent, InputSource};
use crate::input::adapter::{InputAdapter, try_send_nonblocking};

struct HookCtx {
    tx: SyncSender<InputEvent>,
    dropped: Arc<AtomicU64>,
    epoch: Instant,
    button_down: bool,
    screen_w: f32,
    screen_h: f32,
}

thread_local! {
    static HOOK_CTX: std::cell::RefCell<Option<HookCtx>> = const { std::cell::RefCell::new(None) };
}

unsafe extern "system" fn mouse_ll_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // Observe-only: ALWAYS pass events through via CallNextHookEx, never swallow input.
    if code >= 0 && lparam.0 != 0 {
        let msg = wparam.0 as u32;
        if matches!(msg, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP) {
            // SAFETY: when `code >= 0`, `lparam` points to a valid `MSLLHOOKSTRUCT` for the callback lifetime.
            let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
            HOOK_CTX.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ctx) = guard.as_mut() {
                        match msg {
                            WM_LBUTTONDOWN => {
                                // Refresh primary display bounds on press so resolution/DPI changes apply live.
                                ctx.screen_w =
                                    unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(1) as f32;
                                ctx.screen_h =
                                    unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(1) as f32;
                                ctx.button_down = true;
                            }
                            WM_LBUTTONUP => ctx.button_down = false,
                            WM_MOUSEMOVE if ctx.button_down => {
                                // Clear stuck button state if UAC/elevation swallowed WM_LBUTTONUP.
                                if (unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } as u16)
                                    & 0x8000
                                    == 0
                                {
                                    ctx.button_down = false;
                                }
                            }
                            _ => {}
                        }
                        let ev = InputEvent::ScreenPointer {
                            x: info.pt.x as f32,
                            y: info.pt.y as f32,
                            screen_width: ctx.screen_w,
                            screen_height: ctx.screen_h,
                            button_down: ctx.button_down,
                            timestamp_ms: ctx.epoch.elapsed().as_millis() as u64,
                        };
                        if !try_send_nonblocking(&ctx.tx, ev) {
                            ctx.dropped.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            });
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Optional `WH_MOUSE_LL` global hook strictly for explicit **Screen-Edge Fallback** mode.
/// Emits `CoordinateSpace::ScreenPixels` ONLY — never physical touchpad coordinates.
pub struct MouseHookScreenEdgeAdapter {
    running: Arc<AtomicBool>,
    thread_id: Arc<AtomicU32>,
    dropped: Arc<AtomicU64>,
    epoch: Instant,
    thread: Option<JoinHandle<()>>,
    caps: InputCapabilities,
}

impl MouseHookScreenEdgeAdapter {
    pub fn new() -> Self {
        Self::with_epoch(Instant::now())
    }

    pub fn with_epoch(epoch: Instant) -> Self {
        let caps = InputCapabilities {
            source: InputSource::MouseHookScreenEdge,
            coordinate_space: CoordinateSpace::ScreenPixels,
            global_background_delivery: true,
            single_finger_contacts: false,
            multi_finger_contacts: false,
            confidence_palm_bit: false,
            physical_rect: None,
            device_count: 1,
            device_summary: vec!["Primary display cursor hook (WH_MOUSE_LL)".to_string()],
            notes: "SCREEN-EDGE FALLBACK ONLY: Uses display screen edges (drag with primary mouse button), NOT physical touchpad surface edges. Corner taps disabled for OS button safety.".to_string(),
        };
        Self {
            running: Arc::new(AtomicBool::new(false)),
            thread_id: Arc::new(AtomicU32::new(0)),
            dropped: Arc::new(AtomicU64::new(0)),
            epoch,
            thread: None,
            caps,
        }
    }
}

impl Default for MouseHookScreenEdgeAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl InputAdapter for MouseHookScreenEdgeAdapter {
    fn start(&mut self, tx: SyncSender<InputEvent>) -> Result<(), String> {
        if self.running.load(Ordering::Acquire) {
            return Ok(());
        }
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);
        let running = Arc::clone(&self.running);
        let thread_id = Arc::clone(&self.thread_id);
        let dropped = Arc::clone(&self.dropped);
        let epoch = self.epoch;

        let handle = thread::Builder::new()
            .name("edgetap-mouse-hook".to_string())
            .stack_size(128 * 1024)
            .spawn(move || {
                let sw = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(1) as f32;
                let sh = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(1) as f32;
                HOOK_CTX.with(|cell| {
                    *cell.borrow_mut() = Some(HookCtx {
                        tx,
                        dropped,
                        epoch,
                        button_down: false,
                        screen_w: sw,
                        screen_h: sh,
                    });
                });

                let hook: HHOOK =
                    match unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_ll_proc), None, 0) } {
                        Ok(h) => h,
                        Err(e) => {
                            HOOK_CTX.with(|cell| *cell.borrow_mut() = None);
                            let _ = ready_tx.send(Err(format!("SetWindowsHookExW failed: {e}")));
                            return;
                        }
                    };

                let tid = unsafe { GetCurrentThreadId() };
                thread_id.store(tid, Ordering::Release);
                running.store(true, Ordering::Release);
                let _ = ready_tx.send(Ok(()));

                let mut msg = MSG::default();
                while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                    let _ = unsafe { TranslateMessage(&msg) };
                    unsafe { DispatchMessageW(&msg) };
                }

                let _ = unsafe { UnhookWindowsHookEx(hook) };
                HOOK_CTX.with(|cell| *cell.borrow_mut() = None);
                thread_id.store(0, Ordering::Release);
                running.store(false, Ordering::Release);
            })
            .map_err(|e| format!("failed to spawn mouse hook thread: {e}"))?;

        match ready_rx.recv() {
            Ok(Ok(())) => {
                self.thread = Some(handle);
                Ok(())
            }
            Ok(Err(e)) => {
                let _ = handle.join();
                Err(e)
            }
            Err(_) => {
                let _ = handle.join();
                Err("mouse hook thread terminated before ready".to_string())
            }
        }
    }

    fn stop(&mut self) -> Result<(), String> {
        let tid = self.thread_id.swap(0, Ordering::AcqRel);
        if tid != 0 {
            let _ = unsafe { PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0)) };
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

impl Drop for MouseHookScreenEdgeAdapter {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
