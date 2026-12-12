//! Dibujo de la rueda (ventana translúcida por píxel) y detección de porción.
//! Todo se pinta a mano en un buffer: sin librerías gráficas, casi sin RAM.
//! Aspecto: rueda clara con sombra, porción activa en negro, centro con información.

use std::f32::consts::{PI, TAU};

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Lado de la ventana de la rueda para una escala dada.
pub fn size(k: f32) -> i32 {
    (400.0 * k).round() as i32
}

fn radii(k: f32) -> (f32, f32) {
    (crate::wheelgfx::R_OUT * k + 6.0 * k, crate::wheelgfx::R_IN * k - 6.0 * k) // (exterior, interior)
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub oled: bool,
    pub accent: Option<(u8, u8, u8)>,
    pub k: f32,
    pub snow: bool,
}

/// Lo que hay que dibujar.
pub struct View {
    /// (etiqueta, tiene submenú)
    pub labels: Vec<(String, bool)>,
    pub hover: Option<usize>,
    pub caps: String,
    pub big: String,
    pub small: String,
    pub mode_idx: usize,
    pub theme: Theme,
    /// nombre del icono de cada porción
    pub icons: Vec<&'static str>,
    /// resaltado animado 0..1 de cada porción
    pub hov: Vec<f32>,
    pub open: f32,
    pub rot: f32,
    pub fade: f32,
}

fn norm(a: f32) -> f32 {
    let a = a % TAU;
    if a < 0.0 { a + TAU } else { a }
}

fn clamp01(v: f32) -> f32 {
    v.max(0.0).min(1.0)
}

pub fn in_center(dx: f32, dy: f32, k: f32) -> bool {
    (dx * dx + dy * dy).sqrt() < radii(k).1
}

/// Porción bajo el punto (dx, dy) relativo al centro. None = centro o fuera.
pub fn hit(n: usize, dx: f32, dy: f32, k: f32) -> Option<usize> {
    let (r_out, r_in) = radii(k);
    crate::raster::slice_at(n, dx, dy, r_in, r_out + 24.0 * k)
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

unsafe fn make_font(height: f32, weight: i32) -> HFONT {
    CreateFontW(
        -(height.round() as i32),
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

unsafe fn draw_pass(dc: HDC, fonts: &[HFONT], items: &[Txt], half_w: i32, half_h: i32) {
    for t in items.iter().filter(|t| !t.text.is_empty()) {
        let old = SelectObject(dc, fonts[t.font]);
        let mut wide: Vec<u16> = t.text.encode_utf16().collect();
        let mut rect = RECT { left: t.cx as i32 - half_w, top: t.cy as i32 - half_h, right: t.cx as i32 + half_w, bottom: t.cy as i32 + half_h };
        DrawTextW(dc, &mut wide, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(dc, old);
    }
}

/// Mezcla un color liso por encima usando la máscara de texto (canal azul).
fn composite(pixels: &mut [u32], mask: &[u32], color: (u32, u32, u32), alpha: f32) {
    for i in 0..pixels.len() {
        let m = ((mask[i] & 0xFF) as f32 * alpha) as u32;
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

fn f3(c: (u8, u8, u8)) -> (f32, f32, f32) {
    (c.0 as f32, c.1 as f32, c.2 as f32)
}

unsafe fn present_inner(hwnd: HWND, origin: (i32, i32), view: &View) -> Result<()> {
    let th = view.theme;
    let k = th.k;
    let s = size(k);
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(screen);
    let (bmp, px) = dib(mem, s, s)?;
    let old = SelectObject(mem, bmp);
    let pixels = std::slice::from_raw_parts_mut(px, (s * s) as usize);

    use crate::wheelgfx as g;
    let ke = g::open_scale(k, view.open);
    let ga = g::open_alpha(view.open);
    let n = view.labels.len();
    let subs: Vec<bool> = view.labels.iter().map(|l| l.1).collect();
    g::render(
        pixels,
        s,
        &g::Gfx { icons: &view.icons, subs: &subs, hov: &view.hov, dark: th.dark, oled: th.oled, accent: th.accent, k, snow: th.snow, open: view.open, rot: view.rot, fade: view.fade, mode_idx: view.mode_idx },
    );
    let pal = g::palette(th.dark, th.accent);
    let c = s as f32 / 2.0;

    // ---- texto: máscara aparte (GDI no escribe alfa) y varias pasadas de color
    let mem2 = CreateCompatibleDC(screen);
    let (bmp2, px2) = dib(mem2, s, s)?;
    let old2 = SelectObject(mem2, bmp2);
    let mask = std::slice::from_raw_parts_mut(px2, (s * s) as usize);
    SetBkMode(mem2, TRANSPARENT);
    SetTextColor(mem2, COLORREF(0x00FF_FFFF));
    let big_font = if view.big.chars().count() > 8 { 15.0 } else { 23.0 };
    let fonts = [make_font(12.5 * ke, 600), make_font(9.5 * ke, 600), make_font(big_font * ke, 700), make_font(11.0 * ke, 400)];

    let mut dark_items = vec![];
    let mut grey_items = vec![];
    let mut white_items = vec![];
    for (i, (label, sub)) in view.labels.iter().enumerate() {
        let (x, y) = g::slot_pos(i, n, view.rot, c, ke);
        let (_, ly, dy) = g::slot_layout(*sub);
        let hot = view.hov.get(i).copied().unwrap_or(0.0) > 0.5;
        let target = if hot { &mut white_items } else { &mut dark_items };
        target.push(Txt { text: label.clone(), cx: x, cy: y + ly * ke, font: 0 });
        if *sub {
            let t = Txt { text: "···".into(), cx: x, cy: y + dy * ke, font: 0 };
            if hot { white_items.push(t) } else { grey_items.push(t) }
        }
    }
    dark_items.push(Txt { text: view.big.clone(), cx: c, cy: c - 4.0 * ke, font: 2 });
    grey_items.push(Txt { text: view.caps.to_uppercase(), cx: c, cy: c - 31.0 * ke, font: 1 });
    grey_items.push(Txt { text: view.small.clone(), cx: c, cy: c + 21.0 * ke, font: 3 });

    let (hw, hh) = ((64.0 * ke) as i32, (12.0 * ke).max(10.0) as i32);
    for (items, color) in [(&dark_items, pal.text), (&grey_items, pal.muted), (&white_items, pal.hover_text)] {
        if items.is_empty() {
            continue;
        }
        std::ptr::write_bytes(px2, 0, (s * s) as usize);
        draw_pass(mem2, &fonts, items, hw, hh);
        composite(pixels, mask, color, ga * (0.35 + 0.65 * view.fade));
    }
    for f in fonts {
        let _ = DeleteObject(f);
    }

    // ---- mostrar
    let dst = POINT { x: origin.0, y: origin.1 };
    let size_px = SIZE { cx: s, cy: s };
    let src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    let shown = UpdateLayeredWindow(hwnd, screen, Some(&dst), Some(&size_px), mem, Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);

    SelectObject(mem2, old2);
    let _ = DeleteObject(bmp2);
    let _ = DeleteDC(mem2);
    SelectObject(mem, old);
    let _ = DeleteObject(bmp);
    let _ = DeleteDC(mem);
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
