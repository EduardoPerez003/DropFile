//! Parte gráfica pura de la rueda (formas, iconos, nieve): sin Windows, para poder probarla en cualquier sitio.
//! Estilo: porciones oscuras redondeadas con huecos, aro de cristal, disco central; en Navidad, gorro de nieve.

use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

pub struct Gfx<'a> {
    pub icons: &'a [&'a str],
    pub subs: &'a [bool],
    /// 0..1 por porción: cuánto está resaltada (animado)
    pub hov: &'a [f32],
    pub dark: bool,
    pub oled: bool,
    pub accent: Option<(u8, u8, u8)>,
    pub k: f32,
    pub snow: bool,
    /// 0..1 apertura de la rueda
    pub open: f32,
    /// giro extra (rad) al cambiar de modo
    pub rot: f32,
    /// 0..1 aparición de las porciones al cambiar de modo
    pub fade: f32,
    pub mode_idx: usize,
}

#[derive(Clone, Copy)]
pub struct Pal {
    pub text: (u32, u32, u32),
    pub muted: (u32, u32, u32),
    pub hover_text: (u32, u32, u32),
}

type C3 = (f32, f32, f32);

fn f3(c: (u32, u32, u32)) -> C3 {
    (c.0 as f32, c.1 as f32, c.2 as f32)
}

pub fn palette(dark: bool, accent: Option<(u8, u8, u8)>) -> Pal {
    let hover = hover_rgb(dark, accent);
    let lum = 0.299 * hover.0 + 0.587 * hover.1 + 0.114 * hover.2;
    Pal {
        text: if dark { (226, 236, 252) } else { (30, 40, 66) },
        muted: if dark { (150, 154, 170) } else { (120, 123, 136) },
        hover_text: if lum > 150.0 { (14, 18, 30) } else { (255, 255, 255) },
    }
}

fn hover_rgb(dark: bool, accent: Option<(u8, u8, u8)>) -> C3 {
    match accent {
        Some(a) => (a.0 as f32, a.1 as f32, a.2 as f32),
        None => (79.0, 140.0, 255.0),
    }
}

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

fn mix(a: C3, b: C3, t: f32) -> C3 {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t)
}

pub fn ease_out_back(t: f32) -> f32 {
    let t = clamp01(t) - 1.0;
    1.0 + 2.70158 * t * t * t + 1.70158 * t * t
}

pub fn ease_out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - clamp01(t)).powi(3)
}

/// Escala efectiva y opacidad global según la apertura.
pub fn open_scale(k: f32, open: f32) -> f32 {
    k * (0.80 + 0.20 * ease_out_back(open))
}

pub fn open_alpha(open: f32) -> f32 {
    clamp01(open * 2.2)
}

// radios base (a escala 1)
pub const R_IN: f32 = 80.0;
pub const R_OUT: f32 = 160.0;
const R_RIM: f32 = 166.0;
const R_DISC: f32 = 68.0;
const GAP: f32 = 3.2;
const CORNER: f32 = 16.0;

/// Centro de la porción `i` (para el texto y el icono).
pub fn slot_pos(i: usize, n: usize, rot: f32, c: f32, ke: f32) -> (f32, f32) {
    let a = -PI / 2.0 + rot + i as f32 * TAU / n.max(1) as f32;
    let rm = (R_IN + R_OUT) / 2.0 * ke + 1.0 * ke;
    (c + rm * a.cos(), c + rm * a.sin())
}

/// Dónde van icono, etiqueta y "···" respecto al centro de la porción: (icono_y, etiqueta_y, puntos_y) en unidades de k.
pub fn slot_layout(sub: bool) -> (f32, f32, f32) {
    if sub { (-17.0, 5.0, 19.0) } else { (-12.0, 12.0, 0.0) }
}

fn put(px: &mut u32, col: C3, a: f32) {
    if a <= 0.0 {
        return;
    }
    let a = clamp01(a);
    let p = *px;
    let (pa, pr, pg, pb) = (((p >> 24) & 255) as f32, ((p >> 16) & 255) as f32, ((p >> 8) & 255) as f32, (p & 255) as f32);
    let na = a * 255.0 + pa * (1.0 - a);
    let f = |n: f32, o: f32| n * a + o * (1.0 - a);
    *px = ((na + 0.5) as u32) << 24 | ((f(col.0, pr) + 0.5).min(255.0) as u32) << 16 | ((f(col.1, pg) + 0.5).min(255.0) as u32) << 8 | ((f(col.2, pb) + 0.5).min(255.0) as u32);
}

/// Dibuja la rueda en `pix` (s×s, ARGB premultiplicado, ya vacío).
pub fn render(pix: &mut [u32], s: i32, g: &Gfx) {
    let ke = open_scale(g.k, g.open);
    let ga = open_alpha(g.open);
    let c = s as f32 / 2.0;
    let n = g.icons.len();
    let step = TAU / n.max(1) as f32;
    let pal = palette(g.dark, g.accent);
    let hov_col = hover_rgb(g.dark, g.accent);
    let (base, base_a, disc_col, edge_col) = if g.oled {
        ((5.0, 7.0, 12.0), 0.95, (0.0, 0.0, 0.0), (120.0, 150.0, 230.0))
    } else if g.dark {
        ((20.0, 30.0, 52.0), 0.86, (11.0, 17.0, 32.0), (150.0, 200.0, 255.0))
    } else {
        ((244.0, 249.0, 255.0), 0.93, (255.0, 255.0, 255.0), (90.0, 130.0, 190.0))
    };
    let r_in = R_IN * ke;
    let r_out0 = R_OUT * ke;
    let r_rim = R_RIM * ke;
    let r_disc = R_DISC * ke;
    let half_gap = GAP * ke;
    let corner = CORNER * ke;
    let reach = r_rim + 30.0 * ke;
    let lim = (c - 1.0).min(reach) as i32 + 1;
    let (x0, x1) = ((c as i32 - lim).max(0), (c as i32 + lim).min(s - 1));

    for y in x0..=x1 {
        for x in x0..=x1 {
            let dx = x as f32 + 0.5 - c;
            let dy = y as f32 + 0.5 - c;
            let r = (dx * dx + dy * dy).sqrt();
            if r > reach {
                continue;
            }
            let mut px = 0u32;
            // sombra suave
            if r > r_disc {
                let sh = 0.30 * clamp01(1.0 - (r - r_rim + 6.0 * ke) / (24.0 * ke)).powi(2);
                put(&mut px, (0.0, 0.0, 0.0), sh * if g.dark { 1.0 } else { 0.55 });
            }
            let phi = ((dy.atan2(dx) + PI / 2.0) % TAU + TAU) % TAU; // desde arriba, en sentido horario

            // porciones
            if n > 0 && r > r_in - 3.0 * ke && r < r_out0 + 7.0 * ke {
                let t = ((phi - g.rot + step / 2.0) % TAU + TAU) % TAU;
                let idx = ((t / step) as usize).min(n - 1);
                let h = g.hov.get(idx).copied().unwrap_or(0.0);
                let within = t - idx as f32 * step;
                let r_out = r_out0 + 6.0 * ke * h;
                let a = r - r_in;
                let b = r_out - r;
                let sd = if n > 1 { within.min(step - within) * r - half_gap } else { 1e3 };
                let (ea, eb, ec) = ((corner - a).max(0.0), (corner - b).max(0.0), (corner - sd).max(0.0));
                let d = if ea > 0.0 || eb > 0.0 || ec > 0.0 { corner - (ea * ea + eb * eb + ec * ec).sqrt() } else { a.min(b).min(sd) };
                let cov = clamp01(d + 0.5);
                if cov > 0.0 {
                    let grad = clamp01((r - r_in) / (r_out0 - r_in));
                    let lit = if g.dark { mix(base, if g.oled { (20.0, 26.0, 42.0) } else { (34.0, 54.0, 92.0) }, grad * 0.9) } else { mix(base, (214.0, 228.0, 248.0), grad * 0.8) };
                    let hv = mix(hov_col, (255.0, 255.0, 255.0), 0.22 * (1.0 - grad));
                    let col = mix(lit, hv, h);
                    let edge = clamp01(1.5 - d) * (0.13 + 0.10 * (1.0 - grad));
                    let col = mix(col, edge_col, edge);
                    let al = (base_a + (1.0 - base_a) * h) * (0.35 + 0.65 * g.fade) * cov;
                    put(&mut px, col, al);
                }
            }

            // aro de cristal
            let ring = clamp01(1.0 - ((r - r_rim).abs() - 0.8 * ke));
            put(&mut px, edge_col, ring * if g.dark { 0.20 } else { 0.30 });
            

            // disco central
            if r < r_disc + 2.0 {
                let cov = clamp01(r_disc - r + 0.5);
                put(&mut px, disc_col, cov * 0.96);
                let edge = clamp01(1.4 - (r_disc - r).abs());
                put(&mut px, edge_col, edge * 0.20);
            }

            // gorro de nieve
            if g.snow && r > r_rim - 14.0 * ke {
                let sg = dx.atan2(-dy); // -π..π, 0 = arriba
                let env = clamp01(1.0 - (sg.abs() / 1.05).powf(2.4));
                let mut cov = 0.0f32;
                let mut shade = 0.0f32;
                if env > 0.0 {
                    let top = r_rim + (3.0 + env * (8.0 + 3.0 * (sg * 11.0 + 0.5).sin() + 2.0 * (sg * 23.0).sin())) * ke;
                    let low = r_rim - (2.0 + env * 3.0 * (0.5 + 0.5 * (sg * 17.0 + 1.0).sin())) * ke;
                    cov = clamp01((r - low).min(top - r) + 0.5);
                    shade = clamp01((r - low) / (top - low).max(1.0));
                }
                // montoncitos
                for (ang, rad) in [(-0.78f32, 5.0f32), (-0.42, 6.5), (-0.05, 7.5), (0.36, 6.0), (0.74, 5.0)] {
                    let (cx, cy) = (r_rim * ang.sin() + 2.0 * ke * ang.sin(), -(r_rim + 2.0 * ke) * ang.cos());
                    let d = ((dx - cx).powi(2) + (dy - cy).powi(2)).sqrt();
                    let cv = clamp01(rad * ke - d + 0.5);
                    if cv > cov {
                        cov = cv;
                        shade = 0.6;
                    }
                }
                if cov > 0.0 {
                    put(&mut px, mix((255.0, 255.0, 255.0), (206.0, 222.0, 242.0), (1.0 - shade) * 0.85), cov * 0.97);
                }
            }

            if px != 0 {
                let a = ((px >> 24) & 255) as f32 * ga;
                let m = |v: u32| (v as f32 * ga) as u32;
                pix[(y * s + x) as usize] = ((a + 0.5) as u32) << 24 | m((px >> 16) & 255) << 16 | m((px >> 8) & 255) << 8 | m(px & 255);
            }
        }
    }

    // copos de nieve
    if g.snow {
        for (fx, fy, sz, al) in [
            (-170.0f32, -150.0f32, 7.0f32, 0.9f32), (172.0, -138.0, 5.0, 0.8), (-186.0, 20.0, 4.0, 0.7), (182.0, 62.0, 6.0, 0.85),
            (-146.0, 162.0, 5.0, 0.8), (128.0, 176.0, 4.0, 0.7), (-62.0, -186.0, 4.0, 0.7), (66.0, -190.0, 5.0, 0.8),
            (-96.0, 112.0, 5.0, 0.28), (104.0, 96.0, 4.0, 0.28), (-30.0, -126.0, 4.0, 0.25), (38.0, 138.0, 5.0, 0.25),
        ] {
            flake(pix, s, c + fx * g.k, c + fy * g.k, sz * ke, al * ga);
        }
    }

    // iconos
    let is = (22.0 * ke).round().max(8.0) as u32;
    for i in 0..n {
        let h = g.hov.get(i).copied().unwrap_or(0.0);
        let (x, y) = slot_pos(i, n, g.rot, c, ke);
        let (iy, _, _) = slot_layout(g.subs.get(i).copied().unwrap_or(false));
        let by = y + iy * ke;
        let rb = is as f32 * 0.78;
        let bc = mix(if g.dark { (255.0, 255.0, 255.0) } else { (60.0, 110.0, 190.0) }, hov_col, h);
        for yy in (by - rb) as i32 - 1..=(by + rb) as i32 + 1 {
            for xx in (x - rb) as i32 - 1..=(x + rb) as i32 + 1 {
                if xx < 0 || yy < 0 || xx >= s || yy >= s {
                    continue;
                }
                let d = ((xx as f32 + 0.5 - x).powi(2) + (yy as f32 + 0.5 - by).powi(2)).sqrt();
                let cv = clamp01(rb - d + 0.5);
                put(&mut pix[(yy * s + xx) as usize], if h > 0.5 { (255.0, 255.0, 255.0) } else { bc }, cv * (0.10 + 0.14 * h) * ga * g.fade);
            }
        }
        if let Some((sz, src)) = color_icon(g.icons[i]) {
            let d = is as f32 * 1.25;
            blit_color(pix, s, &src, sz, x - d / 2.0, by - d / 2.0, d, ga * (0.35 + 0.65 * g.fade));
            continue;
        }
        let mask = icon_mask(g.icons[i], is);
        let col = mix(f3(pal.text), f3(pal.hover_text), h);
        blit(pix, s, &mask, is as i32, x - is as f32 / 2.0, y + iy * ke - is as f32 / 2.0, col, ga * (0.35 + 0.65 * g.fade));
    }

    // puntos de modo bajo el centro
    for d in 0..3usize {
        let (cx, cy) = (c + (d as f32 - 1.0) * 12.0 * ke, c + 47.0 * ke);
        let on = d == g.mode_idx;
        let col = if on { f3(pal.text) } else if g.dark { (88.0, 91.0, 104.0) } else { (205.0, 207.0, 215.0) };
        let rad = if on { 3.0 } else { 2.5 } * ke;
        for y in (cy as i32 - 6)..=(cy as i32 + 6) {
            for x in (cx as i32 - 6)..=(cx as i32 + 6) {
                if x < 0 || y < 0 || x >= s || y >= s {
                    continue;
                }
                let dd = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                put(&mut pix[(y * s + x) as usize], col, clamp01(rad - dd + 0.5) * ga);
            }
        }
    }
}

fn flake(pix: &mut [u32], s: i32, cx: f32, cy: f32, size: f32, alpha: f32) {
    let r = size.ceil() as i32 + 2;
    for y in (cy as i32 - r)..=(cy as i32 + r) {
        for x in (cx as i32 - r)..=(cx as i32 + r) {
            if x < 0 || y < 0 || x >= s || y >= s {
                continue;
            }
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let mut d = 1e3f32;
            for k in 0..3 {
                let a = k as f32 * PI / 3.0;
                let (al, pe) = (dx * a.cos() + dy * a.sin(), -dx * a.sin() + dy * a.cos());
                d = d.min(pe.abs().max(al.abs() - size));
            }
            put(&mut pix[(y * s + x) as usize], (236.0, 244.0, 255.0), clamp01(0.55 * (size / 4.0).max(1.0).sqrt() - d + 0.5) * alpha);
        }
    }
}

fn blit(pix: &mut [u32], s: i32, mask: &[u8], ms: i32, x0: f32, y0: f32, col: C3, alpha: f32) {
    let (ox, oy) = (x0.round() as i32, y0.round() as i32);
    for my in 0..ms {
        for mx in 0..ms {
            let m = mask[(my * ms + mx) as usize];
            let (x, y) = (ox + mx, oy + my);
            if m == 0 || x < 0 || y < 0 || x >= s || y >= s {
                continue;
            }
            put(&mut pix[(y * s + x) as usize], col, m as f32 / 255.0 * alpha);
        }
    }
}

// ------------------------------------------------------------------ iconos

thread_local! {
    /// Logos a color (por ejemplo, el de una app añadida): nombre -> (lado, píxeles ARGB premultiplicado)
    static COLOR: RefCell<HashMap<String, (u32, std::rc::Rc<Vec<u32>>)>> = RefCell::new(HashMap::new());
}

pub fn set_color_icon(name: &str, size: u32, px: Vec<u32>) {
    COLOR.with(|c| c.borrow_mut().insert(name.to_string(), (size, std::rc::Rc::new(px))));
}

pub fn has_color_icon(name: &str) -> bool {
    COLOR.with(|c| c.borrow().contains_key(name))
}

fn color_icon(name: &str) -> Option<(u32, std::rc::Rc<Vec<u32>>)> {
    COLOR.with(|c| c.borrow().get(name).cloned())
}

/// Dibuja un logo a color escalado a `d` px (interpolación bilinear) sobre `pix`.
fn blit_color(pix: &mut [u32], s: i32, src: &[u32], sz: u32, x0: f32, y0: f32, d: f32, alpha: f32) {
    let n = sz as usize;
    for yy in y0.floor() as i32..(y0 + d).ceil() as i32 {
        for xx in x0.floor() as i32..(x0 + d).ceil() as i32 {
            if xx < 0 || yy < 0 || xx >= s || yy >= s {
                continue;
            }
            let u = ((xx as f32 + 0.5 - x0) / d * sz as f32 - 0.5).clamp(0.0, sz as f32 - 1.0);
            let v = ((yy as f32 + 0.5 - y0) / d * sz as f32 - 0.5).clamp(0.0, sz as f32 - 1.0);
            let (ux, vy) = (u as usize, v as usize);
            let (ux1, vy1) = ((ux + 1).min(n - 1), (vy + 1).min(n - 1));
            let (fu, fv) = (u - ux as f32, v - vy as f32);
            let ch = |sh: u32| {
                let g = |xi: usize, yi: usize| ((src[yi * n + xi] >> sh) & 255) as f32;
                (g(ux, vy) * (1.0 - fu) + g(ux1, vy) * fu) * (1.0 - fv) + (g(ux, vy1) * (1.0 - fu) + g(ux1, vy1) * fu) * fv
            };
            let (a, r, gr, b) = (ch(24), ch(16), ch(8), ch(0));
            let inv = 1.0 - a / 255.0 * alpha;
            let dst = &mut pix[(yy * s + xx) as usize];
            let mix_c = |sh: u32, sv: f32| ((((*dst >> sh) & 255) as f32 * inv + sv * alpha).round().min(255.0)) as u32;
            *dst = mix_c(24, a) << 24 | mix_c(16, r) << 16 | mix_c(8, gr) << 8 | mix_c(0, b);
        }
    }
}

/// Nombre del icono que corresponde a una acción (por su etiqueta).
pub fn icon_for(label: &str) -> &'static str {
    match label {
        "PNG" | "JPG" | "WebP" | "JFIF" | "BMP" | "TIFF" => "image",
        "GIF" => "film",
        "PDF" | "Unir en PDF" => "pdf",
        "MP4" | "WMV" => "video",
        "MP3" | "M4A" | "WAV" | "WMA" | "FLAC" | "Audio" => "music",
        "ZIP" | "TAR" | "TAR.GZ" | "Archivar" => "archive",
        "Comprimir" => "compress",
        "Reducir" => "shrink",
        "Girar" => "rotate",
        "Blanco y negro" => "contrast",
        "Sin metadatos" => "eraser",
        "Unir" => "layers",
        "Extraer" => "download",
        "Dividir" => "scissors",
        "Mono / Estéreo" => "headphones",
        "Copiar ruta" => "link",
        "Mostrar" => "eye",
        "Copiar a" => "copy",
        "Mover a" => "move",
        "Terminal" => "terminal",
        "Fondo" => "monitor",
        _ => "file",
    }
}

fn icon_body(name: &str) -> &'static str {
    match name {
        "image" => r#"<rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.1-3.1a2 2 0 0 0-2.8 0L6 21"/>"#,
        "film" => r#"<rect x="2" y="3" width="20" height="18" rx="2"/><path d="M7 3v18M17 3v18M2 8h5M2 12h20M2 16h5M17 8h5M17 16h5"/>"#,
        "pdf" => r#"<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6M16 13H8M16 17H8M10 9H8"/>"#,
        "video" => r#"<rect x="2" y="6" width="14" height="12" rx="2"/><path d="m22 8-6 4 6 4z"/>"#,
        "music" => r#"<path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/>"#,
        "archive" => r#"<rect x="2" y="3" width="20" height="5" rx="1"/><path d="M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8M10 12h4"/>"#,
        "compress" => r#"<path d="M8 3v3a2 2 0 0 1-2 2H3m18 0h-3a2 2 0 0 1-2-2V3m0 18v-3a2 2 0 0 1 2-2h3M3 16h3a2 2 0 0 1 2 2v3"/>"#,
        "shrink" => r#"<path d="M4 14h6v6M20 10h-6V4M14 10l7-7M3 21l7-7"/>"#,
        "rotate" => r#"<path d="M21 12a9 9 0 1 1-3-6.7L21 8"/><path d="M21 3v5h-5"/>"#,
        "contrast" => r#"<circle cx="12" cy="12" r="10"/><path d="M12 18a6 6 0 0 0 0-12v12z"/>"#,
        "eraser" => r#"<path d="m7 21-4.3-4.3a1 1 0 0 1 0-1.4l9.6-9.6a2 2 0 0 1 2.8 0l5.2 5.2a2 2 0 0 1 0 2.8L13 21"/><path d="M22 21H7M5 11l9 9"/>"#,
        "layers" => r#"<path d="m12 2 10 5-10 5L2 7z"/><path d="m2 12 10 5 10-5M2 17l10 5 10-5"/>"#,
        "download" => r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4M7 10l5 5 5-5M12 15V3"/>"#,
        "scissors" => r#"<circle cx="6" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M20 4 8.1 15.9M14.5 14.5 20 20M8.1 8.1 12 12"/>"#,
        "headphones" => r#"<path d="M3 14v-2a9 9 0 0 1 18 0v2"/><path d="M21 19a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3zM3 19a2 2 0 0 0 2 2h1a2 2 0 0 0 2-2v-3a2 2 0 0 0-2-2H3z"/>"#,
        "link" => r#"<path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7"/><path d="M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7"/>"#,
        "eye" => r#"<path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>"#,
        "copy" => r#"<rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>"#,
        "move" => r#"<path d="M4 20h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.7-.9l-.8-1.2A2 2 0 0 0 7.9 3H4a2 2 0 0 0-2 2v13c0 1.1.9 2 2 2z"/><path d="M9 14h6M12 11l3 3-3 3"/>"#,
        "app" => r#"<rect x="2" y="4" width="20" height="16" rx="2"/><path d="M2 9h20M6 6.5h.01M9 6.5h.01"/>"#,
        "terminal" => r#"<path d="m4 17 6-6-6-6M12 19h8"/>"#,
        "monitor" => r#"<rect x="2" y="3" width="20" height="14" rx="2"/><path d="M8 21h8M12 17v4"/>"#,
        _ => r#"<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6"/>"#,
    }
}

thread_local! {
    static CACHE: RefCell<HashMap<(String, u32), Vec<u8>>> = RefCell::new(HashMap::new());
}

/// Transparencia 0-255 del icono `name` a `size`×`size` px (se dibuja una vez por tamaño).
pub fn icon_mask(name: &str, size: u32) -> Vec<u8> {
    CACHE.with(|c| {
        c.borrow_mut()
            .entry((name.to_string(), size))
            .or_insert_with(|| {
                let svg = format!(
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"#fff\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\">{}</svg>",
                    icon_body(name)
                );
                let blank = vec![0u8; (size * size) as usize];
                let Ok(tree) = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()) else { return blank };
                let Some(mut pm) = resvg::tiny_skia::Pixmap::new(size, size) else { return blank };
                let sc = size as f32 / 24.0;
                resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(sc, sc), &mut pm.as_mut());
                pm.pixels().iter().map(|p| p.alpha()).collect()
            })
            .clone()
    })
}
