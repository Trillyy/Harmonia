//! Gli intervalli colorati devono stare dentro la riga e cadere su confini di carattere UTF-8, qualunque sia il
//! contenuto: la UI li usa per tagliare il testo.

#![allow(clippy::unwrap_used)]

use harmonia_syntax::{MAX_LINES, highlight};

fn assert_spans_valid(text: &str, path: &str) {
    let h = highlight(text, path, "base16-ocean.dark").unwrap_or_else(|| panic!("{path} non riconosciuto"));
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    assert_eq!(h.lines.len(), lines.len());
    for (line, spans) in lines.iter().zip(&h.lines) {
        let content = line.trim_end_matches(['\n', '\r']);
        let mut prev_end = 0;
        for s in spans {
            assert!(
                s.range.start >= prev_end && s.range.start < s.range.end,
                "{path}: {spans:?}"
            );
            assert!(
                s.range.end <= content.len(),
                "{path}: span oltre la riga {content:?}"
            );
            assert!(content.is_char_boundary(s.range.start) && content.is_char_boundary(s.range.end));
            prev_end = s.range.end;
        }
    }
}

#[test]
fn spans_respect_lines_unicode_and_crlf() {
    let rust = "fn main() {\r\n    let città = \"è più bello 🎉\";\r\n    println!(\"{città}\");\r\n}\r\n";
    assert_spans_valid(rust, "src/main.rs");
    let ts = "const saluto: string = `ciao ${'mondo'} ✓`;\nexport default saluto;";
    assert_spans_valid(ts, "web/app.ts");
    assert_spans_valid("<div>{saluto}</div>\n", "web/App.tsx");
    assert_spans_valid("[package]\nname = \"città\"\n", "Cargo.toml");
}

#[test]
fn unknown_or_huge_files_are_not_highlighted() {
    assert!(highlight("testo qualunque\n", "NOTE.unknownext", "base16-ocean.dark").is_none());
    let huge = "x = 1\n".repeat(MAX_LINES + 1);
    assert!(highlight(&huge, "big.py", "base16-ocean.dark").is_none());
}

#[test]
fn unknown_syntax_theme_falls_back() {
    assert!(highlight("fn main() {}\n", "a.rs", "tema-inesistente").is_some());
}

/// Ogni tema integrato deve indicare un tema di sintassi esistente: un nome sbagliato ricadrebbe in silenzio sul
/// tema di riserva.
#[test]
fn builtin_themes_use_existing_syntax_themes() {
    let names = harmonia_syntax::theme_names();
    let set = harmonia_theme::ThemeSet::builtin();
    for id in harmonia_theme::builtin_ids() {
        let (theme, _) = set.resolve(id, harmonia_theme::ThemeKind::Dark);
        assert!(
            names.contains(&theme.diff.syntax_theme),
            "{id}: tema di sintassi «{}» inesistente",
            theme.diff.syntax_theme
        );
    }
}
