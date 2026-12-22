use crate::actions::{HudFeedback, HudIcon};
use std::ffi::c_void;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW,
    SelectObject, SetBkMode, SetTextColor, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, CLEARTYPE_QUALITY, DIB_RGB_COLORS, DT_LEFT,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FONT_CHARSET, FONT_CLIP_PRECISION,
    FONT_OUTPUT_PRECISION, FW_SEMIBOLD, TRANSPARENT,
};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, KillTimer, RegisterClassW, SetTimer, ShowWindow,
    SystemParametersInfoW, UpdateLayeredWindow, SPI_GETWORKAREA, SW_HIDE, SW_SHOWNOACTIVATE,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, ULW_ALPHA, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const TIMER_HUD_HIDE: usize = 9001;
const HUD_HIDE_DELAY_MS: u32 = 1200;
const BASE_WIDTH: i32 = 224;
const BASE_HEIGHT: i32 = 52;
const BASE_BOTTOM_OFFSET: i32 = 88;

unsafe extern "system" fn hud_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_TIMER && wparam.0 == TIMER_HUD_HIDE {
        let _ = KillTimer(Some(hwnd), TIMER_HUD_HIDE);
        let _ = ShowWindow(hwnd, SW_HIDE);
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub struct LayeredHud {
    hwnd: HWND,
    width: i32,
    height: i32,
    scale: f32,
    visible: bool,
}

impl LayeredHud {
    pub fn new(hinstance: HINSTANCE) -> Result<Self, String> {
        let dpi = unsafe { GetDpiForSystem() }.max(96);
        let scale = dpi as f32 / 96.0;
        let width = (BASE_WIDTH as f32 * scale).round() as i32;
        let height = (BASE_HEIGHT as f32 * scale).round() as i32;

        let class_name = w!("TouchpadStudioLayeredHud");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(hud_wndproc),
            hInstance: hinstance,
            lpszClassName: class_name,
            ..Default::default()
        };
        unsafe {
            RegisterClassW(&wc);
        }

        let ex_style = WS_EX_LAYERED
            | WS_EX_TRANSPARENT
            | WS_EX_TOPMOST
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE;

        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                class_name,
                w!("TouchpadStudioHUD"),
                WS_POPUP,
                0,
                0,
                width,
                height,
                None,
                None,
                Some(hinstance),
                None,
            )
        }
        .map_err(|e| format!("HUD CreateWindowExW failed: {e}"))?;

        Ok(Self {
            hwnd,
            width,
            height,
            scale,
            visible: false,
        })
    }

    pub fn show(&mut self, feedback: &HudFeedback) {
        let w = self.width;
        let h = self.height;
        if w <= 0 || h <= 0 {
            return;
        }

        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };

        unsafe {
            let mem_dc = CreateCompatibleDC(None);
            let mut bits: *mut c_void = std::ptr::null_mut();
            let Ok(bitmap) = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(mem_dc);
                return;
            };
            if bits.is_null() {
                let _ = DeleteObject(bitmap.into());
                let _ = DeleteDC(mem_dc);
                return;
            }
            let old_bmp = SelectObject(mem_dc, bitmap.into());

            let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
            render_capsule(pixels, w, h, self.scale, feedback);

            // Render crisp label text via GDI, preserving alpha on drawn glyph pixels
            let font_h = -(14.0 * self.scale).round() as i32;
            let font = CreateFontW(
                font_h,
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
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let old_font = SelectObject(mem_dc, font.into());
            let _ = SetBkMode(mem_dc, TRANSPARENT);
            let _ = SetTextColor(mem_dc, COLORREF(0x00F4_F4F6));

            let label_text = match feedback.percent {
                Some(p) => format!("{}  {}%", feedback.label, p),
                None => feedback.label.to_string(),
            };
            let mut wide: Vec<u16> = label_text.encode_utf16().collect();
            let pad_x = (36.0 * self.scale).round() as i32;
            let top_y = if feedback.percent.is_some() {
                (8.0 * self.scale).round() as i32
            } else {
                0
            };
            let bottom_y = if feedback.percent.is_some() {
                (30.0 * self.scale).round() as i32
            } else {
                h
            };
            let mut text_rect = RECT {
                left: pad_x,
                top: top_y,
                right: w - (16.0 * self.scale).round() as i32,
                bottom: bottom_y,
            };
            let _ = DrawTextW(
                mem_dc,
                &mut wide,
                &mut text_rect,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            // GDI DrawText clears alpha byte to 0 on updated pixels; restore premultiplied alpha inside capsule.
            fix_capsule_alpha(pixels, w, h, h as f32 * 0.5);

            let mut work_area = RECT::default();
            let _ = SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some(&mut work_area as *mut RECT as *mut c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
            let dst_x = work_area.left + (work_area.right - work_area.left - w) / 2;
            let dst_y = work_area.bottom - h - (BASE_BOTTOM_OFFSET as f32 * self.scale).round() as i32;

            let pt_dst = POINT { x: dst_x, y: dst_y };
            let pt_src = POINT { x: 0, y: 0 };
            let size = SIZE { cx: w, cy: h };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };

            let _ = UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&pt_dst),
                Some(&size),
                Some(mem_dc),
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );

            let _ = SelectObject(mem_dc, old_font);
            let _ = DeleteObject(font.into());
            let _ = SelectObject(mem_dc, old_bmp);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(mem_dc);

            if !self.visible {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                self.visible = true;
            }
            let _ = SetTimer(Some(self.hwnd), TIMER_HUD_HIDE, HUD_HIDE_DELAY_MS, None);
        }
    }

    pub fn hide(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_HUD_HIDE);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.visible = false;
    }
}

fn premul_bgra(a: u8, r: u8, g: u8, b: u8) -> u32 {
    let af = a as u32;
    let pr = (r as u32 * af + 127) / 255;
    let pg = (g as u32 * af + 127) / 255;
    let pb = (b as u32 * af + 127) / 255;
    (af << 24) | (pr << 16) | (pg << 8) | pb
}

fn rounded_rect_sdf(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = w * 0.5;
    let cy = h * 0.5;
    let qx = (x - cx).abs() - (cx - r);
    let qy = (y - cy).abs() - (cy - r);
    let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    out + inside - r
}

fn render_capsule(pixels: &mut [u32], w: i32, h: i32, scale: f32, feedback: &HudFeedback) {
    let wf = w as f32;
    let hf = h as f32;
    let radius = hf * 0.5 - 1.0;

    let accent = match feedback.kind {
        HudIcon::Volume => (56, 189, 248),
        HudIcon::Mute | HudIcon::LockOn => (248, 113, 113),
        HudIcon::Brightness => (250, 204, 21),
        HudIcon::Backlight => (167, 139, 250),
        HudIcon::LockOff => (52, 211, 153),
        _ => (96, 165, 250),
    };

    // Capsule background + border
    for y in 0..h {
        for x in 0..w {
            let d = rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, wf, hf, radius);
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov <= 0.0 {
                pixels[(y * w + x) as usize] = 0;
                continue;
            }
            let border = (1.0 - (d + 1.0).abs().min(1.0)) * 0.30;
            let base_a = (218.0 * cov) as u8;
            let r = (22.0 + border * 180.0).min(255.0) as u8;
            let g = (23.0 + border * 185.0).min(255.0) as u8;
            let b = (28.0 + border * 200.0).min(255.0) as u8;
            pixels[(y * w + x) as usize] = premul_bgra(base_a, r, g, b);
        }
    }

    // Minimalist glowing icon dot on the left
    let icon_cx = 20.0 * scale;
    let icon_cy = hf * 0.5;
    let icon_r = 5.5 * scale;
    for y in 0..h {
        for x in 0..w {
            let dist = ((x as f32 + 0.5 - icon_cx).powi(2) + (y as f32 + 0.5 - icon_cy).powi(2)).sqrt();
            if dist <= icon_r + 1.0 {
                let cov = (icon_r + 0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.25 {
                    pixels[(y * w + x) as usize] = premul_bgra((255.0 * cov) as u8, accent.0, accent.1, accent.2);
                }
            }
        }
    }

    // Progress bar for percentage feedback
    if let Some(pct) = feedback.percent {
        let bx0 = (36.0 * scale).round() as i32;
        let bx1 = w - (18.0 * scale).round() as i32;
        let by0 = (34.0 * scale).round() as i32;
        let by1 = (40.0 * scale).round() as i32;
        let span = (bx1 - bx0).max(1) as f32;
        let fill_x = bx0 + ((pct.min(100) as f32 / 100.0) * span).round() as i32;

        for y in by0.max(0)..by1.min(h) {
            for x in bx0.max(0)..bx1.min(w) {
                if x < fill_x {
                    pixels[(y * w + x) as usize] = premul_bgra(255, accent.0, accent.1, accent.2);
                } else {
                    pixels[(y * w + x) as usize] = premul_bgra(210, 62, 66, 78);
                }
            }
        }
    }
}

fn fix_capsule_alpha(pixels: &mut [u32], w: i32, h: i32, radius: f32) {
    let wf = w as f32;
    let hf = h as f32;
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) as usize;
            let px = pixels[idx];
            if (px >> 24) == 0 && (px & 0x00FF_FFFF) != 0 {
                let d = rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, wf, hf, radius - 1.0);
                if d < 0.0 {
                    // GDI wrote RGB without alpha; mark opaque so text stays crisp
                    pixels[idx] = 0xFF00_0000 | (px & 0x00FF_FFFF);
                }
            }
        }
    }
}
