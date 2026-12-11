//! Estado de la licencia: prueba de 14 días, licencia activada o prueba terminada.
//! shortcut: el reloj del PC se puede retrasar para alargar la prueba; si hiciera falta, pasar a validación online.

use std::os::windows::process::CommandExt;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

use crate::licensecore as core;
use crate::settings;

pub const TRIAL_DAYS: u32 = 14;
const REG_KEY: &str = r"HKCU\Software\DropFile";

static ALLOWED: AtomicBool = AtomicBool::new(true);
static MSG: Mutex<String> = Mutex::new(String::new());

pub enum State {
    Licensed(core::Info),
    Trial(u32),
    Expired,
}

/// ¿Se puede usar la rueda? (se calcula al arrancar y al cambiar la licencia)
pub fn allowed() -> bool {
    ALLOWED.load(Relaxed)
}

fn t(es: &str, en: &str) -> String {
    if settings::is_es() { es } else { en }.to_string()
}

fn reg(args: &[&str]) -> Option<String> {
    let o = std::process::Command::new("reg").args(args).creation_flags(0x0800_0000).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).to_string())
}

/// Inicio de la prueba: el más antiguo entre el ajuste y el registro, para que borrar uno no la reinicie.
pub fn init() {
    let from_ini = settings::get().trial_start;
    let from_reg = reg(&["query", REG_KEY, "/v", "t"]).and_then(|o| o.split_whitespace().last().and_then(|v| v.parse::<u32>().ok())).unwrap_or(0);
    let start = [from_ini, from_reg].into_iter().filter(|d| *d > 0).min().unwrap_or_else(core::today);
    if from_ini != start {
        settings::update(|s| s.trial_start = start);
    }
    if from_reg != start {
        reg(&["add", REG_KEY, "/v", "t", "/t", "REG_SZ", "/d", &start.to_string(), "/f"]);
    }
    recompute();
}

pub fn state() -> State {
    let s = settings::get();
    if let Ok(info) = core::verify(&s.license) {
        return State::Licensed(info);
    }
    let used = core::today().saturating_sub(s.trial_start);
    if s.trial_start > 0 && used < TRIAL_DAYS { State::Trial(TRIAL_DAYS - used) } else { State::Expired }
}

fn recompute() {
    ALLOWED.store(!matches!(state(), State::Expired), Relaxed);
}

/// (titular, detalle) para mostrar en Ajustes.
pub fn status() -> (String, String) {
    match state() {
        State::Licensed(i) => {
            let until = i.expires.map(|d| t(&format!("Caduca el {}", core::date(d)), &format!("Expires {}", core::date(d)))).unwrap_or_else(|| t("Sin caducidad", "Never expires"));
            (t("Licencia activada", "License active"), format!("{} · {}", i.name, until))
        }
        State::Trial(n) => (
            t("Versión de prueba", "Trial version"),
            t(&format!("Te quedan {n} días. Después necesitarás una licencia."), &format!("{n} days left. After that you will need a license.")),
        ),
        State::Expired => (
            t("Prueba terminada", "Trial ended"),
            t("Copia tu clave de licencia y pulsa «Activar desde el portapapeles».", "Copy your license key and press “Activate from clipboard”."),
        ),
    }
}

pub fn is_licensed() -> bool {
    matches!(state(), State::Licensed(_))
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

pub fn activate_from_clipboard() {
    let text = crate::actions::sys::get_clipboard().unwrap_or_default();
    match core::verify(&text) {
        Ok(info) => {
            settings::update(|s| s.license = text.split_whitespace().collect::<String>());
            set_message(t(&format!("¡Licencia activada para {}!", info.name), &format!("License activated for {}!", info.name)));
        }
        Err(e) => set_message(if text.trim().is_empty() { t("El portapapeles está vacío: copia primero tu clave.", "The clipboard is empty: copy your key first.") } else { t(&e, "Invalid or expired license key") }),
    }
    recompute();
}

pub fn remove() {
    settings::update(|s| s.license.clear());
    set_message(String::new());
    recompute();
}
