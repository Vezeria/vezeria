//! Rendering su scheda grafica (OpenGL 3.3 / ES 3.0): le mesh restano in memoria video,
//! quindi spostarsi e ingrandire non richiede di ricalcolare nulla.
use crate::color::{proofed, Proof};
use crate::model::*;
use crate::scene::{Cmd, Draw, Layer, Mesh, Scene, Tex};
use glow::HasContext;
use kurbo::{Affine, Rect, Vec2};
use std::collections::HashMap;
use std::sync::Arc;

const MAX: usize = 32;
struct GMesh {
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    ibo: glow::Buffer,
    n: i32,
    _keep: Arc<Mesh>,
    used: u64,
}
struct GTex {
    t: glow::Texture,
    _keep: Arc<Tex>,
    used: u64,
}
struct Target {
    ms: glow::Framebuffer,
    rb: glow::Renderbuffer,
    fbo: glow::Framebuffer,
    tex: glow::Texture,
}
struct Prog {
    p: glow::Program,
    u: HashMap<&'static str, glow::UniformLocation>,
}
pub struct Gpu {
    draw: Prog,
    blur: Prog,
    comp: Prog,
    quad: (glow::VertexArray, glow::Buffer),
    meshes: HashMap<usize, GMesh>,
    texs: HashMap<usize, GTex>,
    targets: Vec<Target>,
    aux: Vec<(glow::Framebuffer, glow::Texture)>,
    size: (i32, i32),
    frame: u64,
    samples: i32,
    last: Option<(usize, [f64; 6], (i32, i32))>,
    pub info: String,
}
pub struct Frame {
    pub scene: Arc<Scene>,
    pub view: Affine,
    pub boards: Vec<Rect>,
    pub paste: [f32; 3],
}
const VS: &str = "layout(location=0) in vec2 p; uniform mat3 uM; out vec2 l; void main(){ l=p; vec3 q=uM*vec3(p,1.0); gl_Position=vec4(q.xy,0.0,1.0); }";
const FS: &str = "in vec2 l; out vec4 o; uniform mat3 uG; uniform int uK; uniform int uS; uniform int uN; uniform vec4 uC[32]; uniform float uT[32]; uniform float uA; uniform sampler2D uX; uniform vec2 uF;
float rad(vec2 q){ vec2 d=q-uF; float k=dot(uF,d); float a=1.0-dot(uF,uF); return a>=1.0?length(q):(k+sqrt(max(k*k+dot(d,d)*a,0.0)))/a; }
void main(){ if(uK==0){ o=uC[0]*uA; return; } vec2 q=(uG*vec3(l,1.0)).xy; if(uK==4){ o=texture(uX,q)*uA; return; }
float t = uK==1 ? q.x : (uK==2 ? rad(q) : fract(atan(q.y,q.x)/6.28318530718));
if(uS==0) t=clamp(t,0.0,1.0); else if(uS==1) t=fract(t); else t=1.0-abs(mod(t,2.0)-1.0);
vec4 c=uC[0]; for(int i=1;i<uN;i++){ c=mix(c,uC[i],clamp((t-uT[i-1])/max(uT[i]-uT[i-1],1e-6),0.0,1.0)); }
o=vec4(c.rgb*c.a,c.a)*uA; }";
const FB: &str = "in vec2 l; out vec4 o; uniform sampler2D uX; uniform vec2 uD; uniform float uR; void main(){ vec2 px=1.0/vec2(textureSize(uX,0)); vec2 u=gl_FragCoord.xy*px;
float st=max(1.0,uR*3.0/40.0); vec4 s=texture(uX,u); float w=1.0; for(int i=1;i<=40;i++){ float d=float(i)*st; if(d>uR*3.2) break; float k=exp(-d*d/(2.0*uR*uR)); s+=k*(texture(uX,u+uD*d*px)+texture(uX,u-uD*d*px)); w+=2.0*k; } o=s/w; }";
const FC: &str = "in vec2 l; out vec4 o; uniform sampler2D uX; uniform sampler2D uB; uniform int uK; uniform float uA; uniform vec4 uC; uniform vec2 uD; uniform vec2 uO; uniform float uG;
float lum(vec3 c){ return dot(c,vec3(0.3,0.59,0.11)); }
vec3 clipc(vec3 c){ float L=lum(c); float n=min(c.r,min(c.g,c.b)); float x=max(c.r,max(c.g,c.b)); if(n<0.0) c=L+(c-L)*L/max(L-n,1e-6); if(x>1.0) c=L+(c-L)*(1.0-L)/max(x-L,1e-6); return c; }
vec3 setl(vec3 c,float L){ return clipc(c+(L-lum(c))); }
float sat(vec3 c){ return max(c.r,max(c.g,c.b))-min(c.r,min(c.g,c.b)); }
vec3 sets(vec3 c,float s){ float n=min(c.r,min(c.g,c.b)); float x=max(c.r,max(c.g,c.b)); return x>n?(c-n)*s/(x-n):vec3(0.0); }
float ch(int k,float b,float s){
 if(k==1) return b*s; if(k==2) return b+s-b*s; if(k==3) return b<=0.5?2.0*b*s:1.0-2.0*(1.0-b)*(1.0-s);
 if(k==4) return min(b,s); if(k==5) return max(b,s); if(k==6) return b<=0.0?0.0:(s>=1.0?1.0:min(1.0,b/(1.0-s)));
 if(k==7) return b>=1.0?1.0:(s<=0.0?0.0:1.0-min(1.0,(1.0-b)/s)); if(k==8) return s<=0.5?2.0*b*s:1.0-2.0*(1.0-b)*(1.0-s);
 if(k==9){ if(s<=0.5) return b-(1.0-2.0*s)*b*(1.0-b); float d=b<=0.25?((16.0*b-12.0)*b+4.0)*b:sqrt(b); return b+(2.0*s-1.0)*(d-b); }
 if(k==10) return abs(b-s); return b+s-2.0*b*s; }
void main(){ vec2 sz=vec2(textureSize(uX,0)); vec2 u=(gl_FragCoord.xy-uO)/sz; if(uK==-1){ o=uC*min(1.0,texture(uX,u-uD/sz).a*uG)*uA; return; }
vec4 s=texture(uX,u); if(uK>0&&s.a>0.0){ vec4 b=texture(uB,u); vec3 cs=s.rgb/s.a; vec3 cb=b.a>0.0?b.rgb/b.a:vec3(0.0); vec3 r;
 if(uK<12) r=vec3(ch(uK,cb.r,cs.r),ch(uK,cb.g,cs.g),ch(uK,cb.b,cs.b)); else if(uK==12) r=setl(sets(cs,sat(cb)),lum(cb)); else if(uK==13) r=setl(sets(cb,sat(cs)),lum(cb)); else if(uK==14) r=setl(cs,lum(cb)); else r=setl(cb,lum(cs));
 s.rgb=mix(cs,r,b.a)*s.a; } o=s*uA; }";

unsafe fn prog(gl: &glow::Context, fs: &str, names: &[&'static str]) -> Result<Prog, String> {
    let head = if gl.version().is_embedded { "#version 300 es\nprecision highp float; precision highp int;\n" } else { "#version 330 core\n" };
    let p = gl.create_program()?;
    for (k, s) in [(glow::VERTEX_SHADER, VS), (glow::FRAGMENT_SHADER, fs)] {
        let h = gl.create_shader(k)?;
        gl.shader_source(h, &format!("{head}{s}"));
        gl.compile_shader(h);
        if !gl.get_shader_compile_status(h) {
            return Err(gl.get_shader_info_log(h));
        }
        gl.attach_shader(p, h);
        gl.delete_shader(h);
    }
    gl.link_program(p);
    if !gl.get_program_link_status(p) {
        return Err(gl.get_program_info_log(p));
    }
    Ok(Prog { p, u: names.iter().filter_map(|n| gl.get_uniform_location(p, n).map(|l| (*n, l))).collect() })
}
fn m3(a: Affine) -> [f32; 9] {
    let c = a.as_coeffs().map(|v| v as f32);
    [c[0], c[1], 0., c[2], c[3], 0., c[4], c[5], 1.]
}
unsafe fn tex(gl: &glow::Context, w: i32, h: i32, px: Option<&[u8]>) -> glow::Texture {
    let t = gl.create_texture().expect("texture");
    gl.bind_texture(glow::TEXTURE_2D, Some(t));
    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(px));
    let min = if px.is_some() { glow::LINEAR_MIPMAP_LINEAR } else { glow::LINEAR };
    if px.is_some() {
        gl.generate_mipmap(glow::TEXTURE_2D);
    }
    for (k, v) in [(glow::TEXTURE_MIN_FILTER, min), (glow::TEXTURE_MAG_FILTER, glow::LINEAR), (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE)] {
        gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
    }
    t
}
impl Gpu {
    pub fn new(gl: &glow::Context) -> Result<Gpu, String> {
        unsafe {
            let draw = prog(gl, FS, &["uM", "uG", "uK", "uS", "uN", "uC", "uT", "uA", "uX", "uF"])?;
            let blur = prog(gl, FB, &["uM", "uX", "uD", "uR"])?;
            let comp = prog(gl, FC, &["uM", "uX", "uB", "uK", "uA", "uC", "uD", "uO", "uG"])?;
            let vao = gl.create_vertex_array()?;
            let vbo = gl.create_buffer()?;
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            let v: Vec<u8> = [-1f32, -1., 1., -1., -1., 1., 1., 1.].iter().flat_map(|v| v.to_ne_bytes()).collect();
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &v, glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 8, 0);
            gl.bind_vertex_array(None);
            let samples = gl.get_parameter_i32(glow::MAX_SAMPLES).clamp(1, 8);
            let info = gl.get_parameter_string(glow::RENDERER);
            Ok(Gpu { draw, blur, comp, quad: (vao, vbo), meshes: Default::default(), texs: Default::default(), targets: vec![], aux: vec![], size: (0, 0), frame: 0, samples, last: None, info })
        }
    }
    unsafe fn ensure(&mut self, gl: &glow::Context, n: usize) {
        let (w, h) = self.size;
        while self.targets.len() < n {
            let (ms, rb) = (gl.create_framebuffer().unwrap(), gl.create_renderbuffer().unwrap());
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(rb));
            gl.renderbuffer_storage_multisample(glow::RENDERBUFFER, self.samples, glow::RGBA8, w, h);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(ms));
            gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::RENDERBUFFER, Some(rb));
            let (fbo, tex) = Self::plain(gl, w, h);
            self.targets.push(Target { ms, rb, fbo, tex });
        }
        while self.aux.len() < 2 {
            self.aux.push(Self::plain(gl, w, h));
        }
    }
    unsafe fn plain(gl: &glow::Context, w: i32, h: i32) -> (glow::Framebuffer, glow::Texture) {
        let f = gl.create_framebuffer().unwrap();
        let t = tex(gl, w, h, None);
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(f));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(t), 0);
        (f, t)
    }
    unsafe fn free_targets(&mut self, gl: &glow::Context) {
        for t in self.targets.drain(..) {
            gl.delete_framebuffer(t.ms);
            gl.delete_framebuffer(t.fbo);
            gl.delete_renderbuffer(t.rb);
            gl.delete_texture(t.tex);
        }
        for (f, t) in self.aux.drain(..) {
            gl.delete_framebuffer(f);
            gl.delete_texture(t);
        }
    }
    unsafe fn resolve(&self, gl: &glow::Context, i: usize) {
        let (w, h) = self.size;
        gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.targets[i].ms));
        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.targets[i].fbo));
        gl.blit_framebuffer(0, 0, w, h, 0, 0, w, h, glow::COLOR_BUFFER_BIT, glow::NEAREST);
    }
    unsafe fn mesh(&mut self, gl: &glow::Context, m: &Arc<Mesh>) -> (glow::VertexArray, i32) {
        let f = self.frame;
        let e = self.meshes.entry(Arc::as_ptr(m) as usize).or_insert_with(|| {
            let (vao, vbo, ibo) = (gl.create_vertex_array().unwrap(), gl.create_buffer().unwrap(), gl.create_buffer().unwrap());
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            let v: Vec<u8> = m.v.iter().flatten().flat_map(|v| v.to_ne_bytes()).collect();
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &v, glow::STATIC_DRAW);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ibo));
            let i: Vec<u8> = m.i.iter().flat_map(|v| v.to_ne_bytes()).collect();
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, &i, glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 8, 0);
            GMesh { vao, vbo, ibo, n: m.i.len() as i32, _keep: m.clone(), used: f }
        });
        e.used = f;
        (e.vao, e.n)
    }
    unsafe fn item(&mut self, gl: &glow::Context, d: &Draw, ndc: Affine, proof: &Proof) {
        if d.mesh.i.is_empty() {
            return;
        }
        let u = |n: &str| self.draw.u.get(n);
        gl.use_program(Some(self.draw.p));
        gl.uniform_matrix_3_f32_slice(u("uM"), false, &m3(ndc * d.xf));
        gl.uniform_1_f32(u("uA"), d.alpha);
        if let Some((t, r)) = &d.tex {
            let g = Affine::scale_non_uniform(1. / r.width(), 1. / r.height()) * Affine::translate(-r.origin().to_vec2());
            gl.uniform_1_i32(u("uK"), 4);
            gl.uniform_1_i32(u("uX"), 0);
            gl.uniform_matrix_3_f32_slice(u("uG"), false, &m3(g));
            gl.active_texture(glow::TEXTURE0);
            let f = self.frame;
            let e = self.texs.entry(Arc::as_ptr(t) as usize).or_insert_with(|| {
                let mut px = t.px.clone();
                px.chunks_exact_mut(4).filter(|p| p[3] < 255).for_each(|p| (0..3).for_each(|i| p[i] = (p[i] as u16 * p[3] as u16 / 255) as u8));
                GTex { t: tex(gl, t.w as i32, t.h as i32, Some(&px)), _keep: t.clone(), used: f }
            });
            e.used = f;
            gl.bind_texture(glow::TEXTURE_2D, Some(e.t));
        } else if let Paint::Grad { kind, stops, p0, p1, ratio, spread, focus } = &d.paint {
            let v = *p1 - *p0;
            let r = if *kind == GradKind::Radial { *ratio } else { 1. };
            let m = Affine::new([v.x, v.y, -v.y * r, v.x * r, p0.x, p0.y]);
            let g = if m.determinant().abs() > 1e-12 { m.inverse() } else { Affine::IDENTITY };
            gl.uniform_1_i32(u("uK"), 1 + *kind as i32);
            gl.uniform_1_i32(u("uS"), *spread as i32);
            let f = inside(*focus);
            gl.uniform_2_f32(u("uF"), f.x as f32, f.y as f32);
            gl.uniform_matrix_3_f32_slice(u("uG"), false, &m3(g));
            let n = stops.len().min(MAX);
            let c: Vec<f32> = stops[..n].iter().flat_map(|s| proofed(&s.color, proof)).collect();
            let t: Vec<f32> = stops[..n].iter().map(|s| s.t).collect();
            gl.uniform_1_i32(u("uN"), n as i32);
            if n > 0 {
                gl.uniform_4_f32_slice(u("uC"), &c);
                gl.uniform_1_f32_slice(u("uT"), &t);
            }
        } else {
            let c = proofed(&d.paint.main_color(), proof);
            gl.uniform_1_i32(u("uK"), 0);
            gl.uniform_4_f32_slice(u("uC"), &[c[0] * c[3], c[1] * c[3], c[2] * c[3], c[3]]);
        }
        let (vao, n) = self.mesh(gl, &d.mesh);
        gl.bind_vertex_array(Some(vao));
        gl.draw_elements(glow::TRIANGLES, n, glow::UNSIGNED_INT, 0);
    }
    /// sfoca `src` e lascia il risultato in aux[1]
    unsafe fn blurred(&self, gl: &glow::Context, src: glow::Texture, sigma: f32) -> glow::Texture {
        gl.disable(glow::BLEND);
        gl.use_program(Some(self.blur.p));
        gl.uniform_matrix_3_f32_slice(self.blur.u.get("uM"), false, &m3(Affine::IDENTITY));
        gl.uniform_1_i32(self.blur.u.get("uX"), 0);
        gl.uniform_1_f32(self.blur.u.get("uR"), sigma.max(0.1));
        gl.active_texture(glow::TEXTURE0);
        gl.bind_vertex_array(Some(self.quad.0));
        for (i, (t, d)) in [(src, (1., 0.)), (self.aux[0].1, (0., 1.))].into_iter().enumerate() {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.aux[i].0));
            gl.bind_texture(glow::TEXTURE_2D, Some(t));
            gl.uniform_2_f32(self.blur.u.get("uD"), d.0, d.1);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
        }
        gl.enable(glow::BLEND);
        self.aux[1].1
    }
    unsafe fn pop(&mut self, gl: &glow::Context, l: &Layer, lv: usize, ndc: Affine, zoom: f64, proof: &Proof) {
        self.resolve(gl, lv);
        let mut src = self.targets[lv].tex;
        if l.blur > 0. {
            src = self.blurred(gl, src, (l.blur * zoom) as f32);
            if l.shadow.is_some() {
                // aux serve ancora all'ombra: si ricopia nel bersaglio risolto
                let (w, h) = self.size;
                gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.aux[1].0));
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.targets[lv].fbo));
                gl.blit_framebuffer(0, 0, w, h, 0, 0, w, h, glow::COLOR_BUFFER_BIT, glow::NEAREST);
                src = self.targets[lv].tex;
            }
        }
        let shadow = l.shadow.as_ref().map(|s| (s, self.blurred(gl, src, (s.blur * zoom) as f32)));
        if l.mode != BlendMode::Normal {
            self.resolve(gl, lv - 1);
        }
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.targets[lv - 1].ms));
        let (vao, m, n) = match &l.clip {
            Some((_, m, xf)) => {
                let (v, n) = self.mesh(gl, m);
                (v, ndc * *xf, Some(n))
            }
            None => (self.quad.0, Affine::IDENTITY, None),
        };
        gl.use_program(Some(self.comp.p));
        gl.bind_vertex_array(Some(vao));
        let u = |n: &str| self.comp.u.get(n);
        gl.uniform_matrix_3_f32_slice(u("uM"), false, &m3(m));
        gl.uniform_1_i32(u("uX"), 0);
        gl.uniform_1_i32(u("uB"), 1);
        gl.uniform_2_f32(u("uO"), 0., 0.);
        gl.uniform_1_f32(u("uA"), l.opacity);
        gl.active_texture(glow::TEXTURE1);
        gl.bind_texture(glow::TEXTURE_2D, Some(self.targets[lv - 1].tex));
        gl.active_texture(glow::TEXTURE0);
        let go = || match n {
            Some(n) => gl.draw_elements(glow::TRIANGLES, n, glow::UNSIGNED_INT, 0),
            None => gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4),
        };
        if let Some((s, t)) = shadow {
            let c = proofed(&s.color, proof);
            gl.uniform_1_i32(u("uK"), -1);
            gl.uniform_1_f32(u("uG"), s.gain() as f32);
            gl.uniform_4_f32(u("uC"), c[0] * c[3], c[1] * c[3], c[2] * c[3], c[3]);
            gl.uniform_2_f32(u("uD"), (s.dx * zoom) as f32, (-s.dy * zoom) as f32);
            gl.bind_texture(glow::TEXTURE_2D, Some(t));
            go();
        }
        gl.uniform_1_i32(u("uK"), l.mode as i32);
        gl.bind_texture(glow::TEXTURE_2D, Some(src));
        go();
    }
    unsafe fn render(&mut self, gl: &glow::Context, f: &Frame) {
        let (w, h) = (self.size.0 as f64, self.size.1 as f64);
        // pixel (y in basso) -> coordinate di clip (y in alto)
        let ndc = Affine::new([2. / w, 0., 0., -2. / h, -1., 1.]) * f.view;
        let zoom = f.view.determinant().abs().sqrt();
        self.ensure(gl, 1);
        gl.viewport(0, 0, self.size.0, self.size.1);
        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::STENCIL_TEST);
        gl.disable(glow::CULL_FACE);
        gl.color_mask(true, true, true, true);
        gl.enable(glow::BLEND);
        gl.blend_equation(glow::FUNC_ADD);
        gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.targets[0].ms));
        gl.clear_color(f.paste[0], f.paste[1], f.paste[2], 1.);
        gl.clear(glow::COLOR_BUFFER_BIT);
        gl.use_program(Some(self.draw.p));
        gl.bind_vertex_array(Some(self.quad.0));
        for b in &f.boards {
            let m = Affine::translate(b.center().to_vec2()) * Affine::scale_non_uniform(b.width() / 2., b.height() / 2.);
            for (d, c) in [(3., [0., 0., 0., 0.25]), (0., [1f32; 4])] {
                gl.uniform_matrix_3_f32_slice(self.draw.u.get("uM"), false, &m3(ndc * Affine::translate(Vec2::new(d, d) / zoom) * m));
                gl.uniform_1_i32(self.draw.u.get("uK"), 0);
                gl.uniform_1_f32(self.draw.u.get("uA"), 1.);
                gl.uniform_4_f32_slice(self.draw.u.get("uC"), &c);
                gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            }
        }
        let vis = f.view.inverse().transform_rect_bbox(Rect::new(0., 0., w, h));
        let mut st: Vec<&Layer> = vec![];
        for c in &f.scene.cmds {
            match c {
                Cmd::Draw(d) => {
                    let b = d.xf.transform_rect_bbox(d.bb);
                    let pad = st.iter().map(|l| l.blur * 3. + l.shadow.as_ref().map_or(0., |s| s.blur * 3. + s.dx.abs() + s.dy.abs())).fold(0., f64::max);
                    let b = b.inflate(pad, pad);
                    if b.x1 >= vis.x0 && b.x0 <= vis.x1 && b.y1 >= vis.y0 && b.y0 <= vis.y1 {
                        self.item(gl, d, ndc, &f.scene.proof);
                    }
                }
                Cmd::Push(l) => {
                    st.push(l);
                    self.ensure(gl, st.len() + 1);
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.targets[st.len()].ms));
                    gl.clear_color(0., 0., 0., 0.);
                    gl.clear(glow::COLOR_BUFFER_BIT);
                }
                Cmd::Pop => {
                    if let Some(l) = st.pop() {
                        self.pop(gl, l, st.len() + 1, ndc, zoom, &f.scene.proof);
                    }
                }
            }
        }
        self.resolve(gl, 0);
    }
    /// `vp`: riquadro di destinazione in pixel (x, y dal basso, larghezza, altezza)
    pub fn paint(&mut self, gl: &glow::Context, f: &Frame, vp: (i32, i32, i32, i32)) {
        if vp.2 < 1 || vp.3 < 1 {
            return;
        }
        unsafe {
            let dst = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            if self.size != (vp.2, vp.3) {
                self.free_targets(gl);
                self.size = (vp.2, vp.3);
                self.last = None;
            }
            let key = (Arc::as_ptr(&f.scene) as usize, f.view.as_coeffs(), self.size);
            if self.last != Some(key) {
                self.frame += 1;
                self.render(gl, f);
                self.last = Some(key);
                let fr = self.frame;
                self.meshes.retain(|_, m| {
                    let keep = fr - m.used < 90;
                    if !keep {
                        gl.delete_vertex_array(m.vao);
                        gl.delete_buffer(m.vbo);
                        gl.delete_buffer(m.ibo);
                    }
                    keep
                });
                self.texs.retain(|_, t| {
                    let keep = fr - t.used < 90;
                    if !keep {
                        gl.delete_texture(t.t);
                    }
                    keep
                });
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, dst);
            gl.viewport(vp.0, vp.1, vp.2, vp.3);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            gl.use_program(Some(self.comp.p));
            gl.bind_vertex_array(Some(self.quad.0));
            gl.uniform_matrix_3_f32_slice(self.comp.u.get("uM"), false, &m3(Affine::IDENTITY));
            gl.uniform_1_i32(self.comp.u.get("uX"), 0);
            gl.uniform_1_i32(self.comp.u.get("uB"), 1);
            gl.uniform_1_i32(self.comp.u.get("uK"), 0);
            gl.uniform_1_f32(self.comp.u.get("uA"), 1.);
            gl.uniform_2_f32(self.comp.u.get("uO"), vp.0 as f32, vp.1 as f32);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.targets[0].tex));
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            gl.bind_vertex_array(None);
            gl.enable(glow::SCISSOR_TEST);
            gl.enable(glow::BLEND);
        }
    }
    pub fn invalidate(&mut self) {
        self.last = None;
    }
}
