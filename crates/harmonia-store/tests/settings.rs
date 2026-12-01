//! Le impostazioni non devono mai impedire l'avvio: file mancante o non valido → default.

#![allow(clippy::unwrap_used)] // anche negli helper dei test, non solo nelle funzioni #[test].

use harmonia_store::{Settings, ThemeMode};

#[test]
fn roundtrip_and_fallback_to_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested").join("settings.toml");
    assert_eq!(
        Settings::load_or_default(&path),
        Settings::default(),
        "file mancante"
    );

    let mut s = Settings::default();
    s.appearance.mode = ThemeMode::Dark;
    s.appearance.dark_theme = "nord".into();
    s.save(&path).unwrap();
    assert_eq!(
        Settings::load_or_default(&path),
        s,
        "roundtrip (crea anche la cartella)"
    );
    assert!(
        !path.with_extension("toml.tmp").exists(),
        "nessun file temporaneo residuo"
    );

    std::fs::write(&path, "[appearance]\nmode = \"dark\"\n").unwrap();
    let partial = Settings::load_or_default(&path);
    assert_eq!(partial.appearance.mode, ThemeMode::Dark);
    assert_eq!(
        partial.appearance.light_theme, "harmonia-light",
        "chiavi mancanti → default"
    );

    std::fs::write(&path, "appearance = 42").unwrap();
    assert_eq!(
        Settings::load_or_default(&path),
        Settings::default(),
        "file non valido"
    );
}
