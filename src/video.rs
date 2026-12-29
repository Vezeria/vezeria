//! Video: sulla tela è un'immagine come le altre, che ricorda il file e l'istante da cui viene.
//! Nei video compressi i fotogrammi completi sono rari: per vederne uno qualsiasi bisogna ricostruire tutti quelli dal
//! precedente completo, anche centinaia. Perciò mentre si scorre si mostra un provino leggero preparato in secondo piano,
//! e solo da fermi si ricostruisce il fotogramma vero, a piena risoluzione.
//! MP4 e MOV in H.264 si leggono senza installare nulla (OpenH264); per gli altri formati serve ffmpeg.
use crate::app::*;
use crate::i18n::{tr, trf};
use crate::icons;
use crate::model::*;
use crate::ops;
use egui::{pos2, vec2, Color32, FontId, Sense, Stroke as Line};
use rayon::prelude::*;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// Compilato senza la lettura diretta di H.264: stessi nomi, ma il decodificatore non c'è e si passa a ffmpeg.
#[cfg(not(feature = "h264"))]
mod openh264 {
    pub mod decoder {
        pub enum Never {}
        pub struct Decoder(Never);
        pub struct DecodedYUV(Never);
        pub enum Flush { NoFlush }
        pub struct DecodeOptions;
        impl DecodeOptions {
            pub fn new() -> Self { DecodeOptions }
            pub fn flush_after_decode(self, _: Flush) -> Self { self }
        }
        impl Decoder {
            pub fn new() -> Result<Decoder, String> { Err("H.264".into()) }
            pub fn decode_with_options(&mut self, _: &[u8], _: DecodeOptions) -> Result<Option<DecodedYUV>, String> { match self.0 {} }
            pub fn flush_remaining(&mut self) -> Result<Vec<DecodedYUV>, String> { match self.0 {} }
        }
        impl super::formats::YUVSource for DecodedYUV {
            fn dimensions(&self) -> (usize, usize) { match self.0 {} }
            fn strides(&self) -> (usize, usize, usize) { match self.0 {} }
            fn y(&self) -> &[u8] { match self.0 {} }
            fn u(&self) -> &[u8] { match self.0 {} }
            fn v(&self) -> &[u8] { match self.0 {} }
        }
    }
    pub mod formats {
        pub trait YUVSource {
            fn dimensions(&self) -> (usize, usize);
            fn strides(&self) -> (usize, usize, usize);
            fn y(&self) -> &[u8];
            fn u(&self) -> &[u8];
            fn v(&self) -> &[u8];
        }
    }
}

pub const EXT: [&str; 9] = ["mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "mpg", "mpeg"];
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Info { pub w: u32, pub h: u32, pub dur: f64, pub fps: f64 }
/// Fotogramma RGB già diritto.
#[derive(Clone)]
pub struct Shot { pub w: usize, pub h: usize, pub px: Vec<u8>, pub t: f64 }
struct Smp { off: u64, size: usize, sync: bool, pts: f64 }
pub struct Native {
    file: std::fs::File,
    s: Vec<Smp>,
    head: Vec<u8>,
    len: usize,
    dim: (usize, usize),
    /// quarti di giro in senso orario
    rot: u8,
    run: Option<Run>,
    /// ultimi fotogrammi interi incontrati: tornare indietro di poco è immediato
    near: Vec<Shot>,
    /// ultimo fotogramma ridotto, con la sua riduzione
    last: Option<(usize, Shot)>,
}
/// Decodifica in corso di un gruppo, dal suo fotogramma completo in poi.
struct Run {
    key: usize,
    /// prossimo campione da leggere
    next: usize,
    /// istanti dati al decodificatore, in ordine: le immagini escono in quest'ordine
    fed: Vec<f64>,
    out: usize,
    /// istanti saltati perché nessun altro fotogramma dipende da loro
    skipped: Vec<f64>,
    dec: openh264::decoder::Decoder,
}
impl Run {
    fn new(key: usize) -> Result<Run, String> {
        Ok(Run { key, next: key, fed: vec![], out: 0, skipped: vec![], dec: openh264::decoder::Decoder::new().map_err(|e| e.to_string())? })
    }
    fn push(&mut self, t: f64) { let k = self.fed.partition_point(|f| *f < t); self.fed.insert(k, t) }
    fn drop_last(&mut self, t: f64) { self.fed.retain(|f| *f != t) }
}
/// Vero se il pacchetto contiene solo un'immagine a cui nessun'altra si appoggia.
fn disposable(b: &[u8]) -> bool {
    let (mut i, mut seen) = (0, false);
    while let Some(k) = b[i..].windows(4).position(|w| w == [0, 0, 0, 1]) {
        let Some(h) = b.get(i + k + 4) else { break };
        if (1..=5).contains(&(h & 31)) { if h >> 5 & 3 != 0 { return false } seen = true }
        i += k + 5;
    }
    seen
}
pub enum Video { Native(Box<Native>, Info), Ffmpeg(PathBuf, PathBuf, Info) }

fn quiet(p: &Path) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(p);
    // su Windows niente finestra nera a ogni fotogramma
    #[cfg(windows)]
    { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000); }
    c.stdin(std::process::Stdio::null());
    c
}
fn ffmpeg() -> Option<PathBuf> {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let near = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join(name)));
    let path = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).map(|d| d.join(name)).collect::<Vec<_>>()).unwrap_or_default();
    near.into_iter().chain(path).find(|p| p.is_file())
}
impl Native {
    fn open(p: &Path) -> Result<(Native, Info), String> {
        let mut file = std::fs::File::open(p).map_err(|e| e.to_string())?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        let m = re_mp4::Mp4::read(std::io::BufReader::new(&mut file), size).map_err(|e| e.to_string())?;
        let t = m.tracks().values().find(|t| t.kind == Some(re_mp4::TrackKind::Video)).ok_or("video")?;
        let trak = t.trak(&m);
        let re_mp4::StsdBoxContent::Avc1(a) = &trak.mdia.minf.stbl.stsd.contents else { return Err(t.codec_string(&m).unwrap_or_default()) };
        let c = &a.avcc;
        let mut head = vec![];
        for n in c.sequence_parameter_sets.iter().chain(&c.picture_parameter_sets) {
            head.extend([0, 0, 0, 1]);
            head.extend(&n.bytes);
        }
        let k = t.timescale.max(1) as f64;
        let s: Vec<Smp> = t.samples.iter().map(|s| Smp { off: s.offset, size: s.size as usize, sync: s.is_sync, pts: s.composition_timestamp as f64 / k }).collect();
        if s.is_empty() || !s[0].sync { return Err("H.264".into()) }
        let x = &trak.tkhd.matrix;
        let rot = match (x.a.signum(), x.b.signum()) { (0, 1) => 1, (-1, 0) => 2, (0, -1) => 3, _ => 0 };
        let (mut w, mut h) = (a.width as u32, a.height as u32);
        if rot % 2 == 1 { std::mem::swap(&mut w, &mut h) }
        let last = s.iter().map(|s| s.pts).fold(0., f64::max);
        let step = if s.len() > 1 { last / (s.len() - 1) as f64 } else { 1. / 25. };
        let i = Info { w, h, dur: last + step, fps: (1. / step.max(1e-4)).clamp(1., 240.) };
        Ok((Native { file, s, head, len: (c.length_size_minus_one & 3) as usize + 1, dim: (a.width as usize, a.height as usize), rot, run: None, near: vec![], last: None }, i))
    }
    fn packet(&mut self, i: usize, first: bool) -> Result<Vec<u8>, String> {
        let s = &self.s[i];
        let mut b = vec![0; s.size];
        self.file.seek(SeekFrom::Start(s.off)).and_then(|_| self.file.read_exact(&mut b)).map_err(|e| e.to_string())?;
        let mut o = if first { self.head.clone() } else { vec![] };
        let mut k = 0;
        // MP4 mette la lunghezza davanti a ogni unità, il decodificatore vuole un separatore
        while k + self.len <= b.len() {
            let n = b[k..k + self.len].iter().fold(0usize, |a, b| a << 8 | *b as usize);
            k += self.len;
            let Some(u) = b.get(k..k.saturating_add(n)) else { break };
            o.extend([0, 0, 0, 1]);
            o.extend(u);
            k += n;
        }
        Ok(o)
    }
    fn sample_at(&self, t: f64) -> usize {
        // il fotogramma visibile in quell'istante: l'ultimo che comincia prima
        (0..self.s.len()).filter(|i| self.s[*i].pts <= t + 1e-4).max_by(|a, b| self.s[*a].pts.total_cmp(&self.s[*b].pts)).unwrap_or(0)
    }
    /// Un fotogramma, ridotto di `k` volte. `stop` interrompe quando non serve più: restituisce None.
    fn at(&mut self, t: f64, k: usize, stop: &dyn Fn() -> bool) -> Result<Option<Shot>, String> {
        let target = self.sample_at(t);
        let pts = self.s[target].pts;
        // lo stesso di prima, o uno appena visto: nessuna ricostruzione (in riproduzione va bene anche se è intero)
        if let Some(s) = self.last.iter().filter(|s| s.0 == k).map(|s| &s.1).chain(&self.near).find(|s| s.t == pts) { return Ok(Some(s.clone())) }
        let key = (0..=target).rev().find(|i| self.s[*i].sync).unwrap_or(0);
        let end = (key + 1..self.s.len()).find(|i| self.s[*i].sync).unwrap_or(self.s.len());
        let mut run = match self.run.take() {
            Some(r) if r.key == key && r.fed.get(..r.out).and_then(|f| f.last()).is_none_or(|l| *l < pts) && !r.skipped.contains(&pts) => r,
            _ => Run::new(key)?,
        };
        let rot = self.rot;
        // i vicini si tengono interi, finché la memoria resta poca
        let keep = if k == 1 { (64_000_000 / (self.size() * 3).max(1)).clamp(1, 8) } else { 0 };
        let step = self.step();
        while run.next < end {
            if stop() { self.run = Some(run); return Ok(None) }
            let i = run.next;
            let p = self.packet(i, i == key)?;
            run.next += 1;
            let at = self.s[i].pts;
            // i fotogrammi passati da cui nessuno dipende non servono; quelli successivi sì, perché potrebbero essere i prossimi
            if i != key && at < pts && (k > 1 || pts - at > step * 12.) && disposable(&p) { run.skipped.push(at); continue }
            run.push(at);
            // un fotogramma rovinato non deve fermare gli altri
            let y = match run.dec.decode_with_options(&p, no_flush()) { Ok(Some(y)) => y, Ok(None) => continue, Err(_) => { run.drop_last(at); continue } };
            run.out += 1;
            let now = run.fed.get(run.out - 1).copied().unwrap_or(f64::MAX);
            if now >= pts {
                let s = shot(&y, rot, pts, k);
                if k == 1 { remember(&mut self.near, &s, keep) } else { self.last = Some((k, s.clone())) }
                drop(y);
                self.run = Some(run);
                return Ok(Some(s));
            }
            if pts - now < step * (keep as f64 - 0.5) { let s = shot(&y, rot, now, 1); remember(&mut self.near, &s, keep) }
        }
        let mut last = None;
        let rest = run.dec.flush_remaining().map_err(|e| e.to_string())?;
        for y in &rest {
            run.out += 1;
            last = Some(y);
            if run.fed.get(run.out - 1).is_none_or(|t| *t >= pts) { break }
        }
        last.map(|y| Some(shot(y, rot, pts, k))).ok_or_else(|| tr("ui.video_frame_unreadable").to_string())
    }
    fn size(&self) -> usize { self.dim.0 * self.dim.1 }
    fn step(&self) -> f64 { self.s.iter().map(|s| s.pts).fold(0., f64::max) / (self.s.len().max(2) - 1) as f64 }
    /// Passa in rassegna un gruppo e consegna un provino ogni `gap` secondi. `see` restituisce falso per smettere.
    fn sweep(&mut self, key: usize, only_key: bool, gap: f64, k: usize, see: &mut dyn FnMut(Shot) -> bool) -> Result<(), String> {
        let end = if only_key { key + 1 } else { (key + 1..self.s.len()).find(|i| self.s[*i].sync).unwrap_or(self.s.len()) };
        let (mut run, mut due, rot) = (Run::new(key)?, f64::MIN, self.rot);
        for i in key..end {
            let p = self.packet(i, i == key)?;
            if i != key && disposable(&p) { continue }
            let at = self.s[i].pts;
            run.push(at);
            match run.dec.decode_with_options(&p, no_flush()) {
                Ok(Some(y)) => {
                    run.out += 1;
                    let t = run.fed.get(run.out - 1).copied().unwrap_or(at);
                    if t >= due { due = t + gap; if !see(shot(&y, rot, t, k)) { return Ok(()) } }
                }
                Ok(None) => {}
                Err(_) => run.drop_last(at),
            }
        }
        for y in &run.dec.flush_remaining().map_err(|e| e.to_string())? {
            run.out += 1;
            let t = run.fed.get(run.out - 1).copied().unwrap_or(0.);
            if t >= due { due = t + gap; if !see(shot(y, rot, t, k)) { return Ok(()) } }
        }
        Ok(())
    }
}
fn no_flush() -> openh264::decoder::DecodeOptions { openh264::decoder::DecodeOptions::new().flush_after_decode(openh264::decoder::Flush::NoFlush) }
fn remember(v: &mut Vec<Shot>, s: &Shot, keep: usize) {
    v.retain(|o| o.t != s.t);
    v.push(s.clone());
    while v.len() > keep.max(1) { v.remove(0); }
}
/// YUV 4:2:0 a gamma ridotta -> RGB, con la rotazione registrata dal telefono.
/// `k` > 1: più piccolo di k volte, con la media della luminosità di ogni quadretto.
fn shot(y: &openh264::decoder::DecodedYUV, rot: u8, t: f64, k: usize) -> Shot {
    use openh264::formats::YUVSource;
    let ((w, h), (sy, su, sv)) = (y.dimensions(), y.strides());
    let (py, pu, pv) = (y.y(), y.u(), y.v());
    // alta definizione: BT.709; definizione normale: BT.601
    let (rv, gu, gv, bu) = if h.min(w) >= 720 { (1.793, 0.213, 0.533, 2.112) } else { (1.596, 0.392, 0.813, 2.017) };
    let (w, h) = ((w / k).max(1), (h / k).max(1));
    let (ow, oh) = if rot % 2 == 1 { (h, w) } else { (w, h) };
    let mut px = vec![0u8; ow * oh * 3];
    px.par_chunks_exact_mut(ow * 3).enumerate().for_each(|(j, row)| for (i, p) in row.chunks_exact_mut(3).enumerate() {
        let (x, z) = match rot { 1 => (j, h - 1 - i), 2 => (w - 1 - i, h - 1 - j), 3 => (w - 1 - j, i), _ => (i, j) };
        let (x, z) = (x * k, z * k);
        let l = if k == 1 { py[z * sy + x] as f32 } else { (0..k).map(|b| py[(z + b) * sy + x..][..k].iter().map(|v| *v as u32).sum::<u32>()).sum::<u32>() as f32 / (k * k) as f32 };
        let l = 1.164 * (l - 16.);
        let (x, z) = ((x + k / 2) / 2, (z + k / 2) / 2);
        let (u, v) = (pu[z * su + x] as f32 - 128., pv[z * sv + x] as f32 - 128.);
        p[0] = (l + rv * v + 0.5) as u8;
        p[1] = (l - gu * u - gv * v + 0.5) as u8;
        p[2] = (l + bu * u + 0.5) as u8;
    });
    Shot { w: ow, h: oh, px, t }
}
impl Video {
    pub fn open(p: &Path) -> Result<Video, String> {
        if !p.is_file() { return Err(tr("ui.video_missing").into()) }
        // prova subito un fotogramma: H.264 a 10 bit o interlacciato lo legge solo ffmpeg
        let why = match Native::open(p).and_then(|(mut n, i)| n.at(0., 4, &|| false).map(|_| (n, i)).map_err(|_| "H.264".into())) { Ok((n, i)) => return Ok(Video::Native(Box::new(n), i)), Err(e) => e };
        let Some(exe) = ffmpeg() else { return Err(trf(if cfg!(feature = "h264") { "ui.video_needs_ffmpeg" } else { "ui.video_always_ffmpeg" }, &[if why.is_empty() { "?".into() } else { why }])) };
        // ffmpeg senza uscita elenca le caratteristiche e termina con un errore: è normale
        let o = quiet(&exe).arg("-hide_banner").arg("-i").arg(p).output().map_err(|e| e.to_string())?;
        let s = String::from_utf8_lossy(&o.stderr).to_string();
        let dur = s.split("Duration: ").nth(1).and_then(|d| d.split(',').next()).map(|d| d.split(':').filter_map(|v| v.trim().parse::<f64>().ok()).fold(0., |a, v| a * 60. + v)).filter(|d| *d > 0.);
        let v = s.lines().find(|l| l.contains("Video:")).ok_or_else(|| tr("ui.video_unreadable").to_string())?;
        let fps = v.split(',').find_map(|f| f.trim().strip_suffix(" fps")?.parse::<f64>().ok()).unwrap_or(25.);
        let mut me = Video::Ffmpeg(exe, p.into(), Info { w: 0, h: 0, dur: dur.unwrap_or(1. / fps), fps });
        // le misure vere si leggono dal primo fotogramma, già ruotato
        let f = me.at(0.)?;
        if let Video::Ffmpeg(_, _, i) = &mut me { (i.w, i.h) = (f.w as u32, f.h as u32) }
        Ok(me)
    }
    pub fn info(&self) -> Info { match self { Video::Native(_, i) | Video::Ffmpeg(_, _, i) => *i } }
    pub fn at(&mut self, t: f64) -> Result<Shot, String> {
        self.get(t, 1, &|| false).and_then(|s| s.ok_or_else(|| tr("ui.video_frame_unreadable").to_string()))
    }
    /// Come `at`, ma ridotto di `k` volte e interrompibile.
    fn get(&mut self, t: f64, k: usize, stop: &dyn Fn() -> bool) -> Result<Option<Shot>, String> {
        match self {
            Video::Native(n, _) => n.at(t, k, stop),
            Video::Ffmpeg(exe, p, i) => {
                // mai oltre l'ultimo fotogramma, dove ffmpeg non restituisce nulla
                let t = t.clamp(0., (i.dur - 1.2 / i.fps).max(0.));
                let o = quiet(exe).args(["-v", "error", "-ss", &format!("{t:.4}"), "-i"]).arg(&*p).args(["-frames:v", "1", "-f", "image2pipe", "-c:v", "bmp", "-"]).output().map_err(|e| e.to_string())?;
                let im = image::load_from_memory(&o.stdout).map_err(|_| { let e = String::from_utf8_lossy(&o.stderr).trim().to_string(); if e.is_empty() { tr("ui.video_frame_unreadable").to_string() } else { e } })?.to_rgb8();
                Ok(Some(Shot { w: im.width() as usize, h: im.height() as usize, px: im.into_raw(), t }))
            }
        }
    }
}
impl Shot {
    fn jpeg(&self, q: u8) -> Vec<u8> {
        let mut o = vec![];
        let _ = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut o, q).encode(&self.px, self.w as u32, self.h as u32, image::ExtendedColorType::Rgb8);
        o
    }
    /// Definitivo: JPEG di alta qualità. Provvisorio: più piccolo e senza compressione, per scorrere veloce.
    pub fn encode(self, last: bool) -> Vec<u8> {
        if last { return self.jpeg(95) }
        let mut o = vec![];
        let k = self.w.max(self.h).div_ceil(1400).max(1);
        let (w, h) = ((self.w / k).max(1), (self.h / k).max(1));
        let px: Vec<u8> = if k == 1 { self.px } else { (0..h).flat_map(|y| (0..w).flat_map(move |x| [0, 1, 2].map(|c| (x, y, c)))).map(|(x, y, c)| self.px[(y * k * self.w + x * k) * 3 + c]).collect() };
        let _ = image::codecs::bmp::BmpEncoder::new(&mut o).encode(&px, w as u32, h as u32, image::ExtendedColorType::Rgb8);
        o
    }
}

/// Provini tenuti in memoria: più fitti di quanto il cursore della barra riesca a distinguere.
const STRIP: f64 = 1200.;
/// Fotogrammi da ricostruire al massimo per preparare i provini: un film intero non deve occupare il computer per minuti.
const WORK: usize = 24_000;
/// Striscia di provini: piccoli fotogrammi JPEG sparsi lungo il video, pronti da mostrare.
pub struct Strip {
    frames: Mutex<BTreeMap<u64, Arc<Vec<u8>>>>,
    /// dove si trova il cursore, in microsecondi: si comincia da lì
    want: AtomicU64,
}
fn micros(t: f64) -> u64 { (t.max(0.) * 1e6).round() as u64 }
impl Strip {
    fn put(&self, s: Shot) { let t = micros(s.t); let b = Arc::new(s.jpeg(78)); self.frames.lock().unwrap().insert(t, b); }
    /// Il provino più vicino a quell'istante.
    fn nearest(&self, t: f64) -> Option<(f64, Arc<Vec<u8>>)> {
        let (f, t) = (self.frames.lock().unwrap(), micros(t));
        let (a, b) = (f.range(..=t).next_back(), f.range(t..).next());
        let (k, v) = match (a, b) { (Some(a), Some(b)) => if t - a.0 <= b.0 - t { a } else { b }, (a, b) => a.or(b)? };
        Some((*k as f64 / 1e6, v.clone()))
    }
    /// Prepara i provini in secondo piano. Chi tiene l'unico `Arc` lo lascia andare e il lavoro si ferma.
    fn start(path: PathBuf, t: f64, ctx: egui::Context) -> Arc<Strip> {
        let me = Arc::new(Strip { frames: Default::default(), want: AtomicU64::new(micros(t)) });
        let w = Arc::downgrade(&me);
        std::thread::spawn(move || match Video::open(&path) {
            Ok(Video::Native(n, i)) => {
                build(&w, &path, *n, i);
                ctx.request_repaint();
            }
            Ok(Video::Ffmpeg(exe, p, i)) => stream(&w, &exe, &p, i),
            Err(_) => {}
        });
        me
    }
}
fn build(w: &Weak<Strip>, path: &Path, mut n: Native, i: Info) {
    let k = (n.dim.0.max(n.dim.1)).div_ceil(640).max(1);
    let keys: Vec<usize> = (0..n.s.len()).filter(|k| n.s[*k].sync).collect();
    // prima i fotogrammi completi: bastano pochi istanti e coprono già tutto il video
    let many = keys.len().div_ceil(STRIP as usize);
    for key in keys.iter().step_by(many) {
        let mut see = |s| w.upgrade().map(|o| o.put(s)).is_some();
        if w.strong_count() == 0 { return }
        let _ = n.sweep(*key, true, 0., k, &mut see);
    }
    // poi gli intervalli lunghi, cominciando da dove si trova il cursore
    let gap = (i.dur / STRIP).max(1. / i.fps);
    let ends: Vec<f64> = keys.iter().skip(1).map(|k| n.s[*k].pts).chain([i.dur]).collect();
    let left = Mutex::new(keys.iter().zip(&ends).filter(|(k, e)| **e - n.s[**k].pts > i.dur / 400.).map(|(k, e)| (*k, n.s[*k].pts, *e)).collect::<Vec<_>>());
    let done = AtomicUsize::new(0);
    // metà dei processori: Vezeria deve restare pronta
    let hands = (std::thread::available_parallelism().map_or(2, |n| n.get()) / 2).clamp(1, 6);
    let work = |n: &mut Native| loop {
        let Some(o) = w.upgrade() else { return };
        if done.load(Ordering::Relaxed) > WORK { return }
        let want = o.want.load(Ordering::Relaxed) as f64 / 1e6;
        drop(o);
        let next = {
            let mut l = left.lock().unwrap();
            let far = |g: &(usize, f64, f64)| if want < g.1 { g.1 - want } else { (want - g.2).max(0.) };
            let Some(b) = (0..l.len()).min_by(|a, b| far(&l[*a]).total_cmp(&far(&l[*b]))) else { return };
            l.swap_remove(b)
        };
        let len = ((next.2 - next.1) * i.fps) as usize;
        done.fetch_add(len, Ordering::Relaxed);
        let _ = n.sweep(next.0, false, gap, k, &mut |s| w.upgrade().map(|o| o.put(s)).is_some());
    };
    std::thread::scope(|sc| {
        for _ in 1..hands { sc.spawn(|| if let Ok((mut n, _)) = Native::open(path) { work(&mut n) }); }
        work(&mut n);
    });
}
/// Provini con ffmpeg: una sola passata, fotogrammi già piccoli.
fn stream(w: &Weak<Strip>, exe: &Path, p: &Path, i: Info) {
    let k = (640. / i.w.max(i.h).max(1) as f64).min(1.);
    let (ow, oh) = (((i.w as f64 * k) as usize).max(2), ((i.h as f64 * k) as usize).max(2));
    let rate = (STRIP / i.dur.max(0.01)).min(i.fps);
    let mut c = quiet(exe);
    c.args(["-v", "error", "-threads", "2"]);
    if i.dur * i.fps > WORK as f64 { c.args(["-skip_frame", "nokey"]); }
    c.arg("-i").arg(p).args(["-an", "-vf", &format!("fps={rate:.6}:round=down,scale={ow}:{oh}:flags=area"), "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    let Ok(mut child) = c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn() else { return };
    if let Some(mut o) = child.stdout.take() {
        for f in 0.. {
            let mut px = vec![0; ow * oh * 3];
            if o.read_exact(&mut px).is_err() { break }
            let Some(s) = w.upgrade() else { break };
            s.put(Shot { w: ow, h: oh, px, t: f as f64 / rate });
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    /// riproduzione: ridotto e veloce
    Play,
    /// fermi, ma con il tasto ancora premuto: intero
    Still,
    /// scelta fatta: intero, e finisce nella cronologia
    Last,
}
type Reply = (u64, Ask, Result<(f64, Vec<u8>), String>);
/// Il lettore vive in un altro thread: la finestra non si ferma mentre si scorre.
pub struct Player { tx: Sender<(u64, f64, Ask)>, rx: Receiver<Reply>, turn: Arc<AtomicU64>, pub busy: Option<Ask> }
impl Player {
    fn new(p: PathBuf, ctx: egui::Context) -> Player {
        let ((tx, work), (out, rx)) = (channel::<(u64, f64, Ask)>(), channel::<Reply>());
        let turn = Arc::new(AtomicU64::new(0));
        let now = turn.clone();
        std::thread::spawn(move || {
            let mut v = Video::open(&p);
            // file sparito: la barra lo dice subito, non al primo trascinamento
            if let Err(e) = &v { let _ = out.send((u64::MAX, Ask::Last, Err(e.clone()))); ctx.request_repaint(); }
            while let Ok(mut m) = work.recv() {
                // conta solo l'ultima richiesta
                while let Ok(n) = work.try_recv() { m = n }
                let (id, t, what) = m;
                let r = match &mut v {
                    Ok(v) => {
                        let i = v.info();
                        let k = if what == Ask::Play { i.w.max(i.h).div_ceil(1000).max(1) as usize } else { 1 };
                        match v.get(t, k, &|| now.load(Ordering::Relaxed) != id) {
                            Ok(Some(s)) => { let t = s.t; Ok((t, s.encode(what != Ask::Play))) }
                            // nel frattempo è arrivata un'altra richiesta
                            Ok(None) => continue,
                            Err(e) => Err(e),
                        }
                    }
                    Err(e) => Err(e.clone()),
                };
                if out.send((id, what, r)).is_err() { break }
                ctx.request_repaint();
            }
        });
        Player { tx, rx, turn, busy: None }
    }
    fn ask(&mut self, t: f64, what: Ask) {
        let id = self.turn.fetch_add(1, Ordering::Relaxed) + 1;
        self.busy = Some(what);
        let _ = self.tx.send((id, t, what));
    }
    /// La richiesta in corso non serve più.
    fn cancel(&mut self) { self.turn.fetch_add(1, Ordering::Relaxed); self.busy = None; }
    fn current(&self, id: u64) -> bool { id == u64::MAX || id == self.turn.load(Ordering::Relaxed) }
}
impl Drop for Player { fn drop(&mut self) { self.cancel() } }
/// Video in uso sulla tela.
pub struct Live {
    tab: u64,
    id: Id,
    path: String,
    player: Player,
    /// documento prima di cominciare a scorrere: diventa una sola voce di Annulla
    base: Option<Doc>,
    /// inizio, istante di partenza, e se il primo fotogramma è già arrivato
    play: Option<(Instant, f64, bool)>,
    strip: Arc<Strip>,
    /// ultimo spostamento del cursore: se resta fermo si carica il fotogramma vero
    moved: Option<Instant>,
    /// istante richiesto, mostrato subito dal cursore
    want: f64,
    err: Option<String>,
}
fn clock(t: f64) -> String { let t = t.max(0.); format!("{}:{:05.2}", (t / 60.) as u64, t % 60.) }
impl App {
    pub fn insert_video(&mut self, p: &Path) {
        self.say(tr("ui.video_opening"));
        let r = Video::open(p).and_then(|mut v| { let i = v.info(); v.at(0.).map(|s| (i, s)) });
        let (i, s) = match r { Ok(v) => v, Err(e) => return self.error(tr("ui.import_video"), e) };
        let (w, h) = (s.w as u32, s.h as u32);
        let v = VideoRef { path: std::path::absolute(p).unwrap_or_else(|_| p.into()).to_string_lossy().into(), t: 0., dur: i.dur, fps: i.fps };
        let mut n = Node::new(&p.file_stem().unwrap_or_default().to_string_lossy(), Kind::Image(ImageData { bytes: Arc::new(s.encode(true)), w, h, video: Some(v) }), vec![]);
        // un 4K riempirebbe tutto: entra nella pagina, centrato
        let r = self.t().doc.boards[self.page()].rect;
        let k = (r.width() / w as f64).min(r.height() / h as f64).min(1.);
        n.xf = kurbo::Affine::translate((r.center().x - w as f64 * k / 2., r.center().y - h as f64 * k / 2.)) * kurbo::Affine::scale(k);
        self.insert(tr("ui.import_video"), n);
        self.set_tool(icons::Tool::Select);
    }
    fn video_of(&self, id: Id) -> Option<VideoRef> { match &self.t().doc.node(id)?.kind { Kind::Image(i) => i.video.clone(), _ => None } }
    /// Percorso del file; se è stato spostato, si prova accanto al documento.
    fn video_file(&self, v: &VideoRef) -> PathBuf {
        let p = PathBuf::from(&v.path);
        if p.is_file() { return p }
        // il nome da solo, anche se il percorso viene da un altro sistema
        let name = v.path.rsplit(['/', '\\']).next().unwrap_or("");
        self.t().path.as_ref().and_then(|d| d.parent()).map(|d| d.join(name)).filter(|q| q.is_file()).unwrap_or(p)
    }
    /// Riceve i fotogrammi pronti e li mette nel documento.
    pub fn video_poll(&mut self) {
        let Some(mut l) = self.video.take() else { return };
        while let Ok(r) = l.player.rx.try_recv() { self.video_frame(&mut l, r) }
        // cambiata selezione o scheda: si ferma e carica per bene il fotogramma in vista
        let here = self.t().uid == l.tab && self.t().sel == [l.id];
        if !here && l.base.is_some() && l.player.busy != Some(Ask::Last) { l.play = None; l.moved = None; l.player.ask(l.want, Ask::Last) }
        if here || l.base.is_some() || l.player.busy.is_some() { self.video = Some(l) }
    }
    fn video_show(&mut self, l: &Live, t: f64, b: Arc<Vec<u8>>) {
        let Some(tab) = self.tabs.iter_mut().find(|x| x.uid == l.tab) else { return };
        // lo stesso provino di prima: niente da ridisegnare
        if tab.doc.node(l.id).is_some_and(|n| matches!(&n.kind, Kind::Image(i) if Arc::ptr_eq(&i.bytes, &b))) { return }
        tab.doc.edit(l.id, |n| if let Kind::Image(i) = &mut n.kind { i.bytes = b; if let Some(v) = &mut i.video { v.t = t } });
        tab.rev += 1;
    }
    fn video_frame(&mut self, l: &mut Live, (id, what, r): Reply) {
        if !l.player.current(id) { return }
        l.player.busy = None;
        let (t, b) = match r { Ok(v) => v, Err(e) => { l.err = Some(e); l.play = None; l.base = None; return } };
        self.video_show(l, t, Arc::new(b));
        // il tempo della riproduzione parte quando si vede il primo fotogramma
        if let Some(p) = l.play.as_mut().filter(|p| !p.2) { *p = (Instant::now(), t, true) }
        let Some(tab) = self.tabs.iter_mut().find(|x| x.uid == l.tab) else { l.base = None; return };
        if what == Ask::Last { if let Some(d) = l.base.take() { if d != tab.doc { tab.push_undo(tr("ui.video_choose_frame"), d); tab.dirty = true; } } }
    }
    /// Prima di salvare o esportare: aspetta il fotogramma definitivo.
    pub fn video_settle(&mut self) {
        let Some(mut l) = self.video.take() else { return };
        if l.base.is_some() {
            l.play = None;
            l.moved = None;
            if l.player.busy != Some(Ask::Last) { l.player.ask(l.want, Ask::Last) }
            let end = Instant::now() + Duration::from_secs(12);
            while l.base.is_some() && Instant::now() < end {
                match l.player.rx.recv_timeout(Duration::from_millis(200)) { Ok(r) => self.video_frame(&mut l, r), Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break, _ => {} }
            }
        }
        self.video = Some(l);
    }
    /// Provini del video: quelli degli ultimi due restano in memoria, così riselezionarlo è immediato.
    fn video_strip(&mut self, p: &Path, t: f64, ctx: &egui::Context) -> Arc<Strip> {
        let when = std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let k = self.strips.iter().position(|s| s.0 == p && s.1 == when);
        let s = match k { Some(k) => self.strips.remove(k).2, None => Strip::start(p.into(), t, ctx.clone()) };
        self.strips.push((p.into(), when, s.clone()));
        if self.strips.len() > 2 { self.strips.remove(0); }
        s
    }
    /// Barra sotto il video selezionato.
    pub fn video_bar(&mut self, ui: &mut egui::Ui, at: impl Fn(kurbo::Point) -> egui::Pos2, clip: egui::Rect) {
        let [id] = self.t().sel[..] else { return };
        let Some(v) = self.video_of(id) else { return };
        if self.cv.menu.is_some() { return }
        let uid = self.t().uid;
        if self.video.as_ref().is_some_and(|l| l.tab != uid || l.id != id || l.path != v.path) && self.video.as_ref().is_some_and(|l| l.base.is_some()) { return }
        if !self.video.as_ref().is_some_and(|l| l.tab == uid && l.id == id && l.path == v.path) {
            let f = self.video_file(&v);
            let strip = self.video_strip(&f, v.t, ui.ctx());
            self.video = Some(Live { tab: uid, id, path: v.path.clone(), player: Player::new(f, ui.ctx().clone()), base: None, play: None, strip, moved: None, want: v.t, err: None });
        }
        let mut l = self.video.take().unwrap();
        if l.player.busy.is_none() && l.play.is_none() && l.base.is_none() { l.want = v.t }
        let Some(b) = ops::world_bounds(&self.t().doc, id) else { return };
        let (a, z) = (at(b.origin()), at(kurbo::Point::new(b.x1, b.y1)));
        let w = (z.x - a.x).clamp(300., 620.);
        // sotto il video; se non c'è posto, dentro il bordo basso della vista
        let y = (z.y + 30.).min(clip.max.y - 48.).max(clip.min.y + 6.);
        let x = ((a.x + z.x - w) / 2.).clamp(clip.min.x + 6., (clip.max.x - w - 22.).max(clip.min.x + 6.));
        let step = 1. / v.fps.max(1.);
        let end = (v.dur - step).max(0.);
        let (mut go, mut last, mut relink, mut slide) = (None::<f64>, false, false, false);
        egui::Area::new(egui::Id::new("barra_video")).fixed_pos(pos2(x, y)).order(egui::Order::Middle).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| ui.horizontal(|ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing.x = 5.;
                if let Some(e) = &l.err {
                    if ui.button(tr("ui.video_find")).clicked() { relink = true }
                    ui.add(egui::Label::new(egui::RichText::new(e).color(Color32::from_rgb(255, 190, 90))).truncate()).on_hover_text(e);
                    return;
                }
                let playing = l.play.is_some();
                if icons::button(ui, if playing { icons::PAUSE } else { icons::PLAY }, 24., playing, tr(if playing { "ui.video_pause" } else { "ui.video_play" })).clicked() {
                    if playing { l.play = None; go = Some(l.want); last = true } else { l.play = Some((Instant::now(), if l.want >= end - step / 2. { 0. } else { l.want }, false)); l.player.cancel() }
                }
                for (d, i, n) in [(-1., icons::LEFT, "ui.video_prev"), (1., icons::RIGHT, "ui.video_next")] {
                    if icons::button(ui, i, 22., false, tr(n)).clicked() { l.play = None; go = Some((l.want + d * step).clamp(0., end)); last = true }
                }
                let t = format!("{} / {}", clock(l.want), clock(v.dur));
                let g = ui.painter().layout_no_wrap(t, FontId::monospace(11.), Color32::from_gray(200));
                let (r, resp) = ui.allocate_exact_size(vec2((ui.available_width() - g.size().x - 10.).max(60.), 24.), Sense::click_and_drag());
                let (x0, x1, cy) = (r.min.x + 7., r.max.x - 7., r.center().y);
                if let Some(p) = resp.interact_pointer_pos() {
                    l.play = None;
                    // sempre su un fotogramma vero
                    let q = ((((p.x - x0) / (x1 - x0)).clamp(0., 1.) as f64 * end) / step).round() * step;
                    if (q - l.want).abs() > 1e-6 { go = Some(q.min(end)); slide = true }
                }
                if resp.drag_stopped() || resp.clicked() { go = Some(go.unwrap_or(l.want)); last = true }
                let k = x0 + (x1 - x0) * if end > 0. { (l.want / end).clamp(0., 1.) as f32 } else { 0. };
                let p = ui.painter();
                p.line_segment([pos2(x0, cy), pos2(x1, cy)], Line::new(4_f32, Color32::from_gray(95)));
                p.line_segment([pos2(x0, cy), pos2(k, cy)], Line::new(4_f32, crate::dialogs::ACCENT));
                p.circle_filled(pos2(k, cy), if resp.hovered() || resp.dragged() { 7. } else { 6. }, Color32::WHITE);
                resp.widget_info(|| egui::WidgetInfo::slider(true, l.want, tr("ui.video_choose_frame")));
                let (tr, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(tr.min, g, Color32::WHITE);
            }));
        });
        if let Some((s, from, on)) = l.play {
            let t = if on { from + s.elapsed().as_secs_f64() } else { from };
            if t >= end { l.play = None; go = Some(end); last = true } else if l.player.busy.is_none() { go = Some(t) } else { l.want = t }
            ui.ctx().request_repaint_after(Duration::from_millis(8));
        }
        if let Some(t) = go {
            if l.base.is_none() { l.base = Some(self.t().doc.clone()) }
            l.want = t;
            l.strip.want.store(micros(t), Ordering::Relaxed);
            if slide {
                // si scorre sui provini; il fotogramma vero arriva quando ci si ferma
                l.player.cancel();
                l.moved = Some(Instant::now());
                if let Some((t, b)) = l.strip.nearest(t) { self.video_show(&l, t, b) }
            }
            if last { l.moved = None; l.player.ask(t, Ask::Last) } else if !slide { l.player.ask(t, Ask::Play) }
        }
        if let Some(m) = l.moved {
            const REST: Duration = Duration::from_millis(180);
            if m.elapsed() >= REST { l.moved = None; l.player.ask(l.want, Ask::Still) } else { ui.ctx().request_repaint_after(REST - m.elapsed()) }
        }
        self.video = Some(l);
        if relink {
            if let Some(p) = rfd::FileDialog::new().add_filter(tr("ui.video"), &EXT).pick_file() {
                let p = p.to_string_lossy().to_string();
                self.change(tr("ui.video_find"), |d| d.edit(id, |n| if let Kind::Image(ImageData { video: Some(v), .. }) = &mut n.kind { v.path = p }));
                self.video = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Ogni fotogramma è un grigio diverso: si vede subito se ne arriva uno sbagliato.
    fn make(name: &str, args: &[&str]) -> Option<PathBuf> {
        let exe = ffmpeg()?;
        let p = std::env::temp_dir().join(format!("vezeria_{}_{name}", std::process::id()));
        let o = quiet(&exe).args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=black:s=320x180:r=25:d=3,format=yuv420p,geq=lum='16+2*N':cb=128:cr=128"]).args(args).arg(&p).output().ok()?;
        if !o.status.success() { eprintln!("{}", String::from_utf8_lossy(&o.stderr)); return None }
        Some(p)
    }
    fn number(s: &Shot) -> i32 {
        let i = (s.h / 2 * s.w + s.w / 2) * 3;
        ((s.px[i] as f32 / 1.164) / 2.).round() as i32
    }
    #[test]
    #[cfg(feature = "h264")]
    fn frames_in_order() {
        // baseline, High con fotogrammi B e gruppi corti, video ruotato
        for (n, a) in [("base.mp4", &["-c:v", "libx264", "-profile:v", "baseline", "-crf", "8"][..]), ("b.mp4", &["-c:v", "libx264", "-bf", "3", "-g", "20", "-crf", "8"]), ("b.mov", &["-c:v", "libx264", "-bf", "2", "-crf", "8"])] {
            let Some(p) = make(n, a) else { eprintln!("ffmpeg assente: prova saltata"); return };
            let mut v = Video::open(&p).unwrap();
            assert!(matches!(v, Video::Native(..)), "{n}");
            let i = v.info();
            assert!((i.w, i.h) == (320, 180) && (i.dur - 3.).abs() < 0.01 && (i.fps - 25.).abs() < 0.1, "{i:?}");
            // avanti, indietro, a salti e oltre la fine
            for k in [0, 1, 2, 3, 30, 31, 74, 5, 21, 20, 19, 60, 0] {
                let s = v.at(k as f64 / 25.).unwrap();
                assert!((number(&s) - k).abs() <= 1, "{n}: chiesto {k}, arrivato {}", number(&s));
                assert!((s.t - k as f64 / 25.).abs() < 1e-3);
            }
            assert!((number(&v.at(99.).unwrap()) - 74).abs() <= 1);
            let _ = std::fs::remove_file(p);
        }
    }
    fn wait(s: &Strip, n: usize) {
        let t = Instant::now();
        while s.frames.lock().unwrap().len() < n { assert!(t.elapsed().as_secs() < 30, "{}", s.frames.lock().unwrap().len()); std::thread::sleep(Duration::from_millis(20)); }
    }
    fn check(s: &Strip, k: i32, tol: i32) {
        let (t, b) = s.nearest(k as f64 / 25.).unwrap();
        let i = image::load_from_memory(&b).unwrap().to_rgb8();
        let g = number(&Shot { w: i.width() as usize, h: i.height() as usize, px: i.into_raw(), t });
        // l'istante dichiarato dal provino è quello del fotogramma che contiene
        assert!((g as f64 - t * 25.).abs() <= tol as f64 && (t * 25. - k as f64).abs() <= 4., "chiesto {k}: istante {}, contenuto {g}", t * 25.);
    }
    #[test]
    #[cfg(feature = "h264")]
    fn long_groups() {
        // un solo fotogramma completo: il caso peggiore
        let Some(p) = make("lungo.mp4", &["-c:v", "libx264", "-bf", "3", "-g", "999", "-sc_threshold", "0", "-crf", "8"]) else { return };
        let (mut n, _) = Native::open(&p).unwrap();
        assert!((1..n.s.len()).any(|i| disposable(&n.packet(i, false).unwrap())));
        // a salti: i fotogrammi trascurabili si saltano, quello chiesto è sempre quello giusto
        for k in [70, 71, 72, 69, 68, 40, 74, 3, 73, 50, 51, 50, 49, 0] {
            for small in [1, 2] {
                let s = n.at(k as f64 / 25., small, &|| false).unwrap().unwrap();
                assert!((number(&s) - k).abs() <= 1, "chiesto {k}, arrivato {}", number(&s));
                assert!(s.w == 320 / small || s.w == 320);
            }
        }
        // interrotto, poi ripreso
        assert!(n.at(1.2, 1, &|| true).unwrap().is_none());
        assert!((number(&n.at(1.2, 1, &|| false).unwrap().unwrap()) - 30).abs() <= 1);
        let st = Strip::start(p.clone(), 0., egui::Context::default());
        let t = Instant::now();
        while st.nearest(2.96).is_none_or(|n| n.0 < 2.8) { assert!(t.elapsed().as_secs() < 30); std::thread::sleep(Duration::from_millis(20)) }
        for k in [0, 10, 37, 60, 74] { check(&st, k, 1) }
        let _ = std::fs::remove_file(p);
    }
    #[test]
    fn other_formats_and_errors() {
        assert!(Video::open(Path::new("/non/esiste.mp4")).is_err());
        let Some(p) = make("v.webm", &["-c:v", "libvpx-vp9", "-crf", "20", "-b:v", "0"]) else { return };
        let mut v = Video::open(&p).unwrap();
        assert!(matches!(v, Video::Ffmpeg(..)) && (v.info().w, v.info().h) == (320, 180) && (v.info().dur - 3.).abs() < 0.1);
        for k in [0, 40, 12] { assert!((number(&v.at(k as f64 / 25. + 0.01).unwrap()) - k).abs() <= 2) }
        assert!(v.at(50.).is_ok());
        let st = Strip::start(p.clone(), 0., egui::Context::default());
        wait(&st, 70);
        for k in [0, 20, 60] { check(&st, k, 2) }
        let _ = std::fs::remove_file(p);
        // la striscia di ffmpeg: stesso istante, stesso fotogramma
        let s = Shot { w: 3000, h: 2, px: vec![7; 18000], t: 0. };
        assert_eq!(image::load_from_memory(&s.encode(false)).unwrap().to_rgb8().dimensions(), (1000, 1));
    }
    /// Tempi su un video vero: VEZERIA_VIDEO=file cargo test --release video_times -- --nocapture
    #[test]
    #[cfg(feature = "h264")]
    fn video_times() {
        let Some(p) = std::env::var_os("VEZERIA_VIDEO").map(PathBuf::from) else { return };
        let (mut n, i) = Native::open(&p).unwrap();
        println!("{i:?}");
        for q in [0.1, 0.5, 0.501, 0.45, 0.9, 0.05] { let t = Instant::now(); let s = n.at(q * i.dur, 1, &|| false).unwrap().unwrap(); println!("fotogramma intero a {:.2} s: {:?}", s.t, t.elapsed()); }
        let b = n.at(0.5 * i.dur, 1, &|| false).unwrap().unwrap().t;
        for d in [1., 1., 1., -2., -1.] { let t = Instant::now(); let s = n.at(b + d / i.fps, 1, &|| false).unwrap().unwrap(); println!("vicino {d:+}: {:?} ({:.3})", t.elapsed(), s.t); }
        let t = Instant::now(); let mut c = 0;
        while t.elapsed().as_secs_f64() < 3. { n.at(b + t.elapsed().as_secs_f64(), 2, &|| false).unwrap(); c += 1 }
        println!("riproduzione: {} al secondo", c / 3);
        let (s, t) = (Strip::start(p, 0., egui::Context::default()), Instant::now());
        let mut last = 0;
        for _ in 0..240 { std::thread::sleep(Duration::from_millis(250)); let f = s.frames.lock().unwrap(); if f.len() != last { last = f.len(); println!("{:.1} s: {} provini, {} KB", t.elapsed().as_secs_f64(), last, f.values().map(|b| b.len()).sum::<usize>() / 1024) } }
    }
}
