//! Generador de licencias de DropFile (solo para su autor): ventana con nombre, código de equipo y duración.
//! Necesita licgen.key junto al .exe. La clave generada se copia al portapapeles y se anota en licencias-emitidas.txt.
#![windows_subsystem = "windows"]

#[path = "licensecore.rs"]
mod core;

use std::io::Write;
use std::os::windows::process::CommandExt;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};

use ed25519_dalek::{Signer, SigningKey};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::*;

const ID_GEN: usize = 101;
const ID_COPY: usize = 102;

static NAME: AtomicIsize = AtomicIsize::new(0);
static CODE: AtomicIsize = AtomicIsize::new(0);
static DAYS: AtomicIsize = AtomicIsize::new(0);
static OUT: AtomicIsize = AtomicIsize::new(0);
static STATUS: AtomicIsize = AtomicIsize::new(0);

fn h(a: &AtomicIsize) -> HWND {
    HWND(a.load(Relaxed) as _)
}

fn get(w: HWND) -> String {
    let mut buf = [0u16; 2048];
    let n = unsafe { GetWindowTextW(w, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize]).trim().to_string()
}

fn set(w: HWND, s: &str) {
    unsafe {
        let _ = SetWindowTextW(w, &HSTRING::from(s));
    }
}

fn load_key() -> Result<SigningKey, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let path = exe.with_file_name("licgen.key");
    let hex = std::fs::read_to_string(&path).map_err(|_| format!("Falta el archivo licgen.key (la clave privada) junto a este programa:\r\n{}", path.display()))?;
    let hex = hex.trim();
    if hex.len() != 64 || !hex.is_ascii() {
        return Err("licgen.key no es válido".into());
    }
    let mut seed = [0u8; 32];
    for (i, b) in seed.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|_| "licgen.key no es válido".to_string())?;
    }
    let key = SigningKey::from_bytes(&seed);
    if key.verifying_key().to_bytes() != core::PUBLIC_KEY {
        return Err("licgen.key no corresponde a esta versión de DropFile".into());
    }
    Ok(key)
}

fn copy(text: &str) -> bool {
    let Ok(mut c) = std::process::Command::new("clip").stdin(std::process::Stdio::piped()).creation_flags(0x0800_0000).spawn() else { return false };
    if let Some(mut i) = c.stdin.take() {
        let _ = i.write_all(text.as_bytes());
    }
    c.wait().map(|s| s.success()).unwrap_or(false)
}

/// Lee los campos, firma y devuelve (clave, resumen).
fn generate() -> Result<(String, String), String> {
    let key = load_key()?;
    let name = get(h(&NAME));
    if name.is_empty() || name.len() > 60 {
        return Err("El nombre debe tener entre 1 y 60 caracteres.".into());
    }
    let machine = core::parse_code(&get(h(&CODE))).ok_or("El código de equipo no es válido (formato XXXX-XXXX-XXXX-XXXX).")?;
    let days = get(h(&DAYS));
    let expires = if days.is_empty() {
        None
    } else {
        match days.parse::<u32>() {
            Ok(n @ 1..=36500) => Some(core::today() + n),
            _ => return Err("Los días deben ser un número entre 1 y 36500 (o vacío = para siempre).".into()),
        }
    };
    let payload = core::payload(&name, expires, machine);
    let text = core::to_text(&payload, &key.sign(&payload).to_bytes());
    let until = expires.map(core::date).unwrap_or_else(|| "para siempre".into());
    if let Ok(exe) = std::env::current_exe() {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(exe.with_file_name("licencias-emitidas.txt")) {
            let _ = writeln!(f, "{} | {name} | {} | {until} | {text}", core::date(core::today()), core::format_code(machine));
        }
    }
    Ok((text, format!("Licencia para {name} · equipo {} · válida: {until}", core::format_code(machine))))
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            match w.0 & 0xFFFF {
                ID_GEN => match generate() {
                    Ok((key, summary)) => {
                        set(h(&OUT), &key);
                        let copied = copy(&key);
                        set(h(&STATUS), &format!("{summary}{}", if copied { "\r\nClave copiada al portapapeles." } else { "" }));
                    }
                    Err(e) => {
                        set(h(&OUT), "");
                        set(h(&STATUS), &e);
                    }
                },
                ID_COPY => {
                    let key = get(h(&OUT));
                    if !key.is_empty() && copy(&key) {
                        set(h(&STATUS), "Clave copiada al portapapeles.");
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

unsafe fn ctl(parent: HWND, font: HFONT, class: PCWSTR, text: &str, style: u32, ex: u32, r: (i32, i32, i32, i32), id: usize) -> HWND {
    let hinst: HINSTANCE = GetModuleHandleW(None).map(Into::into).unwrap_or_default();
    let c = CreateWindowExW(
        WINDOW_EX_STYLE(ex),
        class,
        &HSTRING::from(text),
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
        r.0,
        r.1,
        r.2,
        r.3,
        parent,
        HMENU(id as _),
        hinst,
        None,
    )
    .unwrap_or_default();
    SendMessageW(c, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    c
}

fn main() {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).map(Into::into).unwrap_or_default();
        let k = (GetDpiForSystem() as f32 / 96.0).max(1.0);
        let px = |v: i32| (v as f32 * k) as i32;
        let icon = LoadIconW(hinst, PCWSTR(1usize as *const u16)).unwrap_or_default();
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: hinst,
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH((COLOR_BTNFACE.0 + 1) as isize as _),
            lpszClassName: w!("DropFileLicgen"),
            ..Default::default()
        });
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), w!("DropFileLicgen"), w!("DropFile · Generador de licencias"), style, CW_USEDEFAULT, CW_USEDEFAULT, px(560), px(520), None, None, hinst, None).unwrap_or_default();
        let font = CreateFontW(-px(16), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, CLEARTYPE_QUALITY.0 as u32, 0, w!("Segoe UI"));
        let (edit, button, label) = (w!("EDIT"), w!("BUTTON"), w!("STATIC"));
        let (m, wd) = (px(20), px(520));
        let eh = px(28);
        let (ws_tab, ws_vscroll) = (WS_TABSTOP.0, WS_VSCROLL.0);
        let (auto, multi, ro) = (0x80u32, 0x4u32, 0x800u32);
        let client = WS_EX_CLIENTEDGE.0;

        ctl(hwnd, font, label, "Nombre del cliente", 0, 0, (m, px(16), wd, px(20)), 0);
        NAME.store(ctl(hwnd, font, edit, "", auto | ws_tab, client, (m, px(38), wd, eh), 0).0 as isize, Relaxed);
        ctl(hwnd, font, label, "Código de equipo del cliente (XXXX-XXXX-XXXX-XXXX)", 0, 0, (m, px(78), wd, px(20)), 0);
        CODE.store(ctl(hwnd, font, edit, "", auto | ws_tab, client, (m, px(100), wd, eh), 0).0 as isize, Relaxed);
        ctl(hwnd, font, label, "Días de validez (vacío = para siempre)", 0, 0, (m, px(140), wd, px(20)), 0);
        DAYS.store(ctl(hwnd, font, edit, "", auto | ws_tab | 0x2000 /* ES_NUMBER */, client, (m, px(162), px(140), eh), 0).0 as isize, Relaxed);
        ctl(hwnd, font, button, "Generar licencia", 0x1 /* BS_DEFPUSHBUTTON */ | ws_tab, 0, (m, px(206), px(180), px(34)), ID_GEN);
        ctl(hwnd, font, label, "Clave de licencia", 0, 0, (m, px(256), wd, px(20)), 0);
        OUT.store(ctl(hwnd, font, edit, "", multi | ro | ws_vscroll | 0x40 /* ES_AUTOVSCROLL */, client, (m, px(278), wd, px(80)), 0).0 as isize, Relaxed);
        ctl(hwnd, font, button, "Copiar clave", ws_tab, 0, (m, px(366), px(140), px(32)), ID_COPY);
        let st = ctl(hwnd, font, label, "", 0, 0, (m, px(412), wd, px(60)), 0);
        STATUS.store(st.0 as isize, Relaxed);
        if let Err(e) = load_key() {
            set(st, &e);
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if !IsDialogMessageW(hwnd, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}
