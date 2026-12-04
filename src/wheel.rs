//! Dibujo de la rueda (ventana translúcida por píxel) y detección de porción.
//! Todo se pinta a mano en un buffer: sin librerías gráficas, casi sin RAM.

use std::f32::consts::{PI, TAU};

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const S: i32 = 400;
pub const R_OUT: f32 = 180.0;
pub const R_IN: f32 = 54.0;

fn norm(a: f32) -> f32 {
    let a = a % TAU;
    if a < 0.0 { a + TAU } else { a }
}

fn clamp01(v: f32) -> f32 {
    v.max(0.0).min(1.0)
}

/// Porción bajo el punto (dx, dy) relativo al centro. None = centro o fuera.
pub fn hit(n: usize, dx: f32, dy: f32) -> Option<usize> {
    if n == 0 {
        return None;
    }
    let r = (dx * dx + dy * dy).sqrt();
    if r < R_IN || r > R_OUT + 24.0 {
        return None;
    }
    let step = TAU / n as f32;
    let ang = norm(dy.atan2(dx) + PI / 2.0);
    Some((((ang + step / 2.0) / step) as usize) % n)
}

unsafe fn dib(dc: HDC, w: i32, h: i32) -> Result<(HBITMAP, *mut u32)> {
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let bmp = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
    Ok((bmp, bits as *mut u32))
}

fn pack(a: f32, r: f32, g: f32, b: f32) -> u32 {
    ((a * 255.0 + 0.5) as u32) << 24 | ((r + 0.5) as u32) << 16 | ((g + 0.5) as u32) << 8 | ((b + 0.5) as u32)
}

pub fn present(hwnd: HWND, origin: (i32, i32), labels: &[String], hover: Option<usize>, title: &str, hint: &str) {
    unsafe {
        let _ = present_inner(hwnd, origin, labels, hover, title, hint);
    }
}

unsafe fn draw_text(dc: HDC, text: &str, cx: f32, cy: f32, half_w: i32, half_h: i32) {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let mut rect = RECT {
        left: cx as i32 - half_w,
        top: cy as i32 - half_h,
        right: cx as i32 + half_w,
        bottom: cy as i32 + half_h,
    };
    DrawTextW(dc, &mut wide, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
}

unsafe fn present_inner(hwnd: HWND, origin: (i32, i32), labels: &[String], hover: Option<usize>, title: &str, hint: &str) -> Result<()> {
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(screen);
    let (bmp, px) = dib(mem, S, S)?;
    let old = SelectObject(mem, bmp);
    let pixels = std::slice::from_raw_parts_mut(px, (S * S) as usize);

    // ---- forma de la rueda
    let c = S as f32 / 2.0;
    let n = labels.len();
    let step = if n > 0 { TAU / n as f32 } else { TAU };
    let rc = R_IN - 8.0;
    for y in 0..S {
        for x in 0..S {
            let dx = x as f32 + 0.5 - c;
            let dy = y as f32 + 0.5 - c;
            let r = (dx * dx + dy * dy).sqrt();
            let mut out = 0u32;
            if n > 0 && r >= R_IN - 1.0 && r <= R_OUT + 1.0 {
                let mut a = clamp01(R_OUT - r + 0.5) * clamp01(r - R_IN + 0.5);
                let t = (norm(dy.atan2(dx) + PI / 2.0) + step / 2.0) % TAU;
                let idx = ((t / step) as usize).min(n - 1);
                if n > 1 {
                    let within = t - idx as f32 * step;
                    a *= clamp01(within.min(step - within) * r - 1.0);
                }
                let hot = hover == Some(idx);
                let (cr, cg, cb) = if hot { (64.0, 128.0, 255.0) } else { (34.0, 38.0, 52.0) };
                let al = a * if hot { 0.96 } else { 0.88 };
                out = pack(al, cr * al, cg * al, cb * al);
            }
            if r <= rc + 1.0 {
                let a = clamp01(rc - r + 0.5) * 0.93;
                out = pack(a, 18.0 * a, 20.0 * a, 28.0 * a);
            }
            pixels[(y * S + x) as usize] = out;
        }
    }

    // ---- texto en una máscara aparte (GDI no escribe alfa)
    let mem2 = CreateCompatibleDC(screen);
    let (bmp2, px2) = dib(mem2, S, S)?;
    let old2 = SelectObject(mem2, bmp2);
    let mask = std::slice::from_raw_parts(px2, (S * S) as usize);
    SetBkMode(mem2, TRANSPARENT);
    SetTextColor(mem2, COLORREF(0x00FF_FFFF));

    let font = CreateFontW(-16, 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, ANTIALIASED_QUALITY.0 as u32, 0, w!("Segoe UI"));
    let old_font = SelectObject(mem2, font);
    let rm = (R_IN + R_OUT) / 2.0;
    for (i, label) in labels.iter().enumerate() {
        let a = -PI / 2.0 + i as f32 * step;
        draw_text(mem2, label, c + rm * a.cos(), c + rm * a.sin(), 56, 12);
    }
    draw_text(mem2, title, c, c - 9.0, 44, 12);
    SelectObject(mem2, old_font);
    DeleteObject(font);

    let small = CreateFontW(-11, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, ANTIALIASED_QUALITY.0 as u32, 0, w!("Segoe UI"));
    let old_small = SelectObject(mem2, small);
    draw_text(mem2, hint, c, c + 12.0, 44, 9);
    SelectObject(mem2, old_small);
    DeleteObject(small);

    for i in 0..pixels.len() {
        let m = mask[i] & 0xFF;
        if m == 0 {
            continue;
        }
        let p = pixels[i];
        let (a, r, g, b) = ((p >> 24) & 255, (p >> 16) & 255, (p >> 8) & 255, p & 255);
        let mix = |ch: u32| (ch * (255 - m) + 255 * m) / 255;
        let na = a + m * (255 - a) / 255;
        pixels[i] = (na << 24) | (mix(r) << 16) | (mix(g) << 8) | mix(b);
    }

    // ---- mostrar
    let dst = POINT { x: origin.0, y: origin.1 };
    let size = SIZE { cx: S, cy: S };
    let src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    let shown = UpdateLayeredWindow(hwnd, screen, Some(&dst), Some(&size), mem, Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);

    SelectObject(mem2, old2);
    DeleteObject(bmp2);
    DeleteDC(mem2);
    SelectObject(mem, old);
    DeleteObject(bmp);
    DeleteDC(mem);
    ReleaseDC(None, screen);
    shown
}

/// Icono de la bandeja, dibujado en código.
pub fn make_icon() -> HICON {
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(screen);
        let (color, px) = match dib(mem, 32, 32) {
            Ok(v) => v,
            Err(_) => return HICON::default(),
        };
        let pixels = std::slice::from_raw_parts_mut(px, 32 * 32);
        for y in 0..32 {
            for x in 0..32 {
                let dx = x as f32 + 0.5 - 16.0;
                let dy = y as f32 + 0.5 - 16.0;
                let r = (dx * dx + dy * dy).sqrt();
                let disc = clamp01(15.0 - r + 0.5);
                let ring = clamp01(1.0 - ((r - 10.0).abs() - 0.8)); // anillo claro
                let dot = clamp01(4.5 - r + 0.5);
                let t = (x + y) as f32 / 62.0;
                let (br, bg, bb) = (60.0 + 70.0 * t, 120.0 - 40.0 * t, 255.0);
                let mix = clamp01(ring * 0.8 + dot);
                let (cr, cg, cb) = (br + (255.0 - br) * mix, bg + (255.0 - bg) * mix, bb);
                pixels[y * 32 + x] = pack(disc, cr * disc, cg * disc, cb * disc);
            }
        }
        let mask = CreateBitmap(32, 32, 1, 1, None);
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info).unwrap_or_default();
        DeleteObject(mask);
        DeleteObject(color);
        DeleteDC(mem);
        ReleaseDC(None, screen);
        icon
    }
}
