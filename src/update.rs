//! Avviso di nuova versione: chiede a GitHub quale sia l'ultima pubblicata e, se è più recente, propone di aggiornare o di aprire il sito.
//! Niente si scarica finché non lo si chiede. Senza rete non succede niente e il programma funziona come sempre.
use crate::i18n::{current, set_setting, setting};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const API: &str = "https://api.github.com/repos/vezeria/vezeria/releases/latest";
const DAY: u64 = 24 * 3600;

type Version = [u32; 3];

/// Esito dell'ultimo controllo chiesto dal menu.
#[derive(Clone, PartialEq, Debug)]
pub enum Answer {
    Newer(String),
    Latest,
    Failed,
}
#[derive(Clone, Default)]
pub struct Updates {
    answer: Arc<Mutex<Option<Answer>>>,
    /// versione più recente di questa, da mostrare in alto
    pub newer: Option<String>,
    pub busy: bool,
    pub job: Job,
    progress: Arc<AtomicU32>,
    result: Arc<Mutex<Option<Result<String, &'static str>>>>,
}
/// Aggiornamento sul posto.
#[derive(Clone, Default, PartialEq, Debug)]
pub enum Job {
    #[default]
    None,
    Running,
    /// versione installata: vale dal prossimo avvio
    Ready(String),
}

/// "v0.1.2" → [0, 1, 2]. Le versioni di prova, come "0.2.0-beta", non vengono proposte.
fn parse(s: &str) -> Option<Version> {
    let s = s.trim();
    let v: Vec<u32> = s.strip_prefix(['v', 'V']).unwrap_or(s).split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    matches!(v.len(), 1..=3).then(|| std::array::from_fn(|i| v.get(i).copied().unwrap_or(0)))
}
pub fn clean_version(s: &str) -> Option<String> {
    parse(s).map(plain)
}
pub fn is_newer(found: &str, mine: &str) -> bool {
    matches!((parse(found), parse(mine)), (Some(a), Some(b)) if a > b)
}
fn plain(v: Version) -> String {
    format!("{}.{}.{}", v[0], v[1], v[2])
}
/// Pagina da aprire: sempre il sito di Vezeria, mai un indirizzo ricevuto dalla rete.
pub fn site() -> &'static str {
    if current() == "it" { "https://www.vezeria.com/it/#download" } else { "https://www.vezeria.com/#download" }
}
/// Pagina iniziale del sito, nella lingua del programma.
pub fn home() -> &'static str {
    if current() == "it" { "https://www.vezeria.com/it/" } else { "https://www.vezeria.com/" }
}
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}
/// Un controllo al giorno basta. Un orologio spostato indietro non deve bloccare i controlli.
fn due(last: Option<u64>, now: u64) -> bool {
    last.is_none_or(|l| now < l || now - l >= DAY)
}
pub fn automatic() -> bool {
    setting("update_check").as_deref() != Some("off")
}
pub fn set_automatic(on: bool) {
    set_setting("update_check", if on { "on" } else { "off" });
}

/// `secs`: quanto può durare in tutto una richiesta.
pub fn agent(secs: u64) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig};
    // i certificati sono quelli del sistema: così funziona anche dietro antivirus e reti aziendali
    let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider())).build();
    ureq::Agent::config_builder().tls_config(tls).timeout_connect(Some(Duration::from_secs(15))).timeout_global(Some(Duration::from_secs(secs))).user_agent(concat!("Vezeria/", env!("CARGO_PKG_VERSION"))).build().into()
}
fn fetch(url: &str) -> Option<String> {
    let s = agent(10).get(url).header("Accept", "application/vnd.github+json").call().ok()?.body_mut().with_config().limit(1 << 20).read_to_string().ok()?;
    let v: serde_json::Value = serde_json::from_str(&s).ok()?;
    parse(v.get("tag_name")?.as_str()?).map(plain)
}
fn ask(url: &str, mine: &str) -> Answer {
    match fetch(url) {
        Some(v) if is_newer(&v, mine) => Answer::Newer(v),
        Some(_) => Answer::Latest,
        None => Answer::Failed,
    }
}

impl Updates {
    /// All'avvio: mostra ciò che si sapeva già e, se è passato un giorno, controlla di nuovo.
    pub fn start(ctx: &egui::Context) -> Updates {
        let mut u = Updates::default();
        if !automatic() { return u }
        u.known(setting("update_latest"), setting("update_skip"));
        if due(setting("update_time").and_then(|t| t.parse().ok()), now()) { u.check(ctx, false) }
        u
    }
    fn known(&mut self, latest: Option<String>, skip: Option<String>) {
        self.newer = latest.filter(|v| is_newer(v, env!("CARGO_PKG_VERSION")) && skip.as_ref() != Some(v));
    }
    /// `asked`: chiesto dal menu, quindi serve una risposta anche se non c'è niente di nuovo.
    pub fn check(&mut self, ctx: &egui::Context, asked: bool) {
        if self.busy { return }
        self.busy = asked;
        let (out, ctx) = (self.answer.clone(), ctx.clone());
        std::thread::spawn(move || {
            *out.lock().unwrap() = Some(ask(API, env!("CARGO_PKG_VERSION")));
            ctx.request_repaint();
        });
    }
    /// Raccoglie la risposta arrivata, se c'è. Restituisce qualcosa solo per i controlli chiesti dal menu.
    pub fn poll(&mut self) -> Option<Answer> {
        let a = self.answer.lock().unwrap().take()?;
        let asked = std::mem::take(&mut self.busy);
        // se la rete manca si riprova al prossimo avvio
        if a != Answer::Failed { set_setting("update_time", &now().to_string()) }
        if let Answer::Newer(v) = &a {
            set_setting("update_latest", v);
            // chi lo chiede dal menu rivede anche una versione che aveva nascosto
            self.known(Some(v.clone()), if asked { None } else { setting("update_skip") });
        }
        asked.then_some(a)
    }
    /// Scarica la versione nuova e la mette al posto di questa.
    pub fn install(&mut self, ctx: &egui::Context) {
        if self.job != Job::None { return }
        self.job = Job::Running;
        self.progress.store(0, Ordering::Relaxed);
        let (p, out, ctx) = (self.progress.clone(), self.result.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = crate::install::install(&p);
            *out.lock().unwrap() = Some(r);
            ctx.request_repaint();
        });
    }
    pub fn percent(&self) -> u32 { self.progress.load(Ordering::Relaxed) }
    /// Esito dell'aggiornamento, quando finisce.
    pub fn installed(&mut self) -> Option<Result<String, &'static str>> {
        let r = self.result.lock().unwrap().take()?;
        self.job = match &r { Ok(v) => Job::Ready(v.clone()), Err(_) => Job::None };
        Some(r)
    }
    /// Nasconde l'avviso fino alla versione successiva.
    pub fn skip(&mut self) {
        if let Some(v) = self.newer.take() { set_setting("update_skip", &v) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    /// Un server che risponde una volta sola con il testo dato.
    fn server(status: &str, body: &str) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (url, r) = (format!("http://{}/latest", l.local_addr().unwrap()), format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()));
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let _ = s.read(&mut [0; 4096]);
            let _ = s.write_all(r.as_bytes());
        });
        url
    }
    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(is_newer("v0.1.1", "0.1.0") && is_newer("0.1.10", "0.1.9") && is_newer("v1", "0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0") && !is_newer("0.0.9", "0.1.0"));
        for s in ["", "v", "nuova", "0.2.0-beta", "1.2.3.4", "0.1.x"] { assert!(!is_newer(s, "0.1.0"), "{s}") }
    }
    #[test]
    fn once_a_day() {
        assert!(due(None, 1000) && due(Some(0), DAY) && due(Some(5000), 1000));
        assert!(!due(Some(1000), 1000 + DAY - 1));
    }
    #[test]
    fn answers_from_the_network() {
        assert_eq!(ask(&server("200 OK", r#"{"tag_name":"v0.3.0","html_url":"https://example.com"}"#), "0.1.0"), Answer::Newer("0.3.0".into()));
        assert_eq!(ask(&server("200 OK", r#"{"tag_name":"v0.1.0"}"#), "0.1.0"), Answer::Latest);
        for (s, b) in [("200 OK", "<html>"), ("200 OK", "{}"), ("404 Not Found", "{}"), ("403 Forbidden", r#"{"message":"rate limit"}"#)] {
            assert_eq!(ask(&server(s, b), "0.1.0"), Answer::Failed);
        }
        // nessuno in ascolto
        assert_eq!(ask("http://127.0.0.1:1/", "0.1.0"), Answer::Failed);
    }
    #[test]
    fn a_hidden_version_stays_hidden() {
        let mut u = Updates::default();
        u.known(Some("99.0.0".into()), None);
        assert_eq!(u.newer.as_deref(), Some("99.0.0"));
        u.known(Some("99.0.0".into()), Some("99.0.0".into()));
        assert_eq!(u.newer, None);
        u.known(Some("99.0.1".into()), Some("99.0.0".into()));
        assert_eq!(u.newer.as_deref(), Some("99.0.1"));
        // dopo l'aggiornamento l'avviso salvato non vale più
        u.known(Some(env!("CARGO_PKG_VERSION").into()), None);
        assert_eq!(u.newer, None);
    }
}
