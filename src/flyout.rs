//! Menú de la bandeja: tarjeta con cabecera, opciones con icono y "Salir" abajo.
//! Dibujado a mano; vive solo mientras está abierto.

use std::cell::RefCell;

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::raster::*;
use crate::settings::{self, tr};

#[derive(Clone, Copy, PartialEq)]
pub enum Cmd {
    Pause,
    Settings,
    Help,
    About,
    Exit,
}

struct Pal {
    bg: Rgb,
    border: Rgb,
    text: Rgb,
    muted: Rgb,
    sel: Rgb,
    accent: Rgb,
}

struct Fly {
    hwnd: HWND,
    icon: HICON,
    paused: bool,
    hover: Option<usize>,
    k: f32,
    fonts: Vec<HFONT>,
    dark: bool,
    accent: Rgb,
}

thread_local! {
    static FLY: RefCell<Option<Fly>> = const { RefCell::new(None) };
}

fn with_fly<R>(f: impl FnOnce(&mut Fly) -> R) -> Option<R> {
    FLY.with(|u| u.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn items(paused: bool) -> Vec<(Option<Cmd>, String)> {
    vec![
        (Some(Cmd::Pause), if paused { tr("Reanudar") } else { tr("Pausar") }.to_string()),
        (Some(Cmd::Settings), tr("Ajustes").to_string()),
        (Some(Cmd::Help), tr("Cómo usar DropFile").to_string()),
        (Some(Cmd::About), tr("Acerca de").to_string()),
        (None, String::new()),
        (Some(Cmd::Exit), tr("Salir de DropFile").to_string()),
    ]
}

fn colorref(c: Rgb) -> COLORREF {
    COLORREF(c.0 as u32 | (c.1 as u32) << 8 | (c.2 as u32) << 16)
}

fn palette(dark: bool, accent: Rgb) -> Pal {
    if dark {
        Pal { bg: (33, 33, 40), border: (64, 64, 78), text: (236, 236, 242), muted: (150, 150, 164), sel: (54, 54, 68), accent }
    } else {
        Pal { bg: (252, 252, 254), border: (218, 218, 228), text: (24, 24, 30), muted: (108, 108, 122), sel: (232, 232, 242), accent }
    }
}

/// Geometría común: (ancho, alto cabecera, alto fila, alto separador, margen)
fn metrics(k: f32) -> (i32, i32, i32, i32, i32) {
    let px = |v: f32| (v * k).round() as i32;
    (px(300.0), px(78.0), px(40.0), px(13.0), px(6.0))
}

/// Rectángulos de cada elemento (posición vertical relativa a la ventana).
fn layout(k: f32, list: &[(Option<Cmd>, String)]) -> (Vec<(i32, i32)>, i32) {
    let (_, head, row, sep, pad) = metrics(k);
    let mut y = head + pad;
    let mut out = vec![];
    for (c, _) in list {
        let h = if c.is_some() { row } else { sep };
        out.push((y, h));
        y += h;
    }
    (out, y + pad)
}

pub fn show(icon: HICON, paused: bool, at: POINT) {
    unsafe {
        if with_fly(|f| f.hwnd).is_some() {
            return;
        }
        let Ok(module) = GetModuleHandleW(None) else { return };
        let hinst: HINSTANCE = module.into();
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("DropFileFlyout"),
            ..Default::default()
        });
        let k = (GetDpiForSystem() as f32 / 96.0).max(1.0);
        let list = items(paused);
        let (w, _, _, _, _) = metrics(k);
        let (_, h) = layout(k, &list);

        let mon = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let work = mi.rcWork;
        let x = (at.x - w / 2).clamp(work.left + 8, (work.right - w - 8).max(work.left));
        let mut y = at.y - h - 10;
        if y < work.top {
            y = at.y + 10;
        }
        let y = y.clamp(work.top + 4, (work.bottom - h - 4).max(work.top));

        let Ok(hwnd) = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, w!("DropFileFlyout"), w!("DropFile"), WS_POPUP, x, y, w, h, None, None, hinst, None) else {
            return;
        };
        let face = w!("Segoe UI");
        let mk = |size: f32, wt: i32| {
            CreateFontW(-((size * k) as i32), 0, 0, 0, wt, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, CLEARTYPE_QUALITY.0 as u32, 0, face)
        };
        let fonts = vec![mk(16.0, 700), mk(13.0, 400), mk(15.0, 400), mk(14.0, 600)];
        let st = settings::get();
        let accent = if st.accent { settings::system_accent() } else { (185, 176, 236) };
        FLY.with(|f| {
            *f.borrow_mut() = Some(Fly { hwnd, icon, paused, hover: None, k, fonts, dark: settings::is_dark(), accent });
        });
        // esquinas redondeadas en Windows 11
        let round: i32 = 2;
        let _ = DwmSetWindowAttribute(hwnd, windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(33), &round as *const i32 as *const std::ffi::c_void, 4);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetForegroundWindow(hwnd);
    }
}

fn close() {
    if let Some(h) = with_fly(|f| f.hwnd) {
        unsafe {
            let _ = DestroyWindow(h);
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
        WM_ACTIVATE => {
            if (w.0 & 0xFFFF) == 0 {
                close();
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if w.0 == 0x1B {
                close();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let y = (l.0 >> 16) as i16 as i32;
            let changed = with_fly(|f| {
                let hv = hit(f, y);
                let ch = hv != f.hover;
                f.hover = hv;
                ch
            })
            .unwrap_or(false);
            if changed {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let y = (l.0 >> 16) as i16 as i32;
            let cmd = with_fly(|f| hit(f, y).and_then(|i| items(f.paused)[i].0)).flatten();
            close();
            if let Some(c) = cmd {
                crate::flyout_cmd(c);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            FLY.with(|f| {
                if let Some(fly) = f.borrow_mut().take() {
                    for font in fly.fonts {
                        let _ = DeleteObject(font);
                    }
                }
            });
            crate::trim_memory();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

fn hit(f: &Fly, y: i32) -> Option<usize> {
    let list = items(f.paused);
    let (pos, _) = layout(f.k, &list);
    pos.iter().enumerate().find(|(i, (top, h))| list[*i].0.is_some() && y >= *top && y < top + h).map(|(i, _)| i)
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right.max(1), rc.bottom.max(1));
    let snap = with_fly(|f| (f.icon, f.paused, f.hover, f.k, f.fonts.clone(), f.dark, f.accent));
    if let Some((icon, paused, hover, k, fonts, dark, accent)) = snap {
        let mem = CreateCompatibleDC(hdc);
        if let Ok((bmp, px)) = dib(mem, w, h) {
            let old = SelectObject(mem, bmp);
            let pixels = std::slice::from_raw_parts_mut(px, (w * h) as usize);
            let mut buf = Buf { px: pixels, w, h };
            let p = palette(dark, accent);
            render(&mut buf, mem, &p, icon, paused, hover, k, &fonts);
            let _ = BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
            SelectObject(mem, old);
            let _ = DeleteObject(bmp);
        }
        let _ = DeleteDC(mem);
    }
    let _ = EndPaint(hwnd, &ps);
}

unsafe fn text(dc: HDC, fonts: &[HFONT], font: usize, s: &str, r: RECT, color: Rgb, flags: DRAW_TEXT_FORMAT) {
    if s.is_empty() {
        return;
    }
    let old = SelectObject(dc, fonts[font]);
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, colorref(color));
    let mut wide: Vec<u16> = s.encode_utf16().collect();
    let mut r = r;
    DrawTextW(dc, &mut wide, &mut r, flags | DT_NOPREFIX | DT_SINGLELINE);
    SelectObject(dc, old);
}

#[allow(clippy::too_many_arguments)]
unsafe fn render(buf: &mut Buf, dc: HDC, p: &Pal, icon: HICON, paused: bool, hover: Option<usize>, k: f32, fonts: &[HFONT]) {
    let px = |v: f32| (v * k).round() as i32;
    let (w, head, _, _, pad) = metrics(k);
    let h = buf.h;
    buf.clear(p.bg);

    // cabecera: logo, nombre y estado
    let isz = px(40.0);
    let _ = DrawIconEx(dc, px(16.0), px(18.0), icon, isz, isz, 0, None, DI_NORMAL);
    text(dc, fonts, 0, "DropFile", RECT { left: px(66.0), top: px(14.0), right: w, bottom: px(38.0) }, p.text, DT_LEFT | DT_VCENTER);
    let key = if settings::get().wheel_key == 1 { "Ctrl" } else { "Shift" };
    let status = if paused {
        tr("En pausa").to_string()
    } else if settings::is_es() {
        format!("Listo · arrastra archivos, toca {key}")
    } else {
        format!("Ready · drag files, tap {key}")
    };
    let dot = if paused { (230, 170, 60) } else { (70, 200, 120) };
    buf.circle(px(72.0) as f32, px(50.0) as f32, px(3.5) as f32, dot, 1.0);
    text(dc, fonts, 1, &status, RECT { left: px(82.0), top: px(40.0), right: w - px(8.0), bottom: px(62.0) }, p.muted, DT_LEFT | DT_VCENTER);
    for x in 0..w {
        buf.blend(x, head - 1, p.border, 1.0);
    }

    // opciones
    let list = items(paused);
    let (pos, _) = layout(k, &list);
    for (i, (cmd, label)) in list.iter().enumerate() {
        let (top, rh) = pos[i];
        let Some(cmd) = cmd else {
            for x in px(10.0)..(w - px(10.0)) {
                buf.blend(x, top + rh / 2, p.border, 1.0);
            }
            continue;
        };
        if hover == Some(i) {
            buf.rrect(px(6.0) as f32, top as f32 + 1.0, (w - px(12.0)) as f32, rh as f32 - 2.0, px(7.0) as f32, p.sel, 1.0);
        }
        let (ix, iy) = (px(30.0) as f32, (top + rh / 2) as f32);
        glyph(buf, dc, fonts, *cmd, ix, iy, k, p, paused);
        text(dc, fonts, 2, label, RECT { left: px(56.0), top, right: w - px(10.0), bottom: top + rh }, p.text, DT_LEFT | DT_VCENTER);
    }

    // borde fino
    buf.rrect_border(0.5, 0.5, w as f32 - 1.0, h as f32 - 1.0, px(8.0) as f32, 1.0, p.border, 1.0);
    let _ = pad;
}

/// Iconos sencillos dibujados con formas.
unsafe fn glyph(buf: &mut Buf, dc: HDC, fonts: &[HFONT], cmd: Cmd, cx: f32, cy: f32, k: f32, p: &Pal, paused: bool) {
    let c = p.text;
    match cmd {
        Cmd::Pause => {
            if paused {
                // triángulo "reanudar"
                for dy in -8i32..=8 {
                    let span = (8 - dy.abs()) as f32 * 0.9 * k;
                    for dx in 0..=(span as i32) {
                        buf.blend((cx - 5.0 * k) as i32 + dx, (cy + dy as f32 * k) as i32, c, 1.0);
                    }
                }
            } else {
                buf.rrect(cx - 6.0 * k, cy - 7.0 * k, 4.0 * k, 14.0 * k, 1.5 * k, c, 1.0);
                buf.rrect(cx + 2.0 * k, cy - 7.0 * k, 4.0 * k, 14.0 * k, 1.5 * k, c, 1.0);
            }
        }
        Cmd::Settings => {
            // engranaje: aro + dientes
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                buf.circle(cx + 8.0 * k * a.cos(), cy + 8.0 * k * a.sin(), 1.9 * k, c, 1.0);
            }
            buf.circle(cx, cy, 6.6 * k, c, 1.0);
            buf.circle(cx, cy, 4.8 * k, p.bg, 1.0);
            buf.circle(cx, cy, 2.2 * k, c, 1.0);
            buf.circle(cx, cy, 1.2 * k, p.bg, 1.0);
        }
        Cmd::Help | Cmd::About => {
            buf.circle(cx, cy, 8.6 * k, c, 1.0);
            buf.circle(cx, cy, 7.0 * k, p.bg, 1.0);
            let s = if cmd == Cmd::Help { "?" } else { "i" };
            let r = RECT { left: (cx - 10.0 * k) as i32, top: (cy - 10.0 * k) as i32, right: (cx + 10.0 * k) as i32, bottom: (cy + 10.0 * k) as i32 };
            text(dc, fonts, 3, s, r, c, DT_CENTER | DT_VCENTER);
        }
        Cmd::Exit => {
            // símbolo de apagado: aro abierto por arriba + barra
            buf.circle(cx, cy + 1.0 * k, 8.0 * k, c, 1.0);
            buf.circle(cx, cy + 1.0 * k, 6.3 * k, p.bg, 1.0);
            buf.rrect(cx - 4.0 * k, cy - 11.0 * k, 8.0 * k, 11.0 * k, 0.0, p.bg, 1.0);
            buf.line(cx, cy - 9.0 * k, cx, cy + 0.5 * k, 1.9 * k, c, 1.0);
        }
    }
    let _ = p.accent;
    let _ = p.muted;
}
