//! Risoluzione dei temi: ereditarietà, palette, fallback e diagnostica; validità dei temi integrati.

#![allow(clippy::unwrap_used)] // anche negli helper dei test, non solo nelle funzioni #[test].
#![allow(clippy::disallowed_methods)] // i test confrontano con colori letterali.

use egui::Color32;
use harmonia_theme::{Level, ThemeKind, ThemeSet, builtin_ids, parse_hex};

/// Crea una cartella temi temporanea con i file indicati (`id`, contenuto).
fn user_set(files: &[(&str, &str)]) -> (tempfile::TempDir, ThemeSet) {
    let dir = tempfile::tempdir().unwrap();
    for (id, text) in files {
        std::fs::write(dir.path().join(format!("{id}.toml")), text).unwrap();
    }
    let set = ThemeSet::with_user_dir(dir.path());
    (dir, set)
}

/// Tutti i temi integrati con il tipo atteso (dal nome).
fn builtin() -> Vec<(&'static str, ThemeKind)> {
    let all: Vec<_> = builtin_ids()
        .map(|id| {
            (
                id,
                if id.contains("light") {
                    ThemeKind::Light
                } else {
                    ThemeKind::Dark
                },
            )
        })
        .collect();
    assert!(all.len() >= 10, "temi integrati: {all:?}");
    all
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
    for (id, kind) in builtin() {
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
    for (id, kind) in builtin() {
        let (t, _) = set.resolve(id, kind);
        for c in harmonia_theme::edit::contrast_report(&t) {
            if !c.passes() {
                failures.push(format!("{id}: {} {:.2} < {}", c.what, c.ratio, c.min));
            }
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

#[test]
fn draft_duplicate_edit_save_and_import() {
    use harmonia_theme::edit::{ThemeDraft, token_color};

    let dir = tempfile::tempdir().unwrap();
    let set = ThemeSet::with_user_dir(dir.path());
    let (nord, _) = set.resolve("nord", ThemeKind::Dark);

    // Duplicato: identico all'originale, id ricavato dal nome e mai in conflitto.
    let mut draft = ThemeDraft::duplicate(&set, "nord", "Nord (mio)");
    assert_eq!(draft.id, "nord-mio");
    let preview = |d: &ThemeDraft| {
        let (source, diags) = d.source(dir.path()).unwrap();
        assert!(diags.is_empty(), "{diags:?}");
        set.with_source(source).resolve(&d.id, ThemeKind::Light).0
    };
    let t = preview(&draft);
    assert_eq!(
        (t.kind, &t.ui, &t.graph),
        (ThemeKind::Dark, &nord.ui, &nord.graph)
    );

    // Un colore di palette cambia tutti i token che lo usano, anche quelli ereditati.
    draft.set("palette", "accent", "#ff0000");
    draft.set("status", "ok", "#00ff00");
    let t = preview(&draft);
    assert_eq!(t.ui.accent, hex("#ff0000"));
    assert_eq!(t.refs.head, hex("#ff0000"), "refs.head = $accent ereditato");
    assert_eq!(token_color(&t, "status", "ok"), Some(hex("#00ff00")));
    assert_eq!(draft.raw("status", "ok").as_deref(), Some("#00ff00"));
    let lanes = vec!["$red".to_owned(), "#123456".to_owned()];
    draft.set_list("graph", "lanes", &lanes);
    assert_eq!(preview(&draft).graph.lanes[1], hex("#123456"));

    // Azzerare torna al valore ereditato; la sezione vuota sparisce dal file.
    draft.unset("status", "ok");
    assert_eq!(preview(&draft).status.ok, nord.status.ok);
    assert!(!draft.to_toml().contains("[status]"), "{}", draft.to_toml());

    // Salvataggio e ricarica dalla cartella dei temi: stesso risultato dell'anteprima.
    let expected = preview(&draft);
    draft.save(dir.path()).unwrap();
    let reloaded = ThemeSet::with_user_dir(dir.path());
    assert!(
        reloaded.load_diagnostics().is_empty(),
        "{:?}",
        reloaded.load_diagnostics()
    );
    let (t, diags) = reloaded.resolve("nord-mio", ThemeKind::Light);
    assert!(diags.is_empty(), "{diags:?}");
    assert_eq!(t, expected);
    let raw = reloaded.raw("nord-mio", "ui", "accent").unwrap();
    assert_eq!(
        (raw.text.as_str(), raw.defined_in.as_str()),
        ("$accent", "harmonia-dark")
    );
    let accent = reloaded
        .palette("nord-mio")
        .into_iter()
        .find(|p| p.name == "accent")
        .unwrap();
    assert_eq!(
        (accent.raw.defined_in.as_str(), accent.color),
        ("nord-mio", Some(hex("#ff0000")))
    );

    // Importazione: id nuovo se il nome è già usato; TOML non valido o senza nome rifiutato.
    let imported = ThemeDraft::import(&reloaded, &draft.to_toml()).unwrap();
    assert_eq!(imported.id, "nord-mio-2");
    assert!(
        ThemeDraft::import(
            &reloaded,
            "[meta
name = 1"
        )
        .is_err()
    );
    assert!(
        ThemeDraft::import(
            &reloaded,
            "[ui]
text = \"#fff\""
        )
        .is_err()
    );
}

/// L'esempio di `docs/guida/personalizzazione.md` («Scrivere un tema a mano»): catena utente → nord →
/// harmonia-dark, palette del figlio che arriva ai token definiti due livelli sopra.
#[test]
fn user_guide_example_inherits_through_two_levels() {
    let (_dir, set) = user_set(&[(
        "il-mio-nord",
        r##"
        [meta]
        name    = "Il mio Nord"
        kind    = "dark"
        extends = "nord"

        [palette]
        accent = "#ff9e64"

        [ui]
        selection_bg = "#ff9e6440"

        [graph]
        lanes = ["$blue", "$purple", "$green", "$accent"]
        "##,
    )]);
    let (t, diags) = set.resolve("il-mio-nord", ThemeKind::Dark);
    assert!(diags.is_empty(), "{diags:?}");
    let (nord, _) = set.resolve("nord", ThemeKind::Dark);
    let accent = hex("#ff9e64");
    // `ui.accent = "$accent"` sta in harmonia-dark: va risolto con la palette del figlio.
    assert_eq!(t.ui.accent, accent);
    assert_eq!(t.ui.selection_bg, parse_hex("#ff9e6440").unwrap());
    assert_eq!(t.graph.lanes.len(), 4);
    assert_eq!(
        t.graph.lanes[0], nord.graph.lanes[0],
        "$blue della palette di nord"
    );
    assert_eq!(t.graph.lanes[3], accent);
    // Il resto viene da nord (che a sua volta cambia la palette di harmonia-dark).
    assert_eq!(t.diff.syntax_theme, "Nord");
    assert_eq!(t.ui.window_bg, nord.ui.window_bg);
    assert_eq!(t.status, nord.status);
}
