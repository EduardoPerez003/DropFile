//! Todas las acciones de la rueda viven aquí.
//!
//! PARA AÑADIR UNA ACCIÓN NUEVA:
//!   1. Escribe una función `fn mi_accion(files: &[PathBuf]) -> R`.
//!   2. Añade una línea en `ACTIONS` con su etiqueta y el modo en el que aparece.
//! Nada más: la rueda se reparte sola en porciones.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use image::DynamicImage;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Convert,
    Tools,
    Actions,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Convert, Mode::Tools, Mode::Actions];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Convert => "Convertir",
            Mode::Tools => "Herramientas",
            Mode::Actions => "Acciones",
        }
    }
}

pub enum Outcome {
    Files(Vec<PathBuf>),
    Message(String),
}

pub type R = Result<Outcome, String>;

pub struct Action {
    pub label: &'static str,
    pub mode: Mode,
    /// Solo se muestra si todos los archivos soltados son imágenes.
    pub images_only: bool,
    pub run: fn(&[PathBuf]) -> R,
}

macro_rules! action {
    ($label:expr, $mode:expr, $img:expr, $f:expr) => {
        Action { label: $label, mode: $mode, images_only: $img, run: $f }
    };
}

pub static ACTIONS: &[Action] = &[
    // --- Convertir (imágenes) ---
    action!("PNG", Mode::Convert, true, to_png),
    action!("JPG", Mode::Convert, true, to_jpg),
    action!("WebP", Mode::Convert, true, to_webp),
    action!("BMP", Mode::Convert, true, to_bmp),
    action!("GIF", Mode::Convert, true, to_gif),
    action!("TIFF", Mode::Convert, true, to_tiff),
    // --- Herramientas (imágenes) ---
    action!("Reducir 50%", Mode::Tools, true, resize_half),
    action!("Blanco y negro", Mode::Tools, true, grayscale),
    action!("Girar 90°", Mode::Tools, true, rotate90),
    action!("Comprimir", Mode::Tools, true, compress),
    // --- Acciones (cualquier archivo) ---
    action!("Zip", Mode::Actions, false, zip_files),
    action!("Copiar ruta", Mode::Actions, false, copy_path),
    action!("Mostrar", Mode::Actions, false, show_in_folder),
    action!("Escritorio", Mode::Actions, false, copy_to_desktop),
];

// ------------------------------------------------------------------ utilidades

const IMAGE_EXTS: [&str; 10] = ["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff", "jfif", "ico"];

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn is_image(p: &Path) -> bool {
    p.is_file() && IMAGE_EXTS.contains(&ext_of(p).as_str())
}

/// Ruta que no pisa nada existente: "foto.png", "foto (1).png", ...
fn unique(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut p = dir.join(format!("{stem}.{ext}"));
    let mut i = 1;
    while p.exists() {
        p = dir.join(format!("{stem} ({i}).{ext}"));
        i += 1;
    }
    p
}

fn stem_of(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "archivo".into())
}

fn dir_of(p: &Path) -> PathBuf {
    p.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| PathBuf::from("."))
}

fn err<E: ToString>(e: E) -> String {
    e.to_string()
}

fn save_image(img: &DynamicImage, out: &Path, quality: u8) -> Result<(), String> {
    match ext_of(out).as_str() {
        "jpg" | "jpeg" => {
            let file = BufWriter::new(File::create(out).map_err(err)?);
            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(file, quality);
            DynamicImage::ImageRgb8(img.to_rgb8()).write_with_encoder(enc).map_err(err)
        }
        _ => DynamicImage::ImageRgba8(img.to_rgba8()).save(out).map_err(err),
    }
}

fn finish(done: Vec<PathBuf>, first_error: Option<String>) -> R {
    if done.is_empty() {
        Err(first_error.unwrap_or_else(|| "No hay imágenes que procesar".into()))
    } else {
        Ok(Outcome::Files(done))
    }
}

/// Plantilla para convertir cada imagen a otro formato.
fn convert(files: &[PathBuf], ext: &str) -> R {
    let (mut done, mut first_error) = (vec![], None);
    for f in files.iter().filter(|f| is_image(f)) {
        let out = unique(&dir_of(f), &stem_of(f), ext);
        match image::open(f).map_err(err).and_then(|img| save_image(&img, &out, 90)) {
            Ok(()) => done.push(out),
            Err(e) => first_error = first_error.or(Some(format!("{}: {e}", f.display()))),
        }
    }
    finish(done, first_error)
}

/// Plantilla para transformar cada imagen y guardarla como "nombre (sufijo).ext".
fn transform(files: &[PathBuf], suffix: &str, force_ext: Option<&str>, quality: u8, op: impl Fn(DynamicImage) -> DynamicImage) -> R {
    let (mut done, mut first_error) = (vec![], None);
    for f in files.iter().filter(|f| is_image(f)) {
        let ext = force_ext.map(|e| e.to_string()).unwrap_or_else(|| ext_of(f));
        let out = unique(&dir_of(f), &format!("{} ({suffix})", stem_of(f)), &ext);
        match image::open(f).map_err(err).and_then(|img| save_image(&op(img), &out, quality)) {
            Ok(()) => done.push(out),
            Err(e) => first_error = first_error.or(Some(format!("{}: {e}", f.display()))),
        }
    }
    finish(done, first_error)
}

// ------------------------------------------------------------------ convertir

fn to_png(f: &[PathBuf]) -> R { convert(f, "png") }
fn to_jpg(f: &[PathBuf]) -> R { convert(f, "jpg") }
fn to_webp(f: &[PathBuf]) -> R { convert(f, "webp") }
fn to_bmp(f: &[PathBuf]) -> R { convert(f, "bmp") }
fn to_gif(f: &[PathBuf]) -> R { convert(f, "gif") }
fn to_tiff(f: &[PathBuf]) -> R { convert(f, "tiff") }

// ------------------------------------------------------------------ herramientas

fn resize_half(f: &[PathBuf]) -> R {
    transform(f, "50%", None, 90, |img| {
        let (w, h) = ((img.width() / 2).max(1), (img.height() / 2).max(1));
        img.resize_exact(w, h, FilterType::Lanczos3)
    })
}

fn grayscale(f: &[PathBuf]) -> R {
    transform(f, "bn", None, 90, |img| img.grayscale())
}

fn rotate90(f: &[PathBuf]) -> R {
    transform(f, "girada", None, 95, |img| img.rotate90())
}

fn compress(f: &[PathBuf]) -> R {
    transform(f, "comprimida", Some("jpg"), 60, |img| img)
}

// ------------------------------------------------------------------ acciones

fn add_to_zip(z: &mut zip::ZipWriter<File>, path: &Path, name: &str, opts: zip::write::SimpleFileOptions) -> Result<(), String> {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).map_err(err)? {
            let entry = entry.map_err(err)?;
            let child = format!("{name}/{}", entry.file_name().to_string_lossy());
            add_to_zip(z, &entry.path(), &child, opts)?;
        }
    } else {
        z.start_file(name, opts).map_err(err)?;
        let mut src = File::open(path).map_err(err)?;
        std::io::copy(&mut src, z).map_err(err)?;
    }
    Ok(())
}

fn zip_files(files: &[PathBuf]) -> R {
    let first = files.first().ok_or("No hay archivos")?;
    let stem = if files.len() == 1 { stem_of(first) } else { "Archivo".to_string() };
    let out = unique(&dir_of(first), &stem, "zip");
    let mut z = zip::ZipWriter::new(File::create(&out).map_err(err)?);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for f in files {
        let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "archivo".into());
        add_to_zip(&mut z, f, &name, opts)?;
    }
    z.finish().map_err(err)?;
    Ok(Outcome::Files(vec![out]))
}

fn copy_path(files: &[PathBuf]) -> R {
    let text = files.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\r\n");
    set_clipboard(&text)?;
    Ok(Outcome::Message("Ruta copiada al portapapeles".into()))
}

fn show_in_folder(files: &[PathBuf]) -> R {
    use std::os::windows::process::CommandExt;
    let first = files.first().ok_or("No hay archivos")?;
    std::process::Command::new("explorer")
        .raw_arg(format!("/select,\"{}\"", first.display()))
        .spawn()
        .map_err(err)?;
    Ok(Outcome::Message("Abierto en el Explorador".into()))
}

fn copy_to_desktop(files: &[PathBuf]) -> R {
    let desktop = PathBuf::from(std::env::var("USERPROFILE").map_err(err)?).join("Desktop");
    let mut done = vec![];
    for f in files.iter().filter(|f| f.is_file()) {
        let out = unique(&desktop, &stem_of(f), &ext_of(f));
        std::fs::copy(f, &out).map_err(err)?;
        done.push(out);
    }
    finish(done, Some("Solo se pueden copiar archivos (no carpetas)".into()))
}

fn set_clipboard(text: &str) -> Result<(), String> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    use windows::Win32::System::Ole::CF_UNICODETEXT;
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        OpenClipboard(None).map_err(err)?;
        let result = (|| -> Result<(), String> {
            EmptyClipboard().map_err(err)?;
            let h = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2).map_err(err)?;
            let p = GlobalLock(h) as *mut u16;
            if p.is_null() {
                return Err("Sin memoria".into());
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
            let _ = GlobalUnlock(h);
            SetClipboardData(CF_UNICODETEXT.0 as u32, HANDLE(h.0 as _)).map_err(err)?;
            Ok(())
        })();
        let _ = CloseClipboard();
        result
    }
}

// Evita aviso de import sin usar si se quita alguna acción.
#[allow(dead_code)]
fn _keep(_: &mut dyn Write) {}
