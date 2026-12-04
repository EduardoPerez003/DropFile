#![windows_subsystem = "windows"]
//! OrbitDrop: arrastra archivos, toca Shift y suéltalos sobre una porción de la rueda.
//! Vive en la bandeja del sistema y usa muy poca memoria.

mod actions;
mod dropt;
mod wheel;

use std::cell::RefCell;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering::Relaxed};

use actions::{is_image, Action, Mode, Outcome, ACTIONS};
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

struct App {
    main: HWND,
    wheel: HWND,
    icon: HICON,
    mode: Mode,
    files: Vec<PathBuf>,
    items: Vec<&'static Action>,
    hover: Option<usize>,
    origin: (i32, i32),
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Acceso corto al estado. Nunca se mantiene el préstamo durante llamadas a Windows.
fn app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn items_for(mode: Mode, files: &[PathBuf]) -> Vec<&'static Action> {
    let imgs = files.iter().all(|f| is_image(f));
    ACTIONS.iter().filter(|a| a.mode == mode && (!a.images_only || imgs)).collect()
}

/// El modo pedido, o el siguiente que tenga opciones.
fn usable_mode(mut mode: Mode, files: &[PathBuf]) -> Mode {
    for _ in 0..Mode::ALL.len() {
        if !items_for(mode, files).is_empty() {
            return mode;
        }
        mode = next_mode(mode);
    }
    mode
}

fn next_mode(mode: Mode) -> Mode {
    let i = Mode::ALL.iter().position(|m| *m == mode).unwrap_or(0);
    Mode::ALL[(i + 1) % Mode::ALL.len()]
}

fn redraw() {
    let snap = app(|a| (a.wheel, a.items.iter().map(|x| x.label.to_string()).collect::<Vec<_>>(), a.hover, a.mode, a.origin));
    if let Some((wnd, labels, hover, mode, origin)) = snap {
        wheel::present(wnd, origin, &labels, hover, mode.name(), "Shift: cambiar");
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
            a.mode = usable_mode(a.mode, &a.files);
            a.items = items_for(a.mode, &a.files);
            a.hover = None;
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
    if let Some(wnd) = app(|a| {
        a.hover = None;
        a.wheel
    }) {
        unsafe {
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
        a.files = files;
        a.mode = usable_mode(a.mode, &a.files);
        a.items = items_for(a.mode, &a.files);
        a.hover = None;
    });
    redraw();
}

fn hover_at(a: &App, x: i32, y: i32) -> Option<usize> {
    let c = wheel::S as f32 / 2.0;
    wheel::hit(a.items.len(), x as f32 - (a.origin.0 as f32 + c), y as f32 - (a.origin.1 as f32 + c))
}

pub fn on_over(x: i32, y: i32) {
    let changed = app(|a| {
        let h = hover_at(a, x, y);
        let changed = h != a.hover;
        a.hover = h;
        changed
    })
    .unwrap_or(false);
    if changed {
        redraw();
    }
}

pub fn on_leave() {
    let changed = app(|a| a.hover.take().is_some()).unwrap_or(false);
    if changed {
        redraw();
    }
}

pub fn on_drop(files: Vec<PathBuf>, x: i32, y: i32) {
    let job = app(|a| {
        let action = hover_at(a, x, y).and_then(|i| a.items.get(i).copied());
        let files = if files.is_empty() { a.files.clone() } else { files };
        action.map(|act| (act, files, a.main))
    })
    .flatten();
    hide_wheel();
    let Some((act, files, main)) = job else { return };
    let main = h2i(main);
    std::thread::spawn(move || {
        let (title, text) = match (act.run)(&files) {
            Ok(Outcome::Files(v)) if v.len() == 1 => (
                "Listo".to_string(),
                format!("Creado: {}", v[0].file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()),
            ),
            Ok(Outcome::Files(v)) => ("Listo".to_string(), format!("{} archivos creados", v.len())),
            Ok(Outcome::Message(m)) => ("Listo".to_string(), m),
            Err(e) => ("OrbitDrop: error".to_string(), e),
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
    reg(&["query", RUN_KEY, "/v", "OrbitDrop"])
}

fn set_autostart(on: bool) {
    if on {
        if let Ok(exe) = std::env::current_exe() {
            let value = format!("\"{}\"", exe.display());
            reg(&["add", RUN_KEY, "/v", "OrbitDrop", "/t", "REG_SZ", "/d", &value, "/f"]);
        }
    } else {
        reg(&["delete", RUN_KEY, "/v", "OrbitDrop", "/f"]);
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
                        if !items_for(m, &a.files).is_empty() {
                            break;
                        }
                        m = next_mode(m);
                    }
                    a.mode = m;
                    a.items = items_for(m, &a.files);
                    a.hover = None;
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
            let _ = KillTimer(hwnd, TIMER_HIDE);
            if VISIBLE.load(Relaxed) {
                hide_wheel();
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
    let _mutex = CreateMutexW(None, true, w!("Local\\OrbitDropSingleInstance"))?;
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
        lpszClassName: w!("OrbitDropMain"),
        ..Default::default()
    });
    RegisterClassExW(&WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wheel_proc),
        hInstance: hinst,
        hCursor: cursor,
        lpszClassName: w!("OrbitDropWheel"),
        ..Default::default()
    });

    let main_wnd = CreateWindowExW(WINDOW_EX_STYLE(0), w!("OrbitDropMain"), w!("OrbitDrop"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, hinst, None)?;
    let wheel_wnd = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        w!("OrbitDropWheel"),
        w!("OrbitDropWheel"),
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

    let icon = wheel::make_icon();
    let mut nid = tray_data(main_wnd);
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = icon;
    copy_wide(&mut nid.szTip, "OrbitDrop: arrastra archivos y toca Shift");
    let _ = Shell_NotifyIconW(NIM_ADD, &nid);

    let mode = Mode::Convert;
    APP.with(|a| {
        *a.borrow_mut() = Some(App { main: main_wnd, wheel: wheel_wnd, icon, mode, files: vec![], items: items_for(mode, &[]), hover: None, origin: (0, 0) })
    });

    let target: IDropTarget = dropt::DropTarget.into();
    RegisterDragDrop(wheel_wnd, &target)?;

    let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), hinst, 0)?;
    let keys = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), hinst, 0)?;

    trim_memory();
    balloon(main_wnd, "OrbitDrop activo", "Arrastra archivos y toca Shift para abrir la rueda.");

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
