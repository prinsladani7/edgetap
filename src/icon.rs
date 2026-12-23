//! Pure Rust procedural icon generator for EdgeTap (tray icon, Setup icon, and `.ico` file).

pub const ICON_SIZE: i32 = 32;

/// Generate top-down 32x32 BGRA pixels representing a touchpad surface with edge strips
/// (teal border, cyan right-edge volume bar, amber bottom-edge brightness bar, mint corner dot).
pub fn generate_icon_bgra_top_down() -> Vec<u8> {
    let w = ICON_SIZE;
    let h = ICON_SIZE;
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let in_pad = (2..=29).contains(&x) && (5..=26).contains(&y);
            let is_border = in_pad && (x == 2 || x == 29 || y == 5 || y == 26);
            let is_right_strip = (25..=28).contains(&x) && (9..=22).contains(&y);
            let is_bottom_strip = (6..=23).contains(&x) && (22..=25).contains(&y);
            let is_corner_dot = (5..=8).contains(&x) && (8..=11).contains(&y);

            let (a, r, g, b) = if !in_pad {
                (0x00u8, 0x00u8, 0x00u8, 0x00u8)
            } else if is_border {
                (0xFF, 0x2B, 0xB5, 0xA8) // teal border
            } else if is_right_strip {
                (0xFF, 0x38, 0xBD, 0xF8) // cyan volume strip
            } else if is_bottom_strip {
                (0xFF, 0xF5, 0x9E, 0x0B) // amber brightness strip
            } else if is_corner_dot {
                (0xFF, 0x5E, 0xEA, 0xD4) // mint corner tap dot
            } else {
                (0xFF, 0x0F, 0x17, 0x2A) // dark slate surface
            };
            out.extend_from_slice(&[b, g, r, a]);
        }
    }
    out
}

/// Build a standard Windows `.ico` file (32x32 32-bit BGRA DIB + 1-bit AND mask).
pub fn build_ico_bytes() -> Vec<u8> {
    let w = ICON_SIZE as u32;
    let h = ICON_SIZE as u32;
    let xor_bytes = w * h * 4;
    let and_row_bytes = w.div_ceil(32) * 4;
    let and_bytes = and_row_bytes * h;
    let dib_header_size = 40u32;
    let image_size = dib_header_size + xor_bytes + and_bytes;
    let image_offset = 6u32 + 16u32;

    let mut buf = Vec::with_capacity((image_offset + image_size) as usize);

    // ICONDIR (6 bytes)
    buf.extend_from_slice(&0u16.to_le_bytes()); // reserved
    buf.extend_from_slice(&1u16.to_le_bytes()); // type: 1 = icon
    buf.extend_from_slice(&1u16.to_le_bytes()); // count: 1 image

    // ICONDIRENTRY (16 bytes)
    buf.push(w as u8); // width
    buf.push(h as u8); // height
    buf.push(0); // color count
    buf.push(0); // reserved
    buf.extend_from_slice(&1u16.to_le_bytes()); // planes
    buf.extend_from_slice(&32u16.to_le_bytes()); // bpp
    buf.extend_from_slice(&image_size.to_le_bytes());
    buf.extend_from_slice(&image_offset.to_le_bytes());

    // BITMAPINFOHEADER (40 bytes); biHeight is doubled (XOR + AND masks)
    buf.extend_from_slice(&dib_header_size.to_le_bytes());
    buf.extend_from_slice(&(w as i32).to_le_bytes());
    buf.extend_from_slice(&((h * 2) as i32).to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    buf.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    buf.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
    buf.extend_from_slice(&(xor_bytes + and_bytes).to_le_bytes());
    buf.extend_from_slice(&0i32.to_le_bytes()); // x ppm
    buf.extend_from_slice(&0i32.to_le_bytes()); // y ppm
    buf.extend_from_slice(&0u32.to_le_bytes()); // colors used
    buf.extend_from_slice(&0u32.to_le_bytes()); // colors important

    // XOR bitmap is stored bottom-up in ICO DIB format.
    let top_down = generate_icon_bgra_top_down();
    let row_len = (w * 4) as usize;
    for y in (0..h as usize).rev() {
        let start = y * row_len;
        buf.extend_from_slice(&top_down[start..start + row_len]);
    }

    // AND mask (1 bit per pixel, bottom-up; 1 = transparent, 0 = opaque).
    for y in (0..h as usize).rev() {
        let mut row = vec![0u8; and_row_bytes as usize];
        for x in 0..w as usize {
            let alpha = top_down[y * row_len + x * 4 + 3];
            if alpha == 0 {
                row[x / 8] |= 1 << (7 - (x % 8));
            }
        }
        buf.extend_from_slice(&row);
    }

    buf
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
}
