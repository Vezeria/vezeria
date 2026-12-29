//! Su Windows inserisce l'icona e i dati del programma nel file .exe.
fn main() {
    println!("cargo:rerun-if-changed=assets/icona.ico");
    #[cfg(windows)]
    {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/icona.ico").set("ProductName", "Vezeria").set("FileDescription", "Vezeria");
        // l'icona non è indispensabile: senza il compilatore di risorse il programma si compila lo stesso
        if let Err(e) = r.compile() {
            println!("cargo:warning=icona del file .exe non inserita: {e}");
        }
    }
}
