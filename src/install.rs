//! Aggiornamento sul posto: scarica la versione nuova da GitHub, ne controlla l'impronta e la mette al posto di questa.
//! Se qualcosa va storto il programma presente non viene toccato.
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const NOTICES: &str = "THIRD_PARTY_NOTICES.html";
const LIMIT: u64 = 200 << 20;

/// Archivio pubblicato per questo sistema e nome del programma al suo interno.
fn package() -> Option<(&'static str, &'static str)> {
    // chi lo ha costruito da sé, con il decodificatore H.264, non deve ritrovarsi con una copia diversa
    if cfg!(feature = "h264") || !cfg!(target_arch = "x86_64") { return None }
    if cfg!(windows) { Some(("vezeria-windows-x64.zip", "vezeria.exe")) } else if cfg!(target_os = "linux") { Some(("vezeria-linux-x64.tar.gz", "vezeria")) } else { None }
}
/// Il file in esecuzione, letto prima di spostarlo.
fn me() -> Option<PathBuf> {
    static P: Mutex<Option<PathBuf>> = Mutex::new(None);
    let mut p = P.lock().unwrap();
    if p.is_none() { *p = std::env::current_exe().ok().and_then(|p| if cfg!(windows) { Some(p) } else { p.canonicalize().ok() }) }
    p.clone()
}
/// Si può aggiornare da soli? Serve un archivio per questo sistema e una cartella in cui si può scrivere.
pub fn possible() -> bool {
    static YES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *YES.get_or_init(|| {
        let (Some(_), Some(exe)) = (package(), me()) else { return false };
        let t = beside(&exe, "prova");
        let ok = fs::write(&t, b"").is_ok();
        let _ = fs::remove_file(&t);
        ok
    })
}
/// `vezeria.exe` → `vezeria.vecchio.exe`, nella stessa cartella.
fn beside(exe: &Path, tag: &str) -> PathBuf {
    let s = exe.file_stem().unwrap_or_default().to_string_lossy();
    exe.with_file_name(match exe.extension() { Some(e) => format!("{s}.{tag}.{}", e.to_string_lossy()), None => format!("{s}.{tag}") })
}
fn old(exe: &Path, i: usize) -> PathBuf { beside(exe, &format!("old{i}")) }
/// All'avvio: toglie la copia lasciata da un aggiornamento. Su Windows può servire qualche istante perché quella vecchia si chiuda.
pub fn clean() {
    let Some(exe) = me() else { return };
    if !(0..9).any(|i| old(&exe, i).exists()) { return }
    std::thread::spawn(move || for _ in 0..20 {
        (0..9).for_each(|i| drop(fs::remove_file(old(&exe, i))));
        if !(0..9).any(|i| old(&exe, i).exists()) { break }
        std::thread::sleep(Duration::from_millis(500));
    });
}

fn hex(b: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, b).as_ref().iter().map(|x| format!("{x:02x}")).collect()
}
/// Un file da un archivio, cercato per nome in qualunque cartella.
fn unpack(a: &[u8], name: &str) -> Option<Vec<u8>> {
    if a.starts_with(b"PK") { from_zip(a, name) } else { from_tgz(a, name) }
}
fn is_file(path: &[u8], name: &str) -> bool {
    std::str::from_utf8(path).is_ok_and(|p| p.rsplit(['/', '\\']).next() == Some(name))
}
fn from_zip(a: &[u8], name: &str) -> Option<Vec<u8>> {
    let n2 = |i: usize| a.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let n4 = |i: usize| a.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let end = (0..=a.len().checked_sub(22)?).rev().take(66_000).find(|i| a[*i..].starts_with(b"PK\x05\x06"))?;
    let (count, mut p) = (n2(end + 10)?, n4(end + 16)?);
    for _ in 0..count {
        if !a.get(p..)?.starts_with(b"PK\x01\x02") { return None }
        let (how, crc, packed, size, l, skip, at) = (n2(p + 10)?, n4(p + 16)?, n4(p + 20)?, n4(p + 24)?, n2(p + 28)?, n2(p + 30)? + n2(p + 32)?, n4(p + 42)?);
        if is_file(a.get(p + 46..p + 46 + l)?, name) {
            if size as u64 > LIMIT { return None }
            let from = at + 30 + n2(at + 26)? + n2(at + 28)?;
            let raw = a.get(from..from.checked_add(packed)?)?;
            let mut o = vec![];
            match how { 0 => o.extend(raw), 8 => { flate2::read::DeflateDecoder::new(raw).take(LIMIT).read_to_end(&mut o).ok()?; } _ => return None }
            let mut c = flate2::Crc::new();
            c.update(&o);
            return (o.len() == size && c.sum() as usize == crc).then_some(o);
        }
        p += 46 + l + skip;
    }
    None
}
fn from_tgz(a: &[u8], name: &str) -> Option<Vec<u8>> {
    let mut t = vec![];
    flate2::read::GzDecoder::new(a).take(LIMIT).read_to_end(&mut t).ok()?;
    let mut p = 0;
    while let Some(h) = t.get(p..p + 512) {
        if h[0] == 0 { break }
        let text = |r: std::ops::Range<usize>| h[r].split(|b| *b == 0).next().unwrap_or(&[]);
        let size = usize::from_str_radix(std::str::from_utf8(text(124..136)).ok()?.trim(), 8).ok()?;
        if matches!(h[156], b'0' | 0) && is_file(text(0..100), name) { return t.get(p + 512..p + 512 + size).map(|b| b.to_vec()) }
        p += 512 + size.div_ceil(512) * 512;
    }
    None
}
/// La copia nuova parte davvero su questo computer? Per esempio su Linux potrebbe mancare una libreria.
fn starts(p: &Path) -> bool {
    use std::process::{Command, Stdio};
    let Ok(mut c) = Command::new(p).arg("--help").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return false };
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(30) {
        match c.try_wait() { Ok(Some(s)) => return s.success(), Ok(None) => std::thread::sleep(Duration::from_millis(50)), Err(_) => break }
    }
    let _ = c.kill();
    false
}
/// Mette `new` al posto di `exe`. Un programma aperto non si può sovrascrivere, ma si può rinominare: la copia vecchia sparisce al prossimo avvio.
fn replace(exe: &Path, new: &[u8], check: impl Fn(&Path) -> bool) -> Result<(), &'static str> {
    const W: &str = "ui.install_no_write";
    let t = beside(exe, "new");
    let undo = |e| { let _ = fs::remove_file(&t); Err(e) };
    if fs::write(&t, new).is_err() { return undo(W) }
    if let Ok(m) = fs::metadata(exe) { let _ = fs::set_permissions(&t, m.permissions()); }
    if !check(&t) { return undo("ui.install_bad") }
    let Some(o) = (0..9).map(|i| old(exe, i)).find(|o| { let _ = fs::remove_file(o); !o.exists() }) else { return undo(W) };
    if fs::rename(exe, &o).is_err() { return undo(W) }
    if fs::rename(&t, exe).is_err() {
        let _ = fs::rename(&o, exe);
        return undo(W);
    }
    // su Linux si può togliere subito; su Windows è ancora in uso
    let _ = fs::remove_file(&o);
    Ok(())
}
/// Scarica e installa. `api`: descrizione dell'ultima versione; `files`: cartella da cui si scaricano gli archivi.
fn run(api: &str, files: &str, mine: &str, (name, inner): (&str, &str), exe: &Path, done: &AtomicU32, check: impl Fn(&Path) -> bool) -> Result<String, &'static str> {
    const N: &str = "ui.install_no_net";
    let s = crate::update::agent(20).get(api).header("Accept", "application/vnd.github+json").call().map_err(|_| N)?.body_mut().with_config().limit(1 << 20).read_to_string().map_err(|_| N)?;
    let v: serde_json::Value = serde_json::from_str(&s).map_err(|_| N)?;
    let tag = v["tag_name"].as_str().and_then(crate::update::clean_version).ok_or(N)?;
    if !crate::update::is_newer(&tag, mine) { return Err("ui.update_none") }
    let sum = v["assets"].as_array().and_then(|a| a.iter().find(|a| a["name"] == name)).and_then(|a| a["digest"].as_str()?.strip_prefix("sha256:").map(|s| s.to_lowercase())).ok_or("ui.install_bad")?;
    let mut r = crate::update::agent(900).get(&format!("{files}/v{tag}/{name}")).call().map_err(|_| N)?;
    let total = r.body().content_length().unwrap_or(8 << 20).max(1);
    let (mut b, mut part, mut body) = (vec![], [0; 1 << 16], r.body_mut().with_config().limit(LIMIT).reader());
    loop {
        match body.read(&mut part) {
            Ok(0) => break,
            Ok(n) => { b.extend(&part[..n]); done.store((b.len() as u64 * 100 / total).min(99) as u32, Ordering::Relaxed) }
            Err(_) => return Err(N),
        }
    }
    if hex(&b) != sum { return Err("ui.install_bad") }
    let new = unpack(&b, inner).ok_or("ui.install_bad")?;
    replace(exe, &new, check)?;
    // le licenze stanno accanto al programma solo se è rimasto nella sua cartella
    let n = exe.with_file_name(NOTICES);
    if n.exists() { if let Some(t) = unpack(&b, NOTICES) { let _ = fs::write(n, t); } }
    Ok(tag)
}
pub fn install(done: &AtomicU32) -> Result<String, &'static str> {
    let (Some(p), Some(exe)) = (package(), me()) else { return Err("ui.install_no_write") };
    run(crate::update::API, "https://github.com/vezeria/vezeria/releases/download", env!("CARGO_PKG_VERSION"), p, &exe, done, starts)
}

/// Documenti da riaprire dopo la chiusura, se la si è chiesta per usare la versione nuova.
static AGAIN: Mutex<Option<Vec<PathBuf>>> = Mutex::new(None);
pub fn restart_with(files: Option<Vec<PathBuf>>) { *AGAIN.lock().unwrap() = files }
/// Da chiamare a finestra chiusa.
pub fn restart() {
    if let (Some(f), Some(exe)) = (AGAIN.lock().unwrap().take(), me()) { let _ = std::process::Command::new(exe).args(f).spawn(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let (mut o, mut c) = (vec![], vec![]);
        for (n, b) in files {
            let mut z = flate2::write::DeflateEncoder::new(vec![], Default::default());
            z.write_all(b).unwrap();
            let (z, mut k) = (z.finish().unwrap(), flate2::Crc::new());
            k.update(b);
            let at = o.len() as u32;
            let mut h = vec![20, 0, 0, 0, 8, 0, 0, 0, 0, 0];
            for x in [k.sum(), z.len() as u32, b.len() as u32] { h.extend(x.to_le_bytes()) }
            h.extend((n.len() as u16).to_le_bytes());
            h.extend([0, 0]);
            o.extend(b"PK\x03\x04"); o.extend(&h); o.extend(n.as_bytes()); o.extend(&z);
            c.extend(b"PK\x01\x02\x14\x00"); c.extend(&h); c.extend([0; 10]); c.extend(at.to_le_bytes()); c.extend(n.as_bytes());
        }
        let (at, n) = (o.len() as u32, files.len() as u16);
        o.extend(&c);
        o.extend(b"PK\x05\x06\0\0\0\0"); o.extend(n.to_le_bytes()); o.extend(n.to_le_bytes()); o.extend((c.len() as u32).to_le_bytes()); o.extend(at.to_le_bytes()); o.extend([0, 0]);
        o
    }
    fn tgz(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut t = vec![];
        for (n, b) in files {
            let mut h = [0u8; 512];
            h[..n.len()].copy_from_slice(n.as_bytes());
            h[124..135].copy_from_slice(format!("{:011o}", b.len()).as_bytes());
            h[156] = b'0';
            t.extend(h); t.extend(*b); t.resize(t.len().div_ceil(512) * 512, 0);
        }
        t.extend([0; 1024]);
        let mut z = flate2::write::GzEncoder::new(vec![], Default::default());
        z.write_all(&t).unwrap();
        z.finish().unwrap()
    }
    /// Un finto GitHub: la descrizione della versione, poi l'archivio.
    fn github(json: String, file: Vec<u8>) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || for s in l.incoming().take(2) {
            let mut s = s.unwrap();
            let mut q = [0; 4096];
            let n = s.read(&mut q).unwrap();
            let b: &[u8] = if q[..n].starts_with(b"GET /api") { json.as_bytes() } else if q[..n].starts_with(b"GET /files/v9.0.0/a.zip ") { &file } else { b"" };
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len()).as_bytes());
            let _ = s.write_all(b);
        });
        url
    }
    fn folder(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vezeria_{n}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }
    #[test]
    fn archives() {
        let big: Vec<u8> = (0..70_000u32).map(|i| (i * i >> 7) as u8).collect();
        let f: [(&str, &[u8]); 3] = [("v/README.md", b"ciao"), ("v/vezeria.exe", &big), ("v/vuoto", b"")];
        for a in [zip(&f), tgz(&f)] {
            assert!(unpack(&a, "vezeria.exe").as_ref() == Some(&big) && unpack(&a, "README.md").unwrap() == b"ciao" && unpack(&a, "altro").is_none());
            for k in [0, 3, 40, a.len() / 2] { assert!(unpack(&a[..k], "vezeria.exe").is_none()) }
        }
    }
    #[test]
    fn the_program_is_replaced_in_its_place() {
        let d = folder("agg");
        // il nome scelto dall'utente resta
        let exe = d.join("Mio Vezeria.exe");
        fs::write(&exe, "vecchio").unwrap();
        fs::write(d.join(NOTICES), "vecchie").unwrap();
        let a = zip(&[("x/vezeria.exe", b"nuovo"), ("x/THIRD_PARTY_NOTICES.html", b"nuove")]);
        let json = |sum: &str, tag: &str| format!(r#"{{"tag_name":"{tag}","assets":[{{"name":"altro","digest":"sha256:00"}},{{"name":"a.zip","digest":"sha256:{sum}"}}]}}"#);
        let go = |json: String, file: &[u8], ok: bool| { let u = github(json, file.to_vec()); run(&format!("{u}/api"), &format!("{u}/files"), "0.1.1", ("a.zip", "vezeria.exe"), &exe, &AtomicU32::new(0), |_| ok) };
        // impronta sbagliata, versione non più nuova, programma che non parte: non cambia niente
        assert_eq!(go(json(&hex(b"altro"), "v9.0.0"), &a, true), Err("ui.install_bad"));
        assert_eq!(go(json(&hex(&a), "v0.1.1"), &a, true), Err("ui.update_none"));
        assert_eq!(go(json(&hex(&a), "v9.0.0"), &a, false), Err("ui.install_bad"));
        assert_eq!(go("{}".into(), &a, true), Err("ui.install_no_net"));
        assert_eq!(fs::read_dir(&d).unwrap().count(), 2);
        assert_eq!(fs::read(&exe).unwrap(), b"vecchio");
        assert_eq!(go(json(&hex(&a), "v9.0.0"), &a, true), Ok("9.0.0".into()));
        assert_eq!((fs::read(&exe).unwrap(), fs::read(d.join(NOTICES)).unwrap()), (b"nuovo".to_vec(), b"nuove".to_vec()));
        assert_eq!(fs::read_dir(&d).unwrap().count(), 2, "un solo programma, nessun avanzo");
        fs::remove_dir_all(&d).unwrap();
    }
}
