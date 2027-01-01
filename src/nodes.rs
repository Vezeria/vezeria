//! Grafo procedurale 2D: forme, trasformazioni, ripetizioni e booleane non distruttive.
use crate::geom::{self, Op};
use crate::model::*;
use kurbo::{Affine, BezPath, Point, Rect, Shape, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GOp {
    Output, Number, Math, Rect, Ellipse, Star, Object, Transform, RepeatLinear, RepeatRadial, RepeatGrid,
    Boolean, Offset, Roughen, Round, Twist, Scatter, Colorize, Merge,
}
pub struct Spec {
    pub op: GOp,
    pub name: &'static str,
    /// ingressi di geometria
    pub geo: &'static [&'static str],
    /// parametri numerici, collegabili ad altri nodi: nome, valore iniziale
    pub num: &'static [(&'static str, f64)],
    pub out_num: bool,
}
const fn sp(op: GOp, name: &'static str, geo: &'static [&'static str], num: &'static [(&'static str, f64)]) -> Spec {
    Spec { op, name, geo, num, out_num: matches!(op, GOp::Number | GOp::Math) }
}
pub static SPECS: &[Spec] = &[
    sp(GOp::Output, "node.output", &["node.geometry"], &[]),
    sp(GOp::Number, "node.number", &[], &[("node.value", 10.)]),
    sp(GOp::Math, "node.math", &[], &[("A", 1.), ("B", 1.), ("node.operation", 2.)]),
    sp(GOp::Rect, "node.rectangle", &[], &[("node.width", 60.), ("node.height", 60.), ("node.radius", 0.)]),
    sp(GOp::Ellipse, "node.ellipse", &[], &[("node.width", 60.), ("node.height", 60.)]),
    sp(GOp::Star, "node.star", &[], &[("node.points", 5.), ("node.radius", 40.), ("node.inner", 18.)]),
    sp(GOp::Object, "node.document_object", &[], &[]),
    sp(GOp::Transform, "node.transform", &["node.geometry"], &[("X", 0.), ("Y", 0.), ("node.rotation", 0.), ("node.scale", 100.)]),
    sp(GOp::RepeatLinear, "node.repeat_in_a_line", &["node.geometry"], &[("node.copies", 5.), ("X", 30.), ("Y", 0.), ("node.rotation", 0.), ("node.scale", 100.)]),
    sp(GOp::RepeatRadial, "node.repeat_in_a_circle", &["node.geometry"], &[("node.copies", 8.), ("node.radius", 80.)]),
    sp(GOp::RepeatGrid, "node.repeat_on_a_grid", &["node.geometry"], &[("node.columns", 4.), ("node.rows", 4.), ("node.x_step", 70.), ("node.y_step", 70.)]),
    sp(GOp::Boolean, "node.boolean", &["A", "B"], &[("node.operation", 0.)]),
    sp(GOp::Offset, "node.offset", &["node.geometry"], &[("node.distance", 5.)]),
    sp(GOp::Roughen, "node.roughen", &["node.geometry"], &[("node.amount", 3.), ("node.detail", 8.), ("node.seed", 1.)]),
    sp(GOp::Round, "node.round_corners", &["node.geometry"], &[("node.radius", 8.)]),
    sp(GOp::Twist, "node.twist", &["node.geometry"], &[("node.angle", 45.)]),
    sp(GOp::Scatter, "node.scatter", &["node.geometry"], &[("node.copies", 20.), ("node.width", 200.), ("node.height", 200.), ("node.seed", 1.)]),
    sp(GOp::Colorize, "node.color_sequence", &["node.geometry"], &[("R", 230.), ("G", 80.), ("B", 60.), ("node.r_end", 60.), ("node.g_end", 90.), ("node.b_end", 220.)]),
    sp(GOp::Merge, "node.merge", &["A", "B"], &[]),
];
pub fn spec(o: GOp) -> &'static Spec {
    SPECS.iter().find(|s| s.op == o).unwrap()
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GNode {
    pub id: Id,
    pub op: GOp,
    pub pos: [f32; 2],
    pub vals: Vec<f64>,
    pub geo_in: Vec<Option<Id>>,
    pub num_in: Vec<Option<Id>>,
    pub object: Option<Id>,
}
impl GNode {
    pub fn new(op: GOp, pos: [f32; 2]) -> Self {
        let s = spec(op);
        GNode {
            id: new_id(), op, pos, vals: s.num.iter().map(|n| n.1).collect(),
            geo_in: vec![None; s.geo.len()], num_in: vec![None; s.num.len()], object: None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Graph {
    pub nodes: Vec<GNode>,
}
#[derive(Clone)]
pub struct Item {
    pub path: BezPath,
    pub color: Option<Color>,
    /// aspetto proprio, di un oggetto del documento; altrimenti vale quello del grafo
    pub style: Option<Style>,
}
impl Item {
    fn moved(&self, a: Affine) -> Item {
        Item { path: a * self.path.clone(), color: self.color.clone(), style: self.style.as_ref().map(|s| crate::ops::moved_style(s, a)) }
    }
    /// Come si vede, dentro un grafo con aspetto `own`.
    pub fn look(&self, own: &Style) -> Style {
        let mut s = self.style.as_ref().unwrap_or(own).clone();
        if let Some(c) = &self.color {
            let fills = s.iter().any(|s| s.visible && matches!(s.look, Look::Fill { .. }));
            s.iter_mut().filter(|s| !fills || matches!(s.look, Look::Fill { .. })).for_each(|s| *s.paint_mut() = Paint::Solid(c.clone()));
        }
        s
    }
}
pub type Geo = Vec<Item>;
const MAX: usize = 4000;

impl Graph {
    /// Grafo nuovo: solo l'uscita.
    pub fn empty() -> Graph {
        Graph { nodes: vec![GNode::new(GOp::Output, [660., 60.])] }
    }
    /// Grafo di esempio, per la dimostrazione e le prove.
    pub fn starter() -> Graph {
        let mut a = GNode::new(GOp::Star, [20., 40.]);
        a.vals = vec![5., 30., 13.];
        let mut b = GNode::new(GOp::RepeatRadial, [230., 40.]);
        b.geo_in[0] = Some(a.id);
        let mut c = GNode::new(GOp::Colorize, [440., 20.]);
        c.geo_in[0] = Some(b.id);
        let mut o = GNode::new(GOp::Output, [660., 60.]);
        o.geo_in[0] = Some(c.id);
        Graph { nodes: vec![a, b, c, o] }
    }
    pub fn get(&self, id: Id) -> Option<&GNode> {
        self.nodes.iter().find(|n| n.id == id)
    }
    /// Toglie un nodo. Chi riceveva la sua geometria riceve quella che entrava in lui, così il disegno non si interrompe.
    pub fn remove(&mut self, id: Id) {
        let before = self.get(id).and_then(|n| n.geo_in.iter().flatten().next().copied());
        self.nodes.retain(|n| n.id != id);
        for n in &mut self.nodes {
            n.geo_in.iter_mut().filter(|x| **x == Some(id)).for_each(|x| *x = before);
            n.num_in.iter_mut().filter(|x| **x == Some(id)).for_each(|x| *x = None);
        }
    }
    /// Toglie tutto tranne l'uscita.
    pub fn clear(&mut self) {
        self.nodes.retain(|n| n.op == GOp::Output);
        self.nodes.iter_mut().for_each(|n| n.geo_in.fill(None));
    }
    /// true se collegare `from` all'ingresso di `to` creerebbe un ciclo
    pub fn cycle(&self, from: Id, to: Id) -> bool {
        let (mut st, mut seen) = (vec![from], std::collections::HashSet::new());
        while let Some(i) = st.pop() {
            if i == to {
                return true;
            }
            if seen.insert(i) {
                if let Some(n) = self.get(i) {
                    st.extend(n.geo_in.iter().chain(&n.num_in).flatten());
                }
            }
        }
        false
    }
    pub fn eval(&self, obj: &dyn Fn(Id) -> Option<Geo>) -> Geo {
        let mut c = HashMap::new();
        self.nodes.iter().find(|n| n.op == GOp::Output)
            .and_then(|n| n.geo_in[0]).map(|i| self.geo(i, obj, &mut c, 0)).unwrap_or_default()
    }
    fn num(&self, id: Id, d: u32) -> f64 {
        let Some(n) = self.get(id).filter(|_| d < 64) else { return 0. };
        let v: Vec<f64> = self.vals(n, d);
        match n.op {
            GOp::Number => v[0],
            GOp::Math => match v[2] as i32 {
                0 => v[0] + v[1],
                1 => v[0] - v[1],
                2 => v[0] * v[1],
                3 => if v[1] == 0. { 0. } else { v[0] / v[1] },
                _ => v[0].to_radians().sin() * v[1],
            },
            _ => 0.,
        }
    }
    fn vals(&self, n: &GNode, d: u32) -> Vec<f64> {
        n.vals.iter().zip(&n.num_in).map(|(v, i)| i.map(|i| self.num(i, d + 1)).unwrap_or(*v)).collect()
    }
    fn geo(&self, id: Id, obj: &dyn Fn(Id) -> Option<Geo>, cache: &mut HashMap<Id, Geo>, d: u32) -> Geo {
        if let Some(g) = cache.get(&id) {
            return g.clone();
        }
        let Some(n) = self.get(id).filter(|_| d < 64) else { return vec![] };
        let v = self.vals(n, d);
        let ins: Vec<Geo> = n.geo_in.iter().map(|i| i.map(|i| self.geo(i, obj, cache, d + 1)).unwrap_or_default()).collect();
        let one = |p: BezPath| vec![Item { path: p, color: None, style: None }];
        let map = |f: &dyn Fn(&BezPath) -> BezPath| ins[0].iter().map(|i| Item { path: f(&i.path), ..i.clone() }).collect::<Geo>();
        let rep = |k: usize, f: &dyn Fn(usize) -> Affine| {
            let k = k.min(MAX / ins[0].len().max(1));
            (0..k).flat_map(|i| {
                let a = f(i);
                ins[0].iter().map(move |g| g.moved(a))
            }).collect::<Geo>()
        };
        let bb = |g: &Geo| g.iter().map(|i| path_bbox(&i.path)).reduce(|a, b| a.union(b)).unwrap_or(Rect::ZERO);
        let cnt = |v: f64| v.max(0.).round() as usize;
        let r = match n.op {
            GOp::Output | GOp::Number | GOp::Math => vec![],
            GOp::Rect => {
                let r = Rect::from_center_size((0., 0.), (v[0].abs(), v[1].abs()));
                one(if v[2] > 0. { r.to_rounded_rect(v[2]).to_path(0.01) } else { r.to_path(0.1) })
            }
            GOp::Ellipse => one(ellipse_path(Point::ZERO, v[0].abs() / 2., v[1].abs() / 2.)),
            GOp::Star => one(
                Node::new("", Kind::Star { cx: 0., cy: 0., n: v[0].clamp(3., 500.) as u32, r1: v[1], r2: v[2], rot: 0., poly: false }, vec![])
                    .base_path().unwrap(),
            ),
            GOp::Object => n.object.and_then(obj).unwrap_or_default(),
            GOp::Transform => {
                let a = Affine::translate((v[0], v[1])) * Affine::rotate(v[2].to_radians()) * Affine::scale(v[3] / 100.);
                ins[0].iter().map(|i| i.moved(a)).collect()
            }
            GOp::RepeatLinear => rep(cnt(v[0]), &|i| {
                let i = i as f64;
                Affine::translate((v[1] * i, v[2] * i)) * Affine::rotate((v[3] * i).to_radians()) * Affine::scale((v[4] / 100.).powf(i))
            }),
            GOp::RepeatRadial => {
                let k = cnt(v[0]);
                rep(k, &|i| Affine::rotate(std::f64::consts::TAU * i as f64 / k.max(1) as f64) * Affine::translate((0., -v[1])))
            }
            GOp::RepeatGrid => {
                let (c, r) = (cnt(v[0]).clamp(1, 500), cnt(v[1]).min(500));
                rep(c * r, &|i| Affine::translate(((i % c) as f64 * v[2], (i / c) as f64 * v[3])))
            }
            GOp::Boolean => {
                let u = |g: &Geo| g.iter().fold(vec![], |a, i| geom::boolean(&a, &geom::to_poly(&i.path, false), Op::Union));
                let op = [Op::Union, Op::Difference, Op::Intersect, Op::Xor][(v[0] as usize).min(3)];
                let (color, style) = ins[0].first().map(|i| (i.color.clone(), i.style.clone())).unwrap_or_default();
                vec![Item { path: geom::poly_path(&geom::boolean(&u(&ins[0]), &u(&ins[1]), op)), color, style }]
            }
            GOp::Offset => map(&|p| geom::offset(p, v[0])),
            GOp::Roughen => map(&|p| geom::apply_effect(p, &Effect::Roughen { size: v[0], detail: v[1], seed: v[2] as u32 })),
            GOp::Round => map(&|p| geom::apply_effect(p, &Effect::RoundCorners(v[0]))),
            GOp::Twist => map(&|p| geom::apply_effect(p, &Effect::Twist(v[0]))),
            GOp::Scatter => {
                let h = |i: usize, k: u32| geom::hash01(i as u32, v[3] as u32 * 17 + k);
                rep(cnt(v[0]), &|i| {
                    Affine::translate(Vec2::new(h(i, 1) * v[1], h(i, 2) * v[2])) * Affine::rotate(h(i, 3) * 6.28) * Affine::scale(0.4 + 0.8 * h(i, 4))
                })
            }
            GOp::Colorize => {
                let (a, b) = (Color::rgb8(v[0] as u8, v[1] as u8, v[2] as u8), Color::rgb8(v[3] as u8, v[4] as u8, v[5] as u8));
                let m = (ins[0].len().max(2) - 1) as f32;
                ins[0].iter().enumerate().map(|(i, g)| Item { color: Some(a.lerp(&b, i as f32 / m)), ..g.clone() }).collect()
            }
            GOp::Merge => ins.concat(),
        };
        let _ = (bb, Point::ZERO);
        cache.insert(id, r.clone());
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn starter_graph() {
        let g = Graph::starter();
        let r = g.eval(&|_| None);
        assert_eq!(r.len(), 8);
        assert!(r.iter().all(|i| i.color.is_some()));
        assert!(g.cycle(g.nodes[1].id, g.nodes[0].id));
        assert!(!g.cycle(g.nodes[0].id, g.nodes[2].id));
    }
    #[test]
    fn clearing_leaves_the_output() {
        let mut g = Graph::starter();
        g.clear();
        assert!(matches!(&g.nodes[..], [n] if n.op == GOp::Output && n.geo_in == [None]) && g.eval(&|_| None).is_empty());
    }
    #[test]
    fn removing_a_node_joins_its_neighbours() {
        let mut g = Graph::starter();
        let ids: Vec<Id> = g.nodes.iter().map(|n| n.id).collect();
        g.remove(ids[1]);
        assert_eq!(g.nodes.len(), 3);
        assert_eq!(g.get(ids[2]).unwrap().geo_in[0], Some(ids[0]));
        assert_eq!(g.eval(&|_| None).len(), 1);
        // tolta anche la stella non resta niente da disegnare, ma il grafo c'è
        g.remove(ids[0]);
        assert!(g.get(ids[2]).unwrap().geo_in[0].is_none() && g.eval(&|_| None).is_empty());
    }
    /// Un gruppo con una linea, girato: le copie hanno i suoi colori, i suoi contorni e il suo verso.
    #[test]
    fn document_objects_keep_their_look() {
        let red = Paint::Solid(Color::rgb8(200, 0, 0));
        let a = Node::new("a", Kind::Path(bez_to_subs(&Rect::new(300., 300., 340., 310.).to_path(0.1))), vec![AppItem::fill(red.clone())]);
        let mut line = BezPath::new();
        line.move_to((300., 320.));
        line.line_to((340., 320.));
        let b = Node::new("b", Kind::Path(bez_to_subs(&line)), vec![AppItem::stroke(Stroke::new(Color::rgb8(200, 0, 0), 4.))]);
        let mut group = Node::group("g", vec![a.into(), b.into()], false);
        group.xf = Affine::rotate(std::f64::consts::FRAC_PI_2) * Affine::scale(2.);
        let id = group.id;
        let mut d = Doc::new(800., 600.);
        let l = d.layers[0].id;
        crate::ops::add(&mut d, l, group);
        let (mut o, mut r, mut out) = (GNode::new(GOp::Object, [0., 0.]), GNode::new(GOp::RepeatRadial, [0., 0.]), GNode::new(GOp::Output, [0., 0.]));
        o.object = Some(id);
        (r.geo_in[0], out.geo_in[0]) = (Some(o.id), Some(r.id));
        let v = Graph { nodes: vec![o, r, out] }.eval(&|i| crate::scene::obj_items(&d, i));
        assert_eq!(v.len(), 16);
        let size = path_bbox(&v[0].path).size();
        assert!((size.width - 20.).abs() < 1e-6 && (size.height - 80.).abs() < 1e-6, "{size:?}");
        let s = v[1].look(&vec![]);
        assert!(matches!(&s[..], [s] if s.paint() == &red && matches!(&s.look, Look::Stroke(k) if (k.width - 8.).abs() < 1e-9)));
    }
}
