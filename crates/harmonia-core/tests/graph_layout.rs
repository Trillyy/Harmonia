//! Layout delle lane del grafo. Gli scenari sono resi in ASCII e confrontati con snapshot `insta`:
//! `*` commit, `M` merge, `|` lane che attraversa la riga; a destra le diagonali della riga e i colori.

#![allow(clippy::unwrap_used)] // anche negli helper dei test, non solo nelle funzioni #[test].

use std::collections::HashSet;
use std::fmt::Write as _;

use harmonia_core::Oid;
use harmonia_core::graph::{EdgeKind, GraphLayout, Parent};

fn oid(n: u32) -> Oid {
    let mut bytes = [0u8; 20];
    bytes[..4].copy_from_slice(&n.to_be_bytes());
    Oid::from_bytes(&bytes).unwrap()
}

/// Costruisce il layout da `(commit, [genitori])` nell'ordine dato, marcando come in `harmonia-git`
/// i genitori già mostrati.
fn layout(commits: &[(u32, &[u32])]) -> GraphLayout {
    let mut g = GraphLayout::default();
    let mut shown = HashSet::new();
    for &(id, parents) in commits {
        let parents: Vec<Parent> = parents
            .iter()
            .map(|&p| Parent {
                id: oid(p),
                already_shown: shown.contains(&p),
            })
            .collect();
        shown.insert(id);
        g.push(oid(id), &parents);
    }
    g
}

fn render(g: &GraphLayout, labels: &[(u32, &[u32])]) -> String {
    let vis = g.visible(0..g.len());
    let cols = usize::from(g.max_cols()).max(1);
    let mut out = String::new();
    for (row, node) in vis.nodes.iter().enumerate() {
        let r = u32::try_from(row).unwrap();
        let mut line = vec![' '; cols * 2];
        for s in &vis.spans {
            if s.start_row <= r && r <= s.end_row {
                line[usize::from(s.col) * 2] = '|';
            }
        }
        line[usize::from(node.col) * 2] = if node.merge { 'M' } else { '*' };
        let mut edges = String::new();
        for e in vis.edges.iter().filter(|e| e.row == r) {
            let kind = match e.kind {
                EdgeKind::MergeIn => "entra",
                EdgeKind::ForkOut => "esce",
                EdgeKind::Stub => "moncone",
            };
            write!(edges, " {kind} {}→{}", e.from, e.to).unwrap();
        }
        let (id, _) = labels[row];
        writeln!(
            out,
            "{} c{id} (colore {}){edges}",
            line.iter().collect::<String>(),
            node.color
        )
        .unwrap();
    }
    write!(
        out,
        "colonne max: {}, lane aperte: {}",
        g.max_cols(),
        g.active_lanes()
    )
    .unwrap();
    out
}

fn snapshot(commits: &[(u32, &[u32])]) -> String {
    render(&layout(commits), commits)
}

#[test]
fn linear_history() {
    insta::assert_snapshot!(snapshot(&[(3, &[2]), (2, &[1]), (1, &[])]));
}

#[test]
fn feature_branch_merged() {
    // 5 = merge di 4 (main) e 3 (feature); entrambi partono da 1.
    insta::assert_snapshot!(snapshot(&[
        (5, &[4, 3]),
        (4, &[1]),
        (3, &[2]),
        (2, &[1]),
        (1, &[])
    ]));
}

#[test]
fn two_tips_join_on_common_parent() {
    // Due punte con lo stesso genitore: la seconda si unisce subito alla lane della prima (come git).
    insta::assert_snapshot!(snapshot(&[(3, &[1]), (2, &[1]), (1, &[])]));
}

#[test]
fn merge_parent_already_expected_reuses_lane() {
    // 4 punta a 2; il merge 3 ha come secondo genitore 2, già atteso dalla lane di 4.
    insta::assert_snapshot!(snapshot(&[(4, &[2]), (3, &[1, 2]), (2, &[1]), (1, &[])]));
}

#[test]
fn octopus_merge() {
    insta::assert_snapshot!(snapshot(&[
        (5, &[4, 3, 2]),
        (4, &[1]),
        (3, &[1]),
        (2, &[1]),
        (1, &[])
    ]));
}

#[test]
fn parent_shown_before_child_gets_stub() {
    // Ordine per data con orologi sfasati: 1 compare prima del figlio 2.
    insta::assert_snapshot!(snapshot(&[(3, &[1]), (1, &[]), (2, &[1])]));
}

#[test]
fn visible_window_finds_long_spans_across_blocks() {
    // Una lane laterale che resta aperta per 1.500 righe deve comparire in una finestra a metà history.
    let mut commits: Vec<(u32, Vec<u32>)> = vec![(10_000, vec![1]), (2000, vec![1999, 1])];
    for i in (2..2000).rev() {
        commits.push((i, vec![i - 1]));
    }
    commits.push((1, vec![]));
    let borrowed: Vec<(u32, &[u32])> = commits.iter().map(|(c, p)| (*c, p.as_slice())).collect();
    let g = layout(&borrowed);
    assert_eq!(g.active_lanes(), 0);

    let vis = g.visible(1200..1210);
    assert_eq!(vis.nodes.len(), 10);
    let cols: HashSet<u16> = vis.spans.iter().map(|s| s.col).collect();
    assert_eq!(
        cols,
        HashSet::from([0, 1]),
        "lane principale + lane laterale lunga: {:?}",
        vis.spans
    );
    assert!(vis.spans.iter().all(|s| s.start_row <= 1209 && s.end_row >= 1200));

    // Finestra oltre la fine: niente panico, niente righe.
    assert!(g.visible(5000..5010).nodes.is_empty());
}
