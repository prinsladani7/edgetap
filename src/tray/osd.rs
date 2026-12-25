//! Ultra-lightweight native Win32/GDI floating OSD pill overlay.
//!
//! - Zero WebView, zero background thread, zero idle CPU.
//! - Click-through (`WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`).
//! - Lazily creates the HWND on first feedback event and auto-hides after 900 ms via a single timer.

use std::sync::OnceLock;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateRoundRectRgn, CreateSolidBrush, DT_CENTER,
    DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DeleteObject,
    DrawTextW, Ellipse, EndPaint, FONT_CHARSET, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION,
    FONT_QUALITY, FW_SEMIBOLD, FillRect, HFONT, HGDIOBJ, InvalidateRect, PAINTSTRUCT, PS_SOLID,
    RoundRect, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetSystemMetrics, HWND_TOPMOST,
    KillTimer, LWA_ALPHA, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SetLayeredWindowAttributes, SetTimer, SetWindowPos, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::PCWSTR;

const OSD_TIMER_ID: usize = 7001;
const OSD_HIDE_MS: u32 = 900;

// Palette matching Windows 11 native bottom-center flyout (COLORREF = 0x00BBGGRR)
const COL_BG: COLORREF = COLORREF(0x0024_2424); // #242424 Win11 dark acrylic surface
const COL_BORDER: COLORREF = COLORREF(0x003F_3F3F); // #3F3F3F subtle hairline border
const COL_TRACK: COLORREF = COLORREF(0x005C_5C5C); // #5C5C5C Win11 slider track
const COL_THUMB: COLORREF = COLORREF(0x00FF_FFFF); // #FFFFFF Win11 thumb outer ring
const COL_TEXT: COLORREF = COLORREF(0x00FF_FFFF); // #FFFFFF

pub struct OsdMessage {
    pub label: String,
    pub percent: Option<u8>,
    pub accent: COLORREF,
}

struct OsdState {
    hwnd: HWND,
    dpi: u32,
    font: HFONT,
    msg: OsdMessage,
}

thread_local! {
    static OSD_STATE: std::cell::RefCell<Option<OsdState>> = const { std::cell::RefCell::new(None) };
}

fn osd_class_name() -> &'static [u16] {
    static N: OnceLock<Vec<u16>> = OnceLock::new();
    N.get_or_init(|| "EdgeTapOsdPillV1\0".encode_utf16().collect())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn scale_dpi(px: i32, dpi: u32) -> i32 {
    ((px as i64 * dpi as i64) + 48) as i32 / 96
}

fn make_osd_font(dpi: u32) -> HFONT {
    let face = wide("Segoe UI");
    unsafe {
        CreateFontW(
            scale_dpi(-14, dpi),
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            FONT_CHARSET(0),
            FONT_OUTPUT_PRECISION(0),
            FONT_CLIP_PRECISION(0),
            FONT_QUALITY(5),
            0,
            PCWSTR(face.as_ptr()),
        )
    }
}

unsafe extern "system" fn osd_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    const WM_PAINT: u32 = 0x000F;
    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_TIMER: u32 = 0x0113;
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_TIMER if wparam.0 == OSD_TIMER_ID => {
            let _ = unsafe { KillTimer(Some(hwnd), OSD_TIMER_ID) };
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, SW_HIDE) };
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let mut rc = RECT::default();
            let _ = unsafe { GetClientRect(hwnd, &mut rc) };
            OSD_STATE.with(|c| {
                if let Ok(g) = c.try_borrow() {
                    if let Some(st) = g.as_ref() {
                        paint_pill(st, hdc, &rc);
                    }
                }
            });
            let _ = unsafe { EndPaint(hwnd, &ps) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn paint_pill(st: &OsdState, hdc: windows::Win32::Graphics::Gdi::HDC, rc: &RECT) {
    let d = st.dpi;
    let pen_w = scale_dpi(1, d).max(1);
    let corner = scale_dpi(10, d);
    let is_slider = st.msg.percent.is_some();
    let border_col = if is_slider { COL_BORDER } else { st.msg.accent };
    unsafe {
        let br_bg = CreateSolidBrush(COL_BG);
        let pen_border = CreatePen(
            PS_SOLID,
            if is_slider {
                pen_w
            } else {
                scale_dpi(2, d).max(1)
            },
            border_col,
        );
        FillRect(hdc, rc, br_bg);
        let old_b = SelectObject(hdc, HGDIOBJ(br_bg.0));
        let old_p = SelectObject(hdc, HGDIOBJ(pen_border.0));
        // Inset slightly so rounded border never clips along bottom/right edges.
        let _ = RoundRect(
            hdc,
            rc.left,
            rc.top,
            rc.right - 1,
            rc.bottom - 1,
            corner,
            corner,
        );

        let old_f = SelectObject(hdc, HGDIOBJ(st.font.0));
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COL_TEXT);

        let pad_x = scale_dpi(14, d);
        if let Some(pct) = st.msg.percent {
            // Windows 11-style single-row bottom-center slider bar:
            // [label/icon]   [====(o)----]   [52%]
            let label_w = scale_dpi(74, d);
            let val_w_px = scale_dpi(38, d);
            let mut lbl_rc = RECT {
                left: pad_x,
                top: 0,
                right: pad_x + label_w,
                bottom: rc.bottom,
            };
            let mut lbl_w: Vec<u16> = st.msg.label.encode_utf16().collect();
            let _ = DrawTextW(
                hdc,
                &mut lbl_w,
                &mut lbl_rc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            let bar_l = pad_x + label_w + scale_dpi(6, d);
            let bar_r = rc.right - pad_x - val_w_px - scale_dpi(6, d);
            let bar_w = (bar_r - bar_l).max(1);
            let cy = (rc.top + rc.bottom) / 2;
            let bar_h = scale_dpi(4, d).max(2);
            let bar_t = cy - bar_h / 2;
            let bar_b = bar_t + bar_h;

            let br_tr = CreateSolidBrush(COL_TRACK);
            let pen_tr = CreatePen(PS_SOLID, 1, COL_TRACK);
            let ob_t = SelectObject(hdc, HGDIOBJ(br_tr.0));
            let op_t = SelectObject(hdc, HGDIOBJ(pen_tr.0));
            let _ = RoundRect(hdc, bar_l, bar_t, bar_r, bar_b, bar_h, bar_h);
            SelectObject(hdc, ob_t);
            SelectObject(hdc, op_t);
            let _ = DeleteObject(HGDIOBJ(br_tr.0));
            let _ = DeleteObject(HGDIOBJ(pen_tr.0));

            let fill_w = ((bar_w as i64 * i64::from(pct.min(100))) / 100) as i32;
            if fill_w > 0 {
                let br_fill = CreateSolidBrush(st.msg.accent);
                let pen_fill = CreatePen(PS_SOLID, 1, st.msg.accent);
                let ob_f = SelectObject(hdc, HGDIOBJ(br_fill.0));
                let op_f = SelectObject(hdc, HGDIOBJ(pen_fill.0));
                let _ = RoundRect(
                    hdc,
                    bar_l,
                    bar_t,
                    (bar_l + fill_w).min(bar_r),
                    bar_b,
                    bar_h,
                    bar_h,
                );
                SelectObject(hdc, ob_f);
                SelectObject(hdc, op_f);
                let _ = DeleteObject(HGDIOBJ(br_fill.0));
                let _ = DeleteObject(HGDIOBJ(pen_fill.0));
            }

            // Circular slider thumb (white outer ring + accent inner dot, matching Win11).
            let tx = bar_l + fill_w;
            let r_out = scale_dpi(7, d).max(4);
            let r_in = scale_dpi(4, d).max(2);
            let br_th = CreateSolidBrush(COL_THUMB);
            let pen_th = CreatePen(PS_SOLID, 1, COL_BORDER);
            let ob_h = SelectObject(hdc, HGDIOBJ(br_th.0));
            let op_h = SelectObject(hdc, HGDIOBJ(pen_th.0));
            let _ = Ellipse(hdc, tx - r_out, cy - r_out, tx + r_out, cy + r_out);
            let br_in = CreateSolidBrush(st.msg.accent);
            let pen_in = CreatePen(PS_SOLID, 1, st.msg.accent);
            SelectObject(hdc, HGDIOBJ(br_in.0));
            SelectObject(hdc, HGDIOBJ(pen_in.0));
            let _ = Ellipse(hdc, tx - r_in, cy - r_in, tx + r_in, cy + r_in);
            SelectObject(hdc, ob_h);
            SelectObject(hdc, op_h);
            let _ = DeleteObject(HGDIOBJ(br_th.0));
            let _ = DeleteObject(HGDIOBJ(pen_th.0));
            let _ = DeleteObject(HGDIOBJ(br_in.0));
            let _ = DeleteObject(HGDIOBJ(pen_in.0));

            let mut val_rc = RECT {
                left: rc.right - pad_x - val_w_px,
                top: 0,
                right: rc.right - pad_x,
                bottom: rc.bottom,
            };
            let mut val_w: Vec<u16> = format!("{pct}").encode_utf16().collect();
            let _ = DrawTextW(
                hdc,
                &mut val_w,
                &mut val_rc,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        } else {
            let mut lbl_rc = RECT {
                left: pad_x,
                top: 0,
                right: rc.right - pad_x,
                bottom: rc.bottom,
            };
            let mut lbl_w: Vec<u16> = st.msg.label.encode_utf16().collect();
            let _ = DrawTextW(
                hdc,
                &mut lbl_w,
                &mut lbl_rc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
        }

        SelectObject(hdc, old_f);
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(br_bg.0));
        let _ = DeleteObject(HGDIOBJ(pen_border.0));
    }
}

pub fn show_osd(label: &str, percent: Option<u8>, accent_rgb: u32) {
    let accent = COLORREF(accent_rgb);
    let target = OSD_STATE.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return None;
        };
        if guard.is_none() {
            drop(guard);
            let Ok(hinst) = (unsafe { GetModuleHandleW(None) }) else {
                return None;
            };
            let cname = PCWSTR(osd_class_name().as_ptr());
            let wc = WNDCLASSW {
                lpfnWndProc: Some(osd_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: cname,
                ..Default::default()
            };
            unsafe { RegisterClassW(&wc) };

            let dpi = unsafe { GetDpiForSystem() }.max(96);
            let w = scale_dpi(268, dpi);
            let h = scale_dpi(48, dpi);
            let scr_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
            let scr_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
            let x = (scr_w - w) / 2;
            let y = scr_h - h - scale_dpi(72, dpi);

            let Ok(hwnd) = (unsafe {
                CreateWindowExW(
                    WS_EX_LAYERED
                        | WS_EX_TRANSPARENT
                        | WS_EX_TOPMOST
                        | WS_EX_TOOLWINDOW
                        | WS_EX_NOACTIVATE,
                    cname,
                    PCWSTR::null(),
                    WS_POPUP,
                    x,
                    y,
                    w,
                    h,
                    None,
                    None,
                    Some(hinst.into()),
                    None,
                )
            }) else {
                return None;
            };
            let _ = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 238, LWA_ALPHA) };
            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(dpi);
            // Clip window to true rounded pill region matching Windows 11 flyout corners.
            let rw = scale_dpi(268, dpi);
            let rh = scale_dpi(48, dpi);
            let rr = scale_dpi(10, dpi);
            let rgn = unsafe { CreateRoundRectRgn(0, 0, rw + 1, rh + 1, rr, rr) };
            if !rgn.is_invalid() {
                unsafe { SetWindowRgn(hwnd, Some(rgn), true) };
            }
            let font = make_osd_font(dpi);
            let Ok(mut g2) = cell.try_borrow_mut() else {
                let _ = unsafe { DestroyWindow(hwnd) };
                let _ = unsafe { DeleteObject(HGDIOBJ(font.0)) };
                return None;
            };
            *g2 = Some(OsdState {
                hwnd,
                dpi,
                font,
                msg: OsdMessage {
                    label: label.to_string(),
                    percent,
                    accent,
                },
            });
            return Some((hwnd, dpi));
        }

        let st = guard.as_mut()?;
        st.msg = OsdMessage {
            label: label.to_string(),
            percent,
            accent,
        };
        Some((st.hwnd, st.dpi))
    });

    if let Some((hwnd, dpi)) = target {
        let scr_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let scr_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        let w = scale_dpi(268, dpi);
        let h = scale_dpi(48, dpi);
        let _ = unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                (scr_w - w) / 2,
                scr_h - h - scale_dpi(72, dpi),
                w,
                h,
                SWP_NOACTIVATE,
            )
        };
        let _ =
            unsafe { windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        let _ = unsafe { InvalidateRect(Some(hwnd), None, true) };
        let _ = unsafe { SetTimer(Some(hwnd), OSD_TIMER_ID, OSD_HIDE_MS, None) };
    }
}

pub fn destroy_osd() {
    let taken = OSD_STATE.with(|cell| cell.try_borrow_mut().ok().and_then(|mut g| g.take()));
    if let Some(st) = taken {
        let _ = unsafe { KillTimer(Some(st.hwnd), OSD_TIMER_ID) };
        let _ = unsafe { DestroyWindow(st.hwnd) };
        let _ = unsafe { DeleteObject(HGDIOBJ(st.font.0)) };
    }
}
