#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![allow(dead_code, deprecated, dropping_copy_types, clippy::all)]
mod app; mod canvas; mod color; mod constraints; mod decorate; mod demo; mod dialogs; mod export; mod geom; mod gpu; mod i18n; mod icons; mod install; mod menu; mod model; mod morph; mod net;
mod nodes; mod ops; mod page; mod panels; mod pdf; mod pdf_in; mod raster; mod scene; mod sheet; mod svg_fx;
mod svg_in; mod svg_out; #[cfg(test)] mod svg_test; mod text; mod update; mod vcs; #[cfg(test)] mod wild_test; mod video; mod flush; mod rows;
mod thumbs;
mod clip; mod recent; mod knife; mod build; mod magnet; mod netops; mod netmorph; mod persp; mod blob; #[cfg(test)] mod blend_test;
mod tidy; mod standard; mod chart; mod pattern; mod pen; mod richtext;
use crate::i18n::{tr, trf};

fn export(out: &str, input: &str) -> Result<(), String> {
    let b = std::fs::read(input).map_err(|e| format!("{input}: {e}"))?;
    let doc = if pdf_in::is_pdf(&b) { pdf_in::import(b, 0..1)?.0 } else {
        let s = svg_in::decode(&svg_in::unzip(b));
        match svg_out::restore(&s) {
            Ok(Some(p)) => p.doc,
            _ => svg_in::import_from(&s, std::path::Path::new(input).parent())?.0,
        }
    };
    let scene = scene::build(&doc, 4., color::Proof::Off);
    let ext = out.rsplit('.').next().unwrap_or("").to_lowercase();
    let b = match ext.as_str() {
        "pdf" | "ai" => pdf::export(&doc, &scene, pdf::Opts { cmyk: ext == "pdf", marks: false, bleed: 0. }),
        "svg" => svg_out::export(&doc, None, None).into_bytes(),
        "png" => {
            // senza una risoluzione scelta nel documento, il doppio dello schermo
            let ppi = if doc.ppi == 96. { 192. } else { doc.ppi };
            raster::render(&scene.cmds, doc.boards[0].rect, ppi / 96., None, &color::Proof::Off).and_then(|p| p.encode_png().ok()).map(|b| page::png_with_ppi(b, ppi)).ok_or(tr("ui.image_too_large"))?
        }
        _ => return Err(tr("ui.unknown_output_format_use_pdf_ai_png_or").into()),
    };
    std::fs::write(out, b).map_err(|e| format!("{out}: {e}"))
}
fn main() -> std::process::ExitCode {
    i18n::init();
    let (mut files, mut demo) = (vec![], false);
    let mut a = std::env::args().skip(1);
    while let Some(x) = a.next() {
        let r = match x.as_str() {
            "-h" | "--help" => {
                let _ = std::io::Write::write_all(&mut std::io::stdout(), format!("{}\n", tr("ui.cli_help")).as_bytes());
                return Default::default();
            }
            "--demo" => {
                demo = true;
                Ok(())
            }
            "--lang" => {
                i18n::set(&a.next().unwrap_or_default().to_lowercase());
                Ok(())
            }
            "--icc" => a.next().ok_or(tr("ui.missing_profile_file").into()).and_then(|p| std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| color::load_icc(&p, b))),
            "--export" => match (a.next(), a.next()) {
                (Some(o), Some(i)) => match export(&o, &i) {
                    Ok(()) => return Default::default(),
                    e => e,
                },
                _ => Err(tr("ui.usage_export_output_input_svg").into()),
            },
            f => {
                files.push(std::path::PathBuf::from(f));
                Ok(())
            }
        };
        if let Err(e) = r {
            eprintln!("{}", trf("ui.error", &[e.to_string()]));
            return std::process::ExitCode::FAILURE;
        }
    }
    install::clean();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icona.png")).unwrap_or_default();
    let o = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_icon(icon).with_title("Vezeria").with_app_id("vezeria").with_inner_size([1440., 900.]).with_min_inner_size([900., 600.]),
        ..Default::default()
    };
    match eframe::run_native("Vezeria", o, Box::new(move |cc| Ok(Box::new(app::App::new(cc, files, demo))))) {
        Ok(()) => {
            install::restart();
            Default::default()
        }
        Err(e) => {
            eprintln!("{}", trf("ui.cannot_open_the_window_a_graphics_card", &[e.to_string()]));
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::*;
    fn img(d: &model::Doc) -> tiny_skia::Pixmap {
        let s = scene::build(d, 1., color::Proof::Off);
        raster::render(&s.cmds, d.bounds(), 1., Some(model::Color::white()), &s.proof).unwrap()
    }
    fn dist(a: &tiny_skia::Pixmap, b: &tiny_skia::Pixmap) -> f64 {
        a.data().iter().zip(b.data()).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / a.data().len() as f64
    }
    #[test]
    fn svg_round_trip() {
        let mut d = demo::doc();
        let id = d.layers[1].children().unwrap()[20].id;
        d.edit(id, |n| { n.opacity = 0.5; n.mode = model::BlendMode::Multiply; });
        let s = svg_out::export(&d, Some(&Default::default()), None);
        std::fs::write(std::env::temp_dir().join("vezeria_test.svg"), &s).unwrap();
        let p = svg_out::restore(&s).unwrap().unwrap();
        assert!(p.doc == d, "i dati nativi devono tornare identici");
        // modificato altrove: niente dati nativi, ma il disegno resta lo stesso
        assert!(svg_out::restore(&s.replace("#e76f51", "#e76f52")).is_err());
        let (q, w) = svg_in::import(&s).unwrap();
        println!("{w:?}");
        assert_eq!(q.bounds(), d.bounds());
        let e = dist(&img(&d), &img(&q));
        img(&q).save_png(std::env::temp_dir().join("vezeria_rt.png")).unwrap();
        assert!(e < 2.5, "differenza media {e}");
    }
    #[test]
    fn pdf_print() {
        let mut d = demo::doc();
        let c = d.layers[1].children().unwrap().clone();
        d.edit(c[10].id, |n| if let Some(s) = n.style.first_mut() { *s.paint_mut() = model::Paint::Solid(model::Color { space: model::Space::Spot("Arancio 01 C".into(), [0., 0.65, 1., 0.], 1.), a: 1. }); s.overprint = true; });
        let s = scene::build(&d, 4., color::Proof::Off);
        let b = pdf::export(&d, &s, pdf::Opts { cmyk: true, marks: true, bleed: 11.34 });
        std::fs::write(std::env::temp_dir().join("vezeria_test.pdf"), &b).unwrap();
        let t = String::from_utf8_lossy(&b);
        assert!(t.contains("/Separation/Arancio#2001#20C") && t.contains("/OPM 1") && !t.contains("/DeviceRGB"));
    }
    #[test]
    fn print_is_sharp() {
        // le curve di diffusione hanno bordi netti: in stampa servono almeno 300 punti per pollice
        let d = demo::doc();
        let t = std::time::Instant::now();
        let s = scene::build(&d, 4., color::Proof::Off);
        // stampa e schermo: bordo più fine, stesse sfumature
        let k = d.layers[1].children().unwrap().iter().flat_map(|n| &n.style).find(|s| matches!(s.paint(), model::Paint::Diffusion(_))).unwrap().paint().clone();
        let field = |r: f64| scene::paint_tex(&k, kurbo::Rect::new(614., 40., 854., 245.), &color::Proof::Off, r).unwrap().0;
        let (a, b) = (field(1.), field(4.));
        assert!(b.w > a.w * 2);
        let mut off: Vec<u8> = (0..a.h).flat_map(|y| (0..a.w).map(move |x| (x, y))).map(|(x, y)| {
            let (p, q) = (((y * a.w + x) * 4) as usize, ((((y * 2 + 1) * b.h / a.h / 2) * b.w + (x * 2 + 1) * b.w / a.w / 2) * 4) as usize);
            (0..3).map(|i| a.px[p + i].abs_diff(b.px[q + i])).max().unwrap()
        }).collect();
        off.sort();
        // tranne la striscia sottile lungo le curve
        assert!(off[off.len() * 95 / 100] <= 6, "{} {}", off[off.len() / 2], off[off.len() * 95 / 100]);
        println!("scena per la stampa: {:?}", t.elapsed());
        let (tex, w) = s.cmds.iter().find_map(|c| if let scene::Cmd::Draw(k) = c { match &k.paint { model::Paint::Diffusion(_) => k.tex.as_ref().map(|t| (t.0.clone(), t.1.width() * k.xf.determinant().abs().sqrt())), _ => None } } else { None }).unwrap();
        let ppi = tex.w as f64 / (w / 96.);
        assert!(ppi > 300., "{ppi}");
        // ogni scritta è un tracciato solo, riempito una volta sola
        let b = pdf::export(&d, &s, pdf::Opts { cmyk: true, marks: false, bleed: 0. });
        assert!(!String::from_utf8_lossy(&b).contains("/Font"));
    }
    #[test]
    fn import_features() {
        let s = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="200"><style>.a{fill:#f00}</style>
        <defs><linearGradient id="g"><stop offset="0" stop-color="red"/><stop offset="100%" stop-color="blue"/></linearGradient><clipPath id="c"><circle cx="50" cy="50" r="10"/></clipPath></defs>
        <rect class="a" width="50" height="50"/><rect x="50" y="0" width="50" height="50" fill="url(#g)"/><g clip-path="url(#c)"><rect width="100" height="100" fill="lime"/></g></svg>"##;
        let (d, w) = svg_in::import(s).unwrap();
        assert!(w.is_empty(), "{w:?}");
        let p = img(&d);
        let px = |x, y| { let c = p.pixel(x, y).unwrap(); (c.red(), c.green(), c.blue()) };
        assert_eq!(p.width(), 200);
        assert_eq!(px(20, 20), (255, 0, 0));
        assert_eq!(px(100, 100), (0, 255, 0));
        assert_eq!(px(20, 180), (255, 255, 255));
        assert!(px(110, 10).0 > 200 && px(190, 10).2 > 200);
        assert!(svg_in::import("<html/>").is_err());
        assert!(svg_in::import("niente").is_err());
    }
}
