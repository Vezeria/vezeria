//! Documenti aperti o salvati di recente, dal più nuovo.
use crate::i18n::{data_dir, set_setting, setting};
use std::path::{Path, PathBuf};

const MAX: usize = 10;
pub fn same(a: &Path, b: &Path) -> bool { if cfg!(windows) { a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()) } else { a == b } }
pub fn load() -> Vec<PathBuf> { setting("recent").map(|s| read(&s)).unwrap_or_default() }
fn read(s: &str) -> Vec<PathBuf> { s.lines().filter(|l| !l.trim().is_empty()).map(PathBuf::from).take(MAX).collect() }
fn store(v: &[PathBuf]) { set_setting("recent", &v.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n")) }
fn first(mut v: Vec<PathBuf>, p: PathBuf) -> Vec<PathBuf> {
    v.retain(|q| !same(q, &p));
    v.insert(0, p);
    v.truncate(MAX);
    v
}
/// Rilegge l'elenco prima di scriverlo: un'altra finestra può averlo cambiato. Le copie di recupero non contano.
pub fn add(p: &Path) -> Vec<PathBuf> {
    let p = std::path::absolute(p).unwrap_or(p.into());
    if data_dir().is_some_and(|d| p.starts_with(d)) { return load() }
    let v = first(load(), p);
    store(&v);
    v
}
pub fn forget(p: Option<&Path>) -> Vec<PathBuf> {
    let mut v = load();
    v.retain(|q| p.is_some_and(|p| !same(p, q)));
    store(&v);
    v
}
/// Nome da mostrare; se due file si chiamano uguale si aggiunge la cartella.
pub fn names(v: &[PathBuf]) -> Vec<String> {
    let n = |p: &PathBuf| p.file_name().unwrap_or_default().to_string_lossy().to_string();
    v.iter().map(|p| if v.iter().filter(|q| n(q) == n(p)).count() > 1 { format!("{}  ({})", n(p), p.parent().and_then(|d| d.file_name()).unwrap_or_default().to_string_lossy()) } else { n(p) }).collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn newest_first_without_repeats() {
        let mut v = vec![];
        for i in 0..12 { v = first(v, format!("/a/{i}.svg").into()) }
        assert_eq!((v.len(), v[0].clone(), v[9].clone()), (10, "/a/11.svg".into(), "/a/2.svg".into()));
        let v = first(v, "/a/5.svg".into());
        assert_eq!((v.len(), v.iter().filter(|p| p.ends_with("5.svg")).count(), v[0].clone()), (10, 1, "/a/5.svg".into()));
        assert_eq!(read("/a/b.svg\n\n/c/d.svg\n").len(), 2);
        assert_eq!(names(&["/a/logo.svg".into(), "/b/logo.svg".into(), "/b/x.svg".into()]), ["logo.svg  (a)", "logo.svg  (b)", "x.svg"]);
    }
}
