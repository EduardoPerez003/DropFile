//! Claves de licencia: datos firmados con Ed25519. La app solo conoce la clave pública;
//! la privada vive únicamente en licgen.key (junto al generador) y nunca se publica.

use ed25519_dalek::{Signature, Verifier, VerifyingKey};

pub const PUBLIC_KEY: [u8; 32] = [0xd5, 0xae, 0xba, 0x6a, 0x48, 0xac, 0x53, 0x1a, 0x8c, 0xf8, 0x85, 0xec, 0xb7, 0x42, 0x24, 0x32, 0xc1, 0x6f, 0x1e, 0x83, 0xe4, 0x67, 0x1a, 0x17, 0x16, 0xcd, 0x21, 0x29, 0x24, 0xf4, 0xbd, 0x3e];

pub struct Info {
    pub name: String,
    /// Día (días desde 1970) en que caduca; None = para siempre.
    pub expires: Option<u32>,
}

const ALPHA: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

pub fn today() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| (d.as_secs() / 86400) as u32).unwrap_or(0)
}

/// Datos que se firman: versión, caducidad y nombre.
pub fn payload(name: &str, expires: Option<u32>, machine: [u8; 8]) -> Vec<u8> {
    let mut p = vec![2u8];
    p.extend_from_slice(&expires.unwrap_or(0).to_le_bytes());
    p.extend_from_slice(&machine);
    p.extend_from_slice(name.as_bytes());
    p
}

/// Datos + firma como texto base32 en grupos de 6 letras.
pub fn to_text(payload: &[u8], sig: &[u8; 64]) -> String {
    let (mut out, mut acc, mut bits) = (String::new(), 0u32, 0);
    for b in payload.iter().chain(sig.iter()) {
        acc = (acc << 8) | *b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHA[((acc >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHA[((acc << (5 - bits)) & 31) as usize] as char);
    }
    out.as_bytes().chunks(6).map(|c| std::str::from_utf8(c).unwrap_or("")).collect::<Vec<_>>().join("-")
}

fn from_text(t: &str) -> Option<Vec<u8>> {
    let (mut out, mut acc, mut bits) = (vec![], 0u32, 0);
    for ch in t.chars().filter(|c| !c.is_whitespace() && *c != '-') {
        let v = ALPHA.iter().position(|a| *a as char == ch.to_ascii_uppercase())? as u32;
        acc = (acc << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// Código de equipo: huella corta del identificador de Windows, como XXXX-XXXX-XXXX-XXXX.
pub fn machine_id(guid: &str) -> [u8; 8] {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(format!("DropFile|{}", guid.trim().to_lowercase()));
    h[..8].try_into().unwrap_or([0; 8])
}

pub fn format_code(id: [u8; 8]) -> String {
    let hex: String = id.iter().map(|b| format!("{b:02X}")).collect();
    hex.as_bytes().chunks(4).map(|c| std::str::from_utf8(c).unwrap_or("")).collect::<Vec<_>>().join("-")
}

pub fn parse_code(text: &str) -> Option<[u8; 8]> {
    let hex: String = text.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 16 || text.chars().any(|c| !c.is_ascii_hexdigit() && c != '-' && !c.is_whitespace()) {
        return None;
    }
    let mut id = [0u8; 8];
    for (i, b) in id.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(id)
}

/// Comprueba firma, equipo y caducidad.
pub fn verify(text: &str, machine: [u8; 8]) -> Result<Info, String> {
    let bad = || "Clave no válida".to_string();
    let bytes = from_text(text).ok_or_else(bad)?;
    if bytes.len() < 1 + 4 + 8 + 1 + 64 {
        return Err(bad());
    }
    let (payload, sig) = bytes.split_at(bytes.len() - 64);
    let sig = Signature::from_slice(sig).map_err(|_| bad())?;
    let key = VerifyingKey::from_bytes(&PUBLIC_KEY).map_err(|_| bad())?;
    key.verify(payload, &sig).map_err(|_| bad())?;
    if payload[0] != 2 {
        return Err(bad());
    }
    if payload[5..13] != machine {
        return Err("Esta licencia es de otro equipo".to_string());
    }
    let days = u32::from_le_bytes([payload[1], payload[2], payload[3], payload[4]]);
    let name = String::from_utf8(payload[13..].to_vec()).map_err(|_| bad())?;
    let expires = (days != 0).then_some(days);
    if let Some(d) = expires {
        if d < today() {
            return Err(format!("La licencia caducó el {}", date(d)));
        }
    }
    Ok(Info { name, expires })
}

/// AAAA-MM-DD
pub fn date(days: u32) -> String {
    let z = days as i64 + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y:04}-{m:02}-{d:02}")
}
