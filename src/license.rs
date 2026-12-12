//! Licencia premium: clave firmada y atada al código de este equipo.
//! shortcut: se comprueba solo en local; quien tenga la licencia puede usarla en ese equipo sin conexión.

use std::os::windows::process::CommandExt;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use crate::licensecore as core;
use crate::settings;

pub const CONTACT: &str = "epcz.2008@gmail.com";
pub const DAILY_LIMIT: u32 = 5;

static PREMIUM: AtomicBool = AtomicBool::new(false);
static MSG: Mutex<String> = Mutex::new(String::new());
static MACHINE: OnceLock<[u8; 8]> = OnceLock::new();

pub fn t(es: &str, en: &str) -> String {
    if settings::is_es() { es } else { en }.to_string()
}

/// Identificador de Windows de este equipo (o el nombre del PC si no se puede leer).
fn machine() -> [u8; 8] {
    *MACHINE.get_or_init(|| {
        let guid = std::process::Command::new("reg")
            .args(["query", r"HKLM\SOFTWARE\Microsoft\Cryptography", "/v", "MachineGuid"])
            .creation_flags(0x0800_0000)
            .output()
            .ok()
            .and_then(|o| String::from_utf8_lossy(&o.stdout).split_whitespace().last().map(|s| s.to_string()))
            .filter(|g| g.len() > 8)
            .unwrap_or_else(|| std::env::var("COMPUTERNAME").unwrap_or_default());
        core::machine_id(&guid)
    })
}

pub fn machine_code() -> String {
    core::format_code(machine())
}

/// ¿Hay licencia válida? (se calcula al arrancar y al cambiar la licencia)
pub fn premium() -> bool {
    PREMIUM.load(Relaxed)
}

pub fn is_active() -> bool {
    premium()
}

pub fn init() {
    recompute();
}

fn info() -> Option<core::Info> {
    core::verify(&settings::get().license, machine()).ok()
}

fn recompute() {
    let ok = info().is_some();
    PREMIUM.store(ok, Relaxed);
    if ok {
        WARNED.store(false, Relaxed);
    }
}

static WARNED: AtomicBool = AtomicBool::new(false);

/// Si la licencia ha caducado: quita lo premium y avisa con una ventana (una vez por caducidad).
pub fn check_expiry() {
    let text = settings::get().license;
    if text.is_empty() {
        return;
    }
    let expired = core::verify(&text, machine()).err().is_some_and(|e| e.starts_with("La licencia caducó"));
    recompute();
    if expired && !WARNED.swap(true, Relaxed) {
        let msg = t(
            "Tu licencia de DropFile ha caducado. Las funciones premium quedan bloqueadas y las conversiones gratuitas se limitan a 5 al día. Pide una licencia nueva en Ajustes → Licencia.",
            "Your DropFile license has expired. Premium features are now locked and free conversions are limited to 5 per day. Get a new license in Settings → License.",
        );
        let title = t("Licencia caducada", "License expired");
        // en otro hilo para no bloquear la rueda ni el arrastre mientras la ventana está abierta
        std::thread::spawn(move || unsafe {
            use windows::Win32::UI::WindowsAndMessaging::*;
            MessageBoxW(None, &windows::core::HSTRING::from(msg), &windows::core::HSTRING::from(title), MB_OK | MB_ICONWARNING | MB_TOPMOST | MB_SETFOREGROUND);
        });
    }
}

/// (titular, detalle) para la cabecera del apartado.
pub fn status() -> (String, String) {
    match info() {
        Some(i) => {
            let until = i.expires.map(|d| t(&format!("caduca el {}", core::datetime(d)), &format!("expires {}", core::datetime(d)))).unwrap_or_else(|| t("sin caducidad", "never expires"));
            (t("Edición Premium activa", "Premium edition active"), t(&format!("Licenciada a {} · {until}", i.name), &format!("Licensed to {} · {until}", i.name)))
        }
        None => (
            t("Edición gratuita", "Free edition"),
            {
                let n = remaining();
                t(
                    &format!("Hoy te quedan {n} de {DAILY_LIMIT} conversiones gratuitas. PDF, vídeo, audio, documentos y herramientas de imagen necesitan licencia."),
                    &format!("{n} of {DAILY_LIMIT} free conversions left today. PDF, video, audio, documents and image tools need a license."),
                )
            },
        ),
    }
}

/// La clave activada, abreviada, para enseñarla en el campo.
pub fn key_preview() -> String {
    let k = settings::get().license;
    if info().is_none() || k.len() < 20 {
        return String::new();
    }
    format!("{}…{}", &k[..14], &k[k.len() - 6..])
}

/// Último resultado de activar (o vacío).
pub fn message() -> String {
    MSG.lock().map(|m| m.clone()).unwrap_or_default()
}

fn set_message(m: String) {
    if let Ok(mut g) = MSG.lock() {
        *g = m;
    }
}

/// Conversiones gratuitas que quedan hoy (sin límite con licencia).
/// shortcut: el contador vive en settings.ini y se reinicia a medianoche UTC; borrar el archivo lo reinicia.
pub fn remaining() -> u32 {
    if premium() {
        return u32::MAX;
    }
    let s = settings::get();
    if s.used_day == core::today() { DAILY_LIMIT.saturating_sub(s.used_count) } else { DAILY_LIMIT }
}

pub fn consume() {
    settings::update(|s| {
        if s.used_day != core::today() {
            s.used_day = core::today();
            s.used_count = 0;
        }
        s.used_count += 1;
    });
}

/// Activa la clave escrita en el campo; si está vacío, la que haya en el portapapeles.
pub fn activate(typed: &str) {
    let text = if typed.trim().is_empty() { crate::actions::sys::get_clipboard().unwrap_or_default() } else { typed.to_string() };
    if text.trim().is_empty() {
        set_message(t("El portapapeles está vacío: copia primero tu clave.", "The clipboard is empty: copy your key first."));
    } else {
        match core::verify(&text, machine()) {
            Ok(i) => {
                settings::update(|s| s.license = text.split_whitespace().collect::<String>());
                set_message(t(&format!("¡Licencia activada para {}!", i.name), &format!("License activated for {}!", i.name)));
            }
            Err(e) => set_message(if settings::is_es() { e } else { "Invalid key, expired, or for another computer".to_string() }),
        }
    }
    recompute();
}

pub fn remove() {
    settings::update(|s| s.license.clear());
    set_message(String::new());
    recompute();
}

pub fn copy_code() {
    let ok = crate::actions::sys::set_clipboard(&machine_code()).is_ok();
    set_message(if ok { t("Código copiado.", "Code copied.") } else { String::new() });
}

/// Abre el correo de compra (Gmail) en el idioma de la app, con el código de equipo ya puesto.
pub fn buy() {
    let c = machine_code();
    let base = format!("https://mail.google.com/mail/?view=cm&fs=1&to={CONTACT}");
    let url = match settings::lang_code() {
        0 => format!("{base}&su=Adquirir+licencia+DropFile&body=Hola,+soy+%5BNombre%5D,+estoy+interesado+en+comprar+una+licencia+de+DropFile.%0A%0AEste+es+mi+c%C3%B3digo+de+equipo:+{c}%0A%0A%C2%A1Gracias!"),
        2 => format!("{base}&su=Acheter+une+licence+DropFile&body=Bonjour,+je+m%E2%80%99appelle+%5BNom%5D+et+je+souhaite+acheter+une+licence+DropFile.%0A%0AVoici+mon+code+d%E2%80%99appareil+:+{c}%0A%0AMerci+!"),
        _ => format!("{base}&su=Purchase+DropFile+License&body=Hello,+my+name+is+%5BName%5D,+and+I+am+interested+in+purchasing+a+DropFile+license.%0A%0AHere+is+my+device+code:+{c}%0A%0AThank+you!"),
    };
    open_url(&url);
}

pub fn open_url(url: &str) {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL);
    }
}
