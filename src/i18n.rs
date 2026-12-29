//! Traduzioni. I testi stanno in `lang/*.json`, mai nel codice: qui si usano solo le chiavi.
//! Si possono aggiungere lingue senza ricompilare, mettendo un .json nella cartella `lang`
//! accanto al programma o in quella dei dati utente.
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::RwLock;

type Table = HashMap<&'static str, &'static str>;
const BUILTIN: [(&str, &str); 2] = [("it", include_str!("../lang/it.json")), ("en", include_str!("../lang/en.json"))];
static CUR: RwLock<Option<(String, &'static Table)>> = RwLock::new(None);

/// Cartella dei dati dell'utente (impostazioni, recupero, lingue aggiunte).
pub fn data_dir() -> Option<PathBuf> {
    let e = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let b = if cfg!(windows) { e("APPDATA") } else if cfg!(target_os = "macos") { e("HOME").map(|h| h.join("Library/Application Support")) } else { e("XDG_DATA_HOME").or(e("HOME").map(|h| h.join(".local/share"))) };
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| b.map(|b| {
        let d = b.join("Vezeria");
        // impostazioni e copie di recupero di quando il programma si chiamava Vezier o Vettoria
        for old in ["Vezier", "Vettoria"] { if !d.exists() && b.join(old).is_dir() { let _ = std::fs::rename(b.join(old), &d); } }
        d
    })).clone()
}
fn parse(s: &str) -> Option<BTreeMap<String, String>> {
    serde_json::from_str(s.trim_start_matches('\u{feff}')).ok()
}
/// Lingue aggiunte dall'utente: codice (nome del file) e contenuto.
fn external() -> Vec<(String, BTreeMap<String, String>)> {
    let exe = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.join("lang")));
    let mut o = vec![];
    for d in [exe, data_dir().map(|d| d.join("lang"))].into_iter().flatten() {
        for p in std::fs::read_dir(d).into_iter().flatten().filter_map(|e| e.ok()).map(|e| e.path()) {
            if p.extension().is_some_and(|e| e == "json") {
                if let (Some(c), Some(t)) = (p.file_stem(), std::fs::read_to_string(&p).ok().and_then(|s| parse(&s))) {
                    o.push((c.to_string_lossy().to_lowercase(), t));
                }
            }
        }
    }
    o
}
/// (codice, nome della lingua)
pub fn available() -> Vec<(String, String)> {
    let mut v: BTreeMap<String, String> = BTreeMap::new();
    for (c, t) in BUILTIN.iter().filter_map(|(c, s)| Some((c.to_string(), parse(s)?))).chain(external()) {
        let n = t.get("_language").cloned().unwrap_or_else(|| c.clone());
        v.insert(c, n);
    }
    v.into_iter().collect()
}
/// Attiva una lingua. Le voci mancanti si leggono in inglese, poi in italiano.
pub fn set(code: &str) {
    let mut m: BTreeMap<String, String> = BTreeMap::new();
    let ext = external();
    for c in ["it", "en", code] {
        for (_, s) in BUILTIN.iter().filter(|b| b.0 == c) {
            m.extend(parse(s).unwrap_or_default());
        }
        for (_, t) in ext.iter().filter(|e| e.0 == c) {
            m.extend(t.iter().filter(|e| !e.1.trim().is_empty()).map(|(k, v)| (k.clone(), v.clone())));
        }
    }
    // la tabella resta in memoria: i testi possono essere usati ovunque come &'static str
    let t: Table = m.into_iter().map(|(k, v)| (&*k.leak(), &*v.leak())).collect();
    *CUR.write().unwrap() = Some((code.into(), Box::leak(Box::new(t))));
}
fn settings() -> Option<PathBuf> {
    data_dir().map(|d| d.join("impostazioni.json"))
}
/// Lingua scelta in precedenza dal menu, altrimenti inglese, qualunque sia quella del sistema.
pub fn init() {
    let have = available();
    let pick = |c: &str| {
        let c = c.to_lowercase().replace('_', "-");
        let base = c.split(['-', '.']).next().unwrap_or("").to_string();
        have.iter().find(|h| h.0 == c).or(have.iter().find(|h| h.0 == base)).map(|h| h.0.clone())
    };
    let saved = setting("lang");
    set(&saved.and_then(|s| pick(&s)).unwrap_or("en".into()));
}
pub fn choose(code: &str) {
    set(code);
    set_setting("lang", code);
}
/// Preferenze dell'utente, conservate fra un avvio e l'altro.
pub fn setting(key: &str) -> Option<String> {
    settings().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| parse(&s)).and_then(|m| m.get(key).cloned())
}
pub fn set_setting(key: &str, v: &str) {
    let Some(p) = settings() else { return };
    let mut m = std::fs::read_to_string(&p).ok().and_then(|s| parse(&s)).unwrap_or_default();
    m.insert(key.into(), v.into());
    let _ = p.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(p, serde_json::to_string_pretty(&m).unwrap_or_default());
}
pub fn current() -> String {
    CUR.read().unwrap().as_ref().map(|c| c.0.clone()).unwrap_or("it".into())
}
/// Testo della chiave nella lingua attiva.
pub fn tr(key: &str) -> &'static str {
    let get = || CUR.read().unwrap().as_ref().map(|c| c.1);
    let t = get().unwrap_or_else(|| {
        set("it");
        get().unwrap()
    });
    // una chiave sconosciuta si vede com'è, invece di bloccare il programma
    t.get(key).copied().unwrap_or_else(|| &*key.to_string().leak())
}
/// true se `name` è il testo della chiave in una qualsiasi lingua inclusa o in quella attiva:
/// un file creato in italiano deve comportarsi allo stesso modo anche in inglese.
pub fn is(name: &str, key: &str) -> bool {
    static T: std::sync::OnceLock<Vec<BTreeMap<String, String>>> = std::sync::OnceLock::new();
    name == tr(key) || T.get_or_init(|| BUILTIN.iter().filter_map(|b| parse(b.1)).collect()).iter().any(|t| t.get(key).is_some_and(|v| v == name))
}
/// Testo con segnaposto numerati: {0}, {1}…
pub fn trf(key: &str, args: &[String]) -> String {
    let s = tr(key);
    let mut o = String::with_capacity(s.len() + 32);
    let mut rest = s;
    // una sola passata: il testo inserito non viene mai riletto come segnaposto
    while let Some(i) = rest.find('{') {
        o.push_str(&rest[..i]);
        let end = rest[i..].find('}').map(|e| i + e);
        match end.and_then(|e| Some((e, args.get(rest[i + 1..e].parse::<usize>().ok()?)?))) {
            Some((e, a)) => {
                o.push_str(a);
                rest = &rest[e + 1..];
            }
            None => {
                o.push('{');
                rest = &rest[i + 1..];
            }
        }
    }
    o + rest
}
/// Scorciatoia da tastiera scritta nella lingua attiva.
pub fn keys(k: &str) -> String {
    let k = k.replace("Shift", tr("key.shift"));
    let k = if k == "Del" { tr("key.delete").into() } else { k };
    if cfg!(target_os = "macos") { k.replace("Ctrl+", "Cmd+") } else { k }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    fn src() -> Vec<(String, String)> {
        let d = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()).map(|p| (p.file_name().unwrap().to_string_lossy().to_string(), std::fs::read_to_string(p).unwrap())).filter(|f| f.0 != "i18n.rs").collect()
    }
    fn holes(s: &str) -> BTreeSet<String> {
        s.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|p| p.0.to_string()).filter(|p| p.parse::<usize>().is_ok()).collect()
    }
    /// Ogni file in lang/ deve avere le stesse voci e gli stessi segnaposto dell'italiano.
    #[test]
    fn languages_complete() {
        let it = parse(BUILTIN[0].1).unwrap();
        for p in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/lang")).unwrap().map(|e| e.unwrap().path()) {
            let t = parse(&std::fs::read_to_string(&p).unwrap()).unwrap_or_else(|| panic!("{p:?}: JSON non valido"));
            let (a, b): (BTreeSet<_>, BTreeSet<_>) = (it.keys().collect(), t.keys().collect());
            assert!(a == b, "{p:?}: mancano {:?}, in più {:?}", a.difference(&b).collect::<Vec<_>>(), b.difference(&a).collect::<Vec<_>>());
            for (k, v) in &t {
                assert!(!v.trim().is_empty(), "{p:?}: {k} è vuota");
                assert_eq!(holes(v), holes(&it[k]), "{p:?}: segnaposto diversi in {k}");
            }
        }
    }
    /// Le chiavi usate nel codice esistono, e nessuna voce è rimasta orfana.
    #[test]
    fn keys_match_code() {
        let it = parse(BUILTIN[0].1).unwrap();
        let all: String = src().into_iter().map(|f| f.1).collect();
        let used: BTreeSet<&str> = all.split('"').filter(|s| ["ui.", "key.", "tool.", "effect.", "brush.", "blend.", "prop.", "node.", "tip."].iter().any(|p| s.starts_with(p)) && !s.contains(' ')).collect();
        let miss: Vec<_> = used.iter().filter(|k| !it.contains_key(**k)).collect();
        assert!(miss.is_empty(), "chiavi inesistenti: {miss:?}");
        let orphan: Vec<_> = it.keys().filter(|k| !k.starts_with('_') && !k.starts_with("sheet.err.") && !["key.shift", "key.delete"].contains(&k.as_str()) && !used.contains(k.as_str())).collect();
        assert!(orphan.is_empty(), "voci mai usate: {orphan:?}");
    }
    /// Impedisce di riscrivere testi direttamente nel codice.
    #[test]
    fn no_text_in_code() {
        let mut bad = vec![];
        for (f, s) in src() {
            let s = s.split("#[cfg(test)]").next().unwrap().to_string();
            for (i, l) in s.lines().enumerate() {
                for call in ["ui.label(\"", "ui.weak(\"", "ui.strong(\"", "ui.button(\"", "small_button(\"", "menu_button(\"", "self.say(\"", "on_hover_text(\"", "hint_text(\"", "self.change(\"", "self.act(\"", "edit_sel(\"", "Err(\"", "checkbox(&mut o.cmyk, \""] {
                    for p in l.split(call).skip(1) {
                        let t = p.split('"').next().unwrap_or("");
                        if f != "sheet.rs" && !t.starts_with("ui.") && t.chars().filter(|c| c.is_alphabetic()).count() > 2 {
                            bad.push(format!("{f}:{}: {t}", i + 1));
                        }
                    }
                }
            }
        }
        assert!(bad.is_empty(), "testi nel codice: {bad:#?}");
    }
    #[test]
    fn placeholders() {
        assert_eq!(trf("ui.saved_to", &["{0}x".into()]).matches("{0}x").count(), 1);
        assert!(is("Sfondo", "ui.background") && is("Background", "ui.background") && !is("Altro", "ui.background"));
        assert_eq!(tr("chiave.inesistente"), "chiave.inesistente");
    }
}
