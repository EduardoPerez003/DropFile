//! Reproductor de los GIFs del tutorial (van dentro del .exe). Decodifica de uno en uno: solo hay un fotograma en memoria.
use image::{codecs::gif::GifDecoder, AnimationDecoder, Frames, RgbaImage};
use std::{cell::RefCell, io::Cursor, time::Instant};

pub const TOPICS: usize = 6;

macro_rules! set {
    ($l:literal) => {
        [
            include_bytes!(concat!("../assets/tutorial/", $l, "/demo.gif")).as_slice(),
            include_bytes!(concat!("../assets/tutorial/", $l, "/modes.gif")).as_slice(),
            include_bytes!(concat!("../assets/tutorial/", $l, "/apps.gif")).as_slice(),
            include_bytes!(concat!("../assets/tutorial/", $l, "/formats.gif")).as_slice(),
            include_bytes!(concat!("../assets/tutorial/", $l, "/themes.gif")).as_slice(),
            include_bytes!(concat!("../assets/tutorial/", $l, "/license.gif")).as_slice(),
        ]
    };
}
static GIFS: [[&[u8]; TOPICS]; 3] = [set!("es"), set!("en"), set!("fr")];

struct Player {
    topic: usize,
    lang: usize,
    it: Frames<'static>,
    cur: Option<RgbaImage>,
    due: Instant,
}

thread_local! {
    static P: RefCell<Option<Player>> = const { RefCell::new(None) };
}

fn frames(topic: usize, lang: usize) -> Option<Frames<'static>> {
    Some(GifDecoder::new(Cursor::new(GIFS[lang][topic])).ok()?.into_frames())
}

/// Avanza el GIF del tema si toca. Devuelve true si cambió el fotograma (hay que repintar).
pub fn tick(topic: usize) -> bool {
    let (topic, lang) = (topic.min(TOPICS - 1), crate::settings::lang_code() as usize);
    P.with(|p| {
        let mut g = p.borrow_mut();
        if g.as_ref().map_or(true, |x| x.topic != topic || x.lang != lang) {
            let Some(it) = frames(topic, lang) else { return false };
            *g = Some(Player { topic, lang, it, cur: None, due: Instant::now() });
        }
        let pl = g.as_mut().unwrap();
        if pl.cur.is_some() && Instant::now() < pl.due {
            return false;
        }
        let f = match pl.it.next() {
            Some(Ok(f)) => f,
            _ => match frames(topic, lang).and_then(|mut it| it.next()) {
                Some(Ok(f)) => f, // fin del GIF: vuelve a empezar
                _ => return false,
            },
        };
        let (n, d) = f.delay().numer_denom_ms();
        pl.due = Instant::now() + std::time::Duration::from_millis((n / d.max(1)).max(30) as u64);
        pl.cur = Some(f.into_buffer());
        true
    })
}

/// Fotograma actual: (ancho, alto, RGBA).
pub fn with_frame<R>(f: impl FnOnce(u32, u32, &[u8]) -> R) -> Option<R> {
    P.with(|p| p.borrow().as_ref()?.cur.as_ref().map(|i| f(i.width(), i.height(), i.as_raw())))
}

/// Libera el decodificador al salir de la página.
pub fn stop() {
    P.with(|p| *p.borrow_mut() = None);
}
