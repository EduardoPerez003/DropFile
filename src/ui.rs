//! Ventana de Ajustes: barra lateral + páginas, dibujada a mano (sin controles de Windows) para gastar poca RAM.

use std::cell::RefCell;

use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::actions::{self, Mode, CATS};
use crate::raster::*;
use crate::settings::{self, tr, tr_dyn, Settings};

const PAGES: [&str; 8] = ["General", "Apariencia", "Atajos", "Rueda", "Licencia", "Más apps", "Cómo usar", "Acerca de"];

/// Mis otras apps (nombre, repositorio). Para añadir una, una línea más.
const APPS: [(&str, &str); 1] = [("Shaker.IA", "Shaker.IA")];
const SHAKER_PNG: &[u8] = include_bytes!("../assets/shaker.png");

thread_local! {
    static SHAKER: std::cell::RefCell<Option<(u32, image::RgbaImage)>> = const { std::cell::RefCell::new(None) };
}

/// Logo de Shaker.IA con `w` px de ancho (se redimensiona una vez por tamaño).
fn shaker_logo(w: u32) -> image::RgbaImage {
    SHAKER.with(|c| {
        let mut c = c.borrow_mut();
        if c.as_ref().map(|x| x.0) != Some(w) {
            let img = image::load_from_memory(SHAKER_PNG).map(|i| i.to_rgba8()).unwrap_or_else(|_| image::RgbaImage::new(1, 1));
            let h = (img.height() * w / img.width().max(1)).max(1);
            *c = Some((w, image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle)));
        }
        c.as_ref().unwrap().1.clone()
    })
}
const MODES: [Mode; 3] = Mode::ALL;

#[derive(Clone, Copy, PartialEq)]
enum B {
    ExplorerOnly,
    Steady,
    Autostart,
    Notify,
    Reveal,
    UndoBtn,
    Christmas,
    Accent,
}

#[derive(Clone, Copy, PartialEq)]
enum P {
    Lang,
    Theme,
    Size,
    WheelKey,
    StartMode,
}

#[derive(Clone, Copy, PartialEq)]
enum Cmd {
    Page(usize),
    Bool(B),
    Pick(P, u8),
    Preview,
    Cat(usize),
    WMode(usize),
    WheelArea,
    Topic(usize),
    Save,
    UndoEdit,
    Reset,
    Activate,
    Unlicense,
    CopyCode,
    Buy,
    Open(usize),
    App(usize),
    AddApp,
    DelApp(usize),
}

struct Pal {
    bg: Rgb,
    side: Rgb,
    card: Rgb,
    border: Rgb,
    text: Rgb,
    muted: Rgb,
    accent: Rgb,
    on_accent: Rgb,
    sel: Rgb,
}

fn palette(dark: bool, st: &Settings) -> Pal {
    let accent = if st.accent { settings::system_accent() } else if dark { (79, 140, 255) } else { (52, 110, 230) };
    let lum = 0.299 * accent.0 as f32 + 0.587 * accent.1 as f32 + 0.114 * accent.2 as f32;
    let on_accent = if lum > 150.0 { (20, 20, 26) } else { (255, 255, 255) };
    if st.theme == 3 {
        Pal { bg: (0, 0, 0), side: (5, 6, 10), card: (10, 12, 18), border: (32, 38, 56), text: (232, 238, 250), muted: (128, 140, 166), accent, on_accent, sel: (22, 28, 44) }
    } else if dark {
        Pal { bg: (11, 17, 32), side: (14, 22, 40), card: (20, 30, 52), border: (40, 58, 92), text: (226, 236, 252), muted: (140, 156, 186), accent, on_accent, sel: (34, 54, 92) }
    } else {
        Pal { bg: (236, 243, 252), side: (226, 236, 250), card: (250, 253, 255), border: (200, 214, 238), text: (30, 40, 66), muted: (100, 118, 150), accent, on_accent, sel: (214, 228, 248) }
    }
}

pub struct Ui {
    hwnd: HWND,
    page: usize,
    scroll: i32,
    hits: Vec<(RECT, Cmd)>,
    hover: Option<usize>,
    mouse: (i32, i32),
    fonts: Vec<HFONT>,
    k: f32,
    cat: usize,
    tut: usize,
    wmode: usize,
    edit: Vec<(&'static str, bool)>,
    dirty: bool,
    /// (porción de origen, x, y, ya se movió)
    drag: Option<(usize, i32, i32, bool)>,
    drag_target: Option<usize>,
    autostart: bool,
    content_h: i32,
    wheel_geo: (f32, f32, f32, f32), // cx, cy, r_in, r_out del dibujo de la rueda de ajustes
    /// Campo de texto de la clave de licencia y dónde está ahora mismo
    key_edit: HWND,
    key_rect: Option<RECT>,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
}

fn with_ui<R>(f: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    UI.with(|u| u.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn load_edit(ui: &mut Ui) {
    ui.edit = actions::arranged(ui.cat, MODES[ui.wmode], &settings::get().layout).into_iter().map(|(a, h)| (a.label, h)).collect();
    ui.dirty = false;
    ui.drag = None;
    ui.drag_target = None;
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

fn inside(r: &RECT, p: (i32, i32)) -> bool {
    p.0 >= r.left && p.0 < r.right && p.1 >= r.top && p.1 < r.bottom
}

fn colorref(c: Rgb) -> COLORREF {
    COLORREF(c.0 as u32 | (c.1 as u32) << 8 | (c.2 as u32) << 16)
}

// ------------------------------------------------------------------ abrir / cerrar

pub fn open() {
    unsafe {
        let existing = with_ui(|u| u.hwnd);
        if let Some(h) = existing {
            let _ = ShowWindow(h, SW_RESTORE);
            let _ = SetForegroundWindow(h);
            return;
        }
        let Ok(module) = GetModuleHandleW(None) else { return };
        let hinst: HINSTANCE = module.into();
        let icon = LoadIconW(hinst, PCWSTR(1usize as *const u16)).unwrap_or_default();
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: hinst,
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("DropFileSettings"),
            ..Default::default()
        });
        let k = (GetDpiForSystem() as f32 / 96.0).max(1.0);
        let title = HSTRING::from(format!("DropFile · {}", tr("Ajustes")));
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("DropFileSettings"),
            &title,
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (980.0 * k) as i32,
            (720.0 * k) as i32,
            None,
            None,
            hinst,
            None,
        ) else {
            return;
        };
        let face = w!("Segoe UI");
        let mk = |h: i32, wt: i32| {
            CreateFontW(-((h as f32 * k) as i32), 0, 0, 0, wt, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, CLEARTYPE_QUALITY.0 as u32, 0, face)
        };
        let fonts = vec![mk(15, 600), mk(13, 400), mk(26, 600), mk(14, 600), mk(15, 500), mk(11, 600)];
        let face_font = fonts[1];
        let mut ui = Ui {
            hwnd,
            page: 0,
            scroll: 0,
            hits: vec![],
            hover: None,
            mouse: (0, 0),
            fonts,
            k,
            cat: 0,
            tut: 0,
            wmode: 0,
            edit: vec![],
            dirty: false,
            drag: None,
            drag_target: None,
            autostart: crate::autostart_enabled(),
            content_h: 0,
            wheel_geo: (0.0, 0.0, 0.0, 0.0),
            key_edit: key_edit(hwnd, hinst, face_font),
            key_rect: None,
        };
        load_edit(&mut ui);
        UI.with(|u| *u.borrow_mut() = Some(ui));
        apply_title_bar(hwnd);
        SetTimer(hwnd, 1, 40, None);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

const LINKS: [&str; 2] = ["https://github.com/EduardoPerez003", "https://es.linkedin.com/in/eduardo-perez-carrillo-727487395"];

/// Campo de texto de Windows para pegar la clave; empieza oculto.
unsafe fn key_edit(parent: HWND, hinst: HINSTANCE, font: HFONT) -> HWND {
    let e = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), w!(""), WS_CHILD | WS_TABSTOP | WINDOW_STYLE(0x80), 0, 0, 10, 10, parent, None, hinst, None).unwrap_or_default();
    SendMessageW(e, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    e
}

fn edit_text(e: HWND) -> String {
    let mut buf = [0u16; 2048];
    let n = unsafe { GetWindowTextW(e, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Coloca (o esconde) el campo de la clave sobre el recuadro que dibujó la página.
fn place_key_edit(u: &mut Ui, r: Option<RECT>) {
    if u.key_rect.map(|a| (a.left, a.top, a.right, a.bottom)) == r.map(|a| (a.left, a.top, a.right, a.bottom)) {
        return;
    }
    u.key_rect = r;
    unsafe {
        match r {
            Some(r) => {
                let eh = (20.0 * u.k) as i32;
                let pad = (12.0 * u.k) as i32;
                let _ = MoveWindow(u.key_edit, r.left + pad, r.top + (r.bottom - r.top - eh) / 2, r.right - r.left - 2 * pad, eh, true);
                let _ = ShowWindow(u.key_edit, SW_SHOWNA);
            }
            None => {
                let _ = ShowWindow(u.key_edit, SW_HIDE);
            }
        }
    }
}

fn apply_title_bar(hwnd: HWND) {
    unsafe {
        let dark: i32 = settings::is_dark() as i32;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const i32 as *const std::ffi::c_void, 4);
    }
}

/// Abre los ajustes directamente en una página.
pub fn open_page(page: usize) {
    open();
    with_ui(|u| {
        u.page = page.min(PAGES.len() - 1);
        u.scroll = 0;
        if u.page == 3 {
            load_edit(u);
        }
    });
    refresh();
}

/// Vuelve a pintar (tras cambiar un ajuste desde fuera de la ventana).
pub fn refresh() {
    if let Some(h) = with_ui(|u| u.hwnd) {
        apply_title_bar(h);
        unsafe {
            let _ = InvalidateRect(h, None, false);
        }
    }
}

// ------------------------------------------------------------------ mensajes

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_TIMER => {
            // anima el GIF del tutorial solo si se está viendo
            if let Some(t) = with_ui(|u| (u.page == 6 && !IsIconic(hwnd).as_bool()).then_some(u.tut)).flatten() {
                if crate::tutorial::tick(t) {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            // el campo de la clave con los colores de la tarjeta
            let p = palette(settings::is_dark(), &settings::get());
            let hdc = HDC(w.0 as _);
            SetTextColor(hdc, colorref(p.text));
            SetBkColor(hdc, colorref(p.card));
            SetDCBrushColor(hdc, colorref(p.card));
            LRESULT(GetStockObject(DC_BRUSH).0 as isize)
        }
        WM_SIZE => {
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let mmi = &mut *(l.0 as *mut MINMAXINFO);
            let k = with_ui(|u| u.k).unwrap_or(1.0);
            mmi.ptMinTrackSize = POINT { x: (760.0 * k) as i32, y: (520.0 * k) as i32 };
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
            let redraw = with_ui(|u| {
                u.mouse = (x, y);
                let hv = u.hits.iter().position(|(r, _)| inside(r, (x, y)));
                let mut redraw = hv != u.hover;
                u.hover = hv;
                if let Some((from, sx, sy, moved)) = u.drag {
                    let moved = moved || (x - sx).abs() > 6 || (y - sy).abs() > 6;
                    u.drag = Some((from, sx, sy, moved));
                    let t = wheel_index(u, (x, y));
                    if t != u.drag_target || moved {
                        u.drag_target = t;
                        redraw = true;
                    }
                }
                redraw
            })
            .unwrap_or(false);
            if redraw {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
            let cmd = with_ui(|u| u.hits.iter().find(|(r, _)| inside(r, (x, y))).map(|(_, c)| *c)).flatten();
            match cmd {
                Some(Cmd::WheelArea) => {
                    with_ui(|u| {
                        if let Some(i) = wheel_index(u, (x, y)) {
                            u.drag = Some((i, x, y, false));
                            u.drag_target = Some(i);
                        }
                    });
                    SetCapture(hwnd);
                }
                Some(c) => click(c),
                None => {}
            }
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            with_ui(|u| {
                if let Some((from, _, _, moved)) = u.drag.take() {
                    if moved {
                        if let Some(to) = u.drag_target {
                            if to != from && from < u.edit.len() && to < u.edit.len() {
                                let item = u.edit.remove(from);
                                u.edit.insert(to, item);
                                u.dirty = true;
                            }
                        }
                    } else if from < u.edit.len() {
                        // un clic sin arrastrar oculta o recupera la porción (siempre queda al menos una visible)
                        let visible = u.edit.iter().filter(|e| !e.1).count();
                        if u.edit[from].1 || visible > 1 {
                            u.edit[from].1 = !u.edit[from].1;
                            u.dirty = true;
                        }
                    }
                    u.drag_target = None;
                }
            });
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((w.0 >> 16) as i16) as i32;
            let _ = with_ui(|u| {
                let mut rc = RECT::default();
                let _ = GetClientRect(u.hwnd, &mut rc);
                let max = (u.content_h - rc.bottom + (24.0 * u.k) as i32).max(0);
                u.scroll = (u.scroll - delta / 2).clamp(0, max);
            });
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, 1);
            crate::tutorial::stop();
            UI.with(|u| {
                if let Some(ui) = u.borrow_mut().take() {
                    for f in ui.fonts {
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

fn wheel_index(u: &Ui, p: (i32, i32)) -> Option<usize> {
    let (cx, cy, ri, ro) = u.wheel_geo;
    slice_at(u.edit.len(), p.0 as f32 - cx, p.1 as f32 - cy, ri, ro)
}

/// Diálogo de Windows para elegir el programa a añadir a la barra.
fn pick_app(owner: HWND) -> Option<String> {
    use windows::Win32::UI::Controls::Dialogs::*;
    let es = settings::is_es();
    let filter: Vec<u16> = format!("{}\0*.exe;*.lnk;*.bat;*.cmd\0*.*\0*.*\0\0", if es { "Programas" } else { "Programs" }).encode_utf16().collect();
    let mut buf = vec![0u16; 1024];
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut ofn) }.as_bool() {
        let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]))
    } else {
        None
    }
}

fn click(c: Cmd) {
    let mut preview = false;
    let mut apply = false;
    if c == Cmd::AddApp {
        if let Some(owner) = with_ui(|u| u.hwnd) {
            if let Some(p) = pick_app(owner) {
                let name = std::path::Path::new(&p).file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                settings::update(|s| {
                    if s.apps.len() < settings::MAX_APPS {
                        s.apps.push((name, p));
                    }
                });
                crate::apply_settings();
            }
        }
        return;
    }
    with_ui(|u| match c {
        Cmd::AddApp => {}
        Cmd::DelApp(i) => {
            settings::update(|s| {
                if i < s.apps.len() {
                    s.apps.remove(i);
                }
            });
            apply = true;
        }
        Cmd::Topic(i) => u.tut = i,
        Cmd::Page(i) => {
            u.page = i;
            u.scroll = 0;
            if i == 3 {
                load_edit(u);
            }
        }
        Cmd::Bool(b) => {
            if b == B::Autostart {
                crate::set_autostart(!u.autostart);
                u.autostart = crate::autostart_enabled();
            } else {
                settings::update(|s| match b {
                    B::ExplorerOnly => s.explorer_only = !s.explorer_only,
                    B::Steady => s.steady = !s.steady,
                    B::Notify => s.notify = !s.notify,
                    B::Reveal => s.reveal = !s.reveal,
                    B::UndoBtn => s.undo = !s.undo,
                    B::Christmas => s.christmas = !s.christmas,
                    B::Accent => s.accent = !s.accent,
                    B::Autostart => {}
                });
                apply = true;
            }
        }
        Cmd::Pick(p, v) => {
            settings::update(|s| match p {
                P::Lang => s.lang = v,
                P::Theme => s.theme = v,
                P::Size => s.size = v,
                P::WheelKey => s.wheel_key = v,
                P::StartMode => s.start_mode = v,
            });
            apply = true;
            if p == P::Size {
                preview = true;
            }
        }
        Cmd::Preview => preview = true,
        Cmd::Cat(i) => {
            u.cat = i;
            load_edit(u);
        }
        Cmd::WMode(i) => {
            u.wmode = i;
            load_edit(u);
        }
        Cmd::WheelArea => {}
        Cmd::Save => {
            if u.dirty {
                let key = actions::layout_key(u.cat, MODES[u.wmode]);
                let value: Vec<String> = u.edit.iter().map(|(l, h)| if *h { format!("!{l}") } else { l.to_string() }).collect();
                settings::update(|s| {
                    s.layout.insert(key, value);
                });
                u.dirty = false;
                apply = true;
            }
        }
        Cmd::Activate => {
            let typed = edit_text(u.key_edit);
            crate::license::activate(&typed);
            if crate::license::is_active() {
                unsafe {
                    let _ = SetWindowTextW(u.key_edit, w!(""));
                }
            }
        }
        Cmd::Open(i) => crate::license::open_url(LINKS[i.min(1)]),
        Cmd::App(i) => crate::license::open_url(&format!("https://github.com/EduardoPerez003/{}", APPS[i.min(APPS.len() - 1)].1)),
        Cmd::Unlicense => crate::license::remove(),
        Cmd::CopyCode => crate::license::copy_code(),
        Cmd::Buy => crate::license::buy(),
        Cmd::UndoEdit => load_edit(u),
        Cmd::Reset => {
            let key = actions::layout_key(u.cat, MODES[u.wmode]);
            settings::update(|s| {
                s.layout.remove(&key);
            });
            load_edit(u);
            apply = true;
        }
    });
    if apply {
        crate::apply_settings();
    }
    if preview {
        crate::preview_wheel();
    }
}

// ------------------------------------------------------------------ dibujo

struct Snap {
    page: usize,
    scroll: i32,
    mouse: (i32, i32),
    k: f32,
    cat: usize,
    tut: usize,
    wmode: usize,
    edit: Vec<(&'static str, bool)>,
    dirty: bool,
    drag: Option<(usize, i32, i32, bool)>,
    drag_target: Option<usize>,
    autostart: bool,
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right.max(1), rc.bottom.max(1));

    let snap = with_ui(|u| Snap {
        page: u.page,
        scroll: u.scroll,
        mouse: u.mouse,
        k: u.k,
        cat: u.cat,
        tut: u.tut,
        wmode: u.wmode,
        edit: u.edit.clone(),
        dirty: u.dirty,
        drag: u.drag,
        drag_target: u.drag_target,
        autostart: u.autostart,
    });
    let fonts = with_ui(|u| u.fonts.clone());
    if let (Some(snap), Some(fonts)) = (snap, fonts) {
        let mem = CreateCompatibleDC(hdc);
        if let Ok((bmp, px)) = dib(mem, w, h) {
            let old = SelectObject(mem, bmp);
            let st = settings::get();
            let dark = settings::is_dark();
            let pixels = std::slice::from_raw_parts_mut(px, (w * h) as usize);
            let mut ctx = Ctx { buf: Buf { px: pixels, w, h }, dc: mem, p: palette(dark, &st), k: snap.k, fonts: &fonts, hits: vec![], mouse: snap.mouse, dark, key_rect: None };
            let (content_h, geo) = render(&mut ctx, &snap, &st);
            let hits = std::mem::take(&mut ctx.hits);
            let key_rect = ctx.key_rect;
            let _ = BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
            with_ui(|u| {
                u.hits = hits;
                u.content_h = content_h;
                u.wheel_geo = geo;
                u.hover = u.hits.iter().position(|(r, _)| inside(r, u.mouse));
                place_key_edit(u, key_rect);
            });
            SelectObject(mem, old);
            let _ = DeleteObject(bmp);
        }
        let _ = DeleteDC(mem);
    }
    let _ = EndPaint(hwnd, &ps);
}

struct Ctx<'a> {
    buf: Buf<'a>,
    dc: HDC,
    p: Pal,
    k: f32,
    fonts: &'a [HFONT],
    hits: Vec<(RECT, Cmd)>,
    mouse: (i32, i32),
    dark: bool,
    /// Dónde va el campo de la clave en esta página (None = oculto)
    key_rect: Option<RECT>,
}

const ALIGN_L: DRAW_TEXT_FORMAT = DRAW_TEXT_FORMAT(DT_LEFT.0 | DT_NOPREFIX.0);

impl<'a> Ctx<'a> {
    fn px(&self, v: f32) -> i32 {
        (v * self.k).round() as i32
    }

    fn text(&self, s: &str, r: RECT, font: usize, color: Rgb, flags: DRAW_TEXT_FORMAT) {
        if s.is_empty() {
            return;
        }
        unsafe {
            let old = SelectObject(self.dc, self.fonts[font]);
            SetBkMode(self.dc, TRANSPARENT);
            SetTextColor(self.dc, colorref(color));
            let mut wide: Vec<u16> = s.encode_utf16().collect();
            let mut r = r;
            DrawTextW(self.dc, &mut wide, &mut r, flags | DT_NOPREFIX);
            SelectObject(self.dc, old);
        }
    }

    /// (ancho, alto) del texto; con `max_w` > 0 se parte en líneas.
    fn measure(&self, s: &str, font: usize, max_w: i32) -> (i32, i32) {
        if s.is_empty() {
            return (0, 0);
        }
        unsafe {
            let old = SelectObject(self.dc, self.fonts[font]);
            let mut wide: Vec<u16> = s.encode_utf16().collect();
            let mut r = RECT { left: 0, top: 0, right: if max_w > 0 { max_w } else { 10000 }, bottom: 0 };
            let flags = if max_w > 0 { DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX } else { DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX };
            DrawTextW(self.dc, &mut wide, &mut r, flags);
            SelectObject(self.dc, old);
            (r.right - r.left, r.bottom - r.top)
        }
    }

    fn hot(&self, r: &RECT) -> bool {
        inside(r, self.mouse)
    }

    fn add_hit(&mut self, r: RECT, c: Cmd) {
        self.hits.push((r, c));
    }

    fn card(&mut self, r: RECT) {
        let (x, y, w, h) = (r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32);
        let rad = self.px(14.0) as f32;
        self.buf.rrect(x, y, w, h, rad, self.p.card, 1.0);
        self.buf.rrect_border(x, y, w, h, rad, 1.0, self.p.border, 1.0);
    }

    /// Tarjeta con título y descripción; devuelve su rectángulo. `ctrl_w` = ancho reservado para el control de la derecha.
    fn row(&mut self, x: i32, y: i32, w: i32, title: &str, desc: &str, ctrl_w: i32, extra_h: i32) -> RECT {
        let pad = self.px(18.0);
        let text_w = (w - pad * 2 - ctrl_w - self.px(16.0)).max(self.px(120.0));
        let (_, dh) = if desc.is_empty() { (0, 0) } else { self.measure(desc, 1, text_w) };
        let h = (self.px(16.0) + self.px(22.0) + dh + self.px(16.0) + extra_h).max(self.px(62.0));
        let r = rect(x, y, w, h);
        self.card(r);
        self.text(title, rect(x + pad, y + self.px(14.0), text_w, self.px(22.0)), 0, self.p.text, ALIGN_L);
        if !desc.is_empty() {
            self.text(desc, rect(x + pad, y + self.px(37.0), text_w, dh + 2), 1, self.p.muted, DT_LEFT | DT_WORDBREAK);
        }
        r
    }

    fn toggle(&mut self, row: &RECT, on: bool, cmd: Cmd) {
        let (tw, th) = (self.px(44.0), self.px(24.0));
        let x = row.right - self.px(18.0) - tw;
        let y = (row.top + row.bottom) / 2 - th / 2;
        let r = rect(x, y, tw, th);
        let accent = self.p.accent;
        if on {
            self.buf.rrect(x as f32, y as f32, tw as f32, th as f32, th as f32 / 2.0, accent, 1.0);
        } else {
            self.buf.rrect_border(x as f32, y as f32, tw as f32, th as f32, th as f32 / 2.0, 1.5, self.p.muted, 1.0);
        }
        let kr = th as f32 / 2.0 - self.px(4.0) as f32;
        let kx = if on { x as f32 + tw as f32 - th as f32 / 2.0 } else { x as f32 + th as f32 / 2.0 };
        let knob = if on { self.p.on_accent } else { self.p.muted };
        self.buf.circle(kx, y as f32 + th as f32 / 2.0, kr, knob, 1.0);
        let label = if on { tr("Sí") } else { tr("No") };
        self.text(label, rect(x - self.px(60.0), y, self.px(52.0), th), 3, self.p.muted, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
        self.add_hit(rect(x - self.px(60.0), y - self.px(6.0), tw + self.px(60.0), th + self.px(12.0)), cmd);
        let _ = r;
    }

    fn seg_width(&self, labels: &[String]) -> i32 {
        labels.iter().map(|l| self.measure(l, 3, 0).0 + self.px(30.0)).sum::<i32>() + self.px(8.0)
    }

    /// Selector segmentado alineado a la derecha (o centrado en `center_x` si se indica).
    fn seg(&mut self, x: i32, y: i32, labels: &[String], selected: usize, cmds: &[Cmd]) {
        let h = self.px(34.0);
        let total = self.seg_width(labels);
        self.buf.rrect(x as f32, y as f32, total as f32, h as f32, self.px(14.0) as f32, self.p.bg, if self.dark { 0.55 } else { 0.5 });
        self.buf.rrect_border(x as f32, y as f32, total as f32, h as f32, self.px(14.0) as f32, 1.0, self.p.border, 1.0);
        let mut cx = x + self.px(4.0);
        for (i, label) in labels.iter().enumerate() {
            let wi = self.measure(label, 3, 0).0 + self.px(30.0);
            let r = rect(cx, y + self.px(4.0), wi, h - self.px(8.0));
            if i == selected {
                self.buf.rrect(r.left as f32, r.top as f32, wi as f32, (h - self.px(14.0)) as f32, self.px(6.0) as f32, self.p.accent, 1.0);
            } else if self.hot(&r) {
                self.buf.rrect(r.left as f32, r.top as f32, wi as f32, (h - self.px(14.0)) as f32, self.px(6.0) as f32, self.p.sel, 1.0);
            }
            let color = if i == selected { self.p.on_accent } else { self.p.text };
            self.text(label, r, 3, color, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            self.add_hit(r, cmds[i]);
            cx += wi;
        }
    }

    fn row_seg(&mut self, row: &RECT, labels: &[String], selected: usize, cmds: &[Cmd]) {
        let total = self.seg_width(labels);
        let x = row.right - self.px(18.0) - total;
        let y = (row.top + row.bottom) / 2 - self.px(17.0);
        self.seg(x, y, labels, selected, cmds);
    }

    fn button(&mut self, x: i32, y: i32, label: &str, primary: bool, enabled: bool, cmd: Cmd) -> i32 {
        let w = self.measure(label, 3, 0).0 + self.px(40.0);
        let h = self.px(38.0);
        let r = rect(x, y, w, h);
        let hot = enabled && self.hot(&r);
        let (fill, fg) = if primary {
            (if enabled { self.p.accent } else { mix(self.p.accent, self.p.bg, 0.6) }, if enabled { self.p.on_accent } else { mix(self.p.on_accent, self.p.bg, 0.4) })
        } else {
            (if hot { self.p.sel } else { self.p.card }, if enabled { self.p.text } else { self.p.muted })
        };
        self.buf.rrect(x as f32, y as f32, w as f32, h as f32, self.px(14.0) as f32, fill, 1.0);
        if !primary {
            self.buf.rrect_border(x as f32, y as f32, w as f32, h as f32, self.px(14.0) as f32, 1.0, self.p.border, 1.0);
        }
        self.text(label, r, 3, fg, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        if enabled {
            self.add_hit(r, cmd);
        }
        w
    }
}

/// Icono pequeño (unos 18 px) de cada apartado de la barra lateral, centrado en (cx, cy).
fn nav_icon(c: &mut Ctx, page: usize, cx: f32, cy: f32, col: Rgb) {
    let k = c.k;
    let b = &mut c.buf;
    let ring = |b: &mut Buf, x: f32, y: f32, r: f32, w: f32| b.rrect_border(x - r, y - r, 2.0 * r, 2.0 * r, r, w, col, 1.0);
    match page {
        0 => {
            // engranaje
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                b.circle(cx + 7.2 * k * a.cos(), cy + 7.2 * k * a.sin(), 1.7 * k, col, 1.0);
            }
            ring(b, cx, cy, 5.2 * k, 2.0 * k);
        }
        1 => {
            // paleta: aro con tres puntos
            ring(b, cx, cy, 8.0 * k, 1.8 * k);
            for (dx, dy) in [(-3.0, -2.5), (3.0, -2.5), (0.0, 3.2)] {
                b.circle(cx + dx * k, cy + dy * k, 1.6 * k, col, 1.0);
            }
        }
        2 => {
            // teclado
            b.rrect_border(cx - 9.0 * k, cy - 6.0 * k, 18.0 * k, 12.0 * k, 2.5 * k, 1.8 * k, col, 1.0);
            for i in 0..3 {
                b.rrect(cx - 5.5 * k + i as f32 * 4.0 * k, cy - 2.8 * k, 2.4 * k, 2.2 * k, 0.6 * k, col, 1.0);
            }
            b.rrect(cx - 4.5 * k, cy + 1.2 * k, 9.0 * k, 2.0 * k, 0.8 * k, col, 1.0);
        }
        3 => {
            // rueda: aro con radios
            ring(b, cx, cy, 8.2 * k, 1.8 * k);
            for i in 0..3 {
                let a = i as f32 * std::f32::consts::PI / 3.0 + 0.5;
                b.line(cx - 8.0 * k * a.cos(), cy - 8.0 * k * a.sin(), cx + 8.0 * k * a.cos(), cy + 8.0 * k * a.sin(), 1.4 * k, col, 1.0);
            }
        }
        4 => {
            // llave
            ring(b, cx - 4.5 * k, cy, 4.2 * k, 1.9 * k);
            b.line(cx - 0.5 * k, cy, cx + 8.5 * k, cy, 1.9 * k, col, 1.0);
            b.line(cx + 5.0 * k, cy, cx + 5.0 * k, cy + 3.8 * k, 1.8 * k, col, 1.0);
            b.line(cx + 8.0 * k, cy, cx + 8.0 * k, cy + 3.0 * k, 1.8 * k, col, 1.0);
        }
        5 => {
            // cuadrícula de apps
            for (dx, dy) in [(-5.0, -5.0), (1.2, -5.0), (-5.0, 1.2), (1.2, 1.2)] {
                b.rrect(cx + dx * k - 0.8 * k, cy + dy * k - 0.8 * k, 5.6 * k, 5.6 * k, 1.4 * k, col, 1.0);
            }
        }
        6 => {
            // reproducir: aro con triángulo
            ring(b, cx, cy, 8.2 * k, 1.8 * k);
            for i in 0..6 {
                let t = i as f32 / 5.0;
                let (x, h) = (cx - 2.4 * k + t * 5.6 * k, 4.4 * k * (1.0 - t));
                b.line(x, cy - h, x, cy + h, 1.6 * k, col, 1.0);
            }
        }
        _ => {
            // información
            ring(b, cx, cy, 8.2 * k, 1.8 * k);
            b.circle(cx, cy - 3.6 * k, 1.3 * k, col, 1.0);
            b.line(cx, cy - 0.8 * k, cx, cy + 4.2 * k, 1.9 * k, col, 1.0);
        }
    }
}

/// Botón con el icono de una red social (0 = GitHub, 1 = LinkedIn).
fn social(c: &mut Ctx, x: i32, y: i32, w: i32, which: usize, label: &str) {
    let r = rect(x, y, w, c.px(44.0));
    let hot = c.hot(&r);
    c.buf.rrect(x as f32, y as f32, w as f32, c.px(44.0) as f32, c.px(14.0) as f32, if hot { c.p.sel } else { c.p.card }, 1.0);
    c.buf.rrect_border(x as f32, y as f32, w as f32, c.px(44.0) as f32, c.px(14.0) as f32, 1.0, c.p.border, 1.0);
    let size = c.px(22.0) as u32;
    let (ix, iy) = (x + c.px(22.0), y + (c.px(44.0) - size as i32) / 2);
    for (n, a) in crate::icons::cached(which, size).iter().enumerate() {
        if *a > 0 {
            c.buf.blend(ix + (n as u32 % size) as i32, iy + (n as u32 / size) as i32, c.p.text, *a as f32 / 255.0);
        }
    }
    c.text(label, rect(ix + size as i32 + c.px(12.0), y, w, c.px(44.0)), 3, c.p.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
    c.add_hit(r, Cmd::Open(which));
}

fn toggle_row(c: &mut Ctx, x: i32, y: &mut i32, w: i32, title: &str, desc: &str, on: bool, b: B) {
    let r = c.row(x, *y, w, tr_dyn(title).as_str(), tr_dyn(desc).as_str(), c.px(120.0), 0);
    c.toggle(&r, on, Cmd::Bool(b));
    *y += r.bottom - r.top + c.px(8.0);
}

fn render(c: &mut Ctx, s: &Snap, st: &Settings) -> (i32, (f32, f32, f32, f32)) {
    c.buf.clear(c.p.bg);
    let (w, h) = (c.buf.w, c.buf.h);
    let side = c.px(214.0);
    let x0 = side + c.px(30.0);
    let cw = (w - x0 - c.px(30.0)).max(c.px(320.0));
    let mut y = c.px(24.0) - s.scroll;
    let mut geo = (0.0, 0.0, 0.0, 0.0);

    // título de la página
    c.text(&tr_dyn(PAGES[s.page]), rect(x0, y, cw, c.px(40.0)), 2, c.p.text, ALIGN_L);
    y += c.px(52.0);

    match s.page {
        0 => {
            toggle_row(c, x0, &mut y, cw, "Funcionar solo en el Explorador", "La rueda se abre solo con archivos que arrastres desde el Explorador o el escritorio. Actívalo si al arrastrar con Shift en otras apps (Photoshop, Illustrator, Figma) se abre sin querer.", st.explorer_only, B::ExplorerOnly);
            toggle_row(c, x0, &mut y, cw, "Clics firmes", "Un pequeño temblor al hacer clic nunca se convierte en arrastre, así no se copian ni mueven archivos por error en ninguna app. Desactivado deja Windows como estaba.", st.steady, B::Steady);
            toggle_row(c, x0, &mut y, cw, "Iniciar con Windows", "DropFile arranca en silencio en la bandeja, listo cuando arrastres un archivo.", s.autostart, B::Autostart);
            toggle_row(c, x0, &mut y, cw, "Mostrar avisos al terminar", "Muestra la tarjeta con el resultado unos segundos al terminar una tarea. Los problemas siempre se muestran.", st.notify, B::Notify);
            toggle_row(c, x0, &mut y, cw, "Mostrar archivos nuevos en el Explorador", "Abre la carpeta y selecciona el resultado tras cada conversión.", st.reveal, B::Reveal);
            toggle_row(c, x0, &mut y, cw, "Botón Deshacer", "Cada conversión terminada ofrece Deshacer unos segundos: mueve lo que se acaba de crear a la Papelera.", st.undo, B::UndoBtn);
        }
        1 => {
            // idioma
            let labels: Vec<String> = ["Windows", "Español", "English", "Français"].iter().map(|s| s.to_string()).collect();
            let r = c.row(x0, y, cw, &tr("Idioma"), &tr("Windows: el mismo idioma que Windows. DropFile habla español e inglés."), c.seg_width(&labels) + c.px(10.0), 0);
            c.row_seg(&r, &labels, st.lang as usize, &[Cmd::Pick(P::Lang, 0), Cmd::Pick(P::Lang, 1), Cmd::Pick(P::Lang, 2), Cmd::Pick(P::Lang, 3)]);
            y += r.bottom - r.top + c.px(8.0);

            // tema
            let card_h = c.px(200.0);
            let r = rect(x0, y, cw, card_h);
            c.card(r);
            c.text(&tr("Tema"), rect(x0 + c.px(18.0), y + c.px(14.0), cw, c.px(22.0)), 0, c.p.text, ALIGN_L);
            c.text(&tr("Los cambios se aplican al instante a todo DropFile."), rect(x0 + c.px(18.0), y + c.px(37.0), cw, c.px(20.0)), 1, c.p.muted, ALIGN_L);
            for i in 0..4u8 {
                let (tw, th) = (c.px(118.0), c.px(88.0));
                let tx = x0 + c.px(18.0) + i as i32 * (tw + c.px(12.0));
                let ty = y + c.px(68.0);
                let (light, darkc) = ((244, 244, 248), (27, 27, 33));
                let rad = c.px(8.0) as f32;
                match i {
                    0 => {
                        c.buf.rrect(tx as f32, ty as f32, tw as f32, th as f32, rad, light, 1.0);
                        // mitad oscura a la derecha
                        for yy in ty..ty + th {
                            for xx in (tx + tw / 2)..(tx + tw - 2) {
                                c.buf.blend(xx, yy, darkc, 1.0);
                            }
                        }
                        c.buf.circle((tx + tw / 2) as f32, (ty + th / 2) as f32, c.px(15.0) as f32, (255, 255, 255), 1.0);
                    }
                    1 => {
                        c.buf.rrect(tx as f32, ty as f32, tw as f32, th as f32, rad, light, 1.0);
                        c.buf.circle((tx + tw / 2) as f32, (ty + th / 2) as f32, c.px(16.0) as f32, (255, 255, 255), 1.0);
                        c.buf.circle((tx + tw / 2) as f32, (ty + th / 2) as f32, c.px(16.0) as f32, (30, 30, 36), 0.12);
                    }
                    3 => {
                        c.buf.rrect(tx as f32, ty as f32, tw as f32, th as f32, rad, (0, 0, 0), 1.0);
                        c.buf.circle((tx + tw / 2) as f32, (ty + th / 2) as f32, c.px(16.0) as f32, (26, 30, 44), 1.0);
                    }
                    _ => {
                        c.buf.rrect(tx as f32, ty as f32, tw as f32, th as f32, rad, darkc, 1.0);
                        c.buf.circle((tx + tw / 2) as f32, (ty + th / 2) as f32, c.px(16.0) as f32, (52, 52, 62), 1.0);
                    }
                }
                let sel = st.theme == i;
                let rr = rect(tx, ty, tw, th);
                if sel {
                    c.buf.rrect_border(tx as f32 - 2.0, ty as f32 - 2.0, tw as f32 + 4.0, th as f32 + 4.0, rad + 2.0, 2.5, c.p.accent, 1.0);
                } else {
                    c.buf.rrect_border(tx as f32, ty as f32, tw as f32, th as f32, rad, 1.0, c.p.border, 1.0);
                }
                let name = [tr("Sistema"), tr("Claro"), tr("Oscuro"), tr("Superoscuro")][i as usize];
                c.text(name, rect(tx, ty + th + c.px(6.0), tw, c.px(22.0)), 3, c.p.text, DT_CENTER | DT_SINGLELINE);
                c.add_hit(rr, Cmd::Pick(P::Theme, i));
            }
            y += card_h + c.px(8.0);

            toggle_row(c, x0, &mut y, cw, "Aspecto navideño", "Nieve en la rueda y en las ventanas de DropFile.", st.christmas, B::Christmas);
            toggle_row(c, x0, &mut y, cw, "Usar el color de énfasis de Windows", "Resalta las opciones de la rueda con el color de tu sistema en lugar de blanco y negro.", st.accent, B::Accent);

            // tamaño
            let labels: Vec<String> = ["Pequeña", "Compacta", "Estándar", "Grande"].iter().map(|s| tr_dyn(s)).collect();
            let r = c.row(x0, y, cw, &tr("Tamaño de la rueda"), "", c.seg_width(&labels) + c.px(10.0), c.px(0.0));
            let link = tr("Ver la rueda");
            let (lw, lh) = c.measure(link, 3, 0);
            let lr = rect(x0 + c.px(18.0), r.top + c.px(36.0), lw, lh);
            c.text(link, lr, 3, c.p.accent, ALIGN_L);
            c.add_hit(lr, Cmd::Preview);
            c.row_seg(&r, &labels, st.size as usize, &[Cmd::Pick(P::Size, 0), Cmd::Pick(P::Size, 1), Cmd::Pick(P::Size, 2), Cmd::Pick(P::Size, 3)]);
            y += r.bottom - r.top + c.px(8.0);
        }
        2 => {
            let labels: Vec<String> = ["Shift", "Ctrl"].iter().map(|s| s.to_string()).collect();
            let r = c.row(x0, y, cw, &tr("Tecla de la rueda"), &tr("Toca la tecla mientras arrastras para abrir la rueda; tócala otra vez para cambiar de modo."), c.seg_width(&labels) + c.px(10.0), 0);
            c.row_seg(&r, &labels, st.wheel_key as usize, &[Cmd::Pick(P::WheelKey, 0), Cmd::Pick(P::WheelKey, 1)]);
            y += r.bottom - r.top + c.px(8.0);

            // barra de apps (clic mantenido + tecla, sin archivos)
            let pad = c.px(18.0);
            let desc = tr("Mantén el clic y toca Shift sin arrastrar ningún archivo para abrir una barra con la Terminal y tus apps (hasta 10).");
            let (_, dh) = c.measure(desc, 1, cw - pad * 2);
            let row_h = c.px(46.0);
            let list_h = if st.apps.is_empty() { c.px(28.0) } else { st.apps.len() as i32 * row_h };
            let card_h = c.px(37.0) + dh + c.px(14.0) + list_h + c.px(8.0) + c.px(38.0) + c.px(16.0);
            c.card(rect(x0, y, cw, card_h));
            c.text(&tr("Barra de apps"), rect(x0 + pad, y + c.px(14.0), cw - pad * 2, c.px(22.0)), 0, c.p.text, ALIGN_L);
            c.text(desc, rect(x0 + pad, y + c.px(37.0), cw - pad * 2, dh + 2), 1, c.p.muted, DT_LEFT | DT_WORDBREAK);
            let mut yy = y + c.px(37.0) + dh + c.px(14.0);
            let ell = DRAW_TEXT_FORMAT(DT_LEFT.0 | DT_NOPREFIX.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0);
            if st.apps.is_empty() {
                c.text(&tr("Todavía no has añadido apps."), rect(x0 + pad, yy, cw - pad * 2, c.px(24.0)), 1, c.p.muted, ALIGN_L);
            }
            let rm = tr("Quitar");
            let (rw, _) = c.measure(rm, 3, 0);
            for (i, (name, path)) in st.apps.iter().enumerate() {
                let tw = cw - pad * 2 - rw - c.px(16.0);
                c.text(name, rect(x0 + pad, yy, tw, c.px(22.0)), 3, c.p.text, ell);
                c.text(path, rect(x0 + pad, yy + c.px(22.0), tw, c.px(18.0)), 1, c.p.muted, ell);
                let rr = rect(x0 + cw - pad - rw, yy + c.px(10.0), rw, c.px(24.0));
                c.text(rm, rr, 3, c.p.accent, DT_RIGHT | DT_SINGLELINE | DT_VCENTER);
                c.add_hit(rr, Cmd::DelApp(i));
                yy += row_h;
            }
            if st.apps.is_empty() {
                yy += c.px(28.0);
            }
            c.button(x0 + pad, yy + c.px(8.0), &tr("Añadir app"), true, st.apps.len() < settings::MAX_APPS, Cmd::AddApp);
            y += card_h + c.px(8.0);
        }
        3 => {
            let intro = tr("Haz clic en una porción para ocultarla (otra vez para recuperarla). Arrastra una porción para moverla. Luego pulsa Guardar.");
            let (_, ih) = c.measure(intro, 1, cw);
            c.text(intro, rect(x0, y, cw, ih + 2), 1, c.p.muted, DT_LEFT | DT_WORDBREAK);
            y += ih + c.px(12.0);

            // empezar en
            let labels: Vec<String> = MODES.iter().map(|m| tr_dyn(m.name())).collect();
            let r = c.row(x0, y, cw, &tr("Empezar en"), &tr("Abre la rueda en Herramientas o Acciones en lugar de Convertir."), c.seg_width(&labels) + c.px(10.0), 0);
            c.row_seg(&r, &labels, st.start_mode as usize, &[Cmd::Pick(P::StartMode, 0), Cmd::Pick(P::StartMode, 1), Cmd::Pick(P::StartMode, 2)]);
            y += r.bottom - r.top + c.px(8.0);

            // tarjeta con pestañas y rueda
            let card_h = c.px(500.0);
            let card = rect(x0, y, cw, card_h);
            c.card(card);
            let cats: Vec<String> = CATS[..6].iter().map(|s| tr_dyn(s)).collect();
            let cat_cmds: Vec<Cmd> = (0..cats.len()).map(Cmd::Cat).collect();
            let tw = c.seg_width(&cats);
            c.seg(x0 + (cw - tw) / 2, y + c.px(14.0), &cats, s.cat, &cat_cmds);
            let modes: Vec<String> = MODES.iter().map(|m| tr_dyn(m.name())).collect();
            let mw = c.seg_width(&modes);
            c.seg(x0 + (cw - mw) / 2, y + c.px(58.0), &modes, s.wmode, &[Cmd::WMode(0), Cmd::WMode(1), Cmd::WMode(2)]);

            // rueda editable
            let (cx, cy) = ((x0 + cw / 2) as f32, (y + c.px(300.0)) as f32);
            let (ri, ro) = (c.px(58.0) as f32, c.px(168.0) as f32);
            geo = (cx, cy, ri, ro);
            let n = s.edit.len();
            c.buf.circle(cx, cy, ro + c.px(6.0) as f32, c.p.border, 0.55);
            c.buf.circle(cx, cy, ro + c.px(5.0) as f32, c.p.card, 1.0);
            let step = std::f32::consts::TAU / n.max(1) as f32;
            let slice_fill = if c.dark { (50, 50, 62) } else { (238, 238, 246) };
            for (i, (label, hidden)) in s.edit.iter().enumerate() {
                let center = i as f32 * step;
                let half = if n == 1 { std::f32::consts::PI } else { step / 2.0 };
                let is_src = s.drag.is_some_and(|d| d.3 && d.0 == i);
                let is_dst = s.drag.is_some_and(|d| d.3) && s.drag_target == Some(i) && !is_src;
                if *hidden {
                    c.buf.slice(cx, cy, ri, ro, center, half, c.p.muted, 0.9, true);
                } else {
                    c.buf.slice(cx, cy, ri, ro, center, half, slice_fill, 1.0, false);
                }
                if is_src {
                    c.buf.slice(cx, cy, ri, ro, center, half, c.p.accent, 0.25, false);
                }
                if is_dst {
                    c.buf.slice(cx, cy, ri, ro, center, half, c.p.accent, 0.55, false);
                }
                let rm = (ri + ro) / 2.0;
                let (lx, ly) = (cx + rm * center.sin(), cy - rm * center.cos());
                let r = rect(lx as i32 - c.px(60.0), ly as i32 - c.px(12.0), c.px(120.0), c.px(24.0));
                let color = if *hidden { c.p.muted } else { c.p.text };
                c.text(&tr_dyn(label), r, 3, color, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            }
            // centro
            c.buf.circle(cx, cy, ri - c.px(8.0) as f32, c.p.border, 1.0);
            c.buf.circle(cx, cy, ri - c.px(9.5) as f32, c.p.card, 1.0);
            let shown = s.edit.iter().filter(|e| !e.1).count();
            let big = format!("{} {} {}", shown, tr("de"), n);
            c.text(&big, rect(cx as i32 - c.px(46.0), cy as i32 - c.px(24.0), c.px(92.0), c.px(26.0)), 0, c.p.text, DT_CENTER | DT_SINGLELINE);
            c.text(tr("en la rueda"), rect(cx as i32 - c.px(46.0), cy as i32 + c.px(4.0), c.px(92.0), c.px(20.0)), 1, c.p.muted, DT_CENTER | DT_SINGLELINE);
            c.add_hit(rect((cx - ro) as i32, (cy - ro) as i32, (ro * 2.0) as i32, (ro * 2.0) as i32), Cmd::WheelArea);
            y += card_h + c.px(14.0);

            // botones
            let bx = x0;
            c.button(bx, y, &tr("Restablecer"), false, true, Cmd::Reset);
            let save_w = c.measure(&tr("Guardar"), 3, 0).0 + c.px(40.0);
            let undo_w = c.measure(&tr("Deshacer cambios"), 3, 0).0 + c.px(40.0);
            let right = x0 + cw;
            c.button(right - save_w, y, &tr("Guardar"), true, s.dirty, Cmd::Save);
            c.button(right - save_w - c.px(10.0) - undo_w, y, &tr("Deshacer cambios"), false, s.dirty, Cmd::UndoEdit);
            y += c.px(48.0);
        }
        4 => {
            use crate::license as lic;
            let pad = c.px(20.0);
            let (head, detail) = lic::status();
            c.text(&head, rect(x0, y, cw, c.px(24.0)), 0, c.p.accent, DT_LEFT | DT_SINGLELINE);
            y += c.px(26.0);
            let (_, dh) = c.measure(&detail, 1, cw);
            c.text(&detail, rect(x0, y, cw, dh + 2), 1, c.p.muted, DT_LEFT | DT_WORDBREAK);
            y += dh + c.px(22.0);

            // código de este equipo
            c.text(&tr("Código de este equipo"), rect(x0, y, cw, c.px(20.0)), 1, c.p.muted, DT_LEFT | DT_SINGLELINE);
            y += c.px(24.0);
            let bw = c.measure(&tr("Copiar código"), 3, 0).0 + c.px(40.0);
            let fw = cw - bw - c.px(12.0);
            let (fx, fh) = (x0, c.px(40.0));
            c.buf.rrect(fx as f32, y as f32, fw as f32, fh as f32, c.px(14.0) as f32, c.p.card, 1.0);
            c.buf.rrect_border(fx as f32, y as f32, fw as f32, fh as f32, c.px(14.0) as f32, 1.0, c.p.border, 1.0);
            c.text(&lic::machine_code(), rect(fx + c.px(14.0), y, fw - c.px(20.0), fh), 0, c.p.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            c.button(x0 + fw + c.px(12.0), y, &tr("Copiar código"), false, true, Cmd::CopyCode);
            y += fh + c.px(20.0);

            // clave de licencia
            c.text(&tr("Clave de licencia"), rect(x0, y, cw, c.px(20.0)), 1, c.p.muted, DT_LEFT | DT_SINGLELINE);
            y += c.px(24.0);
            c.buf.rrect(x0 as f32, y as f32, cw as f32, fh as f32, c.px(14.0) as f32, c.p.card, 1.0);
            c.buf.rrect_border(x0 as f32, y as f32, cw as f32, fh as f32, c.px(14.0) as f32, 1.0, c.p.border, 1.0);
            if lic::is_active() {
                c.text(&lic::key_preview(), rect(x0 + c.px(14.0), y, cw - c.px(28.0), fh), 0, c.p.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            } else {
                c.key_rect = Some(rect(x0, y, cw, fh));
            }
            y += fh + c.px(14.0);
            let w1 = c.button(x0, y, &tr("Activar"), true, true, Cmd::Activate);
            if lic::is_active() {
                c.button(x0 + w1 + c.px(10.0), y, &tr("Quitar licencia"), false, true, Cmd::Unlicense);
            }
            let msg = lic::message();
            if !msg.is_empty() {
                c.text(&msg, rect(x0, y + c.px(44.0), cw, c.px(22.0)), 1, c.p.text, DT_LEFT | DT_SINGLELINE);
                y += c.px(26.0);
            }
            y += c.px(58.0);

            // adquirir
            let br = rect(x0, y, cw, c.px(44.0));
            let hot = c.hot(&br);
            c.buf.rrect(br.left as f32, br.top as f32, cw as f32, c.px(44.0) as f32, c.px(14.0) as f32, c.p.accent, if hot { 0.85 } else { 1.0 });
            c.text(&tr("ADQUIRIR LICENCIA"), br, 3, c.p.on_accent, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            c.add_hit(br, Cmd::Buy);
            y += c.px(64.0);

            // instrucciones
            let steps = [
                tr("Cómo conseguir una licencia:").to_string(),
                lic::t("1. Copia el código de este equipo (arriba).", "1. Copy this computer's code (above)."),
                lic::t(&format!("2. Envíalo al creador: {}", lic::CONTACT), &format!("2. Send it to the author: {}", lic::CONTACT)),
                lic::t("3. Copia la clave que recibas y pulsa Activar.", "3. Copy the key you receive and press Activate."),
                String::new(),
                lic::t("La licencia solo funciona en el equipo para el que se emitió. Se comprueba en local; no hace falta internet.", "The license only works on the computer it was issued for. It is checked locally; no internet needed."),
            ];
            for (i, line) in steps.iter().enumerate() {
                if line.is_empty() {
                    y += c.px(10.0);
                    continue;
                }
                let (_, lh) = c.measure(line, 1, cw);
                c.text(line, rect(x0, y, cw, lh + 2), 1, if i == 0 { c.p.text } else { c.p.muted }, DT_LEFT | DT_WORDBREAK);
                y += lh + c.px(4.0);
            }
            let _ = pad;
        }
        5 => {
            let cols = 1; // una sola app: la tarjeta ocupa todo el ancho
            let gap = c.px(12.0);
            let (cwid, ch) = ((cw - gap * (cols as i32 - 1)) / cols as i32, c.px(74.0));
            for (i, (name, _repo)) in APPS.iter().enumerate() {
                let (col, row) = ((i % cols) as i32, (i / cols) as i32);
                let r = rect(x0 + col * (cwid + gap), y + row * (ch + gap), cwid, ch);
                c.card(r);
                // logo sobre una insignia oscura
                let (bx, by, bs) = (r.left + c.px(14.0), r.top + (ch - c.px(52.0)) / 2, c.px(52.0));
                c.buf.rrect(bx as f32, by as f32, bs as f32, bs as f32, c.px(12.0) as f32, (14, 20, 36), 1.0);
                let logo = shaker_logo((bs - c.px(10.0)) as u32);
                let (lx, ly) = (bx + (bs - logo.width() as i32) / 2, by + (bs - logo.height() as i32) / 2);
                for (x, y, p) in logo.enumerate_pixels() {
                    c.buf.blend(lx + x as i32, ly + y as i32, (p[0], p[1], p[2]), p[3] as f32 / 255.0);
                }
                c.text(name, rect(r.left + c.px(80.0), r.top + (ch - c.px(24.0)) / 2, cwid - c.px(190.0), c.px(24.0)), 0, c.p.text, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS);
                c.button(r.right - c.measure(&tr("Obtener"), 3, 0).0 - c.px(40.0) - c.px(14.0), r.top + (ch - c.px(38.0)) / 2, &tr("Obtener"), false, true, Cmd::App(i));
            }
            y += ((APPS.len() + cols - 1) / cols) as i32 * (ch + gap);
        }
        6 => {
            let topics = [tr("Empezar"), tr("Modos"), tr("Barra de apps"), tr("Formatos"), tr("Temas"), tr("Licencia")];
            let (mut bx, gap) = (x0, c.px(8.0));
            for (i, t) in topics.iter().enumerate() {
                let bw = c.measure(t, 3, 0).0 + c.px(40.0);
                if bx + bw > x0 + cw {
                    bx = x0;
                    y += c.px(46.0);
                }
                bx += c.button(bx, y, t, i == s.tut, true, Cmd::Topic(i)) + gap;
            }
            y += c.px(54.0);
            // el GIF, escalado al ancho con esquinas redondas
            let (fw, fh) = (cw, cw * 9 / 16);
            let r = rect(x0, y, fw, fh);
            c.card(r);
            crate::tutorial::with_frame(|gw, gh, src| {
                let rad = c.px(14.0) as f32;
                let (iw, ih) = (fw - 2, (fh - 2).min(((fw - 2) as f32 * gh as f32 / gw as f32) as i32));
                let (ox, oy) = (x0 + 1 + (fw - 2 - iw) / 2, y + 1 + (fh - 2 - ih) / 2);
                for py in 0..ih {
                    for px in 0..iw {
                        let (dx, dy) = ((px as f32).min((iw - 1 - px) as f32), (py as f32).min((ih - 1 - py) as f32));
                        if dx < rad && dy < rad && (rad - dx).hypot(rad - dy) > rad {
                            continue;
                        }
                        let (sx, sy) = ((px * gw as i32 / iw).min(gw as i32 - 1) as usize, (py * gh as i32 / ih).min(gh as i32 - 1) as usize);
                        let i = (sy * gw as usize + sx) * 4;
                        c.buf.blend(ox + px, oy + py, (src[i], src[i + 1], src[i + 2]), 1.0);
                    }
                }
            });
            y += fh + c.px(18.0);
            let descs = [
                "Arrastra uno o varios archivos y, sin soltar, toca Shift: se abre la rueda (puedes cambiarlo a Ctrl en Atajos). Suelta sobre la opción que quieras y el resultado aparece junto al original, que no se toca. Esc cancela.",
                "Toca Shift otra vez para cambiar entre Convertir, Herramientas y Acciones. Deja el cursor sobre una opción con ··· para ver más variantes.",
                "Mantén el clic sin ningún archivo y toca Shift: aparece la barra con Terminal y tus apps (hasta 10). Añádelas en Ajustes → Atajos y suelta sobre una para abrirla.",
                "Imágenes, vídeo, audio, documentos y archivos comprimidos: DropFile convierte entre los formatos más habituales, todo en tu equipo y sin subir nada.",
                "En Apariencia eliges el tema (claro, oscuro o Superoscuro) y el idioma. La rueda y la tarjeta de resultado se adaptan solas.",
                "Con una licencia Premium se quitan los límites y se activan todas las funciones. Introduce la clave en Licencia.",
            ];
            c.text(&topics[s.tut.min(5)], rect(x0, y, cw, c.px(26.0)), 0, c.p.text, ALIGN_L);
            y += c.px(30.0);
            let d = tr_dyn(descs[s.tut.min(5)]);
            let (_, dh) = c.measure(&d, 1, cw);
            c.text(&d, rect(x0, y, cw, dh + 2), 1, c.p.muted, DT_LEFT | DT_WORDBREAK);
            y += dh + c.px(10.0);
        }
        _ => {
            let r = rect(x0, y, cw, c.px(190.0));
            c.card(r);
            c.text("DropFile", rect(x0 + c.px(20.0), y + c.px(16.0), cw, c.px(34.0)), 2, c.p.text, ALIGN_L);
            let lines = [
                format!("{} {}", tr("Versión"), env!("CARGO_PKG_VERSION")),
                format!("{}: Eduardo Perez", tr("Autor")),
                tr("Arrastra archivos, toca Shift y suéltalos sobre la rueda para convertirlos al instante.").to_string(),
                tr("Todo funciona en tu equipo: sin subidas, sin cuenta, sin telemetría.").to_string(),
            ];
            let mut ly = y + c.px(62.0);
            for (i, line) in lines.iter().enumerate() {
                let (_, lh) = c.measure(line, 1, cw - c.px(40.0));
                c.text(line, rect(x0 + c.px(20.0), ly, cw - c.px(40.0), lh + 2), if i < 2 { 0 } else { 1 }, if i < 2 { c.p.text } else { c.p.muted }, DT_LEFT | DT_WORDBREAK);
                ly += lh + c.px(8.0);
            }
            y += c.px(200.0);
            let bw = c.px(150.0);
            social(c, x0 + cw - 2 * bw - c.px(10.0), y, bw, 0, "GitHub");
            social(c, x0 + cw - bw, y, bw, 1, "LinkedIn");
            y += c.px(60.0);
        }
    }

    // barra lateral (encima del contenido)
    let sr = rect(0, 0, side, h);
    c.buf.rrect(0.0, 0.0, side as f32, h as f32, 0.0, c.p.side, 1.0);
    c.text("DropFile", rect(c.px(22.0), c.px(22.0), side, c.px(30.0)), 2, c.p.text, ALIGN_L);
    let mut ny = c.px(78.0);
    for (i, name) in PAGES.iter().enumerate() {
        let r = rect(c.px(12.0), ny, side - c.px(24.0), c.px(40.0));
        if i == s.page {
            c.buf.rrect(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32, c.px(14.0) as f32, c.p.sel, 1.0);
            c.buf.rrect(r.left as f32 + c.px(4.0) as f32, r.top as f32 + c.px(10.0) as f32, c.px(3.0) as f32, (r.bottom - r.top - c.px(20.0)) as f32, 1.5, c.p.accent, 1.0);
        } else if c.hot(&r) {
            c.buf.rrect(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32, c.px(14.0) as f32, c.p.sel, 0.6);
        }
        nav_icon(c, i, (r.left + c.px(26.0)) as f32, (r.top + (r.bottom - r.top) / 2) as f32, if i == s.page { c.p.accent } else { c.p.muted });
        c.text(&tr_dyn(name), rect(r.left + c.px(50.0), r.top, r.right - r.left - c.px(50.0), r.bottom - r.top), 4, c.p.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
        c.add_hit(r, Cmd::Page(i));
        ny += c.px(46.0);
    }
    let _ = sr;
    // nieve por toda la ventana, también sobre la barra lateral
    if st.christmas {
        snow(c, side, w, h, s.page);
    }
    (y + s.scroll, geo)
}

/// Copos de nieve y un montón de nieve abajo, por toda la ventana (posiciones fijas por página).
fn snow(c: &mut Ctx, _side: i32, w: i32, h: i32, seed: usize) {
    let mut v: u32 = 12345 + seed as u32 * 977;
    let mut next = || {
        v = v.wrapping_mul(1664525).wrapping_add(1013904223);
        (v >> 8) as f32 / 16_777_216.0
    };
    let color: Rgb = if crate::settings::is_dark() { (236, 242, 255) } else { (140, 170, 210) };
    for i in 0..46 {
        let (x, y) = (next() * w as f32, next() * h as f32 * 0.94);
        let r = c.px(2.5 + next() * 5.5) as f32;
        let a = 0.35 + next() * 0.4;
        if i % 3 == 0 {
            c.buf.circle(x, y, r * 0.45, color, a); // copo pequeño: bolita
        } else {
            // copo de seis puntas: tres trazos que se cruzan
            for k in 0..3 {
                let t = k as f32 * std::f32::consts::PI / 3.0 + 0.3;
                let (dx, dy) = (r * t.cos(), r * t.sin());
                c.buf.line(x - dx, y - dy, x + dx, y + dy, (r * 0.2).max(1.0), color, a);
            }
        }
    }
    // montón de nieve en el borde inferior
    let mut x = 0.0;
    while x < w as f32 {
        let r = c.px(8.0 + next() * 9.0) as f32;
        c.buf.circle(x, h as f32 + r * 0.35, r, color, 0.55);
        x += r * 1.1;
    }
}
