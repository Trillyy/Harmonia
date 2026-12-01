//! Risoluzione dei temi: ereditarietà, palette, fallback e diagnostica; validità dei temi integrati.

#![allow(clippy::unwrap_used)] // anche negli helper dei test, non solo nelle funzioni #[test].
#![allow(clippy::disallowed_methods)] // i test confrontano con colori letterali.

use egui::Color32;
use harmonia_theme::{Level, ThemeKind, ThemeSet, contrast_ratio, parse_hex};

/// Crea una cartella temi temporanea con i file indicati (`id`, contenuto).
fn user_set(files: &[(&str, &str)]) -> (tempfile::TempDir, ThemeSet) {
    let dir = tempfile::tempdir().unwrap();
    for (id, text) in files {
        std::fs::write(dir.path().join(format!("{id}.toml")), text).unwrap();
    }
    let set = ThemeSet::with_user_dir(dir.path());
    (dir, set)
}

fn hex(s: &str) -> Color32 {
    parse_hex(s).unwrap()
}

#[test]
fn parse_hex_formats() {
    assert_eq!(parse_hex("#fff"), Some(Color32::WHITE));
    assert_eq!(parse_hex("#ff0000"), Some(Color32::from_rgb(255, 0, 0)));
    assert_eq!(
        parse_hex("#ff000080"),
        Some(Color32::from_rgba_unmultiplied(255, 0, 0, 128))
    );
    for bad in ["fff", "#ff", "#gggggg", "#12345", "#ffééff", ""] {
        assert_eq!(parse_hex(bad), None, "{bad}");
    }
}

#[test]
fn builtin_themes_are_complete_and_clean() {
    let set = ThemeSet::builtin();
    assert!(set.load_diagnostics().is_empty(), "{:?}", set.load_diagnostics());
    for (id, kind) in [
        ("harmonia-dark", ThemeKind::Dark),
        ("harmonia-light", ThemeKind::Light),
    ] {
        let (theme, diags) = set.resolve(id, kind);
        assert!(diags.is_empty(), "{id}: {diags:?}");
        assert_eq!(theme.kind, kind);
        assert!(
            theme.graph.lanes.len() >= 6,
            "{id}: palette delle lane troppo corta"
        );
    }
}

/// WCAG AA: 4.5:1 per il testo, 3:1 per testo secondario grande e per elementi grafici (badge, lane, ref).
#[test]
fn builtin_themes_have_sufficient_contrast() {
    let set = ThemeSet::builtin();
    let mut failures = Vec::new();
    for (id, kind) in [
        ("harmonia-dark", ThemeKind::Dark),
        ("harmonia-light", ThemeKind::Light),
    ] {
        let (t, _) = set.resolve(id, kind);
        let mut check = |what: &str, fg: Color32, bg: Color32, min: f32| {
            let ratio = contrast_ratio(fg, bg);
            if ratio < min {
                failures.push(format!("{id}: {what} {ratio:.2} < {min}"));
            }
        };
        for (bg_name, bg) in [("window_bg", t.ui.window_bg), ("panel_bg", t.ui.panel_bg)] {
            check(&format!("text/{bg_name}"), t.ui.text, bg, 4.5);
            check(&format!("text_muted/{bg_name}"), t.ui.text_muted, bg, 3.0);
            for (name, c) in [
                ("status.ok", t.status.ok),
                ("status.dirty", t.status.dirty),
                ("status.ahead", t.status.ahead),
                ("status.behind", t.status.behind),
                ("status.conflict", t.status.conflict),
                ("refs.head", t.refs.head),
                ("refs.local_branch", t.refs.local_branch),
                ("refs.remote_branch", t.refs.remote_branch),
                ("refs.tag", t.refs.tag),
            ] {
                check(&format!("{name}/{bg_name}"), c, bg, 3.0);
            }
        }
        check("text/surface_bg", t.ui.text, t.ui.surface_bg, 4.5);
        for (i, &lane) in t.graph.lanes.iter().enumerate() {
            check(&format!("graph.lanes[{i}]/window_bg"), lane, t.ui.window_bg, 3.0);
        }
    }
    assert!(
        failures.is_empty(),
        "contrasto insufficiente:\n{}",
        failures.join("\n")
    );
}

#[test]
fn child_palette_overrides_parent_tokens() {
    let (_dir, set) = user_set(&[(
        "midnight",
        r##"
        [meta]
        name = "Midnight"
        extends = "harmonia-dark"
        [palette]
        bg0 = "#000010"
        "##,
    )]);
    let (t, diags) = set.resolve("midnight", ThemeKind::Dark);
    assert!(diags.is_empty(), "{diags:?}");
    assert_eq!(t.name, "Midnight");
    assert_eq!(t.kind, ThemeKind::Dark, "kind ereditato dal padre");
    // `ui.window_bg = "$bg0"` è definito nel padre, ma risolto con la palette del figlio.
    assert_eq!(t.ui.window_bg, hex("#000010"));
    // Token non toccati: uguali al padre.
    let (base, _) = set.resolve("harmonia-dark", ThemeKind::Dark);
    assert_eq!(t.status, base.status);
}

#[test]
fn invalid_token_falls_back_to_inherited_value() {
    let (_dir, set) = user_set(&[(
        "broken",
        r##"
        [meta]
        kind = "light"
        [ui]
        border = "not-a-color"
        accent = "$missing"
        [graph]
        lanes = ["#zzzzzz", 42]
        [typography]
        size = 200
        density = "huge"
        "##,
    )]);
    let (t, diags) = set.resolve("broken", ThemeKind::Light);
    let (base, _) = set.resolve("harmonia-light", ThemeKind::Light);
    assert_eq!(t.ui.border, base.ui.border);
    assert_eq!(t.ui.accent, base.ui.accent);
    assert_eq!(
        t.graph.lanes, base.graph.lanes,
        "lista senza colori validi → lista ereditata"
    );
    assert_eq!(t.typography.size, base.typography.size);
    assert_eq!(t.typography.density, base.typography.density);
    let errors = diags.iter().filter(|d| d.level == Level::Error).count();
    // border, accent, lanes[0], lanes[1], size, density (la lista vuota eredita senza un errore in più)
    assert_eq!(errors, 6, "{diags:#?}");
}

#[test]
fn implicit_base_follows_kind() {
    let (_dir, set) = user_set(&[("paper", "[meta]\nkind = \"light\"\n[ui]\naccent = \"#123456\"\n")]);
    let (t, diags) = set.resolve("paper", ThemeKind::Dark);
    assert!(diags.is_empty(), "{diags:?}");
    assert_eq!(t.kind, ThemeKind::Light);
    assert_eq!(t.ui.accent, hex("#123456"));
    let (light, _) = set.resolve("harmonia-light", ThemeKind::Light);
    assert_eq!(
        t.ui.window_bg, light.ui.window_bg,
        "i token mancanti vengono dal tema base chiaro"
    );
}

#[test]
fn unknown_parent_and_cycles_do_not_break_resolution() {
    let (_dir, set) = user_set(&[
        ("orphan", "[meta]\nkind = \"dark\"\nextends = \"nope\"\n"),
        ("a", "[meta]\nkind = \"dark\"\nextends = \"b\"\n"),
        ("b", "[meta]\nextends = \"a\"\n"),
    ]);
    let (base, _) = set.resolve("harmonia-dark", ThemeKind::Dark);

    let (t, diags) = set.resolve("orphan", ThemeKind::Dark);
    assert_eq!(t.ui, base.ui);
    assert!(diags.iter().any(|d| d.message.contains("nope")), "{diags:?}");

    let (t, diags) = set.resolve("a", ThemeKind::Dark);
    assert_eq!(t.ui, base.ui);
    assert!(diags.iter().any(|d| d.message.contains("ciclo")), "{diags:?}");
}

#[test]
fn missing_theme_uses_base_of_requested_kind() {
    let set = ThemeSet::builtin();
    let (t, diags) = set.resolve("does-not-exist", ThemeKind::Light);
    assert_eq!(t.id, "harmonia-light");
    assert_eq!(diags.len(), 1);
}

#[test]
fn loading_problems_are_reported_not_fatal() {
    let (_dir, set) = user_set(&[
        ("harmonia-dark", "[meta]\nkind = \"dark\"\n"),
        ("syntax-error", "[meta\nname = "),
        (
            "typos",
            "[meta]\nkind = \"darkish\"\n[colours]\nx = 1\n[ui]\nbackground = \"#000\"\n",
        ),
    ]);
    assert!(
        set.get("syntax-error").is_none(),
        "TOML non valido → tema scartato"
    );
    assert!(set.get("typos").is_some(), "refusi → tema caricato con avvisi");
    assert_eq!(
        set.get("harmonia-dark").map(|s| &s.origin),
        Some(&harmonia_theme::Origin::Builtin)
    );

    let msgs: Vec<_> = set
        .load_diagnostics()
        .iter()
        .map(|d| (d.theme.as_str(), d.level))
        .collect();
    assert!(
        msgs.contains(&("harmonia-dark", Level::Error)),
        "id riservato: {msgs:?}"
    );
    assert!(msgs.contains(&("syntax-error", Level::Error)), "{msgs:?}");
    let typo_warnings = msgs.iter().filter(|m| **m == ("typos", Level::Warning)).count();
    assert_eq!(typo_warnings, 3, "kind, sezione e chiave sconosciute: {msgs:?}");
}
