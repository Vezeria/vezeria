//! Appunti del sistema. egui consegna soltanto il testo: immagini e file copiati si leggono da qui.
use std::path::{Path, PathBuf};

pub enum Got { Text(String), Image(Vec<u8>), Files(Vec<PathBuf>), Nothing,
    /// gli appunti del sistema non si possono leggere: valgono quelli di Vezeria
    Closed }
const PICTURES: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
fn picture(p: &Path) -> bool { p.extension().is_some_and(|e| PICTURES.iter().any(|x| e.eq_ignore_ascii_case(x))) }

/// Legge senza fermare la finestra: se il programma che possiede gli appunti non risponde si aspetterebbe per parecchi secondi.
pub fn ask() -> std::sync::mpsc::Receiver<Got> {
    let (t, r) = std::sync::mpsc::channel();
    // su macOS gli appunti si leggono dal filo principale, e rispondono sempre
    if cfg!(target_os = "macos") { let _ = t.send(read()); } else { std::thread::spawn(move || t.send(read())); }
    r
}
/// Testo, altrimenti un'immagine, altrimenti i file d'immagine copiati dal gestore di file.
fn read() -> Got {
    let Ok(mut c) = arboard::Clipboard::new() else { return Got::Closed };
    if let Some(t) = c.get_text().ok().filter(|t| !t.trim().is_empty()) { return Got::Text(t) }
    if let Some(b) = c.get_image().ok().and_then(|i| png(i.width as u32, i.height as u32, i.bytes.into_owned())) { return Got::Image(b) }
    let v: Vec<PathBuf> = c.get().file_list().unwrap_or_default().into_iter().filter(|p| picture(p)).collect();
    if v.is_empty() { Got::Nothing } else { Got::Files(v) }
}
fn png(w: u32, h: u32, mut b: Vec<u8>) -> Option<Vec<u8>> {
    // alcuni programmi non scrivono la trasparenza e l'immagine risulterebbe invisibile
    if b.chunks_exact(4).all(|p| p[3] == 0) { b.chunks_exact_mut(4).for_each(|p| p[3] = 255) }
    let i = image::RgbaImage::from_raw(w, h, b).filter(|_| w > 0 && h > 0)?;
    let mut o = std::io::Cursor::new(vec![]);
    // senza trasparenza il file pesa meno
    let r = if i.pixels().all(|p| p[3] == 255) { image::DynamicImage::ImageRgba8(i).to_rgb8().write_to(&mut o, image::ImageFormat::Png) } else { i.write_to(&mut o, image::ImageFormat::Png) };
    r.ok().map(|_| o.into_inner())
}
/// Ctrl+V senza testo negli appunti: egui trattiene il tasto e non dice niente. Resta però il rilascio, senza la pressione che lo precede.
#[derive(Default)]
pub struct Silent { known: bool }
impl Silent {
    /// Vero quando è stato premuto Incolla e non è arrivato alcun testo.
    pub fn feed(&mut self, ev: &[egui::Event]) -> bool {
        let mut o = false;
        for e in ev {
            match e {
                egui::Event::Paste(_) | egui::Event::Key { key: egui::Key::V | egui::Key::Insert, pressed: true, .. } => self.known = true,
                egui::Event::Key { key: egui::Key::V | egui::Key::Insert, pressed: false, .. } => o |= !std::mem::take(&mut self.known),
                _ => {}
            }
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers};
    #[test]
    fn a_paste_without_text_is_noticed() {
        let key = |k, pressed| Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        let mut s = Silent::default();
        // la lettera V, poi un incolla con testo: niente da fare
        assert!(!s.feed(&[key(Key::V, true)]) && !s.feed(&[key(Key::V, false)]));
        assert!(!s.feed(&[Event::Paste("x".into())]) && !s.feed(&[key(Key::V, false)]));
        // solo il rilascio, due volte
        assert!(s.feed(&[key(Key::V, false)]) && s.feed(&[key(Key::V, false)]));
        assert!(!s.feed(&[key(Key::C, false)]));
    }
    #[test]
    fn pictures_become_png() {
        let size = |b: &[u8]| { let i = image::load_from_memory(b).unwrap(); (i.width(), i.height(), i.color().has_alpha(), i.to_rgba8().get_pixel(0, 0).0) };
        assert_eq!(size(&png(2, 1, vec![10, 20, 30, 0, 1, 2, 3, 0]).unwrap()), (2, 1, false, [10, 20, 30, 255]));
        assert_eq!(size(&png(2, 1, vec![10, 20, 30, 128, 1, 2, 3, 0]).unwrap()), (2, 1, true, [10, 20, 30, 128]));
        assert!(png(3, 1, vec![0; 8]).is_none() && png(0, 0, vec![]).is_none());
        assert!(picture(Path::new("a.PNG")) && !picture(Path::new("a.txt")) && !picture(Path::new("png")));
    }
}
