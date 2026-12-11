//! Plan B para .docx sin Office ni LibreOffice: extrae el texto y escribe un PDF sencillo.
//! shortcut: solo texto (sin imágenes, tablas ni formato), A4 con Helvetica; usar Office/LibreOffice si están.

use std::io::Read;
use std::path::Path;

/// Párrafos de texto de un .docx (cada `Vec` interno es una línea lógica).
pub fn docx_text(path: &Path) -> Result<Vec<String>, String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    let mut xml = String::new();
    z.by_name("word/document.xml").map_err(|_| "No es un .docx válido".to_string())?.read_to_string(&mut xml).map_err(|e| e.to_string())?;
    let mut out = vec![String::new()];
    let mut rest = xml.as_str();
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        let Some(j) = rest.find('>') else { break };
        let tag = &rest[..j];
        rest = &rest[j + 1..];
        let name = if tag.starts_with('/') { tag.split_whitespace().next().unwrap_or("") } else { tag.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("") };
        match name {
            "/w:p" => out.push(String::new()),
            "w:tab" => out.last_mut().unwrap().push_str("    "),
            "w:br" => out.push(String::new()),
            "w:t" if !tag.ends_with('/') => {
                let end = rest.find('<').unwrap_or(rest.len());
                let t = &rest[..end];
                out.last_mut().unwrap().push_str(&t.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"));
                rest = &rest[end..];
            }
            _ => {}
        }
    }
    Ok(out)
}

fn latin1(c: char) -> u8 {
    match c {
        '\u{2018}' | '\u{2019}' => b'\'',
        '\u{201C}' | '\u{201D}' => b'"',
        '\u{2013}' | '\u{2014}' => b'-',
        '\u{2022}' => b'*',
        c if (c as u32) < 256 => c as u8,
        _ => b'?',
    }
}

/// Parte `text` en líneas de como mucho `max` caracteres, cortando en espacios.
fn wrap(text: &str, max: usize) -> Vec<String> {
    let mut lines = vec![];
    let mut cur = String::new();
    for w in text.split(' ') {
        let mut w = w.to_string();
        while w.chars().count() > max {
            let head: String = w.chars().take(max).collect();
            w = w.chars().skip(max).collect();
            if !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
            }
            lines.push(head);
        }
        if !cur.is_empty() && cur.chars().count() + 1 + w.chars().count() > max {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(&w);
    }
    lines.push(cur);
    lines
}

pub fn make_pdf(paragraphs: &[String]) -> Vec<u8> {
    const PER_PAGE: usize = 52;
    let lines: Vec<String> = paragraphs.iter().flat_map(|p| wrap(p, 92)).collect();
    let pages: Vec<&[String]> = if lines.is_empty() { vec![&[][..]] } else { lines.chunks(PER_PAGE).collect() };
    let np = pages.len();
    // objetos: 1 catálogo, 2 páginas, 3 fuente, luego (página, contenido) por página
    let mut objs: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Count {np} /Kids [{}] >>", (0..np).map(|i| format!("{} 0 R", 4 + 2 * i)).collect::<Vec<_>>().join(" ")).into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec(),
    ];
    for (i, page) in pages.iter().enumerate() {
        objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>", 5 + 2 * i).into_bytes());
        let mut s = b"BT /F1 11 Tf 14 TL 50 790 Td\n".to_vec();
        for l in page.iter() {
            s.push(b'(');
            for c in l.chars() {
                let b = latin1(c);
                if matches!(b, b'(' | b')' | b'\\') {
                    s.push(b'\\');
                }
                s.push(b);
            }
            s.extend_from_slice(b") Tj T*\n");
        }
        s.extend_from_slice(b"ET");
        let mut o = format!("<< /Length {} >>\nstream\n", s.len()).into_bytes();
        o.extend(s);
        o.extend_from_slice(b"\nendstream");
        objs.push(o);
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offs = vec![];
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).into_bytes());
        out.extend(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).into_bytes());
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").into_bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).into_bytes());
    out
}

pub fn docx_to_pdf(src: &Path, dst: &Path) -> Result<(), String> {
    let text = docx_text(src)?;
    std::fs::write(dst, make_pdf(&text)).map_err(|e| e.to_string())
}

fn esc(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn make_docx(paragraphs: &[String], dst: &Path) -> Result<(), String> {
    use std::io::Write;
    let e = |x: zip::result::ZipError| x.to_string();
    let f = std::fs::File::create(dst).map_err(|x| x.to_string())?;
    let mut z = zip::ZipWriter::new(f);
    let o = zip::write::SimpleFileOptions::default();
    let body: String = paragraphs.iter().map(|p| format!("<w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", esc(p))).collect();
    let files = [
        ("[Content_Types].xml", "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>".to_string()),
        ("_rels/.rels", "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>".to_string()),
        ("word/document.xml", format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}</w:body></w:document>")),
    ];
    for (name, data) in files {
        z.start_file(name, o).map_err(e)?;
        z.write_all(data.as_bytes()).map_err(|x| x.to_string())?;
    }
    z.finish().map_err(e)?;
    Ok(())
}

/// shortcut: solo el texto del PDF (sin diseño ni imágenes); Word lo hace mejor si está instalado.
pub fn pdf_to_docx(src: &Path, dst: &Path) -> Result<(), String> {
    let doc = lopdf::Document::load(src).map_err(|x| x.to_string())?;
    let mut paras = vec![];
    for (no, _) in doc.get_pages() {
        let t = doc.extract_text(&[no]).unwrap_or_default();
        paras.extend(t.lines().map(|l| l.trim_end().to_string()));
    }
    if paras.iter().all(|p| p.trim().is_empty()) {
        return Err("El PDF no tiene texto seleccionable (¿es un escaneo?)".into());
    }
    make_docx(&paras, dst)
}
