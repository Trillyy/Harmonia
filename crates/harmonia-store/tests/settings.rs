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

    // File scritto prima di M7 (le sezioni general, git, diff, network e bulk non esistevano): i valori presenti
    // restano, le sezioni nuove prendono i default.
    let m6 = r#"
last_workspace = "ws-abc"
recent_commands = ["cargo test"]

[appearance]
mode = "dark"
dark_theme = "nord"
icons = "phosphor-fill"
zoom = 1.25

[jobs]
max_concurrency = 4

[layouts.global]
sizes = { sidebar = 300.0 }
hidden_columns = ["hist_sha"]

[shortcuts]
preset = "function-keys"
overrides = { Fetch = "Ctrl+Alt+F" }
"#;
    std::fs::write(&path, m6).unwrap();
    let old = Settings::load_or_default(&path);
    assert_ne!(old, Settings::default(), "il file vecchio non va scartato");
    assert_eq!(old.appearance.dark_theme, "nord");
    assert!((old.appearance.zoom - 1.25).abs() < f32::EPSILON);
    assert_eq!(old.jobs.max_concurrency, Some(4));
    assert_eq!(old.last_workspace.as_deref(), Some("ws-abc"));
    assert_eq!(old.recent_commands, ["cargo test"]);
    assert_eq!(old.layouts["global"].hidden_columns, ["hist_sha"]);
    assert_eq!(old.shortcuts.preset, "function-keys");
    let defaults = Settings::default();
    assert_eq!(
        (&old.general, &old.git, &old.diff, &old.network, &old.bulk),
        (
            &defaults.general,
            &defaults.git,
            &defaults.diff,
            &defaults.network,
            &defaults.bulk
        )
    );

    std::fs::write(&path, "appearance = 42").unwrap();
    assert_eq!(
        Settings::load_or_default(&path),
        Settings::default(),
        "file non valido"
    );
    assert_eq!(
        std::fs::read_to_string(path.with_extension("toml.bak")).unwrap(),
        "appearance = 42",
        "il file rotto resta in una copia: il prossimo salvataggio lo sostituisce"
    );
}
