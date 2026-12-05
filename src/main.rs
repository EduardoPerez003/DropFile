#![windows_subsystem = "windows"]
//! DropFile: arrastra archivos, toca Shift y suéltalos sobre una porción de la rueda.
//! Vive en la bandeja del sistema y usa muy poca memoria.

mod actions;
mod dropt;
mod wheel;

use std::cell::RefCell;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering::Relaxed};

use actions::{applies, human, Action, Mode, Outcome, ACTIONS};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::*;
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
const WM_SHOW: u32 = WM_APP + 2;
const WM_CYCLE: u32 = WM_APP + 3;
const WM_CANCEL: u32 = WM_APP + 4;
const WM_BTNUP: u32 = WM_APP + 5;
const WM_JOB: u32 = WM_APP + 6;

const ID_PAUSE: u32 = 1;
const ID_AUTOSTART: u32 = 2;
const ID_EXIT: u32 = 3;
const TIMER_HIDE: usize = 1;
const TIMER_DWELL: usize = 2;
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
    origin: (i32, i32),
    info: (String, String),
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Acceso corto al estado. Nunca se mantiene el préstamo durante llamadas a Windows.
fn app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn slots_top(mode: Mode, files: &[PathBuf]) -> Vec<Slot> {
    ACTIONS
        .iter()
        .filter(|a| a.mode == mode && (files.is_empty() || applies(a, files)))
        .map(|a| Slot { label: a.label, action: a, arg: a.arg, has_sub: !a.sub.is_empty() })
        .collect()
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
    a.slots = slots_top(a.mode, &a.files);
    a.hover = None;
    a.in_center = false;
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
        return ("Suelta aquí".into(), "".into());
    }
    let total: u64 = files.iter().filter_map(|f| std::fs::metadata(f).ok()).filter(|m| m.is_file()).map(|m| m.len()).sum();
    let big = if files.iter().all(|f| f.is_dir()) { "Carpeta".to_string() } else { human(total) };
    let small = if files.len() == 1 {
        ellipsize(&files[0].file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), 15)
    } else {
        format!("{} elementos", files.len())
    };
    (big, small)
}

fn redraw() {
    let snap = app(|a| {
        let labels = a.slots.iter().map(|s| (s.label.to_string(), s.has_sub)).collect::<Vec<_>>();
        let mode_idx = Mode::ALL.iter().position(|m| *m == a.mode).unwrap_or(0);
        let hovered = a.hover.and_then(|i| a.slots.get(i).cloned());
        let (caps, big, small) = match (&hovered, a.parent) {
            (Some(s), Some(p)) => (p.label.to_string(), s.label.to_string(), "Suelta para aplicar".to_string()),
            (Some(s), None) if s.has_sub => (a.mode.name().to_string(), s.label.to_string(), "Espera para ver más".to_string()),
            (Some(s), None) => (
                a.mode.name().to_string(),
                s.label.to_string(),
                if a.mode == Mode::Convert { format!("Convertir a {}", s.label) } else { "Suelta para aplicar".to_string() },
            ),
            (None, Some(p)) => (a.mode.name().to_string(), p.label.to_string(), "Centro: volver".to_string()),
            (None, None) => (a.mode.name().to_string(), a.info.0.clone(), a.info.1.clone()),
        };
        (a.wheel, a.origin, wheel::View { labels, hover: a.hover, caps, big, small, mode_idx })
    });
    if let Some((wnd, origin, view)) = snap {
        wheel::present(wnd, origin, &view);
    }
}

fn trim_memory() {
    unsafe {
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

// ------------------------------------------------------------------ rueda

fn show_wheel() {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_err() {
            return;
        }
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let work = mi.rcWork;
        let x = (pt.x - wheel::S / 2).clamp(work.left, (work.right - wheel::S).max(work.left));
        let y = (pt.y - wheel::S / 2).clamp(work.top, (work.bottom - wheel::S).max(work.top));

        let wnd = app(|a| {
            a.files.clear();
            rebuild(a);
            a.info = describe(&a.files);
            a.origin = (x, y);
            a.wheel
        });
        if let Some(wnd) = wnd {
            VISIBLE.store(true, Relaxed);
            let _ = ShowWindow(wnd, SW_SHOWNOACTIVATE);
            redraw();
        }
    }
}

fn hide_wheel() {
    VISIBLE.store(false, Relaxed);
    if let Some((wnd, main)) = app(|a| {
        rebuild(a);
        (a.wheel, a.main)
    }) {
        unsafe {
            let _ = KillTimer(main, TIMER_DWELL);
            let _ = ShowWindow(wnd, SW_HIDE);
        }
    }
    trim_memory();
}

pub fn on_enter(files: Vec<PathBuf>) {
    if files.is_empty() {
        return;
    }
    app(|a| {
        a.info = describe(&files);
        a.files = files;
        rebuild(a);
    });
    redraw();
}

/// (porción, está en el centro)
fn hover_at(a: &App, x: i32, y: i32) -> (Option<usize>, bool) {
    let c = wheel::S as f32 / 2.0;
    let (dx, dy) = (x as f32 - (a.origin.0 as f32 + c), y as f32 - (a.origin.1 as f32 + c));
    (wheel::hit(a.slots.len(), dx, dy), wheel::in_center(dx, dy))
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
                return true;
            }
        } else if let Some(i) = a.hover {
            if let Some(slot) = a.slots.get(i).cloned() {
                if slot.has_sub {
                    a.parent = Some(slot.action);
                    a.slots = slots_sub(slot.action);
                    a.hover = None;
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
    let job = app(|a| {
        let slot = hover_at(a, x, y).0.and_then(|i| a.slots.get(i).cloned());
        let files = if files.is_empty() { a.files.clone() } else { files };
        slot.map(|s| (s, files, a.main))
    })
    .flatten();
    hide_wheel();
    let Some((slot, files, main)) = job else { return };
    let main = h2i(main);
    std::thread::spawn(move || {
        let (title, text) = match (slot.action.run)(&files, slot.arg) {
            Ok(Outcome::Files(v)) if v.len() == 1 => (
                "Listo".to_string(),
                format!("Creado: {}", v[0].file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()),
            ),
            Ok(Outcome::Files(v)) => ("Listo".to_string(), format!("{} elementos creados", v.len())),
            Ok(Outcome::Message(m)) => ("Listo".to_string(), m),
            Err(e) => ("DropFile: error".to_string(), e),
        };
        let boxed = Box::into_raw(Box::new((title, text)));
        unsafe {
            let _ = PostMessageW(i2h(main), WM_JOB, WPARAM(0), LPARAM(boxed as isize));
        }
    });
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

fn balloon(hwnd: HWND, title: &str, text: &str) {
    let mut nid = tray_data(hwnd);
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = NIIF_INFO;
    copy_wide(&mut nid.szInfoTitle, title);
    copy_wide(&mut nid.szInfo, text);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn reg(args: &[&str]) -> bool {
    std::process::Command::new("reg")
        .args(args)
        .creation_flags(0x0800_0000) // sin ventana de consola
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn autostart_enabled() -> bool {
    reg(&["query", RUN_KEY, "/v", "DropFile"])
}

fn set_autostart(on: bool) {
    if on {
        if let Ok(exe) = std::env::current_exe() {
            let value = format!("\"{}\"", exe.display());
            reg(&["add", RUN_KEY, "/v", "DropFile", "/t", "REG_SZ", "/d", &value, "/f"]);
        }
    } else {
        reg(&["delete", RUN_KEY, "/v", "DropFile", "/f"]);
    }
}

unsafe fn tray_menu(hwnd: HWND) {
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let Ok(menu) = CreatePopupMenu() else { return };
    let paused = PAUSED.load(Relaxed);
    let pause_text = HSTRING::from(if paused { "Reanudar" } else { "Pausar" });
    let auto_text = HSTRING::from("Iniciar con Windows");
    let exit_text = HSTRING::from("Salir");
    let _ = AppendMenuW(menu, MF_STRING, ID_PAUSE as usize, &pause_text);
    let auto_flags = if autostart_enabled() { MF_STRING | MF_CHECKED } else { MF_STRING };
    let _ = AppendMenuW(menu, auto_flags, ID_AUTOSTART as usize, &auto_text);
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, ID_EXIT as usize, &exit_text);
    let _ = SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RETURNCMD, pt.x, pt.y, 0, hwnd, None).0 as u32;
    let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(menu);
    match cmd {
        ID_PAUSE => {
            PAUSED.store(!paused, Relaxed);
            if !paused && VISIBLE.load(Relaxed) {
                hide_wheel();
            }
        }
        ID_AUTOSTART => set_autostart(!autostart_enabled()),
        ID_EXIT => {
            let _ = DestroyWindow(hwnd);
        }
        _ => {}
    }
}

// ------------------------------------------------------------------ ventanas

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            let ev = (l.0 as u32) & 0xFFFF;
            if ev == WM_RBUTTONUP || ev == WM_LBUTTONUP {
                tray_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_SHOW => {
            if !VISIBLE.load(Relaxed) && !PAUSED.load(Relaxed) {
                show_wheel();
            }
            LRESULT(0)
        }
        WM_CYCLE => {
            if VISIBLE.load(Relaxed) {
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
            // Si se soltó fuera de la rueda, esconderla poco después.
            SetTimer(hwnd, TIMER_HIDE, 700, None);
            LRESULT(0)
        }
        WM_TIMER => {
            if w.0 == TIMER_DWELL {
                let _ = KillTimer(hwnd, TIMER_DWELL);
                dwell_elapsed();
            } else {
                let _ = KillTimer(hwnd, TIMER_HIDE);
                if VISIBLE.load(Relaxed) {
                    hide_wheel();
                }
            }
            LRESULT(0)
        }
        WM_JOB => {
            let boxed = Box::from_raw(l.0 as *mut (String, String));
            balloon(hwnd, &boxed.0, &boxed.1);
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
    CallNextHookEx(None, code, w, l)
}

unsafe extern "system" fn key_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        let msg = w.0 as u32;
        let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        match k.vkCode {
            0x10 | 0xA0 | 0xA1 => {
                if down {
                    if !SHIFT_DOWN.swap(true, Relaxed) && !PAUSED.load(Relaxed) {
                        if VISIBLE.load(Relaxed) {
                            post(WM_CYCLE);
                        } else if LDOWN.load(Relaxed) && MOVED.load(Relaxed) {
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
    CallNextHookEx(None, code, w, l)
}

// ------------------------------------------------------------------ arranque

fn main() {
    unsafe {
        let _ = run();
    }
}

unsafe fn run() -> Result<()> {
    let _mutex = CreateMutexW(None, true, w!("Local\\DropFileSingleInstance"))?;
    if GetLastError() == ERROR_ALREADY_EXISTS {
        return Ok(());
    }
    let _ = SetProcessDPIAware();
    OleInitialize(None)?;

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
        wheel::S,
        wheel::S,
        None,
        None,
        hinst,
        None,
    )?;
    MAIN.store(h2i(main_wnd), Relaxed);

    // Icono incrustado en el .exe (assets/dropfile.ico); si faltara, uno dibujado en código.
    let icon = LoadIconW(hinst, PCWSTR(1usize as *const u16)).unwrap_or_else(|_| wheel::make_icon());
    let mut nid = tray_data(main_wnd);
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = icon;
    copy_wide(&mut nid.szTip, "DropFile: arrastra archivos y toca Shift");
    let _ = Shell_NotifyIconW(NIM_ADD, &nid);

    let mode = Mode::Convert;
    APP.with(|a| {
        *a.borrow_mut() = Some(App { main: main_wnd, wheel: wheel_wnd, icon, mode, files: vec![], slots: slots_top(mode, &[]), parent: None, hover: None, in_center: false, origin: (0, 0), info: (String::new(), String::new()) })
    });

    let target: IDropTarget = dropt::DropTarget.into();
    RegisterDragDrop(wheel_wnd, &target)?;

    let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), hinst, 0)?;
    let keys = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), hinst, 0)?;

    trim_memory();
    balloon(main_wnd, "DropFile activo", "Arrastra archivos y toca Shift para abrir la rueda.");

    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    let _ = UnhookWindowsHookEx(mouse);
    let _ = UnhookWindowsHookEx(keys);
    let _ = RevokeDragDrop(wheel_wnd);
    let _ = Shell_NotifyIconW(NIM_DELETE, &tray_data(main_wnd));
    let _ = app(|a| DestroyIcon(a.icon));
    OleUninitialize();
    Ok(())
}
