//! Generador de licencias de DropFile (solo para su autor). Necesita licgen.key junto al .exe.
//! Es una herramienta de consola: pide nombre y duración y devuelve la clave (y la copia al portapapeles).

#[path = "licensecore.rs"]
mod core;

use ed25519_dalek::{Signer, SigningKey};
use std::io::{BufRead, Write};

fn ask(q: &str) -> String {
    print!("{q}");
    let _ = std::io::stdout().flush();
    let mut s = String::new();
    let _ = std::io::stdin().lock().read_line(&mut s);
    s.trim().to_string()
}

fn load_key() -> Result<SigningKey, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let path = exe.with_file_name("licgen.key");
    let hex = std::fs::read_to_string(&path).map_err(|_| format!("Falta el archivo {} (la clave privada)", path.display()))?;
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
    use std::io::Write;
    let Ok(mut c) = std::process::Command::new("clip").stdin(std::process::Stdio::piped()).spawn() else { return false };
    if let Some(mut i) = c.stdin.take() {
        let _ = i.write_all(text.as_bytes());
    }
    c.wait().map(|s| s.success()).unwrap_or(false)
}

fn main() {
    println!("=== DropFile · Generador de licencias ===\n");
    let key = match load_key() {
        Ok(k) => k,
        Err(e) => {
            println!("{e}");
            ask("\nPulsa Enter para salir");
            return;
        }
    };
    loop {
        let name = ask("Nombre del cliente: ");
        if name.is_empty() || name.len() > 60 {
            println!("El nombre debe tener entre 1 y 60 caracteres.\n");
            continue;
        }
        let Some(machine) = core::parse_code(&ask("Código de equipo del cliente (XXXX-XXXX-XXXX-XXXX): ")) else {
            println!("El código de equipo no es válido.\n");
            continue;
        };
        let days = ask("Días de validez (Enter = para siempre): ");
        let expires = if days.is_empty() {
            None
        } else if let Ok(n @ 1..=36500) = days.parse::<u32>() {
            Some(core::today() + n)
        } else {
            println!("Escribe un número de días entre 1 y 36500.\n");
            continue;
        };
        let payload = core::payload(&name, expires, machine);
        let sig = key.sign(&payload).to_bytes();
        let text = core::to_text(&payload, &sig);
        let until = expires.map(core::date).unwrap_or_else(|| "para siempre".into());
        println!("\nLicencia para {name} · equipo {} · válida: {until}\n\n{text}\n", core::format_code(machine));
        if copy(&text) {
            println!("Copiada al portapapeles.");
        }
        // registro de lo emitido, junto al generador
        if let Ok(exe) = std::env::current_exe() {
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(exe.with_file_name("licencias-emitidas.txt")) {
                let _ = writeln!(f, "{} | {name} | {} | {until} | {text}", core::date(core::today()), core::format_code(machine));
            }
        }
        println!("(guardada en licencias-emitidas.txt)\n");
        if !ask("Enter para otra licencia, o escribe n para salir: ").is_empty() {
            break;
        }
        println!();
    }
}
