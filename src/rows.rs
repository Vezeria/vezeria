//! Righe del pannello Livelli: sceglierne più di una e spostarle in blocco.
use crate::app::*;
use crate::i18n::tr;
use crate::model::*;
use crate::ops;
use kurbo::Affine;
use std::sync::Arc;

/// Selezione prima di premere Maiusc e selezione lasciata dall'ultimo clic.
pub type Base = Option<(Vec<Id>, Vec<Id>)>;

fn is_layer(d: &Doc, id: Id) -> bool { d.layers.iter().any(|l| l.id == id) }
fn above(d: &Doc, id: Id) -> impl Iterator<Item = Id> + '_ { std::iter::successors(d.parent(id), |i| d.parent(*i)) }
/// Cosa resta scelto dopo un clic su `id`, come fra i file: Ctrl aggiunge o toglie, Maiusc prende tutto fino
/// alla riga già scelta più vicina, Ctrl+Maiusc aggiunge quel tratto. `rows`: righe in vista, dall'alto.
/// Si ottengono solo livelli o solo oggetti, mai mescolati.
pub fn pick(d: &Doc, rows: &[Id], now: &[Id], base: &[Id], id: Id, ctrl: bool, shift: bool) -> Vec<Id> {
    let kind = is_layer(d, id);
    let at = |id: Id| rows.iter().position(|r| *r == id);
    if shift {
        // ciò che è scelto dentro un gruppo chiuso si vede come il gruppo
        let from = base.iter().filter_map(|b| std::iter::once(*b).chain(above(d, *b)).find_map(at));
        let Some((to, from)) = at(id).and_then(|to| from.min_by_key(|f| (f.abs_diff(to), *f)).map(|f| (to, f))) else { return vec![id] };
        let start = rows[from];
        let part = &rows[from.min(to)..=from.max(to)];
        let mut v: Vec<Id> = if kind && is_layer(d, start) { part.iter().copied().filter(|r| is_layer(d, *r)).collect() } else {
            // di un gruppo aperto da cui si parte, o in cui si arriva, contano gli elementi; degli altri il gruppo intero
            let k: Vec<Id> = part.iter().copied().filter(|r| !is_layer(d, *r) && !above(d, id).any(|a| a == *r) && (*r == id || !above(d, start).any(|a| a == *r))).collect();
            k.iter().copied().filter(|r| !above(d, *r).any(|a| k.contains(&a))).collect()
        };
        if v.is_empty() { return vec![id] }
        if ctrl { let same = is_layer(d, v[0]); let more: Vec<Id> = base.iter().copied().filter(|b| is_layer(d, *b) == same && !v.contains(b)).collect(); v.extend(more) }
        v
    } else if ctrl {
        let mut v: Vec<Id> = now.iter().copied().filter(|n| is_layer(d, *n) == kind).collect();
        if v.contains(&id) { v.retain(|i| *i != id) } else { v.push(id) }
        // un livello corrente c'è sempre
        if kind && v.is_empty() { v.push(id) }
        v
    } else { vec![id] }
}
/// Dove può andare ciò che si trascina, puntando a `f` (da 0 in alto a 1 in basso) della riga `to`: riga e posto, 0 sopra, 1 dentro, 2 sotto.
pub fn target(d: &Doc, ids: &[Id], to: Id, f: f32) -> Option<(Id, u8)> {
    if ids.first().is_some_and(|i| is_layer(d, *i)) {
        // i livelli si ordinano solo fra loro: una riga dentro un livello vale come il suo fondo
        let l = above(d, to).last().unwrap_or(to);
        return (!ids.contains(&l)).then_some((l, if l == to && f < 0.5 { 0 } else { 2 }));
    }
    if std::iter::once(to).chain(above(d, to)).any(|i| ids.contains(&i)) { return None }
    let n = d.node(to)?;
    let into = n.is_layer() || n.children().is_some() && (0.25..0.75).contains(&f);
    Some((to, if into { 1 } else if f < 0.5 { 0 } else { 2 }))
}
/// Sposta le righe tutte insieme: restano in fila, nello stesso ordine, e sulla tela non si muove niente.
pub fn relocate(d: &mut Doc, ids: &[Id], to: Id, how: u8) {
    let ids = ops::tops(d, ids);
    if std::iter::once(to).chain(above(d, to)).any(|i| ids.contains(&i)) { return }
    let pw = if how == 1 { d.world(to) } else { d.parent_world(to) };
    let mut v: Vec<Arc<Node>> = vec![];
    for id in ids {
        let (w, layer) = (d.world(id), is_layer(d, id));
        let Some(n) = d.remove(id) else { continue };
        let mut n = Arc::unwrap_or_clone(n);
        if !layer { n.xf = clean(pw.inverse() * w, n.xf) }
        v.push(n.into());
    }
    if how == 1 { d.edit(to, |g| if let Some(c) = g.children_mut() { c.extend(v) }); } else {
        // l'elenco mostra in alto ciò che sta davanti
        d.siblings(to, |s, i| { let i = if how == 0 { i + 1 } else { i }; s.splice(i..i, v); });
    }
}
/// Fra gruppi non trasformati la matrice resta quella, senza resti di arrotondamento.
fn clean(a: Affine, was: Affine) -> Affine { if a.as_coeffs().iter().zip(was.as_coeffs()).all(|(a, b)| (a - b).abs() < 1e-12) { was } else { a } }
/// Contenuto dei livelli che si può toccare.
fn inside(d: &Doc, layers: &[Id]) -> Vec<Id> {
    d.layers.iter().filter(|l| layers.contains(&l.id) && l.visible && !l.locked).flat_map(|l| l.children().into_iter().flatten().filter(|n| n.visible && !n.locked).map(|n| n.id)).collect()
}
impl Tab {
    /// Livelli scelti nel pannello. Con più d'uno sono scelti anche i loro oggetti, così sulla tela si muovono insieme;
    /// se poi si sceglie altro sulla tela, i livelli non sono più scelti.
    pub fn picked_layers(&self) -> Vec<Id> {
        let v: Vec<Id> = self.lsel.iter().copied().filter(|i| is_layer(&self.doc, *i)).collect();
        if v.len() > 1 && inside(&self.doc, &v) == self.sel { v } else if self.sel.is_empty() { vec![self.layer] } else { vec![] }
    }
    pub fn picked_rows(&self) -> Vec<Id> { let v = self.picked_layers(); if v.is_empty() { self.sel.clone() } else { v } }
    pub fn pick_rows(&mut self, id: Id, v: Vec<Id>) {
        let layers = v.first().is_some_and(|i| is_layer(&self.doc, *i));
        // il livello in cui si disegna è quello del clic, o il più vicino rimasto
        if let Some(l) = if layers { v.iter().copied().find(|i| *i == id).or(v.last().copied()) } else { std::iter::once(id).chain(above(&self.doc, id)).last() } { self.layer = l }
        self.sel = if !layers { v.clone() } else if v.len() > 1 { inside(&self.doc, &v) } else { vec![] };
        self.lsel = if layers && v.len() > 1 { v } else { vec![] };
        self.nsel.retain(|n| self.sel.contains(&n.0));
    }
    /// Cosa si trascina prendendo questa riga: tutte le righe scelte, se è una di loro.
    pub fn dragged_rows(&self, id: Id) -> Vec<Id> { let v = self.picked_rows(); if v.contains(&id) { v } else { vec![id] } }
}
impl App {
    pub fn move_rows(&mut self, ids: Vec<Id>, to: Id, how: u8) {
        let mut d = self.t().doc.clone();
        relocate(&mut d, &ids, to, how);
        if d != self.t().doc { self.change(tr("ui.reorder"), |o| *o = d); }
    }
    /// Avanti o indietro. `panel`: dai pulsanti dell'elenco, che ordinano anche un livello solo.
    pub fn order(&mut self, how: u8, panel: bool) {
        let v = self.t().picked_layers();
        if v.len() > 1 || panel && !v.is_empty() { self.change(tr("ui.order"), |d| ops::order(d, &v, how)); } else { self.act(tr("ui.order"), |d, s| { ops::order(d, s, how); None }) }
    }
    /// Elimina i livelli scelti; `false` se sono scelti degli oggetti.
    pub fn delete_layers(&mut self, one: bool) -> bool {
        let v = self.t().picked_layers();
        if v.is_empty() || v.len() == 1 && !one { return false }
        self.change(tr("ui.delete_layer"), |d| ops::delete(d, &v));
        let t = self.tab();
        t.sel.clear();
        t.lsel.clear();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Due livelli. Dall'alto: L2 [f e] L1 [d G[c b] a]
    fn doc() -> (Doc, Vec<Id>) {
        let n = |k: &str| Arc::new(Node::new(k, Kind::Rect { x: 0., y: 0., w: 10., h: 10., r: 0. }, vec![]));
        let (a, b, c, e, f, g) = (n("a"), n("b"), n("c"), n("e"), n("f"), n("d"));
        let mut grp = Node::group("G", vec![b.clone(), c.clone()], false);
        grp.xf = Affine::translate((50., 20.));
        let grp = Arc::new(grp);
        let l1 = Node::group("L1", vec![a.clone(), grp.clone(), g.clone()], true);
        let l2 = Node::group("L2", vec![e.clone(), f.clone()], true);
        let ids = vec![l2.id, f.id, e.id, l1.id, g.id, grp.id, c.id, b.id, a.id];
        let mut d = Doc::new(100., 100.);
        d.layers = vec![l1.into(), l2.into()];
        (d, ids)
    }
    fn names(d: &Doc) -> String {
        fn rec(v: &[Arc<Node>]) -> String { v.iter().rev().map(|n| n.children().map_or(n.name.clone(), |c| format!("{}[{}]", n.name, rec(c)))).collect::<Vec<_>>().join(" ") }
        rec(&d.layers)
    }
    #[test]
    fn choosing_rows_like_files() {
        let (d, r) = doc();
        let [l2, f, e, l1, g, grp, c, b, a] = r[..] else { panic!() };
        let sorted = |mut v: Vec<Id>| { v.sort_by_key(|i| r.iter().position(|k| k == i)); v };
        let ctrl = |now: &[Id], id| pick(&d, &r, now, now, id, true, false);
        let shift = |base: &[Id], id| sorted(pick(&d, &r, base, base, id, false, true));
        assert_eq!(pick(&d, &r, &[f, e], &[], a, false, false), [a]);
        assert_eq!((ctrl(&[f], a), ctrl(&[f, a], f), ctrl(&[f], f)), (vec![f, a], vec![a], vec![]));
        // un tratto, anche fra livelli diversi, verso il basso e verso l'alto
        assert_eq!((shift(&[f], g), shift(&[g], f)), (vec![f, e, g], vec![f, e, g]));
        // si parte dalla riga scelta più vicina; le altre si lasciano, con Ctrl+Maiusc restano
        assert_eq!(shift(&[f, c], a), [c, b, a]);
        assert_eq!(sorted(pick(&d, &r, &[f, c], &[f, c], a, true, true)), [f, c, b, a]);
        // un secondo clic con Maiusc ancora premuto parte da dove si era cominciato
        assert_eq!(pick(&d, &r, &[e, g, grp, a], &[e], f, false, true).len(), 2);
        // un gruppo attraversato si prende intero; se vi si arriva dentro, solo gli elementi toccati
        assert_eq!((shift(&[g], a), shift(&[g], c), shift(&[grp], g)), (vec![g, grp, a], vec![g, c], vec![g, grp]));
        // livelli con livelli, mai mescolati agli oggetti
        assert_eq!((shift(&[l2], l1), ctrl(&[l2], l1), ctrl(&[f], l1), ctrl(&[l1], f), ctrl(&[l1], l1)), (vec![l2, l1], vec![l2, l1], vec![l1], vec![f], vec![l1]));
        assert_eq!(shift(&[l2], e), [f, e]);
        // gruppo chiuso con dentro un oggetto scelto; niente di scelto
        assert_eq!(sorted(pick(&d, &[l2, f, e, l1, g, grp, a], &[b], &[b], a, false, true)), [grp, a]);
        assert_eq!(shift(&[], e), [e]);
    }
    #[test]
    fn rows_move_as_a_block() {
        let (d0, r) = doc();
        let [l2, f, e, l1, g, grp, c, b, a] = r[..] else { panic!() };
        assert_eq!(names(&d0), "L2[f e] L1[d G[c b] a]");
        let go = |ids: &[Id], to, how| { let mut d = d0.clone(); relocate(&mut d, ids, to, how); for i in &r { assert_eq!(d.world(*i), d0.world(*i)) } names(&d) };
        // l'ordine in cui si sono scelte non conta, restano come nell'elenco; anche da livelli e gruppi diversi
        assert_eq!(go(&[a, g], f, 0), "L2[d a f e] L1[G[c b]]");
        assert_eq!(go(&[g, a], f, 2), "L2[f d a e] L1[G[c b]]");
        assert_eq!(go(&[a, f, c], e, 2), "L2[e f c a] L1[d G[b]]");
        assert_eq!(go(&[f, e], grp, 1), "L2[] L1[d G[f e c b] a]");
        assert_eq!(go(&[f, e, g], l1, 1), "L2[] L1[f e d G[c b] a]");
        // gruppo insieme a un suo elemento: si muove il gruppo, una volta sola
        assert_eq!(go(&[grp, b], f, 0), "L2[G[c b] f e] L1[d a]");
        // non dentro sé stesso
        assert_eq!((go(&[grp, a], b, 0), go(&[f, e], e, 2)), (names(&d0), names(&d0)));
        // livelli
        assert_eq!((go(&[l1], l2, 0), go(&[l2], l1, 2)), ("L1[d G[c b] a] L2[f e]".into(), "L1[d G[c b] a] L2[f e]".into()));
        assert_eq!((target(&d0, &[l2], b, 0.1), target(&d0, &[l2], f, 0.1), target(&d0, &[l1], l2, 0.2)), (Some((l1, 2)), None, Some((l2, 0))));
        assert_eq!((target(&d0, &[a, g], grp, 0.5), target(&d0, &[a, g], a, 0.5), target(&d0, &[grp], c, 0.5), target(&d0, &[a], l2, 0.1)), (Some((grp, 1)), None, None, Some((l2, 1))));
        // avanti e indietro: chi è già in cima aspetta gli altri senza farsi scavalcare
        let mut d = d0.clone();
        ops::order(&mut d, &[g, grp], 2);
        assert_eq!(names(&d), names(&d0));
        ops::order(&mut d, &[g, grp], 1);
        assert_eq!(names(&d), "L2[f e] L1[a d G[c b]]");
        ops::order(&mut d, &[g, grp], 1);
        assert_eq!(names(&d), "L2[f e] L1[a d G[c b]]");
    }
}
