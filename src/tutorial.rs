//! Ventana emergente "Cómo usar DropFile": un GIF por apartado y un botón redondo → para pasar al siguiente.
//! Los GIFs van dentro del .exe y se decodifican de uno en uno (solo hay un fotograma en memoria).
use image::{codecs::gif::GifDecoder, AnimationDecoder, Frames, RgbaImage};
use std::{cell::RefCell, io::Cursor, time::Instant};

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE, VK_RETURN, VK_RIGHT};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::raster::*;
use crate::settings::{self, tr, tr_dyn};

pub const TOPICS: usize = 6;

macro_rules! set {
    ($l:literal) => {
        [
            include_bytes!(concat!("../assets/tutorial/", $l, "/demo.gif")).as_slice(),
            include_bytes!(concat!("../assets/tutorial/", $l, "/modes.gif")).as_slice(),
            include_bytes!(concat!("../assets/tutorial/", $l, "/apps.gif")).as_slice(),
            include_bytes!(concat!("../assets/tutorial/", $l, "/formats.gif")).as_slice(),
            include_bytes!(concat!("../assets/tutorial/", $l, "/themes.gif")).as_slice(),
            include_bytes!(concat!("../assets/tutorial/", $l, "/license.gif")).as_slice(),
        ]
    };
}
static GIFS: [[&[u8]; TOPICS]; 3] = [set!("es"), set!("en"), set!("fr")];

struct Player {
    topic: usize,
    lang: usize,
    it: Frames<'static>,
    cur: Option<RgbaImage>,
    due: Instant,
}

thread_local! {
    static P: RefCell<Option<Player>> = const { RefCell::new(None) };
}

fn frames(topic: usize, lang: usize) -> Option<Frames<'static>> {
    Some(GifDecoder::new(Cursor::new(GIFS[lang][topic])).ok()?.into_frames())
}

/// Avanza el GIF del tema si toca. Devuelve true si cambió el fotograma (hay que repintar).
pub fn tick(topic: usize) -> bool {
    let (topic, lang) = (topic.min(TOPICS - 1), crate::settings::lang_code() as usize);
    P.with(|p| {
        let mut g = p.borrow_mut();
        if g.as_ref().map_or(true, |x| x.topic != topic || x.lang != lang) {
            let Some(it) = frames(topic, lang) else { return false };
            *g = Some(Player { topic, lang, it, cur: None, due: Instant::now() });
        }
        let pl = g.as_mut().unwrap();
        if pl.cur.is_some() && Instant::now() < pl.due {
            return false;
        }
        let f = match pl.it.next() {
            Some(Ok(f)) => f,
            _ => match frames(topic, lang).and_then(|mut it| it.next()) {
                Some(Ok(f)) => f, // fin del GIF: vuelve a empezar
                _ => return false,
            },
        };
        let (n, d) = f.delay().numer_denom_ms();
        pl.due = Instant::now() + std::time::Duration::from_millis((n / d.max(1)).max(30) as u64);
        pl.cur = Some(f.into_buffer());
        true
    })
}

/// Fotograma actual: (ancho, alto, RGBA).
pub fn with_frame<R>(f: impl FnOnce(u32, u32, &[u8]) -> R) -> Option<R> {
    P.with(|p| p.borrow().as_ref()?.cur.as_ref().map(|i| f(i.width(), i.height(), i.as_raw())))
}


const TITLES: [&str; TOPICS] = ["Empezar", "Modos", "Barra de apps", "Formatos", "Temas", "Licencia"];
const DESCS: [&str; TOPICS] = [
    "Arrastra uno o varios archivos y, sin soltar, toca Shift: se abre la rueda (puedes cambiarlo a Ctrl en Atajos). Suelta sobre la opción que quieras y el resultado aparece junto al original, que no se toca. Esc cancela.",
    "Toca Shift otra vez para cambiar entre Convertir, Herramientas y Acciones. Deja el cursor sobre una opción con ··· para ver más variantes.",
    "Mantén el clic sin ningún archivo y toca Shift: aparece la barra con Terminal y tus apps (hasta 10). Añádelas en Ajustes → Atajos y suelta sobre una para abrirla.",
    "Imágenes, vídeo, audio, documentos y archivos comprimidos: DropFile convierte entre los formatos más habituales, todo en tu equipo y sin subir nada.",
    "En Apariencia eliges el tema (claro, oscuro o Superoscuro) y el idioma. La rueda y la tarjeta de resultado se adaptan solas.",
    "Con una licencia Premium se quitan los límites y se activan todas las funciones. Introduce la clave en Licencia.",
];

struct Win {
    hwnd: HWND,
    k: f32,
    fonts: Vec<HFONT>,
    step: usize,
    hover: bool,
}

thread_local! {
    static W: RefCell<Option<Win>> = const { RefCell::new(None) };
}

fn with_win<R>(f: impl FnOnce(&mut Win) -> R) -> Option<R> {
    W.with(|u| u.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn colorref(c: Rgb) -> COLORREF {
    COLORREF(c.0 as u32 | (c.1 as u32) << 8 | (c.2 as u32) << 16)
}

/// (fondo, borde, texto, secundario, acento, texto sobre acento): los mismos colores que la tarjeta de resultado y los ajustes.
fn colors() -> (Rgb, Rgb, Rgb, Rgb, Rgb, Rgb) {
    let dark = settings::is_dark();
    let accent = if settings::get().accent { settings::system_accent() } else if dark { (79, 140, 255) } else { (52, 110, 230) };
    let on = if 0.299 * accent.0 as f32 + 0.587 * accent.1 as f32 + 0.114 * accent.2 as f32 > 150.0 { (20, 20, 26) } else { (255, 255, 255) };
    if settings::is_oled() {
        ((4, 6, 10), (32, 38, 56), (232, 238, 250), (128, 140, 166), accent, on)
    } else if dark {
        ((14, 22, 40), (40, 58, 92), (226, 236, 252), (140, 156, 186), accent, on)
    } else {
        ((244, 249, 255), (200, 214, 238), (30, 40, 66), (100, 118, 150), accent, on)
    }
}

fn size(k: f32) -> (i32, i32) {
    ((560.0 * k).round() as i32, (508.0 * k).round() as i32)
}

/// Centro y radio del botón redondo →.
fn button(k: f32, w: i32, h: i32) -> (f32, f32, f32) {
    (w as f32 - 20.0 * k - 24.0 * k, h as f32 - 20.0 * k - 24.0 * k, 24.0 * k)
}

pub fn show() {
    unsafe {
        if let Some(h) = with_win(|t| t.hwnd) {
            let _ = ShowWindow(h, SW_RESTORE);
            let _ = SetForegroundWindow(h);
            return;
        }
        let Ok(module) = GetModuleHandleW(None) else { return };
        let hinst: HINSTANCE = module.into();
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("DropFileTutorial"),
            ..Default::default()
        });
        let k = (GetDpiForSystem() as f32 / 96.0).max(1.0);
        let (w, h) = size(k);
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut mi);
        let r = mi.rcWork;
        let (x, y) = (r.left + (r.right - r.left - w) / 2, r.top + (r.bottom - r.top - h) / 2);
        let Ok(hwnd) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, w!("DropFileTutorial"), w!("DropFile"), WS_POPUP, x, y, w, h, None, None, hinst, None) else {
            return;
        };
        let face = w!("Segoe UI");
        let mk = |sz: f32, wt: i32| CreateFontW(-((sz * k) as i32), 0, 0, 0, wt, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, CLEARTYPE_QUALITY.0 as u32, 0, face);
        let fonts = vec![mk(19.0, 700), mk(14.0, 400), mk(12.0, 600)];
        W.with(|t| *t.borrow_mut() = Some(Win { hwnd, k, fonts, step: 0, hover: false }));
        let round: i32 = 2;
        let _ = DwmSetWindowAttribute(hwnd, windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(33), &round as *const i32 as *const std::ffi::c_void, 4);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(hwnd);
        SetTimer(hwnd, 1, 16, None);
    }
}

fn close() {
    if let Some(h) = with_win(|t| t.hwnd) {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

/// Pasa al siguiente apartado; en el último, cierra.
fn next(hwnd: HWND) {
    let last = with_win(|t| {
        t.step += 1;
        t.step >= TOPICS
    })
    .unwrap_or(true);
    if last {
        close();
    } else {
        unsafe {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_TIMER => {
            if let Some(step) = with_win(|t| t.step) {
                if tick(step) {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = ((l.0 & 0xFFFF) as i16 as f32, (l.0 >> 16) as i16 as f32);
            let changed = with_win(|t| {
                let (w, h) = size(t.k);
                let (cx, cy, r) = button(t.k, w, h);
                let hv = (x - cx).hypot(y - cy) <= r;
                let ch = hv != t.hover;
                t.hover = hv;
                ch
            })
            .unwrap_or(false);
            if changed {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if with_win(|t| t.hover).unwrap_or(false) {
                next(hwnd);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = w.0 as u16;
            if vk == VK_ESCAPE.0 {
                close();
            } else if vk == VK_RIGHT.0 || vk == VK_RETURN.0 {
                next(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, 1);
            P.with(|p| *p.borrow_mut() = None);
            W.with(|t| {
                if let Some(t) = t.borrow_mut().take() {
                    for f in t.fonts {
                        let _ = DeleteObject(f);
                    }
                }
            });
            crate::trim_memory();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right.max(1), rc.bottom.max(1));
    if let Some((k, fonts, step, hover)) = with_win(|t| (t.k, t.fonts.clone(), t.step.min(TOPICS - 1), t.hover)) {
        let mem = CreateCompatibleDC(hdc);
        if let Ok((bmp, px)) = dib(mem, w, h) {
            let old = SelectObject(mem, bmp);
            let pixels = std::slice::from_raw_parts_mut(px, (w * h) as usize);
            render(&mut Buf { px: pixels, w, h }, mem, k, &fonts, step, hover);
            let _ = BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
            SelectObject(mem, old);
            let _ = DeleteObject(bmp);
        }
        let _ = DeleteDC(mem);
    }
    let _ = EndPaint(hwnd, &ps);
}

unsafe fn text(dc: HDC, font: HFONT, s: &str, mut r: RECT, color: Rgb, flags: DRAW_TEXT_FORMAT) {
    let old = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, colorref(color));
    let mut wide: Vec<u16> = s.encode_utf16().collect();
    DrawTextW(dc, &mut wide, &mut r, flags | DT_NOPREFIX);
    SelectObject(dc, old);
}

unsafe fn render(buf: &mut Buf, dc: HDC, k: f32, fonts: &[HFONT], step: usize, hover: bool) {
    let px = |v: f32| (v * k).round() as i32;
    let (bg, border, txt, muted, accent, on) = colors();
    let (w, h) = (buf.w, buf.h);
    buf.clear(bg);

    // GIF escalado al ancho, con esquinas redondas
    let (fx, fy, fw) = (px(20.0), px(20.0), w - px(40.0));
    let fh = fw * 9 / 16;
    buf.rrect(fx as f32, fy as f32, fw as f32, fh as f32, px(14.0) as f32, mix(bg, border, 0.5), 1.0);
    with_frame(|gw, gh, src| {
        let rad = px(14.0) as f32;
        let ih = fh.min((fw as f32 * gh as f32 / gw as f32) as i32);
        let oy = fy + (fh - ih) / 2;
        for y in 0..ih {
            for x in 0..fw {
                let (dx, dy) = ((x as f32).min((fw - 1 - x) as f32), (y as f32).min((ih - 1 - y) as f32));
                if dx < rad && dy < rad && (rad - dx).hypot(rad - dy) > rad {
                    continue;
                }
                // muestreo bilineal: nítido al tamaño original y suave si la pantalla pide ampliarlo
                let (u, v) = (((x as f32 + 0.5) * gw as f32 / fw as f32 - 0.5).clamp(0.0, gw as f32 - 1.0), ((y as f32 + 0.5) * gh as f32 / ih as f32 - 0.5).clamp(0.0, gh as f32 - 1.0));
                let (x0, y0) = (u as usize, v as usize);
                let (x1, y1) = ((x0 + 1).min(gw as usize - 1), (y0 + 1).min(gh as usize - 1));
                let (fu, fv) = (u - x0 as f32, v - y0 as f32);
                let at = |sx: usize, sy: usize, c: usize| src[(sy * gw as usize + sx) * 4 + c] as f32;
                let ch = |c: usize| {
                    let top = at(x0, y0, c) * (1.0 - fu) + at(x1, y0, c) * fu;
                    let bot = at(x0, y1, c) * (1.0 - fu) + at(x1, y1, c) * fu;
                    (top * (1.0 - fv) + bot * fv) as u8
                };
                buf.blend(fx + x, oy + y, (ch(0), ch(1), ch(2)), 1.0);
            }
        }
    });
    buf.rrect_border(fx as f32 + 0.5, fy as f32 + 0.5, fw as f32 - 1.0, fh as f32 - 1.0, px(14.0) as f32, 1.0, border, 1.0);

    // título y explicación
    let ty = fy + fh + px(18.0);
    text(dc, fonts[0], &tr(TITLES[step]), RECT { left: fx, top: ty, right: w - fx, bottom: ty + px(28.0) }, txt, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
    text(dc, fonts[1], &tr_dyn(DESCS[step]), RECT { left: fx, top: ty + px(34.0), right: w - fx, bottom: h - px(80.0) }, muted, DT_LEFT | DT_WORDBREAK);

    // puntos de avance
    let dy = (h - px(44.0)) as f32;
    for i in 0..TOPICS {
        let on_dot = i == step;
        buf.circle(fx as f32 + px(6.0) as f32 + i as f32 * 18.0 * k, dy, if on_dot { 4.5 * k } else { 3.5 * k }, if on_dot { accent } else { border }, 1.0);
    }

    // botón redondo → (en el último apartado, ✓ para terminar)
    let (cx, cy, r) = button(k, w, h);
    buf.circle(cx, cy, r + if hover { 1.5 * k } else { 0.0 }, if hover { mix(accent, (255, 255, 255), 0.15) } else { accent }, 1.0);
    if step + 1 < TOPICS {
        buf.line(cx - 8.0 * k, cy, cx + 8.0 * k, cy, 2.6 * k, on, 1.0);
        buf.line(cx + 8.0 * k, cy, cx + 2.5 * k, cy - 5.5 * k, 2.6 * k, on, 1.0);
        buf.line(cx + 8.0 * k, cy, cx + 2.5 * k, cy + 5.5 * k, 2.6 * k, on, 1.0);
    } else {
        buf.line(cx - 7.0 * k, cy + 0.5 * k, cx - 2.0 * k, cy + 5.5 * k, 2.6 * k, on, 1.0);
        buf.line(cx - 2.0 * k, cy + 5.5 * k, cx + 7.5 * k, cy - 5.5 * k, 2.6 * k, on, 1.0);
    }
    buf.rrect_border(0.5, 0.5, w as f32 - 1.0, h as f32 - 1.0, 9.0 * k, 1.0, border, 1.0);
}
