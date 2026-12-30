//! Versioni dentro il file: commit, rami, confronto e unione a tre vie per oggetto e proprietà.
use crate::i18n::{tr, trf};
use crate::model::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Commit {
    pub id: Id,
    pub parents: Vec<Id>,
    pub msg: String,
    pub time: u64,
    pub doc: Doc,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Repo {
    pub commits: Vec<Commit>,
    pub branches: Vec<(String, Option<Id>)>,
    pub cur: usize,
}
impl Default for Repo {
    fn default() -> Self {
        Repo { commits: vec![], branches: vec![(tr("ui.main").into(), None)], cur: 0 }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Added,
    Removed,
    Modified,
}
impl Repo {
    pub fn get(&self, id: Id) -> Option<&Commit> {
        self.commits.iter().find(|c| c.id == id)
    }
    pub fn head(&self) -> Option<&Commit> {
        self.branches[self.cur].1.and_then(|i| self.get(i))
    }
    pub fn commit(&mut self, doc: &Doc, msg: &str, extra: Option<Id>) -> Id {
        let id = new_id();
        let mut parents: Vec<Id> = self.branches[self.cur].1.into_iter().collect();
        parents.extend(extra);
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        self.commits.push(Commit { id, parents, msg: msg.into(), time, doc: doc.clone() });
        self.branches[self.cur].1 = Some(id);
        id
    }
    fn ancestors(&self, id: Id) -> Vec<Id> {
        let (mut o, mut q) = (vec![], std::collections::VecDeque::from([id]));
        while let Some(i) = q.pop_front() {
            if !o.contains(&i) {
                o.push(i);
                q.extend(self.get(i).iter().flat_map(|c| c.parents.iter().copied()));
            }
        }
        o
    }
    pub fn base(&self, a: Id, b: Id) -> Option<Id> {
        let aa = self.ancestors(a);
        self.ancestors(b).into_iter().find(|i| aa.contains(i))
    }
    /// Importa la storia di un'altra copia del file. Restituisce la testa importata.
    pub fn import(&mut self, o: &Repo, name: &str) -> Option<usize> {
        for c in &o.commits {
            if self.get(c.id).is_none() {
                self.commits.push(c.clone());
            }
        }
        let h = o.branches.get(o.cur)?.1?;
        self.branches.push((name.into(), Some(h)));
        Some(self.branches.len() - 1)
    }
}
fn shallow(d: &Doc) -> HashMap<Id, (Node, Option<Id>)> {
    let mut m = HashMap::new();
    for (n, _) in d.walk() {
        let mut s = (*n).clone();
        if let Some(c) = s.children_mut() {
            for k in c.drain(..) {
                m.entry(k.id).or_insert(((*k).clone(), None)).1 = Some(n.id);
            }
        }
        let p = m.get(&n.id).and_then(|x| x.1);
        m.insert(n.id, (s, p));
    }
    m
}
pub fn diff(a: &Doc, b: &Doc) -> Vec<(Id, String, Change)> {
    let (x, y) = (shallow(a), shallow(b));
    let mut o: Vec<_> = b.walk().iter().filter_map(|(n, _)| match x.get(&n.id) {
        None => Some((n.id, n.name.clone(), Change::Added)),
        Some(p) if *p != y[&n.id] => Some((n.id, n.name.clone(), Change::Modified)),
        _ => None,
    }).collect();
    o.extend(a.walk().iter().filter(|(n, _)| !y.contains_key(&n.id)).map(|(n, _)| (n.id, n.name.clone(), Change::Removed)));
    o
}
/// Oggetti toccati passando da `a` a `b`, compresi quelli che hanno solo cambiato posto nella pila.
/// Di un gruppo aggiunto o tolto conta il gruppo, non anche il suo contenuto.
pub fn touched(a: &Doc, b: &Doc) -> Vec<Id> {
    let ids: Vec<Id> = diff(a, b).into_iter().map(|c| c.0).filter(|i| b.node(*i).or_else(|| a.node(*i)).is_some_and(|n| !n.is_layer())).collect();
    if ids.is_empty() { return moved(a, b) }
    let set: std::collections::HashSet<Id> = ids.iter().copied().collect();
    let mut inner = std::collections::HashSet::new();
    for d in [a, b] {
        for (n, _) in d.walk().iter().filter(|n| set.contains(&n.0.id)) {
            inner.extend(n.children().into_iter().flatten().map(|c| c.id));
        }
    }
    ids.into_iter().filter(|i| !inner.contains(i)).collect()
}
fn moved(a: &Doc, b: &Doc) -> Vec<Id> {
    let old: HashMap<Id, Vec<Id>> = a.walk().iter().filter_map(|(n, _)| Some((n.id, n.children()?.iter().map(|c| c.id).collect()))).collect();
    let mut o = vec![];
    for (n, _) in b.walk() {
        let (Some(x), Some(y)) = (old.get(&n.id), n.children()) else { continue };
        let y: Vec<Id> = y.iter().map(|c| c.id).collect();
        if *x == y || x.len() != y.len() { continue }
        let i = (0..y.len()).find(|i| x[*i] != y[*i]).unwrap_or(0);
        let j = (0..y.len()).rfind(|j| x[*j] != y[*j]).unwrap_or(i);
        // uno solo che scavalca gli altri: si indica quello; altrimenti tutto il tratto cambiato
        if x[i + 1..=j] == y[i..j] { o.push(x[i]) } else if x[i..j] == y[i + 1..=j] { o.push(x[j]) } else { o.extend(&y[i..=j]) }
    }
    o
}
fn keyed(v: &[Value]) -> bool {
    !v.is_empty() && v.iter().all(|x| x.get("id").is_some_and(|i| i.is_u64()))
}
fn merge(b: &Value, o: &Value, t: &Value, path: &str, theirs: bool, cf: &mut Vec<String>) -> Value {
    if o == t || t == b {
        return o.clone();
    }
    if o == b {
        return t.clone();
    }
    match (b, o, t) {
        (Value::Object(b), Value::Object(o), Value::Object(t)) => {
            let label = o.get("name").and_then(|n| n.as_str()).map(|n| n.to_string()).unwrap_or(path.into());
            let mut r = Map::new();
            // varianti diverse dello stesso enum: non mescolabili
            if o.len() == 1 && t.len() == 1 && o.keys().next() != t.keys().next() {
                cf.push(label);
                return Value::Object(if theirs { t.clone() } else { o.clone() });
            }
            for k in o.keys().chain(t.keys().filter(|k| !o.contains_key(*k))) {
                let n = &Value::Null;
                let v = merge(b.get(k).unwrap_or(n), o.get(k).unwrap_or(n), t.get(k).unwrap_or(n), &format!("{label} › {k}"), theirs, cf);
                r.insert(k.clone(), v);
            }
            Value::Object(r)
        }
        (Value::Array(b), Value::Array(o), Value::Array(t)) => {
            let empty = |v: &Vec<Value>| v.is_empty();
            if (keyed(o) || empty(o)) && (keyed(t) || empty(t)) && (keyed(b) || empty(b)) && (keyed(o) || keyed(t)) {
                let f = |v: &'_ [Value], id: &Value| v.iter().find(|x| &x["id"] == id).cloned();
                let mut r: Vec<Value> = vec![];
                for x in o {
                    match (f(b, &x["id"]), f(t, &x["id"])) {
                        (Some(bb), Some(tt)) => r.push(merge(&bb, x, &tt, path, theirs, cf)),
                        (Some(bb), None) if bb == *x => {} // eliminato dall'altro
                        (Some(_), None) => {
                            cf.push(trf("ui.conflict_edited_here", &[format!("{}", x["name"].as_str().unwrap_or(tr("ui.generic_object")))]));
                            if !theirs { r.push(x.clone()) }
                        }
                        (None, Some(tt)) => r.push(if theirs { tt } else { x.clone() }),
                        (None, None) => r.push(x.clone()),
                    }
                }
                for (i, x) in t.iter().enumerate() {
                    if f(o, &x["id"]).is_some() {
                        continue;
                    }
                    if let Some(bb) = f(b, &x["id"]) {
                        if bb == *x {
                            continue; // eliminato qui
                        }
                        cf.push(trf("ui.conflict_deleted_here", &[format!("{}", x["name"].as_str().unwrap_or(tr("ui.generic_object")))]));
                        if !theirs {
                            continue;
                        }
                    }
                    let at = t[..i].iter().rev().find_map(|p| r.iter().position(|q| q["id"] == p["id"])).map_or(0, |p| p + 1);
                    r.insert(at, x.clone());
                }
                return Value::Array(r);
            }
            if b.len() == o.len() && o.len() == t.len() {
                return Value::Array((0..o.len()).map(|i| merge(&b[i], &o[i], &t[i], path, theirs, cf)).collect());
            }
            cf.push(path.into());
            Value::Array(if theirs { t.clone() } else { o.clone() })
        }
        _ => {
            cf.push(path.into());
            if theirs { t.clone() } else { o.clone() }
        }
    }
}
/// Unione a tre vie. `theirs`: nei conflitti vince l'altra versione.
pub fn merge3(base: &Doc, ours: &Doc, their: &Doc, theirs: bool) -> Result<(Doc, Vec<String>), String> {
    let j = |d: &Doc| serde_json::to_value(d).map_err(|e| e.to_string());
    let mut cf = vec![];
    let v = merge(&j(base)?, &j(ours)?, &j(their)?, tr("ui.document"), theirs, &mut cf);
    cf.sort();
    cf.dedup();
    let fix = |mut d: Doc| {
        // chi ha cambiato gli stili li contava sul testo com'era da lui: si riportano sulle stesse lettere
        for (n, _) in d.walk() {
            let Some(t) = n.text().filter(|t| !t.runs.is_empty()) else { continue };
            let from = [ours, their].into_iter().filter_map(|o| o.node(n.id)?.text()).find(|o| o.runs == t.runs && o.s != t.s);
            if let Some(o) = from { let mut o = o.clone(); o.set_str(&t.s, None, None); d.edit(n.id, |n| n.text_mut().unwrap().runs = o.runs); }
        }
        d
    };
    serde_json::from_value(v).map(|d| (fix(d), cf)).map_err(|e| trf("ui.merge_failed", &[e.to_string()]))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn doc() -> (Doc, Id, Id) {
        let mut d = Doc::new(100., 100.);
        let st = |r| vec![AppItem::fill(Paint::Solid(Color::rgb(r, 0., 0.)))];
        let a = Node::new("a", Kind::Rect { x: 0., y: 0., w: 10., h: 10., r: 0. }, st(1.));
        let b = Node::new("b", Kind::Ellipse { cx: 5., cy: 5., rx: 3., ry: 3., arc: None }, st(0.5));
        let (i, j) = (a.id, b.id);
        d.edit(d.layers[0].id, |n| n.children_mut().unwrap().extend([a.into(), b.into()]));
        (d, i, j)
    }
    #[test]
    fn touched_objects() {
        let (x, a, b) = doc();
        let l = x.layers[0].id;
        let mut y = x.clone();
        y.edit(b, |n| n.opacity = 0.5);
        assert_eq!(touched(&x, &y), [b]);
        let mut y = x.clone();
        y.edit(l, |n| drop(n.children_mut().unwrap().remove(0)));
        assert_eq!((touched(&x, &y), touched(&y, &x)), (vec![a], vec![a]));
        // gruppo nuovo con due oggetti dentro: si indica il gruppo
        let mut y = x.clone();
        let g = Node::group("g", vec![Node::new("c", Kind::Clone(a), vec![]).into()], false);
        let id = g.id;
        y.edit(l, |n| n.children_mut().unwrap().push(g.into()));
        assert_eq!(touched(&x, &y), [id]);
        // tre in pila: il primo va in cima
        let mut z = y.clone();
        z.edit(l, |n| n.children_mut().unwrap().rotate_left(1));
        assert_eq!((touched(&y, &z), touched(&z, &y)), (vec![a], vec![a]));
        assert!(touched(&x, &x).is_empty());
    }
    #[test]
    fn merge_two_people() {
        let (base, a, b) = doc();
        let (mut x, mut y) = (base.clone(), base.clone());
        x.edit(a, |n| n.opacity = 0.5);
        x.edit(b, |n| n.xf = kurbo::Affine::translate((9., 0.)));
        y.edit(a, |n| *n.style[0].paint_mut() = Paint::Solid(Color::cmyk(1., 0., 0., 0.)));
        let l = y.layers[0].id;
        y.edit(l, |n| n.children_mut().unwrap().push(Node::new("nuovo", Kind::Clone(a), vec![]).into()));
        let (m, cf) = merge3(&base, &x, &y, false).unwrap();
        assert!(cf.is_empty(), "{cf:?}");
        let n = m.node(a).unwrap();
        assert_eq!(n.opacity, 0.5);
        assert_eq!(*n.style[0].paint(), Paint::Solid(Color::cmyk(1., 0., 0., 0.)));
        assert_eq!(m.layers[0].children().unwrap().len(), 3);
        y.edit(a, |n| n.opacity = 0.2);
        let (m, cf) = merge3(&base, &x, &y, true).unwrap();
        assert_eq!(cf.len(), 1);
        assert_eq!(m.node(a).unwrap().opacity, 0.2);
    }
    #[test]
    fn diffs() {
        let (a, i, j) = doc();
        let mut b = a.clone();
        b.remove(j);
        b.edit(i, |n| n.opacity = 0.1);
        let d = diff(&a, &b);
        assert!(d.iter().any(|x| x.0 == i && x.2 == Change::Modified));
        assert!(d.iter().any(|x| x.0 == j && x.2 == Change::Removed));
    }
}
