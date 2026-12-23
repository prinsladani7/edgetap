# Third-Party Notices

EdgeTap is MIT-licensed (see `LICENSE`) and depends only on the following minimal Rust crates (exact resolved versions recorded in `Cargo.lock`):

- **windows** (`MIT OR Apache-2.0`) — Official Microsoft Rust bindings for Win32, COM, Core Audio, WMI, HID, and Shell APIs.
- **serde** (`MIT OR Apache-2.0`) — Serialization/deserialization framework for TOML configuration.
- **toml** (`MIT OR Apache-2.0`) — TOML 1.1 configuration parser and serializer.
- **thiserror** (`MIT OR Apache-2.0`) — Typed error derivation macro.

No browser engine, WebView, Electron, Tauri, telemetry SDK, or executable packer (UPX) is bundled.
