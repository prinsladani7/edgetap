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

    // 1. Multi-resolution smooth SDF squircle icon (16, 24, 32, 48, 64, 128, 256)
    let sizes: [usize; 7] = [16, 24, 32, 48, 64, 128, 256];
    let icons: Vec<(usize, Vec<u8>, u16)> = sizes
        .iter()
        .enumerate()
        .map(|(i, &sz)| (sz, build_ico_dib(sz), (i + 1) as u16))
        .collect();
    for (_, data, id) in &icons {
        append_res_entry(&mut res, 3, *id, 0x0409, data); // RT_ICON
    }

    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes()); // reserved
    group.extend_from_slice(&1u16.to_le_bytes()); // type = icon
    group.extend_from_slice(&(icons.len() as u16).to_le_bytes()); // count = 7
    for (sz, data, id) in &icons {
        let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
        group.push(dim);
        group.push(dim);
        group.push(0);
        group.push(0);
        group.extend_from_slice(&1u16.to_le_bytes());
        group.extend_from_slice(&32u16.to_le_bytes());
        group.extend_from_slice(&(data.len() as u32).to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }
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

fn sdf_round_box(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hw - r);
    let qy = (py - cy).abs() - (hh - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn lerp_u8(a: f32, b: f32, t: f32) -> u8 {
    (a + (b - a) * t.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8
}

fn blend_rgba(dst: &mut (f32, f32, f32, f32), rgb: (f32, f32, f32), cov: f32) {
    let a = cov.clamp(0.0, 1.0);
    if a <= 0.001 {
        return;
    }
    // Premultiplied-alpha Porter-Duff source-over
    let inv = 1.0 - a;
    dst.0 = dst.0 * inv + rgb.0 * a;
    dst.1 = dst.1 * inv + rgb.1 * a;
    dst.2 = dst.2 * inv + rgb.2 * a;
    dst.3 = dst.3 * inv + a;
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

    let n = size as f32;
    let aa = (1.0 / n).max(0.004);
    let mut top_down = Vec::with_capacity(size * size * 4);

    // Sleek dark rounded squircle tile with harmonious light-blue touchpad strips (inspired by modern Win11/smooth icons)
    for iy in 0..size {
        let ny = (iy as f32 + 0.5) / n;
        for ix in 0..size {
            let nx = (ix as f32 + 0.5) / n;
            let mut px = (0.0f32, 0.0f32, 0.0f32, 0.0f32);

            // Outer squircle tile (0.04..0.96, radius 0.23)
            let d_tile = sdf_round_box(nx, ny, 0.50, 0.50, 0.46, 0.46, 0.23);
            let cov_tile = (0.5 - d_tile / aa).clamp(0.0, 1.0);
            if cov_tile > 0.001 {
                let g = ((ny - 0.04) / 0.92).clamp(0.0, 1.0);
                // Smooth dark slate-navy gradient (#141D2E -> #090D16)
                let bg = (
                    20.0 * (1.0 - g) + 9.0 * g,
                    29.0 * (1.0 - g) + 13.0 * g,
                    46.0 * (1.0 - g) + 22.0 * g,
                );
                blend_rgba(&mut px, bg, cov_tile);

                // Subtle luminous light-blue inner rim stroke along tile edge
                let rim_w = (0.020f32).max(aa * 0.9);
                let d_rim = (d_tile + rim_w * 0.5).abs() - rim_w * 0.5;
                let cov_rim = (0.5 - d_rim / aa).clamp(0.0, 1.0) * cov_tile;
                if cov_rim > 0.001 {
                    let rg = (1.0 - g) * 0.7 + 0.3;
                    blend_rgba(
                        &mut px,
                        (
                            56.0 * rg + 28.0 * (1.0 - rg),
                            130.0 * rg + 66.0 * (1.0 - rg),
                            192.0 * rg + 106.0 * (1.0 - rg),
                        ),
                        cov_rim * 0.65,
                    );
                }

                // Soft inner touchpad plate subtle frame
                let d_pad = sdf_round_box(nx, ny, 0.50, 0.50, 0.33, 0.33, 0.11);
                let cov_pad = (0.5 - d_pad / aa).clamp(0.0, 1.0);
                if cov_pad > 0.001 {
                    blend_rgba(&mut px, (11.0, 17.0, 28.0), cov_pad * 0.55);
                }

                // 1. Top-left rounded corner tap pill (bright ice blue #BAE6FD)
                let d_tl = sdf_round_box(nx, ny, 0.31, 0.31, 0.11, 0.11, 0.065);
                let cov_tl = (0.5 - d_tl / aa).clamp(0.0, 1.0);
                if cov_tl > 0.001 {
                    blend_rgba(&mut px, (186.0, 230.0, 253.0), cov_tl);
                }

                // 2. Right vertical Volume slider pill (#38BDF8 -> #56B8FF)
                let d_vol = sdf_round_box(nx, ny, 0.69, 0.42, 0.105, 0.22, 0.075);
                let cov_vol = (0.5 - d_vol / aa).clamp(0.0, 1.0);
                if cov_vol > 0.001 {
                    let vt = ((ny - 0.20) / 0.44).clamp(0.0, 1.0);
                    blend_rgba(
                        &mut px,
                        (
                            130.0 * (1.0 - vt) + 56.0 * vt,
                            212.0 * (1.0 - vt) + 178.0 * vt,
                            255.0,
                        ),
                        cov_vol,
                    );
                }

                // 3. Left vertical Brightness slider pill (airy sky blue #7DD3FC)
                let d_bri = sdf_round_box(nx, ny, 0.31, 0.55, 0.105, 0.095, 0.06);
                let cov_bri = (0.5 - d_bri / aa).clamp(0.0, 1.0);
                if cov_bri > 0.001 {
                    blend_rgba(&mut px, (125.0, 211.0, 252.0), cov_bri);
                }

                // 4. Bottom horizontal Video-Seek bar pill (crisp periwinkle light-blue #60A5FA)
                let d_seek = sdf_round_box(nx, ny, 0.50, 0.725, 0.295, 0.072, 0.055);
                let cov_seek = (0.5 - d_seek / aa).clamp(0.0, 1.0);
                if cov_seek > 0.001 {
                    let st = ((nx - 0.20) / 0.60).clamp(0.0, 1.0);
                    blend_rgba(
                        &mut px,
                        (
                            96.0 * (1.0 - st) + 86.0 * st,
                            165.0 * (1.0 - st) + 184.0 * st,
                            250.0 * (1.0 - st) + 255.0 * st,
                        ),
                        cov_seek,
                    );
                }
            }

            // Un-premultiply straight alpha BGRA for Windows 32-bit ICO DIB
            let a_u8 = lerp_u8(0.0, 255.0, px.3);
            let (r, g, b) = if px.3 > 0.001 {
                (
                    (px.0 / px.3).round().clamp(0.0, 255.0) as u8,
                    (px.1 / px.3).round().clamp(0.0, 255.0) as u8,
                    (px.2 / px.3).round().clamp(0.0, 255.0) as u8,
                )
            } else {
                (0, 0, 0)
            };
            top_down.extend_from_slice(&[b, g, r, a_u8]);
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
            if top_down[y * row_len + x * 4 + 3] < 16 {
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
