# EdgeTap Architecture

EdgeTap is structured as a layered native Rust + Win32 utility with strict boundaries separating OS input capture, pure deterministic gesture recognition, system-control backends, configuration/diagnostics, and the native tray UI.

```text
+---------------------------+     bounded sync_channel(512)     +------------------------+
|       Input Adapters      | --------------------------------> |   Pure Gesture Engine  |
| - RawInputPtpAdapter      |  Normalized InputEvent            | - ZoneMap              |
|   (0x0D/0x05 RIDEV_       |  (carries explicit                | - TapResolver          |
|    INPUTSINK, observe)    |   CoordinateSpace + InputSource)  | - GestureEngine        |
| - WmPointerPtpAdapter     |                                   | - ZERO Win32/COM/I/O   |
|   (scoped, GetProcAddress)|                                   | - Event-driven timeout |
| - MouseHookScreenEdge     |                                   +-----------+------------+
|   (WH_MOUSE_LL, ScreenPx) |                                               |
+---------------------------+                                               | GestureCommand
                                                                            v
+---------------------------+     unbounded action channel      +------------------------+
|     Native Win32 Shell    |                                   |   Action Worker Thread |
| - Hidden top-level window |                                   | - CoreAudioVolume      |
|   (WM_POWERBROADCAST,     |                                   |   (dedicated MTA COM)  |
|    WM_DISPLAYCHANGE,      |                                   | - WmiBrightness        |
|    TaskbarCreated)        |                                   |   (dedicated MTA COM)  |
| - Shell_NotifyIconW tray  |                                   | - SafeActionExecutor   |
| - Native Settings window  |                                   |   (enum allowlists)    |
+---------------------------+                                   +------------------------+
```

## Key Invariants

1. **Honest coordinate spaces**: Every `ContactSample` carries `CoordinateSpace` (`TouchpadNormalized`, `TouchpadPhysical`, or `ScreenPixels`) and `InputSource`. `ContactSample::validate()` rejects mismatches so screen cursor coordinates can never masquerade as physical touchpad coordinates.
2. **Non-blocking input callbacks**: `WM_INPUT`, `WM_POINTER`, and `WH_MOUSE_LL` callbacks only parse packets into normalized events and call `try_send` on a bounded channel (`EVENT_CHANNEL_BOUND = 512`), counting drops without stalling OS input. Default capture never sets `RIDEV_NOLEGACY` and `WH_MOUSE_LL` always calls `CallNextHookEx`.
3. **Pure gesture engine**: `src/gesture/` has zero Win32, COM, WMI, filesystem, sleep, or thread calls. All timestamps are caller-injected, enabling deterministic unit tests (`G-01`..`G-11`).
4. **Zero-polling idle**: `gesture_worker_loop` calls `rx.recv()` when `engine.next_deadline_ms()` is `None`, and uses `rx.recv_timeout(remaining)` strictly during the ~250–350 ms window after a corner tap.
5. **Isolated COM apartments**: Core Audio (`IAudioEndpointVolume`) and WMI (`root\WMI`) each own a dedicated MTA worker thread. All COM interfaces are dropped before `CoUninitialize()` on the same thread.
6. **Clean lifecycle & panic safety**: User-scoped mutex (`Local\EdgeTap_SingleInstance_<username>`), `catch_unwind` boundaries on workers, clean thread joins, hook removal, raw-input deregistration, and tray icon removal on exit.
