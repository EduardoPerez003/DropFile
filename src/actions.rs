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
const PDF: &[Kind] = &[Kind::Pdf];
const VID: &[Kind] = &[Kind::Video];
const AUD: &[Kind] = &[Kind::Audio];
const DOC: &[Kind] = &[Kind::Doc];
const ANY: &[Kind] = &[];

const AUDIO_FORMATS: &[(&str, &str)] = &[("MP3", "mp3"), ("M4A", "m4a"), ("WAV", "wav"), ("WMA", "wma"), ("FLAC", "flac")];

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
    // --- PDF ---
    act!("PNG", Mode::Convert, PDF, pdf_to_images, "png"),
    act!("JPG", Mode::Convert, PDF, pdf_to_images, "jpg"),
    act!("Unir", Mode::Tools, PDF, pdf_merge, ""),
    act!("Dividir", Mode::Tools, PDF, pdf_split, ""),
    act!("Girar", Mode::Tools, PDF, pdf_rotate, "90", &[("Derecha", "90"), ("Izquierda", "270"), ("180°", "180")]),
    act!("Comprimir", Mode::Tools, PDF, pdf_compress, ""),
    // --- Vídeo ---
    act!("MP4", Mode::Convert, VID, video_to, "mp4"),
    act!("WMV", Mode::Convert, VID, video_to, "wmv"),
    act!("GIF", Mode::Convert, VID, video_to_gif, ""),
    act!("Audio", Mode::Convert, VID, audio_to, "mp3", AUDIO_FORMATS),
    act!("Comprimir", Mode::Tools, VID, video_compress, "720", &[("1080p", "1080"), ("720p", "720"), ("480p", "480"), ("240p", "240")]),
    // --- Audio ---
    act!("MP3", Mode::Convert, AUD, audio_to, "mp3"),
    act!("M4A", Mode::Convert, AUD, audio_to, "m4a"),
    act!("WAV", Mode::Convert, AUD, audio_to, "wav"),
    act!("WMA", Mode::Convert, AUD, audio_to, "wma"),
    act!("FLAC", Mode::Convert, AUD, audio_to, "flac"),
    act!("Comprimir", Mode::Tools, AUD, audio_compress, "96", &[("128 kbps", "128"), ("96 kbps", "96"), ("64 kbps", "64"), ("32 kbps", "32")]),
    act!("Mono / Estéreo", Mode::Tools, AUD, audio_channels, "1", &[("Mono", "1"), ("Estéreo", "2")]),
    // --- Documentos ---
    act!("PDF", Mode::Convert, DOC, doc_to_pdf, ""),
    act!("DOCX", Mode::Convert, PDF, pdf_to_docx, ""),
    // --- Comprimidos ---
    act!("ZIP", Mode::Convert, ARC, repack, "zip"),
    act!("TAR", Mode::Convert, ARC, repack, "tar"),
    act!("TAR.GZ", Mode::Convert, ARC, repack, "tar.gz"),
    act!("Extraer", Mode::Tools, ARC, extract, ""),
    // --- Acciones: cualquier archivo ---
    act!("Copiar ruta", Mode::Actions, ANY, copy_path, "full", &[("Ruta", "full"), ("Nombre", "name")]),
    act!("Mostrar", Mode::Actions, ANY, show_in_folder, ""),
    act!("Copiar a", Mode::Actions, ANY, copy_to, "Desktop", FOLDERS),
    act!("Mover a", Mode::Actions, ANY, move_to, "Desktop", FOLDERS),
    act!("Archivar", Mode::Actions, ANY, archive, "zip", &[("ZIP", "zip"), ("TAR", "tar"), ("TAR.GZ", "tar.gz"), ("GZ", "gz")]),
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
        "png" | "jpg" | "jpeg" | "jfif" | "webp" | "bmp" | "gif" | "tif" | "tiff" | "ico" | "svg" | "heic" | "heif" | "avif" | "jxl" | "cr2" | "cr3" | "nef" | "arw" | "dng" | "orf" | "rw2" => Kind::Image,
        "pdf" => Kind::Pdf,
        "mp4" | "m4v" | "mov" | "wmv" | "avi" | "mkv" | "webm" => Kind::Video,
        "mp3" | "wav" | "m4a" | "flac" | "wma" | "aac" | "ogg" => Kind::Audio,
        "zip" | "tar" | "gz" | "tgz" => Kind::Archive,
        "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "cdr" => Kind::Doc,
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

/// Abre una imagen: formatos propios, SVG, y lo que Windows sepa leer (HEIC, AVIF, RAW...).
fn load_image(path: &Path) -> Result<DynamicImage, String> {
    match ext_of(path).as_str() {
        "svg" => render_svg(path),
        "heic" | "heif" | "avif" | "jxl" | "cr2" | "cr3" | "nef" | "arw" | "dng" | "orf" | "rw2" => {
            let (w, h, px) = winmedia::decode(path)?;
            image::RgbaImage::from_raw(w, h, px).map(DynamicImage::ImageRgba8).ok_or_else(|| "Imagen no válida".to_string())
        }
        _ => image::open(path).map_err(err),
    }
}

fn render_svg(path: &Path) -> Result<DynamicImage, String> {
    let data = fs::read(path).map_err(err)?;
    let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default()).map_err(err)?;
    let size = tree.size();
    // al menos 1024 px en el lado mayor, para que el vector no salga borroso
    let scale = (1024.0 / size.width().max(size.height())).max(1.0).min(8.0);
    let (w, h) = ((size.width() * scale).ceil().max(1.0) as u32, (size.height() * scale).ceil().max(1.0) as u32);
    let mut pix = resvg::tiny_skia::Pixmap::new(w, h).ok_or("SVG demasiado grande")?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pix.as_mut());
    let mut img = image::RgbaImage::new(w, h);
    for (dst, src) in img.pixels_mut().zip(pix.pixels()) {
        let c = src.demultiply();
        *dst = image::Rgba([c.red(), c.green(), c.blue(), c.alpha()]);
    }
    Ok(DynamicImage::ImageRgba8(img))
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
        match load_image(f).and_then(|img| save_image(&op(img), &out, quality)) {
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
        match load_image(f).and_then(|img| save_image(&img, &out, 92)) {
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
            let img = load_image(f)?;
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
    let img = load_image(path)?;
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

/// Empaqueta `items` en `out_dir/<stem>.<fmt>`.
fn pack_into(items: &[PathBuf], fmt: &str, out_dir: &Path, stem: &str) -> Result<PathBuf, String> {
    let first = items.first().ok_or("No hay archivos")?;
    match fmt {
        "zip" => {
            let out = unique(out_dir, stem, "zip");
            let mut z = zip::ZipWriter::new(File::create(&out).map_err(err)?);
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            for f in items {
                add_to_zip(&mut z, f, &name_of(f), opts)?;
            }
            z.finish().map_err(err)?;
            Ok(out)
        }
        "tar" | "tar.gz" => {
            let out = unique(out_dir, stem, fmt);
            let file = BufWriter::new(File::create(&out).map_err(err)?);
            let add = |b: &mut tar::Builder<Box<dyn Write>>| -> Result<(), String> {
                for f in items {
                    if f.is_dir() {
                        b.append_dir_all(name_of(f), f).map_err(err)?;
                    } else {
                        b.append_path_with_name(f, name_of(f)).map_err(err)?;
                    }
                }
                b.finish().map_err(err)
            };
            let sink: Box<dyn Write> = if fmt == "tar" {
                Box::new(file)
            } else {
                Box::new(flate2::write::GzEncoder::new(file, flate2::Compression::default()))
            };
            let mut b = tar::Builder::new(sink);
            add(&mut b)?;
            // cierra el compresor para que escriba el final
            drop(b.into_inner().map_err(err)?);
            Ok(out)
        }
        "gz" => {
            if items.len() != 1 || first.is_dir() {
                return Err("GZ comprime un solo archivo; para varios usa TAR.GZ".into());
            }
            let out = unique(out_dir, &name_of(first), "gz");
            let mut enc = flate2::write::GzEncoder::new(BufWriter::new(File::create(&out).map_err(err)?), flate2::Compression::default());
            std::io::copy(&mut File::open(first).map_err(err)?, &mut enc).map_err(err)?;
            enc.finish().map_err(err)?;
            Ok(out)
        }
        _ => Err("Formato no admitido".into()),
    }
}

fn archive(files: &[PathBuf], fmt: &str) -> R {
    let first = files.first().ok_or("No hay archivos")?;
    let stem = if files.len() == 1 { stem_of(first) } else { "Archivo".to_string() };
    Ok(Outcome::Files(vec![pack_into(files, fmt, &dir_of(first), &stem)?]))
}

/// Descomprime en `dest` (para convertir entre formatos).
fn unpack(f: &Path, dest: &Path) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(err)?;
    let open = || File::open(f).map_err(err);
    match ext_of(f).as_str() {
        "zip" => zip::ZipArchive::new(open()?).map_err(err)?.extract(dest).map_err(err),
        "tar" => tar::Archive::new(open()?).unpack(dest).map_err(err),
        "tgz" => tar::Archive::new(flate2::read::GzDecoder::new(open()?)).unpack(dest).map_err(err),
        _ => {
            let gz = flate2::read::GzDecoder::new(open()?);
            if stem_of(f).ends_with(".tar") {
                tar::Archive::new(gz).unpack(dest).map_err(err)
            } else {
                let mut gz = gz;
                std::io::copy(&mut gz, &mut File::create(dest.join(stem_of(f))).map_err(err)?).map_err(err)?;
                Ok(())
            }
        }
    }
}

/// ZIP <-> TAR <-> TAR.GZ: descomprime en una carpeta temporal y vuelve a empaquetar.
fn repack(files: &[PathBuf], fmt: &str) -> R {
    let (mut done, mut first_error) = (vec![], None);
    for (i, f) in files.iter().filter(|f| kind_of(f) == Kind::Archive).enumerate() {
        let tmp = std::env::temp_dir().join(format!("dropfile-{}-{i}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let result = (|| {
            unpack(f, &tmp)?;
            let items: Vec<PathBuf> = fs::read_dir(&tmp).map_err(err)?.filter_map(|e| e.ok().map(|e| e.path())).collect();
            let stem = stem_of(f);
            let stem = stem.strip_suffix(".tar").unwrap_or(&stem).to_string();
            pack_into(&items, fmt, &dir_of(f), &stem)
        })();
        let _ = fs::remove_dir_all(&tmp);
        match result {
            Ok(out) => done.push(out),
            Err(e) => first_error = first_error.or(Some(format!("{}: {e}", name_of(f)))),
        }
    }
    finish(done, first_error)
}

// ------------------------------------------------------------------ PDF existentes

fn pdfs(files: &[PathBuf]) -> impl Iterator<Item = &PathBuf> {
    files.iter().filter(|f| kind_of(f) == Kind::Pdf)
}

/// Copia a cada página lo que hereda de sus nodos padre (tamaño, recursos, giro).
fn flatten_inherited(doc: &mut lopdf::Document) {
    use lopdf::Object;
    let ids: Vec<_> = doc.get_pages().into_values().collect();
    for id in ids {
        for key in [&b"Resources"[..], b"MediaBox", b"CropBox", b"Rotate"] {
            let mut cur = id;
            let mut found = None;
            for _ in 0..32 {
                let Ok(d) = doc.get_dictionary(cur) else { break };
                if let Ok(v) = d.get(key) {
                    found = Some(v.clone());
                    break;
                }
                match d.get(b"Parent").and_then(Object::as_reference) {
                    Ok(p) => cur = p,
                    Err(_) => break,
                }
            }
            if let (Some(v), Ok(page)) = (found, doc.get_dictionary_mut(id)) {
                if !page.has(key) {
                    page.set(key.to_vec(), v);
                }
            }
        }
    }
}

fn pdf_merge(files: &[PathBuf], _: &str) -> R {
    use lopdf::{Document, Object};
    use std::collections::BTreeMap;
    let list: Vec<&PathBuf> = pdfs(files).collect();
    if list.len() < 2 {
        return Err("Selecciona al menos dos PDF para unirlos".into());
    }
    let mut max_id = 1;
    let mut page_objs: BTreeMap<lopdf::ObjectId, Object> = BTreeMap::new();
    let mut objects: BTreeMap<lopdf::ObjectId, Object> = BTreeMap::new();
    for f in &list {
        let mut d = Document::load(f).map_err(|e| format!("{}: {e}", name_of(f)))?;
        flatten_inherited(&mut d);
        d.renumber_objects_with(max_id);
        max_id = d.max_id + 1;
        for id in d.get_pages().into_values() {
            if let Ok(o) = d.get_object(id) {
                page_objs.insert(id, o.clone());
            }
        }
        objects.extend(d.objects);
    }
    let mut doc = Document::with_version("1.5");
    for (id, o) in objects {
        match o.type_name().unwrap_or("") {
            "Catalog" | "Pages" | "Page" | "Outlines" | "Outline" => {}
            _ => {
                doc.objects.insert(id, o);
            }
        }
    }
    let pages_id = doc.new_object_id();
    let mut kids = vec![];
    for (id, o) in &page_objs {
        if let Ok(d) = o.as_dict() {
            let mut d = d.clone();
            d.set("Parent", pages_id);
            kids.push(Object::Reference(*id));
            doc.objects.insert(*id, Object::Dictionary(d));
        }
    }
    doc.objects.insert(
        pages_id,
        Object::Dictionary(lopdf::dictionary! { "Type" => "Pages", "Count" => kids.len() as i64, "Kids" => kids }),
    );
    let cat = doc.add_object(lopdf::dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", cat);
    doc.max_id = doc.objects.len() as u32;
    doc.renumber_objects();
    doc.compress();
    let out = unique(&dir_of(list[0]), &format!("{} (unido)", stem_of(list[0])), "pdf");
    doc.save(&out).map_err(err)?;
    Ok(Outcome::Files(vec![out]))
}

fn pdf_split(files: &[PathBuf], _: &str) -> R {
    let (mut done, mut first_error) = (vec![], None);
    for f in pdfs(files) {
        let r: Result<Vec<PathBuf>, String> = (|| {
            let total = lopdf::Document::load(f).map_err(err)?.get_pages().len() as u32;
            if total < 2 {
                return Err("Solo tiene una página".into());
            }
            let dir = unique(&dir_of(f), &format!("{} (páginas)", stem_of(f)), "");
            fs::create_dir_all(&dir).map_err(err)?;
            let mut out = vec![];
            for n in 1..=total {
                let mut d = lopdf::Document::load(f).map_err(err)?;
                let others: Vec<u32> = (1..=total).filter(|p| *p != n).collect();
                d.delete_pages(&others);
                d.prune_objects();
                d.compress();
                let p = dir.join(format!("{} - {n}.pdf", stem_of(f)));
                d.save(&p).map_err(err)?;
                out.push(p);
            }
            Ok(vec![dir])
        })();
        match r {
            Ok(v) => done.extend(v),
            Err(e) => first_error = first_error.or(Some(format!("{}: {e}", name_of(f)))),
        }
    }
    finish(done, first_error)
}

fn pdf_rotate(files: &[PathBuf], deg: &str) -> R {
    let add: i64 = deg.parse().unwrap_or(90);
    let (mut done, mut first_error) = (vec![], None);
    for f in pdfs(files) {
        let r: Result<PathBuf, String> = (|| {
            let mut d = lopdf::Document::load(f).map_err(err)?;
            flatten_inherited(&mut d);
            let ids: Vec<_> = d.get_pages().into_values().collect();
            for id in ids {
                let page = d.get_dictionary_mut(id).map_err(err)?;
                let cur = page.get(b"Rotate").ok().and_then(|o| o.as_i64().ok()).unwrap_or(0);
                page.set("Rotate", (cur + add).rem_euclid(360));
            }
            let out = unique(&dir_of(f), &format!("{} (girado)", stem_of(f)), "pdf");
            d.save(&out).map_err(err)?;
            Ok(out)
        })();
        match r {
            Ok(p) => done.push(p),
            Err(e) => first_error = first_error.or(Some(format!("{}: {e}", name_of(f)))),
        }
    }
    finish(done, first_error)
}

fn pdf_compress(files: &[PathBuf], _: &str) -> R {
    let (mut done, mut first_error) = (vec![], None);
    for f in pdfs(files) {
        let r: Result<PathBuf, String> = (|| {
            let mut d = lopdf::Document::load(f).map_err(err)?;
            d.prune_objects();
            d.delete_zero_length_streams();
            d.renumber_objects();
            d.compress();
            let out = unique(&dir_of(f), &format!("{} (comprimido)", stem_of(f)), "pdf");
            d.save(&out).map_err(err)?;
            Ok(out)
        })();
        match r {
            Ok(p) => done.push(p),
            Err(e) => first_error = first_error.or(Some(format!("{}: {e}", name_of(f)))),
        }
    }
    finish(done, first_error)
}

/// Cada página del PDF como imagen (la dibuja Windows).
fn pdf_to_images(files: &[PathBuf], ext: &str) -> R {
    let (mut done, mut first_error) = (vec![], None);
    for f in pdfs(files) {
        let multi_dir = dir_of(f);
        let mut pages: Vec<(usize, Vec<u8>)> = vec![];
        // se guardan al vuelo; la carpeta solo se crea si hay varias páginas
        let mut folder: Option<PathBuf> = None;
        let mut count = 0usize;
        let r = winmedia::render_pdf(f, &mut |i, png| {
            count = i + 1;
            if i == 0 {
                pages.push((i, png));
                return Ok(());
            }
            if folder.is_none() {
                let dir = unique(&multi_dir, &stem_of(f), "");
                fs::create_dir_all(&dir).map_err(err)?;
                let (_, first) = pages.remove(0);
                save_png_bytes(&first, &dir.join(format!("{} - 1.{ext}", stem_of(f))), ext)?;
                folder = Some(dir);
            }
            let dir = folder.clone().unwrap();
            save_png_bytes(&png, &dir.join(format!("{} - {}.{ext}", stem_of(f), i + 1)), ext)
        });
        let r = r.and_then(|_| match (&folder, pages.pop()) {
            (Some(d), _) => {
                done.push(d.clone());
                Ok(())
            }
            (None, Some((_, png))) => {
                let out = unique(&multi_dir, &stem_of(f), ext);
                save_png_bytes(&png, &out, ext)?;
                done.push(out);
                Ok(())
            }
            _ => Err("El PDF no tiene páginas".to_string()),
        });
        let _ = count;
        if let Err(e) = r {
            first_error = first_error.or(Some(format!("{}: {e}", name_of(f))));
        }
    }
    finish(done, first_error)
}

fn save_png_bytes(png: &[u8], out: &Path, ext: &str) -> Result<(), String> {
    if ext == "png" {
        return fs::write(out, png).map_err(err);
    }
    let img = image::load_from_memory(png).map_err(err)?;
    save_image(&img, out, 90)
}

// ------------------------------------------------------------------ vídeo, audio y documentos (Windows)

fn media_files(files: &[PathBuf], kinds: &[Kind]) -> Vec<PathBuf> {
    files.iter().filter(|f| kinds.contains(&kind_of(f))).cloned().collect()
}

fn each_media(files: &[PathBuf], kinds: &[Kind], suffix: Option<&str>, ext: &str, job: impl Fn(&Path, &Path) -> Result<(), String>) -> R {
    let (mut done, mut first_error) = (vec![], None);
    for f in media_files(files, kinds) {
        let stem = match suffix {
            Some(s) => format!("{} ({s})", stem_of(&f)),
            None => stem_of(&f),
        };
        let out = unique(&dir_of(&f), &stem, ext);
        match job(&f, &out) {
            Ok(()) => done.push(out),
            Err(e) => {
                let _ = fs::remove_file(&out);
                first_error = first_error.or(Some(format!("{}: {e}", name_of(&f))));
            }
        }
    }
    finish(done, first_error)
}

fn video_to(files: &[PathBuf], ext: &str) -> R {
    each_media(files, &[Kind::Video], None, ext, |i, o| winmedia::transcode(i, o, ext, 0, 0, 0))
}

fn video_compress(files: &[PathBuf], height: &str) -> R {
    let h: u32 = height.parse().unwrap_or(720);
    each_media(files, &[Kind::Video], Some("comprimido"), "mp4", |i, o| winmedia::transcode(i, o, "mp4", 0, 0, h))
}

fn audio_to(files: &[PathBuf], ext: &str) -> R {
    each_media(files, &[Kind::Audio, Kind::Video], None, ext, |i, o| winmedia::transcode(i, o, ext, 0, 0, 0))
}

/// Formato de salida al retocar un audio: el mismo si Windows sabe escribirlo.
fn audio_same_ext(f: &Path) -> &'static str {
    match ext_of(f).as_str() {
        "mp3" => "mp3",
        "wav" => "wav",
        "flac" => "flac",
        "wma" => "wma",
        _ => "m4a",
    }
}

fn audio_compress(files: &[PathBuf], kbps: &str) -> R {
    let k: u32 = kbps.parse().unwrap_or(96);
    let (mut done, mut first_error) = (vec![], None);
    for f in media_files(files, &[Kind::Audio]) {
        let ext = audio_same_ext(&f);
        let out = unique(&dir_of(&f), &format!("{} (comprimido)", stem_of(&f)), if ext == "wav" || ext == "flac" { "m4a" } else { ext });
        let fmt = if ext == "wav" || ext == "flac" { "m4a" } else { ext };
        match winmedia::transcode(&f, &out, fmt, k * 1000, 0, 0) {
            Ok(()) => done.push(out),
            Err(e) => {
                let _ = fs::remove_file(&out);
                first_error = first_error.or(Some(format!("{}: {e}", name_of(&f))));
            }
        }
    }
    finish(done, first_error)
}

fn audio_channels(files: &[PathBuf], ch: &str) -> R {
    let c: u16 = ch.parse().unwrap_or(1);
    let (mut done, mut first_error) = (vec![], None);
    for f in media_files(files, &[Kind::Audio]) {
        let ext = audio_same_ext(&f);
        let out = unique(&dir_of(&f), &format!("{} ({})", stem_of(&f), if c == 1 { "mono" } else { "estéreo" }), ext);
        match winmedia::transcode(&f, &out, ext, 0, c, 0) {
            Ok(()) => done.push(out),
            Err(e) => {
                let _ = fs::remove_file(&out);
                first_error = first_error.or(Some(format!("{}: {e}", name_of(&f))));
            }
        }
    }
    finish(done, first_error)
}

fn video_to_gif(files: &[PathBuf], _: &str) -> R {
    each_media(files, &[Kind::Video], None, "gif", |i, o| {
        use image::codecs::gif::{GifEncoder, Repeat};
        use image::{Delay, Frame};
        let mut enc = GifEncoder::new_with_speed(BufWriter::new(File::create(o).map_err(err)?), 15);
        enc.set_repeat(Repeat::Infinite).map_err(err)?;
        let mut n = 0;
        winmedia::video_frames(i, 10, 480, 12, &mut |w, h, px| {
            let img = image::RgbaImage::from_raw(w, h, px).ok_or("Fotograma no válido")?;
            n += 1;
            enc.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(100, 1))).map_err(err)
        })?;
        if n == 0 {
            return Err("No se pudo leer ningún fotograma".into());
        }
        Ok(())
    })
}

fn pdf_to_docx(files: &[PathBuf], _: &str) -> R {
    each_media(files, &[Kind::Pdf], None, "docx", |i, o| winmedia::pdf_to_docx(i, o))
}

fn doc_to_pdf(files: &[PathBuf], _: &str) -> R {
    each_media(files, &[Kind::Doc], None, "pdf", |i, o| winmedia::doc_to_pdf(i, o))
}

#[cfg(windows)]
#[path = "winmedia.rs"]
mod winmedia;

/// En otros sistemas no existe; las pruebas del resto de funciones sí corren.
#[cfg(not(windows))]
mod winmedia {
    use std::path::Path;
    const NO: &str = "Solo disponible en Windows";
    pub fn decode(_: &Path) -> Result<(u32, u32, Vec<u8>), String> { Err(NO.into()) }
    pub fn render_pdf(_: &Path, _: &mut dyn FnMut(usize, Vec<u8>) -> Result<(), String>) -> Result<(), String> { Err(NO.into()) }
    pub fn transcode(_: &Path, _: &Path, _: &str, _: u32, _: u16, _: u32) -> Result<(), String> { Err(NO.into()) }
    pub fn video_frames(_: &Path, _: u32, _: u32, _: u32, _: &mut dyn FnMut(u32, u32, Vec<u8>) -> Result<(), String>) -> Result<(), String> { Err(NO.into()) }
    pub fn doc_to_pdf(_: &Path, _: &Path) -> Result<(), String> { Err(NO.into()) }
    pub fn pdf_to_docx(_: &Path, _: &Path) -> Result<(), String> { Err(NO.into()) }
}

/// Las funciones premium (PDF, vídeo, audio, documentos, conversión de comprimidos y herramientas de imagen) piden licencia.
pub fn is_premium(a: &Action) -> bool {
    a.kinds.iter().any(|k| matches!(k, Kind::Pdf | Kind::Video | Kind::Audio | Kind::Doc))
        || (a.mode == Mode::Convert && a.kinds.contains(&Kind::Archive))
        || (a.mode == Mode::Tools && a.kinds.contains(&Kind::Image))
        || matches!(a.label, "PDF" | "Unir en PDF")
}

/// Lo gratuito que cuenta para el límite diario.
pub fn is_limited(a: &Action) -> bool {
    a.mode == Mode::Convert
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

/// Entrada de la barra de apps: arg vacío = Terminal, si no, la ruta de la app.
pub static LAUNCH: Action = Action { label: "Apps", mode: Mode::Actions, kinds: ANY, run: launch, arg: "", sub: &[] };

fn launch(_: &[PathBuf], arg: &str) -> R {
    if arg.is_empty() {
        sys::terminal(&known_folder("")?)?;
    } else {
        crate::license::open_url(arg);
    }
    Ok(Outcome::Message(String::new()))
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
pub mod sys {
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

    pub fn get_clipboard() -> Result<String, String> {
        use windows::Win32::Foundation::HGLOBAL;
        use windows::Win32::System::DataExchange::*;
        use windows::Win32::System::Memory::*;
        use windows::Win32::System::Ole::CF_UNICODETEXT;
        unsafe {
            OpenClipboard(None).map_err(err)?;
            let result = (|| -> Result<String, String> {
                let h = GetClipboardData(CF_UNICODETEXT.0 as u32).map_err(err)?;
                let g = HGLOBAL(h.0 as _);
                let p = GlobalLock(g) as *const u16;
                if p.is_null() {
                    return Err("Portapapeles vacío".into());
                }
                let mut n = 0;
                while *p.add(n) != 0 && n < 4096 {
                    n += 1;
                }
                let text = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                let _ = GlobalUnlock(g);
                Ok(text)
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
    pub fn get_clipboard() -> Result<String, String> { Err("Solo en Windows".into()) }
    pub fn reveal(_: &Path) -> Result<(), String> { Err("Solo en Windows".into()) }
    pub fn terminal(_: &Path) -> Result<(), String> { Err("Solo en Windows".into()) }
    pub fn wallpaper(_: &Path) -> Result<(), String> { Err("Solo en Windows".into()) }
}
