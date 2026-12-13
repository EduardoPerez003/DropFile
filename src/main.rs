#![windows_subsystem = "windows"]
//! DropFile: arrastra archivos, toca Shift y suéltalos sobre una porción de la rueda.
//! Vive en la bandeja del sistema y usa muy poca memoria.

mod actions;
mod docxpdf;
mod dropt;
mod flyout;
mod fr;
mod icons;
mod license;
mod licensecore;
mod raster;
mod settings;
mod toast;
mod ui;
mod wheel;
mod wheelgfx;

use std::cell::RefCell;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering::Relaxed};

use actions::{arranged, cat_of, human, Action, Mode, Outcome};
use settings::{tr, tr_dyn};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::*;
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow};
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
const WM_SHOW: u32 = WM_APP + 2;
const WM_CYCLE: u32 = WM_APP + 3;
const WM_CANCEL: u32 = WM_APP + 4;
const WM_BTNUP: u32 = WM_APP + 5;
const WM_JOB: u32 = WM_APP + 6;

const TIMER_HIDE: usize = 1;
const TIMER_DWELL: usize = 2;
const TIMER_ANIM: usize = 3;
const TIMER_LIC: usize = 4;
const TIMER_DECIDE: usize = 5;
const TIMER_POLL: usize = 6;
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

// Estado que leen los hooks (deben ser rapidísimos, por eso son atómicos).
static LDOWN: AtomicBool = AtomicBool::new(false);
static MOVED: AtomicBool = AtomicBool::new(false);
static SHIFT_DOWN: AtomicBool = AtomicBool::new(false);
static VISIBLE: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(false);
static PX: AtomicI32 = AtomicI32::new(0);
static PY: AtomicI32 = AtomicI32::new(0);
static MAIN: AtomicIsize = AtomicIsize::new(0);
static EXPLORER_ONLY: AtomicBool = AtomicBool::new(false);
static WHEEL_CTRL: AtomicBool = AtomicBool::new(false);
static NOTIFY: AtomicBool = AtomicBool::new(true);
static REVEAL: AtomicBool = AtomicBool::new(false);

fn h2i(h: HWND) -> isize {
    h.0 as isize
}
fn i2h(i: isize) -> HWND {
    HWND(i as _)
}

#[derive(Clone)]
struct Slot {
    label: &'static str,
    action: &'static Action,
    arg: &'static str,
    has_sub: bool,
}

struct App {
    main: HWND,
    wheel: HWND,
    icon: HICON,
    mode: Mode,
    files: Vec<PathBuf>,
    slots: Vec<Slot>,
    /// Some(acción) = se está viendo su submenú.
    parent: Option<&'static Action>,
    hover: Option<usize>,
    in_center: bool,
    /// Barra de apps (Shift sin archivos) en vez de la rueda de archivos
    launcher: bool,
    /// Esperando a ver si llegan archivos (arrastre) o no (barra de apps)
    pending: bool,
    origin: (i32, i32),
    info: (String, String),
    theme: wheel::Theme,
    // animación
    hov: Vec<f32>,
    open_t0: std::time::Instant,
    mode_t0: std::time::Instant,
    last: std::time::Instant,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Acceso corto al estado. Nunca se mantiene el préstamo durante llamadas a Windows.
fn app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn leak(s: &str) -> &'static str {
    thread_local! { static C: RefCell<std::collections::HashMap<String, &'static str>> = RefCell::new(Default::default()); }
    C.with(|c| *c.borrow_mut().entry(s.to_string()).or_insert_with(|| Box::leak(s.to_string().into_boxed_str())))
}

/// Logo de una app (el que muestra el Explorador) como ARGB premultiplicado, para dibujarlo en la rueda.
fn app_icon(path: &str) -> Option<(u32, Vec<u32>)> {
    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    unsafe {
        let mut fi = SHFILEINFOW::default();
        let r = SHGetFileInfoW(&HSTRING::from(path), FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut fi), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_LARGEICON);
        if r == 0 || fi.hIcon.is_invalid() {
            return None;
        }
        let mut ii = ICONINFO::default();
        let out = (|| {
            GetIconInfo(fi.hIcon, &mut ii).ok()?;
            let mut bm = BITMAP::default();
            GetObjectW(ii.hbmColor, std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
            let (w, h) = (bm.bmWidth, bm.bmHeight);
            if w <= 0 || w != h {
                return None;
            }
            let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
            let mut px = vec![0u32; (w * h) as usize];
            let dc = GetDC(None);
            GetDIBits(dc, ii.hbmColor, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
            if !px.iter().any(|p| p >> 24 != 0) {
                // icono sin canal alfa: la máscara dice qué es transparente
                let mut mk = vec![0u32; (w * h) as usize];
                GetDIBits(dc, ii.hbmMask, 0, h as u32, Some(mk.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
                for (p, m) in px.iter_mut().zip(&mk) {
                    *p = if m & 0xFF == 0 { *p | 0xFF00_0000 } else { 0 };
                }
            }
            ReleaseDC(None, dc);
            for p in px.iter_mut() {
                let a = *p >> 24;
                let f = |sh: u32| ((((*p >> sh) & 255) * a + 127) / 255) << sh;
                *p = a << 24 | f(16) | f(8) | f(0);
            }
            Some((w as u32, px))
        })();
        if !ii.hbmColor.is_invalid() {
            let _ = DeleteObject(ii.hbmColor);
        }
        if !ii.hbmMask.is_invalid() {
            let _ = DeleteObject(ii.hbmMask);
        }
        let _ = DestroyIcon(fi.hIcon);
        out
    }
}

fn launcher_slots() -> Vec<Slot> {
    let mut v = vec![Slot { label: "Terminal", action: &actions::LAUNCH, arg: "", has_sub: false }];
    for (n, p) in settings::get().apps.iter().take(settings::MAX_APPS) {
        let key = format!("app:{p}");
        if !wheelgfx::has_color_icon(&key) {
            if let Some((sz, px)) = app_icon(p) {
                wheelgfx::set_color_icon(&key, sz, px);
            }
        }
        v.push(Slot { label: leak(n), action: &actions::LAUNCH, arg: leak(p), has_sub: false });
    }
    v
}

fn slots_top(mode: Mode, files: &[PathBuf]) -> Vec<Slot> {
    arranged(cat_of(files), mode, &settings::get().layout)
        .into_iter()
        .filter(|(_, hidden)| !hidden)
        .map(|(a, _)| Slot { label: a.label, action: a, arg: a.arg, has_sub: !a.sub.is_empty() })
        .collect()
}

fn make_theme() -> wheel::Theme {
    let st = settings::get();
    wheel::Theme {
        dark: settings::is_dark(),
        oled: settings::is_oled(),
        accent: if st.accent { Some(settings::system_accent()) } else { None },
        k: settings::SCALES[st.size.min(3) as usize],
        snow: st.christmas,
    }
}

fn slots_sub(a: &'static Action) -> Vec<Slot> {
    a.sub.iter().map(|(label, arg)| Slot { label, action: a, arg, has_sub: false }).collect()
}

fn next_mode(mode: Mode) -> Mode {
    let i = Mode::ALL.iter().position(|m| *m == mode).unwrap_or(0);
    Mode::ALL[(i + 1) % Mode::ALL.len()]
}

/// El modo pedido, o el siguiente que tenga opciones.
fn usable_mode(mut mode: Mode, files: &[PathBuf]) -> Mode {
    for _ in 0..Mode::ALL.len() {
        if !slots_top(mode, files).is_empty() {
            return mode;
        }
        mode = next_mode(mode);
    }
    mode
}

/// Vuelve a la vista principal del modo actual.
fn rebuild(a: &mut App) {
    a.parent = None;
    a.mode = usable_mode(a.mode, &a.files);
    a.slots = if a.launcher { launcher_slots() } else { slots_top(a.mode, &a.files) };
    a.hover = None;
    a.in_center = false;
    a.hov.clear();
    a.mode_t0 = std::time::Instant::now();
}

fn ellipsize(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let head: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

fn describe(files: &[PathBuf]) -> (String, String) {
    if files.is_empty() {
        return (tr("Suelta aquí").to_string(), "".to_string());
    }
    let total: u64 = files.iter().filter_map(|f| std::fs::metadata(f).ok()).filter(|m| m.is_file()).map(|m| m.len()).sum();
    let big = if files.iter().all(|f| f.is_dir()) { tr("Carpeta").to_string() } else { human(total) };
    let small = if files.len() == 1 {
        ellipsize(&files[0].file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), 15)
    } else {
        format!("{} {}", files.len(), tr("elementos"))
    };
    (big, small)
}

fn redraw() {
    let snap = app(|a| {
        let labels = a.slots.iter().map(|s| (tr_dyn(s.label), s.has_sub)).collect::<Vec<_>>();
        let mode_idx = Mode::ALL.iter().position(|m| *m == a.mode).unwrap_or(0);
        let hovered = a.hover.and_then(|i| a.slots.get(i).cloned());
        let mode_name = tr(a.mode.name()).to_string();
        let (caps, big, small) = if a.launcher {
            (tr("Barra de apps").to_string(), hovered.as_ref().map_or(tr("Apps").to_string(), |s| tr_dyn(s.label)), tr("Suelta para abrir").to_string())
        } else {
          match (&hovered, a.parent) {
            (Some(s), Some(p)) => (tr_dyn(p.label), tr_dyn(s.label), tr("Suelta para aplicar").to_string()),
            (Some(s), None) if s.has_sub => (mode_name, tr_dyn(s.label), tr("Espera para ver más").to_string()),
            (Some(s), None) => (
                mode_name,
                tr_dyn(s.label),
                if a.mode == Mode::Convert {
                    if settings::is_es() { format!("Convertir a {}", s.label) } else { format!("Convert to {}", s.label) }
                } else {
                    tr("Suelta para aplicar").to_string()
                },
            ),
            (None, Some(p)) => (mode_name, tr_dyn(p.label), tr("Centro: volver").to_string()),
            (None, None) => (mode_name, a.info.0.clone(), a.info.1.clone()),
          }
        };
        let locked = hovered.as_ref().is_some_and(|s| actions::is_premium(s.action)) && !license::premium();
        let spent = hovered.as_ref().is_some_and(|s| actions::is_limited(s.action)) && license::remaining() == 0;
        let small = if locked {
            tr("Función premium: requiere licencia").to_string()
        } else if spent {
            tr("Límite diario alcanzado").to_string()
        } else {
            small
        };
        // animación: resaltado suave, apertura con "pop" y giro al cambiar de modo
        let now = std::time::Instant::now();
        let dt = now.duration_since(a.last).as_secs_f32().min(0.05);
        a.last = now;
        if a.hov.len() != a.slots.len() {
            a.hov = vec![0.0; a.slots.len()];
        }
        let f = 1.0 - (-dt * 20.0).exp();
        let mut busy = false;
        for (i, h) in a.hov.iter_mut().enumerate() {
            let t = if a.hover == Some(i) { 1.0 } else { 0.0 };
            *h += (t - *h) * f;
            if (t - *h).abs() < 0.01 { *h = t } else { busy = true }
        }
        let open = (now.duration_since(a.open_t0).as_secs_f32() / 0.26).min(1.0);
        let e = (now.duration_since(a.mode_t0).as_secs_f32() / 0.30).min(1.0);
        busy |= open < 1.0 || e < 1.0;
        let fade = wheelgfx::ease_out_cubic(e);
        let launcher = a.launcher;
        let icons = a.slots.iter().map(|s| if launcher { if s.arg.is_empty() { "terminal" } else { let k = leak(&format!("app:{}", s.arg)); if wheelgfx::has_color_icon(k) { k } else { "app" } } } else { wheelgfx::icon_for(a.parent.map_or(s.label, |p| p.label)) }).collect();
        let view = wheel::View { labels, hover: a.hover, caps, big, small, mode_idx, theme: a.theme, icons, hov: a.hov.clone(), open, rot: (1.0 - fade) * 0.45, fade };
        (a.wheel, a.origin, view, busy, a.main)
    });
    if let Some((wnd, origin, view, busy, main)) = snap {
        unsafe {
            if busy {
                SetTimer(main, TIMER_ANIM, 16, None);
            } else {
                let _ = KillTimer(main, TIMER_ANIM);
            }
        }
        // siempre por encima de cualquier otra ventana, también de las que se abrieron después
        unsafe {
            let _ = SetWindowPos(wnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        wheel::present(wnd, origin, &view);
    }
}

pub(crate) fn trim_memory() {
    unsafe {
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

// ------------------------------------------------------------------ rueda

fn show_wheel() {
    let mut pt = POINT::default();
    unsafe {
        if GetCursorPos(&mut pt).is_err() {
            return;
        }
    }
    show_wheel_at(pt, true);
}

fn show_wheel_at(pt: POINT, pending: bool) {
    log("rueda: mostrar");
    unsafe {
        let theme = make_theme();
        let side = wheel::size(theme.k);
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let work = mi.rcWork;
        let x = (pt.x - side / 2).clamp(work.left, (work.right - side).max(work.left));
        let y = (pt.y - side / 2).clamp(work.top, (work.bottom - side).max(work.top));

        let start = Mode::ALL[settings::get().start_mode.min(2) as usize];
        let wnd = app(|a| {
            a.files.clear();
            a.launcher = false;
            a.pending = pending;
            a.theme = theme;
            a.mode = start;
            rebuild(a);
            a.info = describe(&a.files);
            a.origin = (x, y);
            // pendiente: invisible hasta saber si hay archivos (si llegan, on_enter la anima)
            a.open_t0 = std::time::Instant::now() + std::time::Duration::from_secs(if pending { 3 } else { 0 });
            (a.wheel, a.main)
        });
        if let Some((wnd, main)) = wnd {
            if pending {
                SetTimer(main, TIMER_DECIDE, 250, None);
            }
            VISIBLE.store(true, Relaxed);
            let _ = ShowWindow(wnd, SW_SHOWNOACTIVATE);
            log("rueda: ventana visible");
            redraw();
            log("rueda: dibujada");
        }
    }
}

/// Muestra la rueda en el centro de la pantalla unos segundos (botón "Ver la rueda" de los ajustes).
pub(crate) fn preview_wheel() {
    unsafe {
        let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        hide_wheel();
        show_wheel_at(POINT { x: w / 2, y: h / 2 }, false);
        if let Some(main) = app(|a| a.main) {
            SetTimer(main, TIMER_HIDE, 2600, None);
        }
    }
}

fn hide_wheel() {
    log("rueda: ocultar");
    VISIBLE.store(false, Relaxed);
    if let Some((wnd, main)) = app(|a| {
        a.launcher = false;
        a.pending = false;
        rebuild(a);
        (a.wheel, a.main)
    }) {
        unsafe {
            let _ = KillTimer(main, TIMER_DWELL);
            let _ = KillTimer(main, TIMER_ANIM);
            let _ = KillTimer(main, TIMER_DECIDE);
            let _ = KillTimer(main, TIMER_POLL);
            let _ = ShowWindow(wnd, SW_HIDE);
        }
    }
    trim_memory();
}

pub fn on_enter(files: Vec<PathBuf>) {
    log(&format!("arrastre entra: {} archivos", files.len()));
    if files.is_empty() {
        return;
    }
    let main = app(|a| {
        a.info = describe(&files);
        a.files = files;
        a.launcher = false;
        if a.pending {
            a.pending = false;
            a.open_t0 = std::time::Instant::now();
        }
        rebuild(a);
        a.main
    });
    if let Some(main) = main {
        unsafe {
            let _ = KillTimer(main, TIMER_DECIDE);
        }
    }
    redraw();
}

/// (porción, está en el centro)
fn hover_at(a: &App, x: i32, y: i32) -> (Option<usize>, bool) {
    let c = wheel::size(a.theme.k) as f32 / 2.0;
    let (dx, dy) = (x as f32 - (a.origin.0 as f32 + c), y as f32 - (a.origin.1 as f32 + c));
    (wheel::hit(a.slots.len(), dx, dy, a.theme.k), wheel::in_center(dx, dy, a.theme.k))
}

pub fn on_over(x: i32, y: i32) {
    let r = app(|a| {
        let (h, center) = hover_at(a, x, y);
        let changed = h != a.hover || center != a.in_center;
        a.hover = h;
        a.in_center = center;
        // Mantener sobre una opción con "···" abre su submenú; mantener en el centro dentro de uno, vuelve.
        let dwell = (a.parent.is_none() && h.is_some_and(|i| a.slots[i].has_sub)) || (a.parent.is_some() && center);
        (changed, dwell, a.main)
    });
    if let Some((changed, dwell, main)) = r {
        if changed {
            unsafe {
                if dwell {
                    SetTimer(main, TIMER_DWELL, 450, None);
                } else {
                    let _ = KillTimer(main, TIMER_DWELL);
                }
            }
            redraw();
        }
    }
}

pub fn on_leave() {
    let r = app(|a| {
        let changed = a.hover.take().is_some() || a.in_center;
        a.in_center = false;
        (changed, a.main)
    });
    if let Some((changed, main)) = r {
        unsafe {
            let _ = KillTimer(main, TIMER_DWELL);
        }
        if changed {
            redraw();
        }
    }
}

/// Se cumplió el tiempo de espera sobre una opción: entrar o salir del submenú.
fn dwell_elapsed() {
    let changed = app(|a| {
        if let Some(p) = a.parent {
            if a.in_center {
                let _ = p;
                a.parent = None;
                a.slots = slots_top(a.mode, &a.files);
                a.hover = None;
                a.hov.clear();
                a.mode_t0 = std::time::Instant::now();
                return true;
            }
        } else if let Some(i) = a.hover {
            if let Some(slot) = a.slots.get(i).cloned() {
                if slot.has_sub {
                    a.parent = Some(slot.action);
                    a.slots = slots_sub(slot.action);
                    a.hover = None;
                    a.hov.clear();
                    a.mode_t0 = std::time::Instant::now();
                    a.in_center = false;
                    return true;
                }
            }
        }
        false
    })
    .unwrap_or(false);
    if changed {
        redraw();
    }
}

pub fn on_drop(files: Vec<PathBuf>, x: i32, y: i32) {
    // Sin archivos no hay nada que procesar: es un arrastre de texto o enlace (p. ej. en el navegador) con la
    // barra de apps abierta. La app ya se abre al soltar el clic (WM_BTNUP); aquí se abriría una segunda vez.
    if files.is_empty() && app(|a| a.files.is_empty()).unwrap_or(true) {
        return;
    }
    let job = app(|a| {
        let slot = hover_at(a, x, y).0.and_then(|i| a.slots.get(i).cloned());
        let files = if files.is_empty() { a.files.clone() } else { files };
        slot.map(|s| (s, files, a.main))
    })
    .flatten();
    hide_wheel();
    let Some((slot, files, main)) = job else { return };
    if actions::is_premium(slot.action) && !license::premium() {
        let (t, b) = if settings::is_es() {
            ("Función premium", "Activa una licencia en Ajustes → Licencia para usarla.")
        } else {
            ("Premium feature", "Activate a license in Settings → License to use it.")
        };
        balloon(main, t, b);
        return;
    }
    if actions::is_limited(slot.action) && license::remaining() == 0 {
        let (t, b) = if settings::is_es() {
            ("Límite diario alcanzado", format!("Las ediciones gratuitas hacen {} conversiones al día. Activa una licencia en Ajustes → Licencia.", license::DAILY_LIMIT))
        } else {
            ("Daily limit reached", format!("The free edition does {} conversions a day. Activate a license in Settings → License.", license::DAILY_LIMIT))
        };
        balloon(main, t, &b);
        return;
    }
    if actions::is_limited(slot.action) && !license::premium() {
        license::consume();
    }
    let main = h2i(main);
    std::thread::spawn(move || {
        let size_in: u64 = files.iter().filter_map(|f| std::fs::metadata(f).ok()).map(|m| m.len()).sum();
        let in_dir = files.first().and_then(|f| f.parent()).map(|p| p.to_path_buf());
        let can_undo = slot.action.label != "Mover a"; // deshacer en "Mover a" mandaría el original a la Papelera
        let result = (slot.action.run)(&files, slot.arg);
        if let Ok(Outcome::Files(v)) = &result {
            if REVEAL.load(Relaxed) {
                if let Some(first) = v.first() {
                    let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", first.display())).spawn();
                }
            }
        }
        let lang = settings::lang_code();
        let spec = match result {
            Ok(Outcome::Files(v)) if !v.is_empty() => {
                let name = v[0].file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let title = if v.len() == 1 {
                    match lang { 0 => format!("{name} creado"), 1 => format!("{name} created"), _ => format!("{name} créé") }
                } else {
                    match lang { 0 => format!("{} elementos creados", v.len()), 1 => format!("{} items created", v.len()), _ => format!("{} éléments créés", v.len()) }
                };
                let size_out: u64 = v.iter().filter_map(|f| std::fs::metadata(f).ok()).map(|m| m.len()).sum();
                let same = v[0].parent().map(|p| p.to_path_buf()) == in_dir;
                let place = if same { tr("Mismo sitio").to_string() } else { v[0].parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default() };
                let sub = if size_in > 0 { format!("{place} · {} → {}", actions::human(size_in), actions::human(size_out)) } else { format!("{place} · {}", actions::human(size_out)) };
                toast::Spec { title, sub, kind: 0, files: if can_undo { v } else { vec![] } }
            }
            Ok(Outcome::Files(_)) => toast::Spec { title: tr("Listo").to_string(), sub: String::new(), kind: 0, files: vec![] },
            Ok(Outcome::Message(m)) => toast::Spec { title: tr("Listo").to_string(), sub: tr_dyn(&m), kind: 0, files: vec![] },
            Err(e) => toast::Spec { title: tr("No se pudo completar").to_string(), sub: tr_dyn(&e), kind: 1, files: vec![] },
        };
        let boxed = Box::into_raw(Box::new(spec));
        unsafe {
            let _ = PostMessageW(i2h(main), WM_JOB, WPARAM(0), LPARAM(boxed as isize));
        }
    });
}

fn foreground_is_explorer() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut buf);
        let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        matches!(class.as_str(), "CabinetWClass" | "ExploreWClass" | "Progman" | "WorkerW" | "#32770")
    }
}

/// La ventana en primer plano ocupa todo el monitor (juego, vídeo o presentación en pantalla completa).
/// El escritorio de Windows también lo hace, por eso se excluye.
fn foreground_is_fullscreen() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return false;
        }
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut buf);
        if matches!(String::from_utf16_lossy(&buf[..n.max(0) as usize]).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
            return false;
        }
        let mut r = RECT::default();
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetWindowRect(hwnd, &mut r).is_err() || !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            return false;
        }
        let m = mi.rcMonitor;
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

/// "Clics firmes": sube el umbral de arrastre de Windows para que un temblor no cuente como arrastre.
fn set_drag_threshold(steady: bool) {
    unsafe {
        let v: u32 = if steady { 24 } else { 4 };
        let _ = SystemParametersInfoW(SPI_SETDRAGWIDTH, v, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let _ = SystemParametersInfoW(SPI_SETDRAGHEIGHT, v, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
}

/// Aplica los ajustes guardados a todo lo que está en marcha.
pub(crate) fn apply_settings() {
    let st = settings::get();
    EXPLORER_ONLY.store(st.explorer_only, Relaxed);
    WHEEL_CTRL.store(st.wheel_key == 1, Relaxed);
    NOTIFY.store(st.notify, Relaxed);
    REVEAL.store(st.reveal, Relaxed);
    set_drag_threshold(st.steady);
    let theme = make_theme();
    app(|a| {
        a.theme = theme;
        if VISIBLE.load(Relaxed) {
            rebuild(a);
        }
    });
    if VISIBLE.load(Relaxed) {
        redraw();
    }
    ui::refresh();
}

// ------------------------------------------------------------------ bandeja

fn copy_wide<const N: usize>(dst: &mut [u16; N], s: &str) {
    for (i, ch) in s.encode_utf16().take(N - 1).enumerate() {
        dst[i] = ch;
    }
}

fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, ..Default::default() }
}

fn balloon(_hwnd: HWND, title: &str, text: &str) {
    toast::show(toast::Spec { title: title.to_string(), sub: text.to_string(), kind: 2, files: vec![] });
}

fn reg(args: &[&str]) -> bool {
    std::process::Command::new("reg")
        .args(args)
        .creation_flags(0x0800_0000) // sin ventana de consola
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub(crate) fn autostart_enabled() -> bool {
    reg(&["query", RUN_KEY, "/v", "DropFile"])
}

pub(crate) fn set_autostart(on: bool) {
    if on {
        if let Ok(exe) = std::env::current_exe() {
            let value = format!("\"{}\"", exe.display());
            reg(&["add", RUN_KEY, "/v", "DropFile", "/t", "REG_SZ", "/d", &value, "/f"]);
        }
    } else {
        reg(&["delete", RUN_KEY, "/v", "DropFile", "/f"]);
    }
}

/// Abre el menú de la bandeja (tarjeta propia).
fn open_flyout() {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    if let Some((icon, _)) = app(|a| (a.icon, ())) {
        flyout::show(icon, PAUSED.load(Relaxed), pt);
    }
}

/// Una opción del menú de la bandeja.
pub(crate) fn flyout_cmd(c: flyout::Cmd) {
    match c {
        flyout::Cmd::Pause => {
            let paused = !PAUSED.load(Relaxed);
            PAUSED.store(paused, Relaxed);
            if paused && VISIBLE.load(Relaxed) {
                hide_wheel();
            }
        }
        flyout::Cmd::Settings => ui::open(),
        flyout::Cmd::About => ui::open_page(6),
        flyout::Cmd::Help => unsafe {
            let key = if settings::get().wheel_key == 1 { "Ctrl" } else { "Shift" };
            let (title, body) = if settings::is_es() {
                (
                    "Cómo usar DropFile",
                    format!("1. Arrastra uno o varios archivos en el Explorador o el escritorio.\n2. Sin soltar, toca {key}: se abre la rueda.\n3. Suelta sobre la opción que quieras. El resultado aparece junto al original, que no se toca.\n\nToca {key} otra vez para cambiar entre Convertir, Herramientas y Acciones. Esc cancela. Mantén el cursor sobre una opción con ··· para ver más."),
                )
            } else {
                (
                    "How to use DropFile",
                    format!("1. Drag one or more files in File Explorer or on the desktop.\n2. Without letting go, tap {key}: the wheel opens.\n3. Let go on the option you want. The result appears next to the original, which is never changed.\n\nTap {key} again to switch between Convert, Tools and Actions. Esc cancels. Rest on an option with ··· to see more."),
                )
            };
            let (t, b) = (HSTRING::from(title), HSTRING::from(body));
            MessageBoxW(None, &b, &t, MB_OK | MB_ICONINFORMATION);
        },
        flyout::Cmd::Exit => unsafe {
            if let Some(main) = app(|a| a.main) {
                let _ = DestroyWindow(main);
            }
        },
    }
}

// ------------------------------------------------------------------ ventanas

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    guard(LRESULT(0), || main_proc_inner(hwnd, msg, w, l))
}

unsafe fn main_proc_inner(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            let ev = (l.0 as u32) & 0xFFFF;
            if ev == WM_RBUTTONUP || ev == WM_LBUTTONUP {
                open_flyout();
            }
            LRESULT(0)
        }
        WM_SHOW => {
            log("tecla: abrir rueda");
            if !VISIBLE.load(Relaxed) && !PAUSED.load(Relaxed) && !foreground_is_fullscreen() && (!EXPLORER_ONLY.load(Relaxed) || foreground_is_explorer()) {
                show_wheel();
            }
            LRESULT(0)
        }
        WM_CYCLE => {
            if VISIBLE.load(Relaxed) && !app(|a| a.launcher).unwrap_or(false) {
                app(|a| {
                    let mut m = next_mode(a.mode);
                    for _ in 0..Mode::ALL.len() {
                        if !slots_top(m, &a.files).is_empty() {
                            break;
                        }
                        m = next_mode(m);
                    }
                    a.mode = m;
                    rebuild(a);
                });
                redraw();
            }
            LRESULT(0)
        }
        WM_CANCEL => {
            if VISIBLE.load(Relaxed) {
                hide_wheel();
            }
            LRESULT(0)
        }
        WM_BTNUP => {
            if app(|a| a.launcher).unwrap_or(false) {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let slot = app(|a| hover_at(a, pt.x, pt.y).0.and_then(|i| a.slots.get(i).cloned())).flatten();
                hide_wheel();
                if let Some(slot) = slot {
                    std::thread::spawn(move || {
                        if let Err(e) = (slot.action.run)(&[], slot.arg) {
                            let spec = toast::Spec { title: tr("No se pudo completar").to_string(), sub: tr_dyn(&e), kind: 1, files: vec![] };
                            unsafe {
                                let _ = PostMessageW(i2h(MAIN.load(Relaxed)), WM_JOB, WPARAM(0), LPARAM(Box::into_raw(Box::new(spec)) as isize));
                            }
                        }
                    });
                }
                return LRESULT(0);
            }
            // Si se soltó fuera de la rueda, esconderla poco después.
            SetTimer(hwnd, TIMER_HIDE, 700, None);
            LRESULT(0)
        }
        WM_TIMER => {
            if w.0 == TIMER_DECIDE {
                let _ = KillTimer(hwnd, TIMER_DECIDE);
                let go = VISIBLE.load(Relaxed) && app(|a| a.pending).unwrap_or(false);
                if go && LDOWN.load(Relaxed) {
                    app(|a| {
                        a.pending = false;
                        a.launcher = true;
                        a.info = (tr("Apps").to_string(), String::new());
                        a.open_t0 = std::time::Instant::now();
                        rebuild(a);
                    });
                    SetTimer(hwnd, TIMER_POLL, 30, None);
                    redraw();
                } else if go {
                    hide_wheel();
                }
            } else if w.0 == TIMER_POLL {
                let mut pt = POINT::default();
                if VISIBLE.load(Relaxed) && GetCursorPos(&mut pt).is_ok() {
                    on_over(pt.x, pt.y);
                } else {
                    let _ = KillTimer(hwnd, TIMER_POLL);
                }
            } else if w.0 == TIMER_DWELL {
                let _ = KillTimer(hwnd, TIMER_DWELL);
                dwell_elapsed();
            } else if w.0 == TIMER_LIC {
                license::check_expiry();
            } else if w.0 == TIMER_ANIM {
                if VISIBLE.load(Relaxed) {
                    redraw();
                } else {
                    let _ = KillTimer(hwnd, TIMER_ANIM);
                }
            } else {
                let _ = KillTimer(hwnd, TIMER_HIDE);
                if VISIBLE.load(Relaxed) {
                    hide_wheel();
                }
            }
            LRESULT(0)
        }
        WM_JOB => {
            let spec = Box::from_raw(l.0 as *mut toast::Spec);
            if spec.kind != 0 || NOTIFY.load(Relaxed) {
                toast::show(*spec);
            }
            trim_memory();
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

unsafe extern "system" fn wheel_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    guard(LRESULT(0), || wheel_proc_inner(hwnd, msg, w, l))
}

unsafe fn wheel_proc_inner(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

// ------------------------------------------------------------------ hooks globales

fn post(msg: u32) {
    unsafe {
        let _ = PostMessageW(i2h(MAIN.load(Relaxed)), msg, WPARAM(0), LPARAM(0));
    }
}

unsafe extern "system" fn mouse_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    guard((), || mouse_hook_inner(code, w, l));
    CallNextHookEx(None, code, w, l)
}

unsafe fn mouse_hook_inner(code: i32, w: WPARAM, l: LPARAM) {
    if code >= 0 {
        let ms = &*(l.0 as *const MSLLHOOKSTRUCT);
        match w.0 as u32 {
            WM_LBUTTONDOWN => {
                LDOWN.store(true, Relaxed);
                MOVED.store(false, Relaxed);
                PX.store(ms.pt.x, Relaxed);
                PY.store(ms.pt.y, Relaxed);
            }
            WM_MOUSEMOVE => {
                if LDOWN.load(Relaxed) && !MOVED.load(Relaxed) {
                    let (dx, dy) = (ms.pt.x - PX.load(Relaxed), ms.pt.y - PY.load(Relaxed));
                    if dx.abs() > 8 || dy.abs() > 8 {
                        MOVED.store(true, Relaxed);
                    }
                }
            }
            WM_LBUTTONUP => {
                LDOWN.store(false, Relaxed);
                MOVED.store(false, Relaxed);
                if VISIBLE.load(Relaxed) {
                    post(WM_BTNUP);
                }
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn key_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    guard((), || key_hook_inner(code, w, l));
    CallNextHookEx(None, code, w, l)
}

unsafe fn key_hook_inner(code: i32, w: WPARAM, l: LPARAM) {
    if code >= 0 {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        let msg = w.0 as u32;
        let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        match k.vkCode {
            vk if (WHEEL_CTRL.load(Relaxed) && matches!(vk, 0x11 | 0xA2 | 0xA3)) || (!WHEEL_CTRL.load(Relaxed) && matches!(vk, 0x10 | 0xA0 | 0xA1)) => {
                if down {
                    if !SHIFT_DOWN.swap(true, Relaxed) && !PAUSED.load(Relaxed) {
                        if VISIBLE.load(Relaxed) {
                            post(WM_CYCLE);
                        } else if LDOWN.load(Relaxed) {
                            post(WM_SHOW);
                        }
                    }
                } else if up {
                    SHIFT_DOWN.store(false, Relaxed);
                }
            }
            0x1B if down && VISIBLE.load(Relaxed) => post(WM_CANCEL),
            _ => {}
        }
    }
}

// ------------------------------------------------------------------ arranque

/// Anota en %TEMP%\DropFile-log.txt lo que salga mal, para poder arreglarlo.
pub(crate) fn log(msg: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(std::env::temp_dir().join("DropFile-log.txt")) {
        let _ = writeln!(f, "{msg}");
    }
}

/// Un fallo interno se anota y se ignora; la app sigue viva.
pub(crate) fn guard<R>(default: R, f: impl FnOnce() -> R) -> R {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(default)
}

/// Si Windows mata el proceso (acceso a memoria inválido, etc.), anota el código antes de morir.
unsafe extern "system" fn crash_filter(info: *const windows::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS) -> i32 {
    if let Some(rec) = info.as_ref().and_then(|i| i.ExceptionRecord.as_ref()) {
        log(&format!("CIERRE: excepcion {:#x} en {:p}", rec.ExceptionCode.0, rec.ExceptionAddress));
    }
    0
}

fn main() {
    unsafe {
        windows::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter(Some(crash_filter));
    }
    log("--- inicio");
    std::panic::set_hook(Box::new(|i| log(&format!("fallo interno: {i}"))));
    unsafe {
        if let Err(e) = run() {
            log(&format!("no se pudo iniciar: {e}"));
        }
    }
}

unsafe fn run() -> Result<()> {
    let _mutex = CreateMutexW(None, true, w!("Local\\DropFileSingleInstance"))?;
    if GetLastError() == ERROR_ALREADY_EXISTS {
        return Ok(());
    }
    let _ = SetProcessDPIAware();
    OleInitialize(None)?;
    license::init();

    let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
    let cursor = LoadCursorW(None, IDC_ARROW)?;
    RegisterClassExW(&WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(main_proc),
        hInstance: hinst,
        lpszClassName: w!("DropFileMain"),
        ..Default::default()
    });
    RegisterClassExW(&WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wheel_proc),
        hInstance: hinst,
        hCursor: cursor,
        lpszClassName: w!("DropFileWheel"),
        ..Default::default()
    });

    let main_wnd = CreateWindowExW(WINDOW_EX_STYLE(0), w!("DropFileMain"), w!("DropFile"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, hinst, None)?;
    let wheel_wnd = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        w!("DropFileWheel"),
        w!("DropFileWheel"),
        WS_POPUP,
        0,
        0,
        400,
        400,
        None,
        None,
        hinst,
        None,
    )?;
    MAIN.store(h2i(main_wnd), Relaxed);
    license::check_expiry();
    SetTimer(main_wnd, TIMER_LIC, 30_000, None);

    // Icono incrustado en el .exe (assets/dropfile.ico); si faltara, uno dibujado en código.
    let icon = LoadIconW(hinst, PCWSTR(1usize as *const u16)).unwrap_or_else(|_| wheel::make_icon());
    let mut nid = tray_data(main_wnd);
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = icon;
    copy_wide(&mut nid.szTip, if settings::is_es() { "DropFile: arrastra archivos y toca Shift" } else { "DropFile: drag files and tap Shift" });
    let _ = Shell_NotifyIconW(NIM_ADD, &nid);

    let mode = Mode::Convert;
    APP.with(|a| {
        *a.borrow_mut() = Some(App { main: main_wnd, wheel: wheel_wnd, icon, mode, files: vec![], slots: slots_top(mode, &[]), parent: None, hover: None, in_center: false, launcher: false, pending: false, origin: (0, 0), info: (String::new(), String::new()), theme: make_theme(), hov: vec![], open_t0: std::time::Instant::now(), mode_t0: std::time::Instant::now(), last: std::time::Instant::now() })
    });

    let target: IDropTarget = dropt::DropTarget.into();
    RegisterDragDrop(wheel_wnd, &target)?;

    let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), hinst, 0)?;
    let keys = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), hinst, 0)?;

    apply_settings();
    trim_memory();

    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    set_drag_threshold(false);
    let _ = UnhookWindowsHookEx(mouse);
    let _ = UnhookWindowsHookEx(keys);
    let _ = RevokeDragDrop(wheel_wnd);
    let _ = Shell_NotifyIconW(NIM_DELETE, &tray_data(main_wnd));
    let _ = app(|a| DestroyIcon(a.icon));
    OleUninitialize();
    Ok(())
}
