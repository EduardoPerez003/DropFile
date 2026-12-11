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
        res.set_manifest(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0"><dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency><application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings><dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true</dpiAware></windowsSettings></application></assembly>"#,
        );
        res.compile().expect("no se pudo incrustar el icono");
    }
}
