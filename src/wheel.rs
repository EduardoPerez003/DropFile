//! Dibujo de la rueda (ventana translúcida por píxel) y detección de porción.
//! Todo se pinta a mano en un buffer: sin librerías gráficas, casi sin RAM.
//! Aspecto: rueda clara con sombra, porción activa en negro, centro con información.

use std::f32::consts::{PI, TAU};

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const S: i32 = 400;
pub const R_OUT: f32 = 168.0;
pub const R_IN: f32 = 58.0;
const R_DISC: f32 = R_IN - 8.0;

/// Lo que hay que dibujar.
pub struct View {
    /// (etiqueta, tiene submenú)
    pub labels: Vec<(String, bool)>,
    pub hover: Option<usize>,
    pub caps: String,
    pub big: String,
    pub small: String,
    pub mode_idx: usize,
}

fn norm(a: f32) -> f32 {
    let a = a % TAU;
    if a < 0.0 { a + TAU } else { a }
}

fn clamp01(v: f32) -> f32 {
    v.max(0.0).min(1.0)
}

pub fn in_center(dx: f32, dy: f32) -> bool {
    (dx * dx + dy * dy).sqrt() < R_IN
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

/// Color premultiplicado a partir de componentes 0..255 y alfa 0..1.
fn pack(a: f32, r: f32, g: f32, b: f32) -> u32 {
    ((a * 255.0 + 0.5) as u32) << 24 | ((r * a + 0.5) as u32) << 16 | ((g * a + 0.5) as u32) << 8 | ((b * a + 0.5) as u32)
}

fn mix3(a: (f32, f32, f32), b: (f32, f32, f32), t: f32) -> (f32, f32, f32) {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t)
}

pub fn present(hwnd: HWND, origin: (i32, i32), view: &View) {
    unsafe {
        let _ = present_inner(hwnd, origin, view);
    }
}

unsafe fn make_font(height: i32, weight: i32) -> HFONT {
    CreateFontW(
        -height,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        ANTIALIASED_QUALITY.0 as u32,
        0,
        w!("Segoe UI"),
    )
}

struct Txt {
    text: String,
    cx: f32,
    cy: f32,
    font: usize,
}

unsafe fn draw_pass(dc: HDC, fonts: &[HFONT], items: &[Txt]) {
    for t in items {
        let old = SelectObject(dc, fonts[t.font]);
        let mut wide: Vec<u16> = t.text.encode_utf16().collect();
        let mut rect = RECT { left: t.cx as i32 - 64, top: t.cy as i32 - 12, right: t.cx as i32 + 64, bottom: t.cy as i32 + 12 };
        DrawTextW(dc, &mut wide, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(dc, old);
    }
}

/// Mezcla un color liso por encima usando la máscara de texto (canal azul).
fn composite(pixels: &mut [u32], mask: &[u32], color: (u32, u32, u32)) {
    for i in 0..pixels.len() {
        let m = mask[i] & 0xFF;
        if m == 0 {
            continue;
        }
        let p = pixels[i];
        let (a, r, g, b) = ((p >> 24) & 255, (p >> 16) & 255, (p >> 8) & 255, p & 255);
        let mixc = |ch: u32, c: u32| (ch * (255 - m) + c * m) / 255;
        let na = a + m * (255 - a) / 255;
        pixels[i] = (na << 24) | (mixc(r, color.0) << 16) | (mixc(g, color.1) << 8) | mixc(b, color.2);
    }
}

unsafe fn present_inner(hwnd: HWND, origin: (i32, i32), view: &View) -> Result<()> {
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(screen);
    let (bmp, px) = dib(mem, S, S)?;
    let old = SelectObject(mem, bmp);
    let pixels = std::slice::from_raw_parts_mut(px, (S * S) as usize);

    // ---- forma
    let c = S as f32 / 2.0;
    let n = view.labels.len();
    let step = if n > 0 { TAU / n as f32 } else { TAU };
    let base = (251.0, 251.0, 253.0);
    let grey = (224.0, 226.0, 232.0);
    let dark = (17.0, 17.0, 20.0);
    for y in 0..S {
        for x in 0..S {
            let dx = x as f32 + 0.5 - c;
            let dy = y as f32 + 0.5 - c;
            let r = (dx * dx + dy * dy).sqrt();

            // sombra suave fuera del aro
            let shadow = if r > R_OUT - 1.0 { 0.20 * clamp01(1.0 - (r - R_OUT) / 26.0).powi(2) } else { 0.0 };
            let ring = clamp01(R_OUT - r + 0.5);
            let mut col = base;
            let mut alpha = 0.97;

            if r >= R_IN && n > 0 {
                let t = (norm(dy.atan2(dx) + PI / 2.0) + step / 2.0) % TAU;
                let idx = ((t / step) as usize).min(n - 1);
                if view.hover == Some(idx) {
                    col = dark;
                }
                if n > 1 {
                    let within = t - idx as f32 * step;
                    let d = within.min(step - within) * r;
                    col = mix3(col, grey, 1.0 - clamp01(d - 0.8));
                }
            }
            // borde fino del aro y de la zona central
            col = mix3(col, grey, clamp01(r - (R_OUT - 2.0)) * 0.9);
            col = mix3(col, grey, clamp01(1.5 - (r - R_IN).abs()) * if view.hover.is_some() { 0.0 } else { 0.0 });

            // disco central blanco
            if r < R_DISC + 1.0 {
                let disc = clamp01(R_DISC - r + 0.5);
                let edge = clamp01(1.6 - (R_DISC - r).abs());
                let disc_col = mix3((255.0, 255.0, 255.0), grey, edge * 0.9);
                col = mix3(col, disc_col, disc.max(edge));
                alpha = 0.98;
            }

            let a_ring = ring * alpha;
            let a = a_ring + (1.0 - a_ring) * shadow;
            // color premultiplicado: anillo + sombra negra
            let rr = (col.0 * a_ring) / a.max(0.0001);
            let gg = (col.1 * a_ring) / a.max(0.0001);
            let bb = (col.2 * a_ring) / a.max(0.0001);
            pixels[(y * S + x) as usize] = if a <= 0.0 { 0 } else { pack(a, rr, gg, bb) };
        }
    }

    // puntos de modo bajo el centro
    for k in 0..3usize {
        let (cx, cy) = (c - 12.0 + 12.0 * k as f32, c + 40.0);
        let colr = if k == view.mode_idx { (40.0, 40.0, 46.0) } else { (205.0, 207.0, 215.0) };
        for y in (cy as i32 - 4)..=(cy as i32 + 4) {
            for x in (cx as i32 - 4)..=(cx as i32 + 4) {
                let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                let cov = clamp01(2.6 - d + 0.5);
                if cov > 0.0 {
                    let i = (y * S + x) as usize;
                    let p = pixels[i];
                    let (pa, pr, pg, pb) = (((p >> 24) & 255) as f32 / 255.0, ((p >> 16) & 255) as f32, ((p >> 8) & 255) as f32, (p & 255) as f32);
                    let na = cov + pa * (1.0 - cov);
                    let f = |new: f32, old: f32| new * cov + old * (1.0 - cov);
                    pixels[i] = ((na * 255.0 + 0.5) as u32) << 24
                        | (f(colr.0 * 1.0, pr) as u32) << 16
                        | (f(colr.1, pg) as u32) << 8
                        | (f(colr.2, pb) as u32);
                }
            }
        }
    }

    // ---- texto: máscara aparte (GDI no escribe alfa) y varias pasadas de color
    let mem2 = CreateCompatibleDC(screen);
    let (bmp2, px2) = dib(mem2, S, S)?;
    let old2 = SelectObject(mem2, bmp2);
    let mask = std::slice::from_raw_parts_mut(px2, (S * S) as usize);
    SetBkMode(mem2, TRANSPARENT);
    SetTextColor(mem2, COLORREF(0x00FF_FFFF));
    let fonts = [make_font(15, 600), make_font(10, 600), make_font(20, 600), make_font(11, 400)];

    let rm = (R_IN + R_OUT) / 2.0 + 2.0;
    let pos = |i: usize| {
        let a = -PI / 2.0 + i as f32 * step;
        (c + rm * a.cos(), c + rm * a.sin())
    };

    // 1) etiquetas normales + texto grande del centro: oscuro
    let mut dark_items = vec![];
    let mut grey_items = vec![];
    let mut white_items = vec![];
    for (i, (label, sub)) in view.labels.iter().enumerate() {
        let (x, y) = pos(i);
        let hot = view.hover == Some(i);
        let dy = if *sub { -6.0 } else { 0.0 };
        let target = if hot { &mut white_items } else { &mut dark_items };
        target.push(Txt { text: label.clone(), cx: x, cy: y + dy, font: 0 });
        if *sub {
            let t = Txt { text: "···".into(), cx: x, cy: y + 9.0, font: 0 };
            if hot { white_items.push(t) } else { grey_items.push(t) }
        }
    }
    dark_items.push(Txt { text: view.big.clone(), cx: c, cy: c - 4.0, font: 2 });
    grey_items.push(Txt { text: view.caps.to_uppercase(), cx: c, cy: c - 28.0, font: 1 });
    grey_items.push(Txt { text: view.small.clone(), cx: c, cy: c + 18.0, font: 3 });

    for (items, color) in [(&dark_items, (28, 28, 34)), (&grey_items, (118, 120, 132)), (&white_items, (255, 255, 255))] {
        if items.is_empty() {
            continue;
        }
        std::ptr::write_bytes(px2, 0, (S * S) as usize);
        draw_pass(mem2, &fonts, items);
        composite(pixels, mask, color);
    }
    for f in fonts {
        DeleteObject(f);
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
                let ring = clamp01(1.0 - ((r - 10.0).abs() - 0.8));
                let dot = clamp01(4.5 - r + 0.5);
                let t = (x + y) as f32 / 62.0;
                let (br, bg, bb) = (60.0 + 70.0 * t, 120.0 - 40.0 * t, 255.0);
                let m = clamp01(ring * 0.8 + dot);
                let (cr, cg, cb) = (br + (255.0 - br) * m, bg + (255.0 - bg) * m, bb);
                pixels[y * 32 + x] = pack(disc, cr, cg, cb);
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
