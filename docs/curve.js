// The V of the logo, as two curves you can drag. Dragging a node moves its handles too, as in Vezeria.
(() => {
  const root = document.getElementById("curve");
  if (!root) return;
  const start = { a: [56, 62], a1: [66, 130], b1: [92, 176], b: [128, 206], b2: [164, 176], c1: [190, 130], c: [200, 62] };
  const near = { a: ["a1"], b: ["b1", "b2"], c: ["c1"] };
  const owner = { a1: "a", b1: "b", b2: "b", c1: "c" };
  let p = structuredClone(start);
  const at = k => root.querySelector(`[data-k="${k}"]`);
  const xy = k => p[k].map(v => Math.round(v)).join(" ");
  const clamp = v => [Math.min(268, Math.max(-12, v[0])), Math.min(248, Math.max(14, v[1]))];
  const code = document.getElementById("curve-code");
  function draw() {
    const left = `M${xy("a")}C${xy("a1")} ${xy("b1")} ${xy("b")}`, right = `M${xy("c")}C${xy("c1")} ${xy("b2")} ${xy("b")}`;
    root.querySelectorAll(".left").forEach(e => e.setAttribute("d", left));
    root.querySelectorAll(".right").forEach(e => e.setAttribute("d", right));
    for (const k in p) at(k).setAttribute("transform", `translate(${p[k]})`);
    for (const k in owner) {
      const l = root.querySelector(`[data-l="${k}"]`), [x, y] = p[owner[k]];
      l.setAttribute("x1", x); l.setAttribute("y1", y); l.setAttribute("x2", p[k][0]); l.setAttribute("y2", p[k][1]);
    }
    code.textContent = `<path d="${left}"/> <path d="${right}"/>`;
  }
  function move(k, dx, dy) {
    const to = clamp([p[k][0] + dx, p[k][1] + dy]), d = [to[0] - p[k][0], to[1] - p[k][1]];
    for (const q of [k, ...(near[k] || [])]) p[q] = [p[q][0] + d[0], p[q][1] + d[1]];
    draw();
  }
  let held = null;
  const point = e => { const m = root.getScreenCTM().inverse(), q = new DOMPoint(e.clientX, e.clientY).matrixTransform(m); return [q.x, q.y]; };
  root.addEventListener("pointerdown", e => {
    const g = e.target.closest(".grab");
    if (!g || e.button) return;
    const q = point(e), k = g.dataset.k;
    held = { k, off: [p[k][0] - q[0], p[k][1] - q[1]] };
    g.setPointerCapture(e.pointerId);
    g.focus({ preventScroll: true });
    e.preventDefault();
  });
  root.addEventListener("pointermove", e => {
    if (!held) return;
    const q = point(e);
    move(held.k, q[0] + held.off[0] - p[held.k][0], q[1] + held.off[1] - p[held.k][1]);
  });
  for (const t of ["pointerup", "pointercancel"]) root.addEventListener(t, () => { held = null; });
  root.addEventListener("keydown", e => {
    const g = e.target.closest(".grab"), d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (!g || !d) return;
    const n = e.shiftKey ? 10 : 2;
    move(g.dataset.k, d[0] * n, d[1] * n);
    e.preventDefault();
  });
  document.getElementById("curve-reset").addEventListener("click", () => { p = structuredClone(start); draw(); });
  draw();
})();
