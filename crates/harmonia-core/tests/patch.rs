//! Lettura dei diff di git e costruzione delle patch parziali (logica pura; l'applicazione reale con
//! `git apply` è verificata nei test d'integrazione di `harmonia-git`).

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;

use harmonia_core::diff::LineKind;
use harmonia_core::patch::{Direction, HunkSelection, Whole, new_file_patch, parse_git_diff};
use harmonia_core::repo::GitPath;

const DIFF: &str = "diff --git a/f.txt b/f.txt
index 1111111..2222222 100644
--- a/f.txt
+++ b/f.txt
@@ -1,4 +1,4 @@ fn intestazione()
 uno
-due
+DUE
+due e mezzo
 tre
-quattro
\\ No newline at end of file
@@ -10,2 +10,3 @@
 dieci\r
+undici\r
 dodici\r
";

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn parses_hunks_markers_and_crlf() {
    let p = parse_git_diff(DIFF.as_bytes()).unwrap();
    assert_eq!(p.header.len(), 4);
    assert_eq!(p.hunks.len(), 2);
    let h = &p.hunks[0];
    assert_eq!((h.old_start, h.old_len, h.new_start, h.new_len), (1, 4, 1, 4));
    assert_eq!(h.context, "fn intestazione()");
    let last = h.lines.last().unwrap();
    assert_eq!(
        (last.kind, last.content.as_slice(), last.no_newline),
        (LineKind::Removed, b"quattro".as_slice(), true)
    );
    assert_eq!(
        p.hunks[1].lines[1].content, b"undici\r",
        "il \\r resta: la patch deve coincidere byte per byte"
    );

    // Righe per la vista: numeri dei due lati, senza \r.
    let diff = p.to_file_diff(GitPath::new(b"f.txt".to_vec()));
    let harmonia_core::diff::DiffContent::Text {
        rows,
        additions,
        deletions,
        ..
    } = diff.content
    else {
        panic!()
    };
    assert_eq!((additions, deletions), (3, 2));
    assert_eq!(rows.len(), 2 + 6 + 3, "2 intestazioni, 6 + 3 righe");
    assert_eq!(p.row_positions().iter().filter(|x| x.is_none()).count(), 2);

    assert!(parse_git_diff(b"").unwrap().is_empty(), "nessuna differenza");
    let bin =
        parse_git_diff(b"diff --git a/x b/x\nindex 1..2 100644\nBinary files a/x and b/x differ\n").unwrap();
    assert!(bin.whole == Some(Whole::Binary) && bin.hunks.is_empty());
    assert!(parse_git_diff(b"@@ rotto @@\n").is_err());
}

#[test]
fn whole_selection_roundtrips_the_original_hunks() {
    let p = parse_git_diff(DIFF.as_bytes()).unwrap();
    let all = [(0, HunkSelection::All), (1, HunkSelection::All)];
    let out = text(&p.select(&all, Direction::Forward).unwrap());
    assert!(out.starts_with("diff --git a/f.txt b/f.txt\n"));
    assert!(out.contains("@@ -1,4 +1,4 @@ fn intestazione()\n uno\n-due\n+DUE\n+due e mezzo\n tre\n-quattro\n\\ No newline at end of file\n"));
    assert!(out.contains("@@ -10,2 +10,3 @@\n dieci\r\n+undici\r\n dodici\r\n"));
}

#[test]
fn forward_partial_keeps_old_side_and_reverse_keeps_new_side() {
    let p = parse_git_diff(DIFF.as_bytes()).unwrap();
    // Solo "+DUE" (indice 2): "-due" non scelta → contesto; "+due e mezzo" non scelta → scartata.
    let only = |i: usize| vec![(0, HunkSelection::Lines(BTreeSet::from([i])))];
    let fwd = text(&p.select(&only(2), Direction::Forward).unwrap());
    assert!(
        fwd.contains("@@ -1,4 +1,5 @@ fn intestazione()\n uno\n due\n+DUE\n tre\n quattro\n"),
        "{fwd}"
    );

    // Al contrario: "+due e mezzo" non scelta → contesto, "-due" non scelta → scartata.
    let rev = text(&p.select(&only(2), Direction::Reverse).unwrap());
    assert!(
        rev.contains("@@ -1,3 +1,4 @@ fn intestazione()\n uno\n+DUE\n due e mezzo\n tre\n"),
        "{rev}"
    );

    // Selezione di sole righe di contesto: niente da fare.
    assert!(p.select(&only(0), Direction::Forward).is_none());
}

#[test]
fn later_hunks_are_shifted_by_earlier_partial_hunks() {
    let p = parse_git_diff(DIFF.as_bytes()).unwrap();
    // Primo blocco senza "+due e mezzo" (una riga in meno sul lato nuovo), secondo intero.
    let sel = [
        (0, HunkSelection::Lines(BTreeSet::from([1, 2, 5]))),
        (1, HunkSelection::All),
    ];
    let out = text(&p.select(&sel, Direction::Forward).unwrap());
    assert!(out.contains("@@ -1,4 +1,3 @@"), "{out}");
    assert!(
        out.contains("@@ -10,2 +9,3 @@"),
        "il secondo blocco parte una riga prima sul lato nuovo:\n{out}"
    );
}

#[test]
fn partial_deletion_keeps_the_file() {
    let diff = "diff --git a/g.txt b/g.txt
deleted file mode 100644
index 3333333..0000000
--- a/g.txt
+++ /dev/null
@@ -1,3 +0,0 @@
-uno
-due
-tre
";
    let p = parse_git_diff(diff.as_bytes()).unwrap();
    let full = text(&p.select(&[(0, HunkSelection::All)], Direction::Forward).unwrap());
    assert!(
        full.contains("deleted file mode") && full.contains("+++ /dev/null"),
        "cancellazione completa"
    );
    let part = text(
        &p.select(
            &[(0, HunkSelection::Lines(BTreeSet::from([1])))],
            Direction::Forward,
        )
        .unwrap(),
    );
    assert!(
        !part.contains("deleted file mode") && part.contains("+++ b/g.txt"),
        "{part}"
    );
    assert!(part.contains("@@ -1,3 +1,2 @@\n uno\n-due\n tre\n"), "{part}");
}

#[test]
fn new_file_patch_from_content() {
    let path = GitPath::new(b"n.txt".to_vec());
    let p = new_file_patch(&path, b"a\nb\nc");
    assert_eq!(p.hunks[0].lines.len(), 3);
    assert!(p.hunks[0].lines[2].no_newline);
    let out = text(
        &p.select(
            &[(0, HunkSelection::Lines(BTreeSet::from([1])))],
            Direction::Forward,
        )
        .unwrap(),
    );
    assert!(
        out.contains("new file mode 100644\n--- /dev/null\n+++ b/n.txt\n@@ -0,0 +1 @@\n+b\n"),
        "{out}"
    );
    assert!(new_file_patch(&path, b"").hunks.is_empty());
}
