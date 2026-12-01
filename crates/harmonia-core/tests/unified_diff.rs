//! Costruzione delle righe di un diff unificato (formato di `git diff`).

#![allow(clippy::unwrap_used)] // anche negli helper dei test, non solo nelle funzioni #[test].

use harmonia_core::diff::{DiffRow, Edit, LineKind, unified_rows};

fn lines(n: u32) -> Vec<String> {
    (1..=n).map(|i| format!("{i}\n")).collect()
}

fn render(rows: &[DiffRow]) -> String {
    rows.iter()
        .map(|r| match r {
            DiffRow::Hunk(h) => h.clone(),
            DiffRow::Line(l) => {
                let p = match l.kind {
                    LineKind::Context => ' ',
                    LineKind::Added => '+',
                    LineKind::Removed => '-',
                };
                format!("{p}{}", l.text)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn run(old: &[String], new: &[String], edits: &[Edit]) -> (String, u32, u32) {
    let old: Vec<&str> = old.iter().map(String::as_str).collect();
    let new: Vec<&str> = new.iter().map(String::as_str).collect();
    let (rows, add, del, truncated) = unified_rows(&old, &new, edits);
    assert!(!truncated);
    (render(&rows), add, del)
}

#[test]
fn single_change_has_three_lines_of_context() {
    let old = lines(10);
    let mut new = old.clone();
    new[4] = "cinque\n".into();
    let (text, add, del) = run(
        &old,
        &new,
        &[Edit {
            before: 4..5,
            after: 4..5,
        }],
    );
    assert_eq!((add, del), (1, 1));
    assert_eq!(text, "@@ -2,7 +2,7 @@\n 2\n 3\n 4\n-5\n+cinque\n 6\n 7\n 8");
}

#[test]
fn nearby_changes_share_a_hunk_distant_ones_do_not() {
    let old = lines(30);
    let mut new = old.clone();
    new[2] = "x\n".into(); // riga 3
    new[8] = "y\n".into(); // riga 9: 5 righe invariate in mezzo (≤ 6) → stesso blocco
    new[25] = "z\n".into(); // riga 26: lontana → blocco separato
    let edits = [
        Edit {
            before: 2..3,
            after: 2..3,
        },
        Edit {
            before: 8..9,
            after: 8..9,
        },
        Edit {
            before: 25..26,
            after: 25..26,
        },
    ];
    let (text, _, _) = run(&old, &new, &edits);
    let headers: Vec<&str> = text.lines().filter(|l| l.starts_with("@@")).collect();
    assert_eq!(headers, ["@@ -1,12 +1,12 @@", "@@ -23,7 +23,7 @@"]);
}

#[test]
fn whole_file_added_or_deleted_uses_zero_ranges() {
    let content = lines(2);
    let (added, add, del) = run(
        &[],
        &content,
        &[Edit {
            before: 0..0,
            after: 0..2,
        }],
    );
    assert_eq!((add, del), (2, 0));
    assert_eq!(added, "@@ -0,0 +1,2 @@\n+1\n+2");
    let (deleted, _, _) = run(
        &content,
        &[],
        &[Edit {
            before: 0..2,
            after: 0..0,
        }],
    );
    assert_eq!(deleted, "@@ -1,2 +0,0 @@\n-1\n-2");
}

#[test]
fn changes_at_file_edges_clip_context() {
    let old = lines(5);
    let mut new = old.clone();
    new.insert(0, "inizio\n".into());
    new.push("fine\n".into());
    let edits = [
        Edit {
            before: 0..0,
            after: 0..1,
        },
        Edit {
            before: 5..5,
            after: 6..7,
        },
    ];
    let (text, add, del) = run(&old, &new, &edits);
    assert_eq!((add, del), (2, 0));
    assert_eq!(text, "@@ -1,5 +1,7 @@\n+inizio\n 1\n 2\n 3\n 4\n 5\n+fine");
}

#[test]
fn line_numbers_follow_each_side() {
    let old = lines(4);
    let new: Vec<String> = ["1\n", "nuova\n", "2\n", "4\n"].map(String::from).to_vec();
    let edits = [
        Edit {
            before: 1..1,
            after: 1..2,
        },
        Edit {
            before: 2..3,
            after: 3..3,
        },
    ];
    let o: Vec<&str> = old.iter().map(String::as_str).collect();
    let n: Vec<&str> = new.iter().map(String::as_str).collect();
    let (rows, ..) = unified_rows(&o, &n, &edits);
    let numbers: Vec<(Option<u32>, Option<u32>)> = rows
        .iter()
        .filter_map(|r| match r {
            DiffRow::Line(l) => Some((l.old_no, l.new_no)),
            DiffRow::Hunk(_) => None,
        })
        .collect();
    assert_eq!(
        numbers,
        [
            (Some(1), Some(1)),
            (None, Some(2)),
            (Some(2), Some(3)),
            (Some(3), None),
            (Some(4), Some(4))
        ]
    );
}

#[test]
fn crlf_terminators_are_stripped() {
    let old: Vec<String> = ["a\r\n", "b\r\n"].map(String::from).to_vec();
    let new: Vec<String> = ["a\r\n", "B\r\n"].map(String::from).to_vec();
    let (text, ..) = run(
        &old,
        &new,
        &[Edit {
            before: 1..2,
            after: 1..2,
        }],
    );
    assert!(!text.contains('\r'), "{text:?}");
}
