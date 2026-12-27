//! Pure Rust procedural SDF icon generator for EdgeTap (tray icon, app icon, Setup, and `.ico`).
//!
//! Renders the sleek dark rounded-squircle app tile with subtle light-blue rim and harmonious
//! sky-blue touchpad edge strips matching `build.rs` and the EdgeTap light-blue UI.

pub const ICON_SIZE: i32 = 32;

#[inline]
fn sdf_round_box(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hw - r);
    let qy = (py - cy).abs() - (hh - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

#[inline]
fn blend_rgba(dst: &mut (f32, f32, f32, f32), rgb: (f32, f32, f32), cov: f32) {
    let a = cov.clamp(0.0, 1.0);
    if a <= 0.001 {
        return;
    }
    let inv = 1.0 - a;
    dst.0 = dst.0 * inv + rgb.0 * a;
    dst.1 = dst.1 * inv + rgb.1 * a;
    dst.2 = dst.2 * inv + rgb.2 * a;
    dst.3 = dst.3 * inv + a;
}

/// Generate top-down `size x size` straight-alpha BGRA pixels for the EdgeTap squircle logo.
pub fn generate_icon_bgra_sized(size: usize) -> Vec<u8> {
    let n = size.max(1) as f32;
    let aa = (1.0 / n).max(0.004);
    let mut out = Vec::with_capacity(size * size * 4);

    for iy in 0..size {
        let ny = (iy as f32 + 0.5) / n;
        for ix in 0..size {
            let nx = (ix as f32 + 0.5) / n;
            let mut px = (0.0f32, 0.0f32, 0.0f32, 0.0f32);

            let d_tile = sdf_round_box(nx, ny, 0.50, 0.50, 0.46, 0.46, 0.23);
            let cov_tile = (0.5 - d_tile / aa).clamp(0.0, 1.0);
            if cov_tile > 0.001 {
                let g = ((ny - 0.04) / 0.92).clamp(0.0, 1.0);
                let bg = (
                    20.0 * (1.0 - g) + 9.0 * g,
                    29.0 * (1.0 - g) + 13.0 * g,
                    46.0 * (1.0 - g) + 22.0 * g,
                );
                blend_rgba(&mut px, bg, cov_tile);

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

                let d_pad = sdf_round_box(nx, ny, 0.50, 0.50, 0.33, 0.33, 0.11);
                let cov_pad = (0.5 - d_pad / aa).clamp(0.0, 1.0);
                if cov_pad > 0.001 {
                    blend_rgba(&mut px, (11.0, 17.0, 28.0), cov_pad * 0.55);
                }

                // Top-left corner tap pill (#BAE6FD)
                let d_tl = sdf_round_box(nx, ny, 0.31, 0.31, 0.11, 0.11, 0.065);
                let cov_tl = (0.5 - d_tl / aa).clamp(0.0, 1.0);
                if cov_tl > 0.001 {
                    blend_rgba(&mut px, (186.0, 230.0, 253.0), cov_tl);
                }

                // Right vertical Volume pill (#82D4FF -> #38B2FF)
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

                // Left vertical Brightness pill (#7DD3FC)
                let d_bri = sdf_round_box(nx, ny, 0.31, 0.55, 0.105, 0.095, 0.06);
                let cov_bri = (0.5 - d_bri / aa).clamp(0.0, 1.0);
                if cov_bri > 0.001 {
                    blend_rgba(&mut px, (125.0, 211.0, 252.0), cov_bri);
                }

                // Bottom horizontal Video-Seek bar (#60A5FA -> #56B8FF)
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

            let a_u8 = (px.3 * 255.0).round().clamp(0.0, 255.0) as u8;
            let (r, g, b) = if px.3 > 0.001 {
                (
                    (px.0 / px.3).round().clamp(0.0, 255.0) as u8,
                    (px.1 / px.3).round().clamp(0.0, 255.0) as u8,
                    (px.2 / px.3).round().clamp(0.0, 255.0) as u8,
                )
            } else {
                (0, 0, 0)
            };
            out.extend_from_slice(&[b, g, r, a_u8]);
        }
    }
    out
}

/// Generate top-down 32x32 BGRA pixels for the EdgeTap squircle logo.
pub fn generate_icon_bgra_top_down() -> Vec<u8> {
    generate_icon_bgra_sized(ICON_SIZE as usize)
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

    let top_down = generate_icon_bgra_sized(size);
    let row_len = (w * 4) as usize;
    for y in (0..h as usize).rev() {
        let start = y * row_len;
        buf.extend_from_slice(&top_down[start..start + row_len]);
    }
    for y in (0..h as usize).rev() {
        let mut row = vec![0u8; and_row_bytes as usize];
        for x in 0..w as usize {
            if top_down[y * row_len + x * 4 + 3] < 16 {
                row[x / 8] |= 1 << (7 - (x % 8));
            }
        }
        buf.extend_from_slice(&row);
    }
    buf
}

fn build_ico_for_sizes(sizes: &[usize]) -> Vec<u8> {
    let entries: Vec<(usize, Vec<u8>)> = sizes.iter().map(|&s| (s, build_ico_dib(s))).collect();
    let mut offset = 6u32 + (16u32 * entries.len() as u32);
    let mut buf =
        Vec::with_capacity(offset as usize + entries.iter().map(|(_, d)| d.len()).sum::<usize>());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (sz, data) in &entries {
        let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
        buf.push(dim);
        buf.push(dim);
        buf.push(0);
        buf.push(0);
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&32u16.to_le_bytes());
        buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
        buf.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in &entries {
        buf.extend_from_slice(data);
    }
    buf
}

/// Build a single-size 32x32 Windows `.ico` file.
pub fn build_ico_bytes() -> Vec<u8> {
    build_ico_for_sizes(&[ICON_SIZE as usize])
}

/// Build a crisp multi-resolution (`16`–`256 px`) Windows `.ico` file for shortcuts & Installed Apps.
pub fn build_multi_ico_bytes() -> Vec<u8> {
    build_ico_for_sizes(&[16, 24, 32, 48, 64, 128, 256])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ico_bytes_have_valid_header_and_exact_size() {
        let ico = build_ico_bytes();
        assert_eq!(&ico[0..6], &[0, 0, 1, 0, 1, 0]);
        assert_eq!(ico[6], 32);
        assert_eq!(ico[7], 32);
        // 6 + 16 + 40 + (32*32*4) + (32*4) = 4286 bytes
        assert_eq!(ico.len(), 6 + 16 + 40 + 4096 + 128);
    }

    #[test]
    fn multi_ico_contains_seven_resolutions_including_256() {
        let ico = build_multi_ico_bytes();
        assert_eq!(&ico[0..6], &[0, 0, 1, 0, 7, 0]);
        // Last entry (256x256) encodes width/height as 0x00 per ICO spec.
        let last_off = 6 + 6 * 16;
        assert_eq!(ico[last_off], 0);
        assert_eq!(ico[last_off + 1], 0);
    }
}
