//! Pure-Rust Windows resource compiler (`build.rs`) — zero external `rc.exe`/`mt.exe`/`cvtres.exe`.
//!
//! Emits a valid Win32 `.res` file linked directly into `[[bin]]` targets by both MSVC `link.exe`
//! and `rust-lld.exe`, embedding:
//! 1. `RT_ICON` (3) + `RT_GROUP_ICON` (14): crisp 16x16 and 32x32 EdgeTap touchpad icons
//! 2. `RT_MANIFEST` (24, ID 1): Common Controls v6, `PerMonitorV2` DPI awareness, `asInvoker`
//!    (prevents Windows Installer Detection UAC prompts on `EdgeTap-Setup.exe`!), Win10/11 compat
//! 3. `RT_VERSION` (16, ID 1): complete `VS_VERSIONINFO` for Explorer Properties & Task Manager

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");

    if env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }

    let version_str = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.5.0".to_string());
    let mut ver_parts = version_str
        .split('.')
        .map(|s| s.parse::<u16>().unwrap_or(0))
        .collect::<Vec<_>>();
    while ver_parts.len() < 4 {
        ver_parts.push(0);
    }

    let mut res = Vec::new();
    // Mandatory 32-byte null resource header at start of every Win32 .res file.
    res.extend_from_slice(&[0u8; 4]); // DataSize = 0
    res.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize = 32
    res.extend_from_slice(&[0xFF, 0xFF, 0x00, 0x00]); // Type = 0
    res.extend_from_slice(&[0xFF, 0xFF, 0x00, 0x00]); // Name = 0
    res.extend_from_slice(&[0u8; 16]); // DataVersion, MemoryFlags, LanguageId, Version, Characteristics

    // 1. Multi-resolution icon (16x16 = ID 1, 32x32 = ID 2)
    let icon16 = build_ico_dib(16);
    let icon32 = build_ico_dib(32);
    append_res_entry(&mut res, 3, 1, 0x0409, &icon16); // RT_ICON #1
    append_res_entry(&mut res, 3, 2, 0x0409, &icon32); // RT_ICON #2

    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes()); // reserved
    group.extend_from_slice(&1u16.to_le_bytes()); // type = icon
    group.extend_from_slice(&2u16.to_le_bytes()); // count = 2
    // GRPICONDIRENTRY for 16x16 (14 bytes each)
    group.push(16);
    group.push(16);
    group.push(0);
    group.push(0);
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&32u16.to_le_bytes());
    group.extend_from_slice(&(icon16.len() as u32).to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes()); // resource ID 1
    // GRPICONDIRENTRY for 32x32
    group.push(32);
    group.push(32);
    group.push(0);
    group.push(0);
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&32u16.to_le_bytes());
    group.extend_from_slice(&(icon32.len() as u32).to_le_bytes());
    group.extend_from_slice(&2u16.to_le_bytes()); // resource ID 2
    append_res_entry(&mut res, 14, 1, 0x0409, &group); // RT_GROUP_ICON #1

    // 2. Application Manifest (Common Controls v6 + PerMonitorV2 + asInvoker)
    let manifest = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="{}.{}.{}.{}" processorArchitecture="*" name="EdgeTap.WindowsApp" type="win32"/>
  <description>EdgeTap — Windows 11 Touchpad Edge Customizer</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
</assembly>"#,
        ver_parts[0], ver_parts[1], ver_parts[2], ver_parts[3]
    );
    append_res_entry(&mut res, 24, 1, 0x0409, manifest.as_bytes()); // RT_MANIFEST #1

    // 3. VS_VERSIONINFO (RT_VERSION = 16, ID = 1)
    let version_info = build_version_info(
        [ver_parts[0], ver_parts[1], ver_parts[2], ver_parts[3]],
        &version_str,
    );
    append_res_entry(&mut res, 16, 1, 0x0409, &version_info);

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let res_path = out_dir.join("edgetap_resources.res");
    fs::write(&res_path, &res).expect("failed to write edgetap_resources.res");
    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}

fn append_res_entry(out: &mut Vec<u8>, res_type: u16, res_id: u16, lang: u16, data: &[u8]) {
    while out.len() % 4 != 0 {
        out.push(0);
    }
    out.extend_from_slice(&(data.len() as u32).to_le_bytes()); // DataSize
    out.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize (numeric type + numeric name)
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_type.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&0x1030u16.to_le_bytes()); // MemoryFlags (MOVEABLE | PURE | DISCARDABLE)
    out.extend_from_slice(&lang.to_le_bytes()); // LanguageId
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    out.extend_from_slice(data);
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

fn build_ico_dib(size: usize) -> Vec<u8> {
    let w = size as u32;
    let h = size as u32;
    let xor_bytes = w * h * 4;
    let and_row_bytes = w.div_ceil(32) * 4;
    let and_bytes = and_row_bytes * h;
    let mut buf = Vec::with_capacity((40 + xor_bytes + and_bytes) as usize);

    buf.extend_from_slice(&40u32.to_le_bytes());
    buf.extend_from_slice(&(w as i32).to_le_bytes());
    buf.extend_from_slice(&((h * 2) as i32).to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&32u16.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&(xor_bytes + and_bytes).to_le_bytes());
    buf.extend_from_slice(&0i32.to_le_bytes());
    buf.extend_from_slice(&0i32.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());

    let mut top_down = Vec::with_capacity(size * size * 4);
    let sx = |v: f32| (v * (size as f32 / 32.0)).round() as i32;
    let pad_l = sx(2.0);
    let pad_r = (size as i32 - 1) - sx(2.0);
    let pad_t = sx(5.0);
    let pad_b = (size as i32 - 1) - sx(5.0);

    for y in 0..size as i32 {
        for x in 0..size as i32 {
            let in_pad = x >= pad_l && x <= pad_r && y >= pad_t && y <= pad_b;
            let rounded_corner = (x == pad_l || x == pad_r) && (y == pad_t || y == pad_b);
            let is_border =
                in_pad && !rounded_corner && (x == pad_l || x == pad_r || y == pad_t || y == pad_b);
            let is_right_strip = x >= pad_r - sx(4.0).max(2)
                && x < pad_r
                && y >= pad_t + sx(4.0).max(2)
                && y <= pad_b - sx(4.0).max(2);
            let is_bottom_strip = x >= pad_l + sx(4.0).max(2)
                && x <= pad_r - sx(6.0).max(3)
                && y >= pad_b - sx(4.0).max(2)
                && y < pad_b;
            let is_corner_dot = x >= pad_l + sx(2.0).max(1)
                && x <= pad_l + sx(5.0).max(3)
                && y >= pad_t + sx(2.0).max(1)
                && y <= pad_t + sx(5.0).max(3);

            let (a, r, g, b) = if !in_pad || rounded_corner {
                (0x00u8, 0x00u8, 0x00u8, 0x00u8)
            } else if is_border {
                (0xFF, 0x14, 0xB8, 0xA6) // crisp teal #14B8A6
            } else if is_right_strip {
                (0xFF, 0x38, 0xBD, 0xF8) // cyan volume #38BDF8
            } else if is_bottom_strip {
                (0xFF, 0xF5, 0x9E, 0x0B) // amber brightness #F59E0B
            } else if is_corner_dot {
                (0xFF, 0x5E, 0xEA, 0xD4) // mint corner tap #5EEAD4
            } else {
                (0xFF, 0x0F, 0x17, 0x2A) // slate #0F172A
            };
            top_down.extend_from_slice(&[b, g, r, a]);
        }
    }

    let row_len = size * 4;
    for y in (0..size).rev() {
        let start = y * row_len;
        buf.extend_from_slice(&top_down[start..start + row_len]);
    }
    for y in (0..size).rev() {
        let mut row = vec![0u8; and_row_bytes as usize];
        for x in 0..size {
            if top_down[y * row_len + x * 4 + 3] == 0 {
                row[x / 8] |= 1 << (7 - (x % 8));
            }
        }
        buf.extend_from_slice(&row);
    }
    buf
}

fn align4(buf: &mut Vec<u8>) {
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

fn push_wstr(buf: &mut Vec<u8>, s: &str) {
    for u in s.encode_utf16() {
        buf.extend_from_slice(&u.to_le_bytes());
    }
    buf.extend_from_slice(&0u16.to_le_bytes());
}

fn version_node(key: &str, value_bytes: &[u8], wtype: u16, children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&0u16.to_le_bytes()); // wLength placeholder
    let wval_len = if wtype == 1 {
        (value_bytes.len() / 2) as u16
    } else {
        value_bytes.len() as u16
    };
    b.extend_from_slice(&wval_len.to_le_bytes());
    b.extend_from_slice(&wtype.to_le_bytes());
    push_wstr(&mut b, key);
    align4(&mut b);
    if !value_bytes.is_empty() {
        b.extend_from_slice(value_bytes);
        align4(&mut b);
    }
    for child in children {
        align4(&mut b);
        b.extend_from_slice(child);
    }
    let len = b.len() as u16;
    b[0..2].copy_from_slice(&len.to_le_bytes());
    b
}

fn string_entry(key: &str, val: &str) -> Vec<u8> {
    let mut v = Vec::new();
    push_wstr(&mut v, val);
    version_node(key, &v, 1, &[])
}

fn build_version_info(v: [u16; 4], ver_str: &str) -> Vec<u8> {
    let mut ffi = Vec::with_capacity(52);
    ffi.extend_from_slice(&0xFEEF_04BDu32.to_le_bytes()); // dwSignature
    ffi.extend_from_slice(&0x0001_0000u32.to_le_bytes()); // dwStrucVersion
    let ms = ((v[0] as u32) << 16) | (v[1] as u32);
    let ls = ((v[2] as u32) << 16) | (v[3] as u32);
    ffi.extend_from_slice(&ms.to_le_bytes()); // FileVersionMS
    ffi.extend_from_slice(&ls.to_le_bytes()); // FileVersionLS
    ffi.extend_from_slice(&ms.to_le_bytes()); // ProductVersionMS
    ffi.extend_from_slice(&ls.to_le_bytes()); // ProductVersionLS
    ffi.extend_from_slice(&0x3Fu32.to_le_bytes()); // dwFileFlagsMask
    ffi.extend_from_slice(&0u32.to_le_bytes()); // dwFileFlags
    ffi.extend_from_slice(&0x0004_0004u32.to_le_bytes()); // VOS_NT_WINDOWS32
    ffi.extend_from_slice(&0x0000_0001u32.to_le_bytes()); // VFT_APP
    ffi.extend_from_slice(&0u32.to_le_bytes()); // dwFileSubtype
    ffi.extend_from_slice(&0u32.to_le_bytes()); // dwFileDateMS
    ffi.extend_from_slice(&0u32.to_le_bytes()); // dwFileDateLS

    let strings = vec![
        string_entry("CompanyName", "EdgeTap Contributors"),
        string_entry(
            "FileDescription",
            "EdgeTap — Windows 11 Touchpad Edge Customizer",
        ),
        string_entry("FileVersion", ver_str),
        string_entry("InternalName", "EdgeTap"),
        string_entry("LegalCopyright", "Copyright (c) 2026 EdgeTap Contributors"),
        string_entry("ProductName", "EdgeTap"),
        string_entry("ProductVersion", ver_str),
    ];
    let st = version_node("040904B0", &[], 1, &strings);
    let sfi = version_node("StringFileInfo", &[], 1, &[st]);
    let trans_val = [0x09u8, 0x04, 0xB0, 0x04];
    let trans = version_node("Translation", &trans_val, 0, &[]);
    let vfi = version_node("VarFileInfo", &[], 1, &[trans]);

    version_node("VS_VERSION_INFO", &ffi, 0, &[sfi, vfi])
}
