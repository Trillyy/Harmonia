//! Su Windows incorpora l'icona e i metadati di versione nell'eseguibile (Esplora file, taskbar,
//! collegamenti). Serve `rc.exe` del Windows SDK, già richiesto dal toolchain MSVC.

fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    // `winresource` è una build-dependency solo su host Windows.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("icons/icon.ico")
            .set("ProductName", "Harmonia")
            .set("FileDescription", "Harmonia");
        res.compile()?;
    }
    Ok(())
}
