//! Tarjeta de resultado: aparece abajo en el centro con ✓, el archivo creado, los tamaños y "Deshacer".
//! Dibujada a mano como el menú de la bandeja; se cierra sola.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Instant;

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Shell::{SHFileOperationW, SHFILEOPSTRUCTW};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::raster::*;
use crate::settings::{self, tr};

/// Qué mostrar. `kind`: 0 = hecho (✓ verde), 1 = error (✗ rojo), 2 = aviso (! ámbar).
pub struct Spec {
    pub title: String,
    pub sub: String,
    pub kind: u8,
    /// Archivos creados: si no está vacío y el ajuste lo permite, aparece "Deshacer".
    pub files: Vec<PathBuf>,
}

struct Toast {
    hwnd: HWND,
    k: f32,
    fonts: Vec<HFONT>,
    spec: Spec,
    hover: bool,
    t0: Instant,
    x: i32,
    y: i32,
    dark: bool,
}

thread_local! {
    static TOAST: RefCell<Option<Toast>> = const { RefCell::new(None) };
}

fn with_toast<R>(f: impl FnOnce(&mut Toast) -> R) -> Option<R> {
    TOAST.with(|u| u.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn colorref(c: Rgb) -> COLORREF {
    COLORREF(c.0 as u32 | (c.1 as u32) << 8 | (c.2 as u32) << 16)
}

struct Pal {
    bg: Rgb,
    border: Rgb,
    text: Rgb,
    muted: Rgb,
    btn: Rgb,
    btn_hot: Rgb,
}

fn palette(dark: bool) -> Pal {
    if settings::is_oled() {
        Pal { bg: (4, 6, 10), border: (32, 38, 56), text: (232, 238, 250), muted: (128, 140, 166), btn: (22, 28, 44), btn_hot: (44, 70, 130) }
    } else if dark {
        Pal { bg: (14, 22, 40), border: (40, 58, 92), text: (226, 236, 252), muted: (140, 156, 186), btn: (28, 44, 80), btn_hot: (46, 76, 140) }
    } else {
        Pal { bg: (244, 249, 255), border: (200, 214, 238), text: (30, 40, 66), muted: (100, 118, 150), btn: (222, 234, 250), btn_hot: (190, 212, 245) }
    }
}

fn size(k: f32) -> (i32, i32) {
    ((420.0 * k).round() as i32, (76.0 * k).round() as i32)
}

/// Botón "Deshacer": (x, y, ancho, alto).
fn button(k: f32, w: i32, h: i32) -> (i32, i32, i32, i32) {
    let (bw, bh) = ((98.0 * k) as i32, (34.0 * k) as i32);
    (w - bw - (16.0 * k) as i32, (h - bh) / 2, bw, bh)
}

fn has_undo(t: &Toast) -> bool {
    !t.spec.files.is_empty() && settings::get().undo
}

pub fn show(spec: Spec) {
    unsafe {
        close();
        let Ok(module) = GetModuleHandleW(None) else { return };
        let hinst: HINSTANCE = module.into();
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("DropFileToast"),
            ..Default::default()
        });
        let k = (GetDpiForSystem() as f32 / 96.0).max(1.0);
        let (w, h) = size(k);
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let mon = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let work = mi.rcWork;
        let x = work.left + (work.right - work.left - w) / 2;
        let y = work.bottom - h - (28.0 * k) as i32;
        let slide = (18.0 * k) as i32;
        let Ok(hwnd) = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("DropFileToast"), w!("DropFile"), WS_POPUP, x, y + slide, w, h, None, None, hinst, None) else {
            return;
        };
        let face = w!("Segoe UI");
        let mk = |sz: f32, wt: i32| CreateFontW(-((sz * k) as i32), 0, 0, 0, wt, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, CLEARTYPE_QUALITY.0 as u32, 0, face);
        let fonts = vec![mk(15.5, 700), mk(12.5, 400), mk(13.5, 600)];
        let ms = if spec.kind == 0 { 6000 } else { 9000 };
        TOAST.with(|t| *t.borrow_mut() = Some(Toast { hwnd, k, fonts, spec, hover: false, t0: Instant::now(), x, y, dark: settings::is_dark() }));
        let round: i32 = 2;
        let _ = DwmSetWindowAttribute(hwnd, windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(33), &round as *const i32 as *const std::ffi::c_void, 4);
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(hwnd, 1, 16, None);
        SetTimer(hwnd, 2, ms, None);
    }
}

fn close() {
    if let Some(h) = with_toast(|t| t.hwnd) {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

/// Mueve a la Papelera lo que se acaba de crear (no borra nada para siempre).
fn undo() {
    let files = with_toast(|t| std::mem::take(&mut t.spec.files)).unwrap_or_default();
    let mut from: Vec<u16> = vec![];
    for f in files.iter().filter(|f| f.exists()) {
        from.extend(f.as_os_str().to_string_lossy().encode_utf16());
        from.push(0);
    }
    from.push(0);
    let code = unsafe {
        let mut op = SHFILEOPSTRUCTW { wFunc: 3 /* FO_DELETE */, pFrom: PCWSTR(from.as_ptr()), fFlags: 0x40 | 0x10 | 0x4 | 0x400 /* papelera, sin preguntar, sin ventanas */, ..Default::default() };
        SHFileOperationW(&mut op)
    };
    let hwnd = with_toast(|t| {
        if code == 0 {
            t.spec = Spec { title: tr("Deshecho").to_string(), sub: tr("Movido a la Papelera").to_string(), kind: 0, files: vec![] };
        } else {
            t.spec = Spec { title: tr("No se pudo completar").to_string(), sub: format!("{code:#x}"), kind: 1, files: vec![] };
        }
        t.hwnd
    });
    if let Some(h) = hwnd {
        unsafe {
            SetTimer(h, 2, 2500, None);
            let _ = InvalidateRect(h, None, false);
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
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_TIMER => {
            if w.0 == 1 {
                let st = with_toast(|t| (t.t0.elapsed().as_secs_f32() / 0.22, t.x, t.y, t.k));
                if let Some((u, x, y, k)) = st {
                    let e = 1.0 - (1.0 - u.min(1.0)).powi(3);
                    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), (255.0 * e) as u8, LWA_ALPHA);
                    let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y + ((1.0 - e) * 18.0 * k) as i32, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
                    if u >= 1.0 {
                        let _ = KillTimer(hwnd, 1);
                    }
                }
            } else {
                close();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = ((l.0 & 0xFFFF) as i16 as i32, (l.0 >> 16) as i16 as i32);
            let changed = with_toast(|t| {
                let (w, h) = size(t.k);
                let (bx, by, bw, bh) = button(t.k, w, h);
                let hv = has_undo(t) && x >= bx && x < bx + bw && y >= by && y < by + bh;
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
            let on_btn = with_toast(|t| t.hover && has_undo(t)).unwrap_or(false);
            if on_btn {
                undo();
            } else {
                close();
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            TOAST.with(|t| {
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
    let snap = with_toast(|t| (t.k, t.fonts.clone(), t.dark, t.spec.title.clone(), t.spec.sub.clone(), t.spec.kind, has_undo(t), t.hover));
    if let Some((k, fonts, dark, title, sub, kind, undo, hover)) = snap {
        let mem = CreateCompatibleDC(hdc);
        if let Ok((bmp, px)) = dib(mem, w, h) {
            let old = SelectObject(mem, bmp);
            let pixels = std::slice::from_raw_parts_mut(px, (w * h) as usize);
            let mut buf = Buf { px: pixels, w, h };
            render(&mut buf, mem, &palette(dark), k, &fonts, &title, &sub, kind, undo, hover);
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
    DrawTextW(dc, &mut wide, &mut r, flags | DT_NOPREFIX | DT_SINGLELINE | DT_END_ELLIPSIS);
    SelectObject(dc, old);
}

#[allow(clippy::too_many_arguments)]
unsafe fn render(buf: &mut Buf, dc: HDC, p: &Pal, k: f32, fonts: &[HFONT], title: &str, sub: &str, kind: u8, undo: bool, hover: bool) {
    let px = |v: f32| (v * k).round() as i32;
    let (w, h) = (buf.w, buf.h);
    buf.clear(p.bg);

    // círculo de estado
    let (cx, cy) = (px(34.0) as f32, h as f32 / 2.0);
    let col = match kind {
        0 => (52, 199, 120),
        1 => (235, 87, 87),
        _ => (240, 170, 50),
    };
    buf.circle(cx, cy, 17.0 * k, col, 1.0);
    let white = (255, 255, 255);
    match kind {
        0 => {
            buf.line(cx - 6.5 * k, cy + 0.5 * k, cx - 2.0 * k, cy + 5.0 * k, 2.6 * k, white, 1.0);
            buf.line(cx - 2.0 * k, cy + 5.0 * k, cx + 6.5 * k, cy - 5.0 * k, 2.6 * k, white, 1.0);
        }
        1 => {
            buf.line(cx - 5.5 * k, cy - 5.5 * k, cx + 5.5 * k, cy + 5.5 * k, 2.6 * k, white, 1.0);
            buf.line(cx + 5.5 * k, cy - 5.5 * k, cx - 5.5 * k, cy + 5.5 * k, 2.6 * k, white, 1.0);
        }
        _ => {
            buf.line(cx, cy - 7.0 * k, cx, cy + 2.0 * k, 2.8 * k, white, 1.0);
            buf.circle(cx, cy + 6.5 * k, 1.8 * k, white, 1.0);
        }
    }

    // textos
    let right = if undo { button(k, w, h).0 - px(10.0) } else { w - px(16.0) };
    text(dc, fonts, 0, title, RECT { left: px(62.0), top: px(13.0), right, bottom: px(37.0) }, p.text, DT_LEFT | DT_VCENTER);
    text(dc, fonts, 1, sub, RECT { left: px(62.0), top: px(39.0), right, bottom: px(61.0) }, p.muted, DT_LEFT | DT_VCENTER);

    // botón Deshacer
    if undo {
        let (bx, by, bw, bh) = button(k, w, h);
        buf.rrect(bx as f32, by as f32, bw as f32, bh as f32, 14.0 * k, if hover { p.btn_hot } else { p.btn }, 1.0);
        buf.rrect_border(bx as f32 + 0.5, by as f32 + 0.5, bw as f32 - 1.0, bh as f32 - 1.0, 14.0 * k, 1.0, p.border, 1.0);
        text(dc, fonts, 2, &tr("Deshacer"), RECT { left: bx, top: by, right: bx + bw, bottom: by + bh }, p.text, DT_CENTER | DT_VCENTER);
    }

    buf.rrect_border(0.5, 0.5, w as f32 - 1.0, h as f32 - 1.0, 9.0 * k, 1.0, p.border, 1.0);
}
