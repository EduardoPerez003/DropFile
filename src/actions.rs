//! Todas las acciones de la rueda viven aquí.
//!
//! PARA AÑADIR UNA ACCIÓN NUEVA:
//!   1. Escribe `fn mi_accion(files: &[PathBuf], arg: &str) -> R`.
//!   2. Añade una línea en `ACTIONS` (etiqueta, modo, tipos de archivo, función, argumento).
//!      Si quieres un submenú, usa la variante con lista de opciones `("Etiqueta", "argumento")`.
//! La rueda se reparte sola en porciones y se filtra por tipo de archivo.

use std::fs::{self, File};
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

    pub fn key(self) -> &'static str {
        match self {
            Mode::Convert => "convert",
            Mode::Tools => "tools",
            Mode::Actions => "actions",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Image,
    Pdf,
    Video,
    Audio,
    Archive,
    Doc,
    Folder,
    Other,
}

pub enum Outcome {
    Files(Vec<PathBuf>),
    Message(String),
}

pub type R = Result<Outcome, String>;

pub struct Action {
    pub label: &'static str,
    pub mode: Mode,
    /// Tipos de archivo admitidos. Vacío = cualquiera.
    pub kinds: &'static [Kind],
    pub run: fn(&[PathBuf], &str) -> R,
    /// Argumento por defecto (el que se usa al soltar directamente sobre la porción).
    pub arg: &'static str,
    /// Submenú: (etiqueta, argumento).
    pub sub: &'static [(&'static str, &'static str)],
}

macro_rules! act {
    ($l:expr, $m:expr, $k:expr, $f:expr, $a:expr) => {
        Action { label: $l, mode: $m, kinds: $k, run: $f, arg: $a, sub: &[] }
    };
    ($l:expr, $m:expr, $k:expr, $f:expr, $a:expr, $s:expr) => {
        Action { label: $l, mode: $m, kinds: $k, run: $f, arg: $a, sub: $s }
    };
}

const IMG: &[Kind] = &[Kind::Image];
const ARC: &[Kind] = &[Kind::Archive];
const ANY: &[Kind] = &[];

const FOLDERS: &[(&str, &str)] = &[("Escritorio", "Desktop"), ("Documentos", "Documents"), ("Descargas", "Downloads"), ("Imágenes", "Pictures")];

pub static ACTIONS: &[Action] = &[
    // --- Convertir: imágenes ---
    act!("PNG", Mode::Convert, IMG, convert, "png"),
    act!("JPG", Mode::Convert, IMG, convert, "jpg"),
    act!("WebP", Mode::Convert, IMG, convert, "webp"),
    act!("JFIF", Mode::Convert, IMG, convert, "jfif"),
    act!("BMP", Mode::Convert, IMG, convert, "bmp"),
    act!("TIFF", Mode::Convert, IMG, convert, "tiff"),
    act!("GIF", Mode::Convert, IMG, convert, "gif"),
    act!("PDF", Mode::Convert, IMG, image_to_pdf, ""),
    // --- Herramientas: imágenes ---
    act!("Comprimir", Mode::Tools, IMG, compress, "1024", &[("1 MB", "1024"), ("500 KB", "500"), ("200 KB", "200"), ("100 KB", "100")]),
    act!("Reducir", Mode::Tools, IMG, resize, "50", &[("75%", "75"), ("50%", "50"), ("25%", "25")]),
    act!("Girar", Mode::Tools, IMG, rotate, "r90", &[("Derecha", "r90"), ("Izquierda", "l90"), ("180°", "r180"), ("Voltear H", "fh"), ("Voltear V", "fv")]),
    act!("Blanco y negro", Mode::Tools, IMG, grayscale, ""),
    act!("Sin metadatos", Mode::Tools, IMG, strip_metadata, ""),
    act!("Unir en PDF", Mode::Tools, IMG, merge_pdf, ""),
    // --- Herramientas: comprimidos ---
    act!("Extraer", Mode::Tools, ARC, extract, ""),
    // --- Acciones: cualquier archivo ---
    act!("Copiar ruta", Mode::Actions, ANY, copy_path, "full", &[("Ruta", "full"), ("Nombre", "name")]),
    act!("Mostrar", Mode::Actions, ANY, show_in_folder, ""),
    act!("Copiar a", Mode::Actions, ANY, copy_to, "Desktop", FOLDERS),
    act!("Mover a", Mode::Actions, ANY, move_to, "Desktop", FOLDERS),
    act!("Zip", Mode::Actions, ANY, zip_files, ""),
    act!("Terminal", Mode::Actions, ANY, terminal, ""),
    act!("Fondo", Mode::Actions, IMG, wallpaper, ""),
];

// ------------------------------------------------------------------ tipos y utilidades

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn kind_of(p: &Path) -> Kind {
    if p.is_dir() {
        return Kind::Folder;
    }
    match ext_of(p).as_str() {
        "png" | "jpg" | "jpeg" | "jfif" | "webp" | "bmp" | "gif" | "tif" | "tiff" | "ico" => Kind::Image,
        "pdf" => Kind::Pdf,
        "mp4" | "m4v" | "mov" | "wmv" | "avi" | "mkv" | "webm" => Kind::Video,
        "mp3" | "wav" | "m4a" | "flac" | "wma" | "aac" | "ogg" => Kind::Audio,
        "zip" | "tar" | "gz" | "tgz" => Kind::Archive,
        "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" => Kind::Doc,
        _ => Kind::Other,
    }
}

pub fn applies(a: &Action, files: &[PathBuf]) -> bool {
    a.kinds.is_empty() || (!files.is_empty() && files.iter().all(|f| a.kinds.contains(&kind_of(f))))
}

// ------------------------------------------------------------------ categorías de la rueda

pub const CATS: [&str; 7] = ["Fotos", "Vídeo", "Audio", "PDF", "Documentos", "Comprimidos", "Cualquier archivo"];
const CAT_KEYS: [&str; 7] = ["photos", "video", "audio", "pdf", "docs", "archives", "any"];

fn cat_kind(c: usize) -> Option<Kind> {
    match c {
        0 => Some(Kind::Image),
        1 => Some(Kind::Video),
        2 => Some(Kind::Audio),
        3 => Some(Kind::Pdf),
        4 => Some(Kind::Doc),
        5 => Some(Kind::Archive),
        _ => None,
    }
}

/// Categoría de un grupo de archivos: la de todos si coinciden, o "Cualquier archivo".
pub fn cat_of(files: &[PathBuf]) -> usize {
    let Some(first) = files.first() else { return 0 };
    let k = kind_of(first);
    if files.iter().all(|f| kind_of(f) == k) {
        (0..6).find(|c| cat_kind(*c) == Some(k)).unwrap_or(6)
    } else {
        6
    }
}

fn applies_cat(a: &Action, c: usize) -> bool {
    a.kinds.is_empty() || cat_kind(c).is_some_and(|k| a.kinds.contains(&k))
}

/// Acciones de una categoría y modo en el orden elegido por el usuario: (acción, oculta).
pub fn arranged(c: usize, mode: Mode, layout: &std::collections::HashMap<String, Vec<String>>) -> Vec<(&'static Action, bool)> {
    let base: Vec<&'static Action> = ACTIONS.iter().filter(|a| a.mode == mode && applies_cat(a, c)).collect();
    let mut out: Vec<(&'static Action, bool)> = vec![];
    if let Some(saved) = layout.get(&layout_key(c, mode)) {
        for e in saved {
            let (name, hidden) = match e.strip_prefix('!') {
                Some(n) => (n, true),
                None => (e.as_str(), false),
            };
            if let Some(a) = base.iter().find(|a| a.label == name) {
                if !out.iter().any(|(o, _)| std::ptr::eq(*o, *a)) {
                    out.push((a, hidden));
                }
            }
        }
    }
    for a in base {
        if !out.iter().any(|(o, _)| std::ptr::eq(*o, a)) {
            out.push((a, false));
        }
    }
    out
}

pub fn layout_key(c: usize, mode: Mode) -> String {
    format!("{}.{}", CAT_KEYS[c.min(6)], mode.key())
}

pub fn human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b < KB {
        format!("{bytes} B")
    } else if b < KB * KB {
        format!("{:.0} KB", b / KB)
    } else if b < KB * KB * KB {
        format!("{:.1} MB", b / KB / KB)
    } else {
        format!("{:.1} GB", b / KB / KB / KB)
    }
}

/// Ruta que no pisa nada existente: "foto.png", "foto (1).png", ...
fn unique(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let name = |n: &str| if ext.is_empty() { n.to_string() } else { format!("{n}.{ext}") };
    let mut p = dir.join(name(stem));
    let mut i = 1;
    while p.exists() {
        p = dir.join(name(&format!("{stem} ({i})")));
        i += 1;
    }
    p
}

fn stem_of(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "archivo".into())
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "archivo".into())
}

fn dir_of(p: &Path) -> PathBuf {
    p.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| PathBuf::from("."))
}

fn err<E: ToString>(e: E) -> String {
    e.to_string()
}

fn finish(done: Vec<PathBuf>, first_error: Option<String>) -> R {
    if done.is_empty() {
        Err(first_error.unwrap_or_else(|| "No hay nada que procesar".into()))
    } else {
        Ok(Outcome::Files(done))
    }
}

// ------------------------------------------------------------------ imágenes

/// Aplana la transparencia sobre blanco (JPG y PDF no tienen alfa).
fn flatten(img: &DynamicImage) -> image::RgbImage {
    let rgba = img.to_rgba8();
    let mut out = image::RgbImage::new(rgba.width(), rgba.height());
    for (x, y, p) in rgba.enumerate_pixels() {
        let a = p[3] as u32;
        let blend = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
        out.put_pixel(x, y, image::Rgb([blend(p[0]), blend(p[1]), blend(p[2])]));
    }
    out
}

fn encode_jpeg(img: &DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality);
    DynamicImage::ImageRgb8(flatten(img)).write_with_encoder(enc).map_err(err)?;
    Ok(buf)
}

fn save_image(img: &DynamicImage, out: &Path, quality: u8) -> Result<(), String> {
    match ext_of(out).as_str() {
        "jpg" | "jpeg" | "jfif" => {
            let file = BufWriter::new(File::create(out).map_err(err)?);
            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(file, quality);
            DynamicImage::ImageRgb8(flatten(img)).write_with_encoder(enc).map_err(err)
        }
        _ => DynamicImage::ImageRgba8(img.to_rgba8()).save(out).map_err(err),
    }
}

fn images(files: &[PathBuf]) -> impl Iterator<Item = &PathBuf> {
    files.iter().filter(|f| kind_of(f) == Kind::Image)
}

/// Plantilla: transforma cada imagen y la guarda como "nombre (sufijo).ext".
fn transform(files: &[PathBuf], suffix: &str, force_ext: Option<&str>, quality: u8, op: impl Fn(DynamicImage) -> DynamicImage) -> R {
    let (mut done, mut first_error) = (vec![], None);
    for f in images(files) {
        let ext = force_ext.map(|e| e.to_string()).unwrap_or_else(|| ext_of(f));
        let out = unique(&dir_of(f), &format!("{} ({suffix})", stem_of(f)), &ext);
        match image::open(f).map_err(err).and_then(|img| save_image(&op(img), &out, quality)) {
            Ok(()) => done.push(out),
            Err(e) => first_error = first_error.or(Some(format!("{}: {e}", name_of(f)))),
        }
    }
    finish(done, first_error)
}

fn convert(files: &[PathBuf], ext: &str) -> R {
    let (mut done, mut first_error) = (vec![], None);
    for f in images(files) {
        let out = unique(&dir_of(f), &stem_of(f), ext);
        match image::open(f).map_err(err).and_then(|img| save_image(&img, &out, 92)) {
            Ok(()) => done.push(out),
            Err(e) => first_error = first_error.or(Some(format!("{}: {e}", name_of(f)))),
        }
    }
    finish(done, first_error)
}

fn resize(files: &[PathBuf], pct: &str) -> R {
    let p: u32 = pct.parse().unwrap_or(50).clamp(1, 100);
    transform(files, &format!("{p}%"), None, 92, |img| {
        let (w, h) = ((img.width() * p / 100).max(1), (img.height() * p / 100).max(1));
        img.resize_exact(w, h, FilterType::Lanczos3)
    })
}

fn rotate(files: &[PathBuf], how: &str) -> R {
    let (suffix, how) = match how {
        "l90" => ("izquierda", 1),
        "r180" => ("180", 2),
        "fh" => ("volteada H", 3),
        "fv" => ("volteada V", 4),
        _ => ("derecha", 0),
    };
    transform(files, suffix, None, 95, move |img| match how {
        1 => img.rotate270(),
        2 => img.rotate180(),
        3 => img.fliph(),
        4 => img.flipv(),
        _ => img.rotate90(),
    })
}

fn grayscale(files: &[PathBuf], _: &str) -> R {
    transform(files, "bn", None, 92, |img| img.grayscale())
}

fn strip_metadata(files: &[PathBuf], _: &str) -> R {
    transform(files, "sin metadatos", None, 95, |img| img)
}

/// Comprime a JPG por debajo de N KB bajando calidad y, si hace falta, tamaño.
fn compress(files: &[PathBuf], kb: &str) -> R {
    let limit = kb.parse::<usize>().unwrap_or(1024) * 1024;
    let (mut done, mut first_error) = (vec![], None);
    for f in images(files) {
        let result = (|| -> Result<PathBuf, String> {
            let img = image::open(f).map_err(err)?;
            for scale in [1.0f32, 0.85, 0.7, 0.55, 0.4, 0.3, 0.2] {
                let cur = if scale < 1.0 {
                    img.resize_exact(((img.width() as f32 * scale) as u32).max(1), ((img.height() as f32 * scale) as u32).max(1), FilterType::Lanczos3)
                } else {
                    img.clone()
                };
                for q in [88u8, 78, 68, 58, 48, 38, 28] {
                    let bytes = encode_jpeg(&cur, q)?;
                    if bytes.len() <= limit {
                        let out = unique(&dir_of(f), &format!("{} ({kb} KB)", stem_of(f)), "jpg");
                        fs::write(&out, bytes).map_err(err)?;
                        return Ok(out);
                    }
                }
            }
            Err("No se pudo llegar a ese tamaño".into())
        })();
        match result {
            Ok(p) => done.push(p),
            Err(e) => first_error = first_error.or(Some(format!("{}: {e}", name_of(f)))),
        }
    }
    finish(done, first_error)
}

// ------------------------------------------------------------------ PDF (escritor mínimo)

/// Cada página lleva un JPEG: (bytes, ancho, alto) en píxeles.
fn write_pdf(pages: &[(Vec<u8>, u32, u32)], out: &Path) -> Result<(), String> {
    let mut buf: Vec<u8> = b"%PDF-1.4\n".to_vec();
    let mut offsets: Vec<usize> = vec![];
    let n = pages.len();

    let kids: String = (0..n).map(|i| format!("{} 0 R", 3 + 3 * i)).collect::<Vec<_>>().join(" ");
    offsets.push(buf.len());
    buf.extend(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offsets.push(buf.len());
    buf.extend(format!("2 0 obj\n<< /Type /Pages /Kids [{kids}] /Count {n} >>\nendobj\n").into_bytes());

    for (i, (jpeg, w, h)) in pages.iter().enumerate() {
        let (pw, ph) = (*w as f32 * 0.75, *h as f32 * 0.75); // 96 ppp -> puntos
        let (page, content, image) = (3 + 3 * i, 4 + 3 * i, 5 + 3 * i);
        offsets.push(buf.len());
        buf.extend(
            format!(
                "{page} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /XObject << /Im0 {image} 0 R >> >> /Contents {content} 0 R >>\nendobj\n"
            )
            .into_bytes(),
        );
        let stream = format!("q {pw:.2} 0 0 {ph:.2} 0 0 cm /Im0 Do Q");
        offsets.push(buf.len());
        buf.extend(format!("{content} 0 obj\n<< /Length {} >>\nstream\n{stream}\nendstream\nendobj\n", stream.len()).into_bytes());
        offsets.push(buf.len());
        buf.extend(
            format!(
                "{image} 0 obj\n<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
                jpeg.len()
            )
            .into_bytes(),
        );
        buf.extend(jpeg);
        buf.extend(b"\nendstream\nendobj\n");
    }

    let xref = buf.len();
    buf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).into_bytes());
    for o in &offsets {
        buf.extend(format!("{o:010} 00000 n \n").into_bytes());
    }
    buf.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).into_bytes());
    let mut f = File::create(out).map_err(err)?;
    f.write_all(&buf).map_err(err)
}

fn page_of(path: &Path) -> Result<(Vec<u8>, u32, u32), String> {
    let img = image::open(path).map_err(err)?;
    Ok((encode_jpeg(&img, 90)?, img.width(), img.height()))
}

fn image_to_pdf(files: &[PathBuf], _: &str) -> R {
    let (mut done, mut first_error) = (vec![], None);
    for f in images(files) {
        let out = unique(&dir_of(f), &stem_of(f), "pdf");
        match page_of(f).and_then(|p| write_pdf(&[p], &out)) {
            Ok(()) => done.push(out),
            Err(e) => first_error = first_error.or(Some(format!("{}: {e}", name_of(f)))),
        }
    }
    finish(done, first_error)
}

fn merge_pdf(files: &[PathBuf], _: &str) -> R {
    let first = images(files).next().ok_or("No hay imágenes")?;
    let pages = images(files).map(|f| page_of(f)).collect::<Result<Vec<_>, _>>()?;
    let out = unique(&dir_of(first), &format!("{} (unido)", stem_of(first)), "pdf");
    write_pdf(&pages, &out)?;
    Ok(Outcome::Files(vec![out]))
}

// ------------------------------------------------------------------ comprimidos

fn extract(files: &[PathBuf], _: &str) -> R {
    let (mut done, mut first_error) = (vec![], None);
    for f in files.iter().filter(|f| kind_of(f) == Kind::Archive) {
        let stem = stem_of(f);
        let stem = stem.strip_suffix(".tar").unwrap_or(&stem).to_string();
        let dest = unique(&dir_of(f), &stem, "");
        let result: Result<(), String> = (|| {
            match ext_of(f).as_str() {
                "zip" => {
                    zip::ZipArchive::new(File::open(f).map_err(err)?).map_err(err)?.extract(&dest).map_err(err)?;
                }
                "tar" => {
                    fs::create_dir_all(&dest).map_err(err)?;
                    tar::Archive::new(File::open(f).map_err(err)?).unpack(&dest).map_err(err)?;
                }
                "tgz" => {
                    fs::create_dir_all(&dest).map_err(err)?;
                    tar::Archive::new(flate2::read::GzDecoder::new(File::open(f).map_err(err)?)).unpack(&dest).map_err(err)?;
                }
                _ => {
                    // .gz: tar.gz si el nombre interior acaba en .tar; si no, un solo archivo
                    let is_tar = stem_of(f).ends_with(".tar");
                    let gz = flate2::read::GzDecoder::new(File::open(f).map_err(err)?);
                    if is_tar {
                        fs::create_dir_all(&dest).map_err(err)?;
                        tar::Archive::new(gz).unpack(&dest).map_err(err)?;
                    } else {
                        let single = unique(&dir_of(f), &stem_of(f), "");
                        let mut gz = gz;
                        std::io::copy(&mut gz, &mut File::create(&single).map_err(err)?).map_err(err)?;
                        return Ok(());
                    }
                }
            }
            Ok(())
        })();
        match result {
            Ok(()) => done.push(dest),
            Err(e) => first_error = first_error.or(Some(format!("{}: {e}", name_of(f)))),
        }
    }
    finish(done, first_error)
}

fn add_to_zip(z: &mut zip::ZipWriter<File>, path: &Path, name: &str, opts: zip::write::SimpleFileOptions) -> Result<(), String> {
    if path.is_dir() {
        for entry in fs::read_dir(path).map_err(err)? {
            let entry = entry.map_err(err)?;
            add_to_zip(z, &entry.path(), &format!("{name}/{}", entry.file_name().to_string_lossy()), opts)?;
        }
    } else {
        z.start_file(name, opts).map_err(err)?;
        std::io::copy(&mut File::open(path).map_err(err)?, z).map_err(err)?;
    }
    Ok(())
}

fn zip_files(files: &[PathBuf], _: &str) -> R {
    let first = files.first().ok_or("No hay archivos")?;
    let stem = if files.len() == 1 { stem_of(first) } else { "Archivo".to_string() };
    let out = unique(&dir_of(first), &stem, "zip");
    let mut z = zip::ZipWriter::new(File::create(&out).map_err(err)?);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for f in files {
        add_to_zip(&mut z, f, &name_of(f), opts)?;
    }
    z.finish().map_err(err)?;
    Ok(Outcome::Files(vec![out]))
}

// ------------------------------------------------------------------ acciones generales

fn copy_path(files: &[PathBuf], how: &str) -> R {
    let text = files
        .iter()
        .map(|p| if how == "name" { name_of(p) } else { p.display().to_string() })
        .collect::<Vec<_>>()
        .join("\r\n");
    sys::set_clipboard(&text)?;
    Ok(Outcome::Message(if how == "name" { "Nombre copiado" } else { "Ruta copiada" }.into()))
}

fn show_in_folder(files: &[PathBuf], _: &str) -> R {
    sys::reveal(files.first().ok_or("No hay archivos")?)?;
    Ok(Outcome::Message("Abierto en el Explorador".into()))
}

fn terminal(files: &[PathBuf], _: &str) -> R {
    let first = files.first().ok_or("No hay archivos")?;
    let dir = if first.is_dir() { first.clone() } else { dir_of(first) };
    sys::terminal(&dir)?;
    Ok(Outcome::Message("Terminal abierta".into()))
}

fn wallpaper(files: &[PathBuf], _: &str) -> R {
    let first = images(files).next().ok_or("No hay imágenes")?;
    sys::wallpaper(first)?;
    Ok(Outcome::Message("Fondo de pantalla cambiado".into()))
}

fn known_folder(name: &str) -> Result<PathBuf, String> {
    let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).map_err(err)?;
    Ok(PathBuf::from(home).join(name))
}

fn copy_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    if src.is_dir() {
        fs::create_dir_all(dst).map_err(err)?;
        for e in fs::read_dir(src).map_err(err)? {
            let e = e.map_err(err)?;
            copy_recursive(&e.path(), &dst.join(e.file_name()))?;
        }
    } else {
        fs::copy(src, dst).map_err(err)?;
    }
    Ok(())
}

fn transfer(files: &[PathBuf], folder: &str, remove: bool) -> R {
    let dest_dir = known_folder(folder)?;
    fs::create_dir_all(&dest_dir).map_err(err)?;
    let mut done = vec![];
    for f in files {
        let dest = unique(&dest_dir, &stem_of(f), &ext_of(f));
        if remove && fs::rename(f, &dest).is_ok() {
            done.push(dest);
            continue;
        }
        copy_recursive(f, &dest)?;
        if remove {
            if f.is_dir() { fs::remove_dir_all(f) } else { fs::remove_file(f) }.map_err(err)?;
        }
        done.push(dest);
    }
    finish(done, None)
}

fn copy_to(files: &[PathBuf], folder: &str) -> R {
    transfer(files, folder, false)
}

fn move_to(files: &[PathBuf], folder: &str) -> R {
    transfer(files, folder, true)
}

// ------------------------------------------------------------------ partes que solo existen en Windows

#[cfg(windows)]
mod sys {
    use super::err;
    use std::os::windows::process::CommandExt;
    use std::path::Path;

    pub fn set_clipboard(text: &str) -> Result<(), String> {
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

    pub fn reveal(p: &Path) -> Result<(), String> {
        std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", p.display())).spawn().map_err(err)?;
        Ok(())
    }

    pub fn terminal(dir: &Path) -> Result<(), String> {
        std::process::Command::new("cmd").raw_arg(format!("/c start \"\" /D \"{}\" cmd.exe", dir.display())).spawn().map_err(err)?;
        Ok(())
    }

    pub fn wallpaper(p: &Path) -> Result<(), String> {
        use windows::core::HSTRING;
        use windows::Win32::UI::WindowsAndMessaging::*;
        let path = HSTRING::from(p.as_os_str());
        unsafe {
            SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, Some(path.as_ptr() as *mut _), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE).map_err(err)
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use std::path::Path;
    pub fn set_clipboard(_: &str) -> Result<(), String> { Err("Solo en Windows".into()) }
    pub fn reveal(_: &Path) -> Result<(), String> { Err("Solo en Windows".into()) }
    pub fn terminal(_: &Path) -> Result<(), String> { Err("Solo en Windows".into()) }
    pub fn wallpaper(_: &Path) -> Result<(), String> { Err("Solo en Windows".into()) }
}
