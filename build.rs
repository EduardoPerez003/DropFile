// Datos del .exe (icono, nombre, autor) que Windows muestra en Propiedades.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/dropfile.ico");
        res.set("ProductName", "DropFile");
        res.set("FileDescription", "DropFile");
        res.set("CompanyName", "Eduardo Perez");
        res.set("LegalCopyright", "© 2026 Eduardo Perez");
        res.set("OriginalFilename", "DropFile.exe");
        res.compile().expect("no se pudo incrustar el icono");
    }
}
