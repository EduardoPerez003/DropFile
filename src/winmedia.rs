//! Lo que Windows ya sabe hacer: leer HEIC/AVIF/RAW, dibujar PDF, convertir vídeo y audio,
//! y pasar documentos de Office a PDF. Todo con las propias APIs del sistema.

use std::os::windows::process::CommandExt;
use std::path::Path;

use windows::core::{Interface, HSTRING};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat};
use windows::Media::Editing::{MediaClip, MediaComposition, VideoFramePrecision};
use windows::Media::MediaProperties::{AudioEncodingQuality, MediaEncodingProfile, VideoEncodingQuality};
use windows::Media::Transcoding::MediaTranscoder;
use windows::Storage::Streams::{Buffer, DataReader, IBuffer, IRandomAccessStream, InMemoryRandomAccessStream};
use windows::Storage::{CreationCollisionOption, FileAccessMode, StorageFile, StorageFolder};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

fn e<T: ToString>(x: T) -> String {
    x.to_string()
}

fn init() {
    // varias veces es inofensivo: solo avisa de que ya estaba iniciado
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
}

fn file(p: &Path) -> Result<StorageFile, String> {
    let full = std::fs::canonicalize(p).map_err(e)?;
    let s = full.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    StorageFile::GetFileFromPathAsync(&HSTRING::from(s)).map_err(e)?.get().map_err(e)
}

fn new_file(p: &Path) -> Result<StorageFile, String> {
    let dir = p.parent().ok_or("Ruta no válida")?;
    let full = std::fs::canonicalize(dir).map_err(e)?;
    let s = full.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let folder = StorageFolder::GetFolderFromPathAsync(&HSTRING::from(s)).map_err(e)?.get().map_err(e)?;
    let name = p.file_name().ok_or("Nombre no válido")?.to_string_lossy().to_string();
    folder.CreateFileAsync(&HSTRING::from(name), CreationCollisionOption::ReplaceExisting).map_err(e)?.get().map_err(e)
}

fn read_buffer(b: &IBuffer) -> Result<Vec<u8>, String> {
    let n = b.Length().map_err(e)? as usize;
    let mut v = vec![0u8; n];
    let r = DataReader::FromBuffer(b).map_err(e)?;
    r.ReadBytes(&mut v).map_err(e)?;
    Ok(v)
}

fn read_stream(s: &InMemoryRandomAccessStream) -> Result<Vec<u8>, String> {
    let size = s.Size().map_err(e)? as u32;
    let r = DataReader::CreateDataReader(&s.GetInputStreamAt(0).map_err(e)?).map_err(e)?;
    r.LoadAsync(size).map_err(e)?.get().map_err(e)?;
    let mut v = vec![0u8; size as usize];
    r.ReadBytes(&mut v).map_err(e)?;
    Ok(v)
}

/// RGBA de cualquier imagen que Windows sepa leer (HEIC, AVIF, JPEG XL, RAW...).
fn decode_stream(stream: &IRandomAccessStream) -> Result<(u32, u32, Vec<u8>), String> {
    let dec = BitmapDecoder::CreateAsync(stream).map_err(e)?.get().map_err(|_| "Windows no tiene el códec de este formato".to_string())?;
    let bmp = dec
        .GetSoftwareBitmapConvertedAsync(BitmapPixelFormat::Rgba8, BitmapAlphaMode::Straight)
        .map_err(e)?
        .get()
        .map_err(e)?;
    let (w, h) = (bmp.PixelWidth().map_err(e)? as u32, bmp.PixelHeight().map_err(e)? as u32);
    let buf = Buffer::Create(w * h * 4).map_err(e)?;
    let ib: IBuffer = buf.cast().map_err(e)?;
    bmp.CopyToBuffer(&ib).map_err(e)?;
    ib.SetLength(w * h * 4).map_err(e)?;
    Ok((w, h, read_buffer(&ib)?))
}

pub fn decode(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    init();
    let f = file(path)?;
    let stream = f.OpenAsync(FileAccessMode::Read).map_err(e)?.get().map_err(e)?;
    decode_stream(&stream.cast().map_err(e)?)
}

/// Dibuja cada página del PDF como PNG y se la pasa a `f` (número de página, bytes).
pub fn render_pdf(path: &Path, f: &mut dyn FnMut(usize, Vec<u8>) -> Result<(), String>) -> Result<(), String> {
    init();
    let doc = PdfDocument::LoadFromFileAsync(&file(path)?).map_err(e)?.get().map_err(|_| "PDF protegido o dañado".to_string())?;
    let n = doc.PageCount().map_err(e)?;
    for i in 0..n {
        let page = doc.GetPage(i).map_err(e)?;
        let size = page.Size().map_err(e)?;
        let opts = PdfPageRenderOptions::new().map_err(e)?;
        // páginas a 192 ppp, sin pasar de 4000 px
        let w = ((size.Width * 2.0).round() as u32).clamp(200, 4000);
        opts.SetDestinationWidth(w).map_err(e)?;
        let stream = InMemoryRandomAccessStream::new().map_err(e)?;
        page.RenderWithOptionsToStreamAsync(&stream, &opts).map_err(e)?.get().map_err(e)?;
        f(i as usize, read_stream(&stream)?)?;
    }
    Ok(())
}

/// Convierte vídeo/audio. `fmt`: mp4, wmv, mp3, m4a, wav, wma, flac.
/// `bitrate` (bps), `channels` y `height` valen 0 para dejar lo que trae el perfil.
pub fn transcode(src: &Path, dst: &Path, fmt: &str, bitrate: u32, channels: u16, height: u32) -> Result<(), String> {
    init();
    let q = |h: u32| match h {
        0 => VideoEncodingQuality::Auto,
        1..=300 => VideoEncodingQuality::Qvga,
        301..=500 => VideoEncodingQuality::Vga,
        501..=800 => VideoEncodingQuality::HD720p,
        _ => VideoEncodingQuality::HD1080p,
    };
    let hq = AudioEncodingQuality::High;
    let profile = match fmt {
        "mp4" => MediaEncodingProfile::CreateMp4(q(height)),
        "wmv" => MediaEncodingProfile::CreateWmv(q(height)),
        "mp3" => MediaEncodingProfile::CreateMp3(hq),
        "m4a" => MediaEncodingProfile::CreateM4a(hq),
        "wav" => MediaEncodingProfile::CreateWav(hq),
        "wma" => MediaEncodingProfile::CreateWma(hq),
        "flac" => MediaEncodingProfile::CreateFlac(hq),
        _ => return Err("Formato no admitido".into()),
    }
    .map_err(e)?;
    if bitrate > 0 || channels > 0 {
        let a = profile.Audio().map_err(e)?;
        if bitrate > 0 {
            a.SetBitrate(bitrate).map_err(e)?;
        }
        if channels > 0 {
            a.SetChannelCount(channels as u32).map_err(e)?;
        }
    }
    let input = file(src)?;
    let output = new_file(dst)?;
    let tc = MediaTranscoder::new().map_err(e)?;
    let prep = tc.PrepareFileTranscodeAsync(&input, &output, &profile).map_err(e)?.get().map_err(e)?;
    if !prep.CanTranscode().map_err(e)? {
        return Err("Windows no puede convertir este archivo (falta el códec)".into());
    }
    prep.TranscodeAsync().map_err(e)?.get().map_err(e)?;
    Ok(())
}

/// Fotogramas RGBA de un vídeo, a `fps`, con ancho máximo y duración máxima (segundos).
pub fn video_frames(path: &Path, fps: u32, max_w: u32, max_secs: u32, f: &mut dyn FnMut(u32, u32, Vec<u8>) -> Result<(), String>) -> Result<(), String> {
    init();
    let clip = MediaClip::CreateFromFileAsync(&file(path)?).map_err(e)?.get().map_err(|_| "No se puede abrir el vídeo".to_string())?;
    let props = clip.GetVideoEncodingProperties().map_err(e)?;
    let (vw, vh) = (props.Width().map_err(e)?.max(2), props.Height().map_err(e)?.max(2));
    let w = vw.min(max_w) & !1;
    let h = ((vh as u64 * w as u64 / vw as u64) as u32) & !1;
    let comp = MediaComposition::new().map_err(e)?;
    comp.Clips().map_err(e)?.Append(&clip).map_err(e)?;
    let total = comp.Duration().map_err(e)?.Duration; // unidades de 100 ns
    let limit = (max_secs as i64) * 10_000_000;
    let end = total.min(limit);
    let step = 10_000_000 / fps as i64;
    let mut t = 0i64;
    while t < end {
        let stream = comp
            .GetThumbnailAsync(windows::Foundation::TimeSpan { Duration: t }, w as i32, h as i32, VideoFramePrecision::NearestFrame)
            .map_err(e)?
            .get()
            .map_err(e)?;
        let (fw, fh, px) = decode_stream(&stream.cast().map_err(e)?)?;
        f(fw, fh, px)?;
        t += step;
    }
    Ok(())
}

fn run_hidden(cmd: &mut std::process::Command) -> Result<std::process::ExitStatus, String> {
    cmd.creation_flags(0x0800_0000).status().map_err(e)
}

/// PDF a Word: Word lo convierte conservando el diseño; si no hay Word, queda solo el texto.
pub fn pdf_to_docx(src: &Path, dst: &Path) -> Result<(), String> {
    let script = "$a=New-Object -ComObject Word.Application; $a.Visible=$false; $a.DisplayAlerts=0; try{ $d=$a.Documents.Open($env:DF_IN,$false,$true); $d.SaveAs2($env:DF_OUT,16); $d.Close(0) } finally { $a.Quit() }";
    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .env("DF_IN", src)
        .env("DF_OUT", dst)
        .stdin(std::process::Stdio::null())
        .creation_flags(0x08000000);
    if matches!(cmd.output(), Ok(o) if o.status.success()) && dst.exists() {
        return Ok(());
    }
    crate::docxpdf::pdf_to_docx(src, dst)
}

/// Word, Excel o PowerPoint a PDF con Office; si no hay Office, con LibreOffice.
pub fn doc_to_pdf(src: &Path, dst: &Path) -> Result<(), String> {
    let ext = src.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    if ext == "cdr" {
        return Err("CorelDRAW: abre el archivo y expórtalo a PDF desde allí".into());
    }
    let script = match ext.as_str() {
        "doc" | "docx" => {
            "$a=New-Object -ComObject Word.Application; $a.Visible=$false; try{ $d=$a.Documents.Open($env:DF_IN,$false,$true); $d.ExportAsFixedFormat($env:DF_OUT,17); $d.Close(0) } finally { $a.Quit() }"
        }
        "xls" | "xlsx" => {
            "$a=New-Object -ComObject Excel.Application; $a.Visible=$false; $a.DisplayAlerts=$false; try{ $b=$a.Workbooks.Open($env:DF_IN,0,$true); $b.ExportAsFixedFormat(0,$env:DF_OUT); $b.Close($false) } finally { $a.Quit() }"
        }
        _ => {
            "$a=New-Object -ComObject PowerPoint.Application; try{ $d=$a.Presentations.Open($env:DF_IN,-1,0,0); $d.SaveAs($env:DF_OUT,32); $d.Close() } finally { $a.Quit() }"
        }
    };
    let mut err = String::new();
    {
        let mut cmd = std::process::Command::new("powershell");
        cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
            .env("DF_IN", src)
            .env("DF_OUT", dst)
            .stdin(std::process::Stdio::null())
            .creation_flags(0x08000000);
        match cmd.output() {
            Ok(o) if o.status.success() && dst.exists() => return Ok(()),
            Ok(o) => err = String::from_utf8_lossy(&o.stderr).lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().chars().take(120).collect(),
            Err(e) => err = e.to_string(),
        }
    }
    // LibreOffice
    let pf = ["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(|v| std::env::var_os(v)).map(std::path::PathBuf::from);
    let soffice = pf.map(|p| p.join("LibreOffice").join("program").join("soffice.exe")).find(|p| p.exists());
    if let Some(so) = soffice {
        let tmp = std::env::temp_dir().join(format!("dropfile-doc-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let done = run_hidden(std::process::Command::new(&so).args(["--headless", "--convert-to", "pdf", "--outdir"]).arg(&tmp).arg(src)).map(|s| s.success()).unwrap_or(false);
        let made = tmp.join(format!("{}.pdf", src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()));
        let moved = done && std::fs::copy(&made, dst).is_ok();
        let _ = std::fs::remove_dir_all(&tmp);
        if moved {
            return Ok(());
        }
    }
    if matches!(ext.as_str(), "docx") {
        // sin Office ni LibreOffice: PDF de solo texto
        if crate::docxpdf::docx_to_pdf(src, dst).is_ok() {
            return Ok(());
        }
    }
    Err(format!("Hace falta Microsoft Office o LibreOffice instalado ({err})"))
}
