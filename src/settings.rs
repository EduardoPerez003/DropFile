//! Ajustes de DropFile: se guardan en %APPDATA%\DropFile\settings.ini (texto plano, sin dependencias).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

#[derive(Clone)]
pub struct Settings {
    pub explorer_only: bool,
    pub steady: bool,
    pub notify: bool,
    pub reveal: bool,
    pub undo: bool,
    /// 0 = Windows, 1 = Español, 2 = English
    pub lang: u8,
    /// 0 = Sistema, 1 = Claro, 2 = Oscuro
    pub theme: u8,
    pub accent: bool,
    pub christmas: bool,
    /// 0 = Pequeña, 1 = Compacta, 2 = Estándar, 3 = Grande
    pub size: u8,
    /// 0 = Shift, 1 = Ctrl
    pub wheel_key: u8,
    /// 0 = Convertir, 1 = Herramientas, 2 = Acciones
    pub start_mode: u8,
    /// Clave de licencia activada (vacía = ninguna)
    pub license: String,
    /// Conversiones gratuitas de hoy: día (desde 1970) y cuántas se han hecho
    pub used_day: u32,
    pub used_count: u32,
    /// "categoria.modo" -> ["PNG", "!JPG", ...] (con ! = oculta)
    pub layout: HashMap<String, Vec<String>>,
    /// Apps de la barra (nombre, ruta); como mucho MAX_APPS
    pub apps: Vec<(String, String)>,
}

pub const MAX_APPS: usize = 10;

impl Default for Settings {
    fn default() -> Self {
        Settings {
            explorer_only: false,
            steady: false,
            notify: true,
            reveal: false,
            undo: true,
            lang: 0,
            theme: 0,
            accent: true,
            christmas: false,
            size: 2,
            wheel_key: 0,
            start_mode: 0,
            license: String::new(),
            used_day: 0,
            used_count: 0,
            layout: HashMap::new(),
            apps: vec![],
        }
    }
}

static CUR: OnceLock<Mutex<Settings>> = OnceLock::new();
static LANG: AtomicU8 = AtomicU8::new(0);
static SYS_ES: OnceLock<bool> = OnceLock::new();

fn file() -> PathBuf {
    let base = std::env::var("APPDATA").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    base.join("DropFile").join("settings.ini")
}

fn parse(text: &str) -> Settings {
    let mut s = Settings::default();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        let b = || v == "1";
        let n = || v.parse::<u8>().unwrap_or(0);
        match k {
            "explorer_only" => s.explorer_only = b(),
            "steady" => s.steady = b(),
            "notify" => s.notify = b(),
            "reveal" => s.reveal = b(),
            "undo" => s.undo = b(),
            "lang" => s.lang = n().min(3),
            "theme" => s.theme = n().min(3),
            "accent" => s.accent = b(),
            "christmas" => s.christmas = b(),
            "size" => s.size = n().min(3),
            "wheel_key" => s.wheel_key = n().min(1),
            "start_mode" => s.start_mode = n().min(2),
            "license" => s.license = v.to_string(),
            "used_day" => s.used_day = v.parse().unwrap_or(0),
            "used_count" => s.used_count = v.parse().unwrap_or(0),
            "app" => {
                if let Some((n, p)) = v.split_once('|') {
                    if s.apps.len() < MAX_APPS && !p.is_empty() {
                        s.apps.push((n.to_string(), p.to_string()));
                    }
                }
            }
            _ => {
                if let Some(name) = k.strip_prefix("layout.") {
                    s.layout.insert(name.to_string(), v.split(',').filter(|x| !x.is_empty()).map(|x| x.to_string()).collect());
                }
            }
        }
    }
    s
}

fn serialize(s: &Settings) -> String {
    let b = |v: bool| if v { 1 } else { 0 };
    let mut out = format!(
        "explorer_only={}\nsteady={}\nnotify={}\nreveal={}\nundo={}\nlang={}\ntheme={}\naccent={}\nchristmas={}\nsize={}\nwheel_key={}\nstart_mode={}\n",
        b(s.explorer_only), b(s.steady), b(s.notify), b(s.reveal), b(s.undo), s.lang, s.theme, b(s.accent), b(s.christmas), s.size, s.wheel_key, s.start_mode
    );
    out.push_str(&format!("license={}\nused_day={}\nused_count={}\n", s.license, s.used_day, s.used_count));
    for (n, p) in &s.apps {
        out.push_str(&format!("app={n}|{p}\n"));
    }
    let mut keys: Vec<_> = s.layout.keys().collect();
    keys.sort();
    for k in keys {
        out.push_str(&format!("layout.{k}={}\n", s.layout[k].join(",")));
    }
    out
}

fn cell() -> &'static Mutex<Settings> {
    CUR.get_or_init(|| {
        let s = std::fs::read_to_string(file()).map(|t| parse(&t)).unwrap_or_default();
        LANG.store(s.lang, Relaxed);
        Mutex::new(s)
    })
}

pub fn get() -> Settings {
    cell().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn update(f: impl FnOnce(&mut Settings)) {
    if let Ok(mut g) = cell().lock() {
        f(&mut g);
        LANG.store(g.lang, Relaxed);
        let path = file();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, serialize(&g));
    }
}

// ------------------------------------------------------------------ idioma

fn sys_es() -> bool {
    *SYS_ES.get_or_init(|| unsafe {
        use windows::Win32::Globalization::GetUserDefaultLocaleName;
        let mut buf = [0u16; 85];
        let n = GetUserDefaultLocaleName(&mut buf);
        n > 0 && String::from_utf16_lossy(&buf[..n as usize]).to_lowercase().starts_with("es")
    })
}

pub fn is_es() -> bool {
    cell();
    match LANG.load(Relaxed) {
        1 => true,
        2 | 3 => false,
        _ => sys_es(),
    }
}

/// Idioma en uso: 0 español, 1 inglés, 2 francés.
pub fn lang_code() -> u8 {
    if is_es() { 0 } else if is_fr() { 2 } else { 1 }
}

fn is_fr() -> bool {
    cell();
    match LANG.load(Relaxed) {
        3 => true,
        0 => sys_lang("fr"),
        _ => false,
    }
}

fn sys_lang(prefix: &str) -> bool {
    unsafe {
        use windows::Win32::Globalization::GetUserDefaultLocaleName;
        let mut buf = [0u16; 85];
        let n = GetUserDefaultLocaleName(&mut buf);
        n > 0 && String::from_utf16_lossy(&buf[..n as usize]).to_lowercase().starts_with(prefix)
    }
}

fn lookup(s: &str) -> Option<&'static str> {
    if is_fr() {
        if let Some((_, f)) = crate::fr::FR.iter().find(|(es, _)| *es == s) {
            return Some(f);
        }
    }
    EN.iter().find(|(es, _)| *es == s).map(|(_, en)| *en)
}

/// Traduce un texto escrito en español al idioma elegido. Lo que no está en la tabla se devuelve igual.
pub fn tr(s: &'static str) -> &'static str {
    if is_es() {
        return s;
    }
    lookup(s).unwrap_or(s)
}

/// Igual que `tr`, pero para textos que llegan en tiempo de ejecución.
pub fn tr_dyn(s: &str) -> String {
    if is_es() {
        return s.to_string();
    }
    lookup(s).unwrap_or(s).to_string()
}

// ------------------------------------------------------------------ tema

pub fn system_dark() -> bool {
    unsafe {
        use windows::core::w;
        use windows::Win32::System::Registry::*;
        let mut v: u32 = 1;
        let mut size = 4u32;
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut std::ffi::c_void),
            Some(&mut size),
        );
        r.is_ok() && v == 0
    }
}

/// Tema superoscuro: negro puro.
pub fn is_oled() -> bool {
    get().theme == 3
}

pub fn is_dark() -> bool {
    match get().theme {
        1 => false,
        2 | 3 => true,
        _ => system_dark(),
    }
}

/// Color de énfasis de Windows (r, g, b).
pub fn system_accent() -> (u8, u8, u8) {
    unsafe {
        let (mut c, mut opaque) = (0u32, windows::Win32::Foundation::BOOL(0));
        if windows::Win32::Graphics::Dwm::DwmGetColorizationColor(&mut c, &mut opaque).is_ok() {
            return (((c >> 16) & 255) as u8, ((c >> 8) & 255) as u8, (c & 255) as u8);
        }
        (0, 120, 215)
    }
}

pub const SCALES: [f32; 4] = [0.72, 0.86, 1.0, 1.22];

const EN: &[(&str, &str)] = &[
    ("Licencia", "License"),
    ("Activar", "Activate"),
    ("Quitar licencia", "Remove license"),
    ("Copiar código", "Copy code"),
    ("Código de este equipo", "This computer's code"),
    ("Clave de licencia (pégala aquí)", "License key (paste it here)"),
    ("Copia tu clave y pulsa Activar", "Copy your key and press Activate"),
    ("ADQUIRIR LICENCIA", "GET A LICENSE"),
    ("Cómo conseguir una licencia:", "How to get a license:"),
    ("Función premium: requiere licencia", "Premium feature: license required"),
    ("Límite diario alcanzado", "Daily limit reached"),
    ("Unir", "Merge"),
    ("Dividir", "Split"),
    ("Archivar", "Archive"),
    ("Mono / Estéreo", "Mono / Stereo"),
    ("Mono", "Mono"),
    ("Estéreo", "Stereo"),
    // modos y rueda
    ("Convertir", "Convert"),
    ("Herramientas", "Tools"),
    ("Acciones", "Actions"),
    ("Suelta aquí", "Drop here"),
    ("Suelta para aplicar", "Release to apply"),
    ("Espera para ver más", "Wait for more"),
    ("Centro: volver", "Centre: back"),
    ("Carpeta", "Folder"),
    ("cambiar", "switch"),
    ("Comprimir", "Compress"),
    ("Reducir", "Resize"),
    ("Girar", "Rotate"),
    ("Blanco y negro", "Grayscale"),
    ("Sin metadatos", "Remove metadata"),
    ("Unir en PDF", "Merge to PDF"),
    ("Extraer", "Extract"),
    ("Copiar ruta", "Copy path"),
    ("Mostrar", "Show"),
    ("Copiar a", "Copy to"),
    ("Mover a", "Move to"),
    ("Terminal", "Terminal"),
    ("Fondo", "Wallpaper"),
    ("Escritorio", "Desktop"),
    ("Documentos", "Documents"),
    ("Descargas", "Downloads"),
    ("Imágenes", "Pictures"),
    ("Derecha", "Right"),
    ("Izquierda", "Left"),
    ("Voltear H", "Flip H"),
    ("Voltear V", "Flip V"),
    ("Ruta", "Path"),
    ("Nombre", "Name"),
    // resultados
    ("Listo", "Done"),
    ("Ruta copiada", "Path copied"),
    ("Nombre copiado", "Name copied"),
    ("Abierto en el Explorador", "Opened in Explorer"),
    ("Terminal abierta", "Terminal opened"),
    ("Fondo de pantalla cambiado", "Wallpaper changed"),
    ("Deshacer", "Undo"),
    ("Cerrar", "Close"),
    ("Mismo sitio", "Same folder"),
    ("Barra de apps", "Apps bar"),
    ("Suelta para abrir", "Release to open"),
    ("Añadir app", "Add app"),
    ("Quitar", "Remove"),
    ("Mantén el clic y toca Shift sin arrastrar ningún archivo para abrir una barra con la Terminal y tus apps (hasta 10).", "Hold the click and tap Shift without dragging a file to open a bar with the Terminal and your apps (up to 10)."),
    ("Todavía no has añadido apps.", "You haven't added any apps yet."),
    ("Apps", "Apps"),
    ("Deshecho", "Undone"),
    ("Movido a la Papelera", "Moved to the Recycle Bin"),
    ("No se pudo completar", "Couldn't finish"),
    // menú de bandeja
    ("Ajustes", "Settings"),
    ("Pausar", "Pause"),
    ("Reanudar", "Resume"),
    ("Salir", "Exit"),
    ("Salir de DropFile", "Quit DropFile"),
    ("Cómo usar DropFile", "How to use DropFile"),
    ("En pausa", "Paused"),
    ("elementos", "items"),
    ("Sí", "On"),
    ("No", "Off"),
    // ventana de ajustes
    ("General", "General"),
    ("Apariencia", "Appearance"),
    ("Atajos", "Shortcuts"),
    ("Rueda", "Wheel"),
    ("Acerca de", "About"),
    ("Cómo usar", "How to use"),
    ("Empezar", "Start"),
    ("Modos", "Modes"),
    ("Barra de apps", "Apps bar"),
    ("Formatos", "Formats"),
    ("Temas", "Themes"),
    ("Arrastra uno o varios archivos y, sin soltar, toca Shift: se abre la rueda (puedes cambiarlo a Ctrl en Atajos). Suelta sobre la opción que quieras y el resultado aparece junto al original, que no se toca. Esc cancela.", "Drag one or more files and, without letting go, tap Shift: the wheel opens (you can switch it to Ctrl in Shortcuts). Let go on the option you want and the result appears next to the original, which is never changed. Esc cancels."),
    ("Toca Shift otra vez para cambiar entre Convertir, Herramientas y Acciones. Deja el cursor sobre una opción con ··· para ver más variantes.", "Tap Shift again to switch between Convert, Tools and Actions. Rest the cursor on an option with ··· to see more variants."),
    ("Mantén el clic sin ningún archivo y toca Shift: aparece la barra con Terminal y tus apps (hasta 10). Añádelas en Ajustes → Atajos y suelta sobre una para abrirla.", "Hold the click with no file and tap Shift: the bar appears with Terminal and your apps (up to 10). Add them in Settings → Shortcuts and let go on one to open it."),
    ("Imágenes, vídeo, audio, documentos y archivos comprimidos: DropFile convierte entre los formatos más habituales, todo en tu equipo y sin subir nada.", "Images, video, audio, documents and archives: DropFile converts between the most common formats, all on your computer and with nothing uploaded."),
    ("En Apariencia eliges el tema (claro, oscuro o Superoscuro) y el idioma. La rueda y la tarjeta de resultado se adaptan solas.", "In Appearance you pick the theme (light, dark or Superdark) and the language. The wheel and the result card follow it automatically."),
    ("Con una licencia Premium se quitan los límites y se activan todas las funciones. Introduce la clave en Licencia.", "A Premium license removes the limits and turns on every feature. Enter the key in License."),
    ("Más apps", "More apps"),
    ("Abrir", "Open"),
    ("Obtener", "Get"),
    ("Funcionar solo en el Explorador", "Work only in File Explorer"),
    ("La rueda se abre solo con archivos que arrastres desde el Explorador o el escritorio. Actívalo si al arrastrar con Shift en otras apps (Photoshop, Illustrator, Figma) se abre sin querer.", "The wheel opens only for files you drag from File Explorer or the desktop. Turn this on if Shift-dragging in other apps (like Photoshop, Illustrator or Figma) opens it by mistake."),
    ("Clics firmes", "Steady clicks"),
    ("Un pequeño temblor al hacer clic nunca se convierte en arrastre, así no se copian ni mueven archivos por error en ninguna app. Desactivado deja Windows como estaba.", "A tiny wobble while you click never turns into a drag, so files don't get copied or moved by mistake, in any app. Off puts Windows back as it was."),
    ("Iniciar con Windows", "Launch at Windows sign-in"),
    ("DropFile arranca en silencio en la bandeja, listo cuando arrastres un archivo.", "DropFile starts quietly in the notification area, ready when you drag a file."),
    ("Mostrar avisos al terminar", "Show completion notifications"),
    ("Muestra la tarjeta con el resultado unos segundos al terminar una tarea. Los problemas siempre se muestran.", "Keep the result card on screen for a few seconds when a task finishes. Problems are always shown."),
    ("Mostrar archivos nuevos en el Explorador", "Show new files in File Explorer"),
    ("Abre la carpeta y selecciona el resultado tras cada conversión.", "Open the folder and select the result after each conversion."),
    ("Botón Deshacer", "Undo button"),
    ("Cada conversión terminada ofrece Deshacer unos segundos: mueve lo que se acaba de crear a la Papelera.", "Every finished conversion offers Undo for a few seconds: it moves what was just made to the Recycle Bin."),
    ("Idioma", "Language"),
    ("Windows: el mismo idioma que Windows. DropFile habla español e inglés.", "Windows: the same language as Windows. DropFile speaks Spanish and English."),
    ("Windows", "Windows"),
    ("Español", "Español"),
    ("English", "English"),
    ("Tema", "Theme"),
    ("Los cambios se aplican al instante a todo DropFile.", "Changes apply instantly to every DropFile surface."),
    ("Sistema", "System"),
    ("Claro", "Light"),
    ("Oscuro", "Dark"),
    ("Superoscuro", "Pure black"),
    ("Aspecto navideño", "Christmas look"),
    ("Nieve en la rueda y en las ventanas de DropFile.", "Snow on the wheel and on DropFile's windows."),
    ("Usar el color de énfasis de Windows", "Use Windows accent colour"),
    ("Resalta las opciones de la rueda con el color de tu sistema en lugar de blanco y negro.", "Highlight wheel options with your system accent instead of black and white."),
    ("Tamaño de la rueda", "Wheel size"),
    ("Ver la rueda", "Preview the wheel"),
    ("Pequeña", "Small"),
    ("Compacta", "Compact"),
    ("Estándar", "Standard"),
    ("Grande", "Large"),
    ("Tecla de la rueda", "Wheel key"),
    ("Toca la tecla mientras arrastras para abrir la rueda; tócala otra vez para cambiar de modo.", "Tap while dragging files to open the wheel; tap again to switch mode."),
    ("Haz clic en una porción para ocultarla (otra vez para recuperarla). Arrastra una porción para moverla. Luego pulsa Guardar.", "Click a slice to hide it (click again to bring it back). Drag a slice to move it. Then press Save."),
    ("Empezar en", "Start on"),
    ("Abre la rueda en Herramientas o Acciones en lugar de Convertir.", "Open the wheel on Tools or Actions instead of Convert."),
    ("Fotos", "Photos"),
    ("Vídeo", "Video"),
    ("Audio", "Audio"),
    ("PDF", "PDF"),
    ("Comprimidos", "Archives"),
    ("Cualquier archivo", "Any file"),
    ("en la rueda", "on the wheel"),
    ("de", "of"),
    ("Restablecer", "Reset"),
    ("Deshacer cambios", "Undo changes"),
    ("Guardar", "Save"),
    ("Versión", "Version"),
    ("Autor", "Author"),
    ("Arrastra archivos, toca Shift y suéltalos sobre la rueda para convertirlos al instante.", "Drag files, tap Shift and let go on the wheel to convert them instantly."),
    ("Todo funciona en tu equipo: sin subidas, sin cuenta, sin telemetría.", "Everything runs locally: no uploads, no account, no telemetry."),
];
