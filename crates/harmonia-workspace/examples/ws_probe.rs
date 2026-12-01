//! `ws_probe <cartella> <manifest> <workspaces.toml>`: scansione, manifest e salvataggio dei workspace.

use std::time::Instant;

use harmonia_core::repo::Cancel;
use harmonia_workspace::{RepoEntry, Workspace, WorkspaceList, manifest, scan};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder, manifest_path, out] = args.as_slice() else {
        return Err("uso: ws_probe <cartella> <manifest> <out>".into());
    };

    let started = Instant::now();
    let found = scan::find_repos(folder.as_ref(), scan::DEFAULT_DEPTH, &Cancel::default());
    println!(
        "scan: {} repo in {:?} (illeggibili: {})",
        found.repos.len(),
        started.elapsed(),
        found.unreadable.len()
    );
    assert!(
        found
            .repos
            .iter()
            .all(|p| !p.to_string_lossy().contains("node_modules")),
        "node_modules non saltato"
    );

    let m = manifest::load(manifest_path.as_ref())?;
    for r in &m.repos {
        println!(
            "manifest: {} -> {} (presente: {}) tag {:?}",
            r.entry.name(),
            r.entry.path.display(),
            r.present,
            r.entry.tags
        );
    }

    let mut ws = Workspace::new("piattaforma (scan)");
    let added = ws.add_repos(found.repos.into_iter().map(RepoEntry::new));
    let again = ws.add_repos(m.repos.iter().map(|r| r.entry.clone()));
    println!("workspace: {added} dalla scansione, {again} aggiunti dal manifest (gli altri già presenti)");
    let from_manifest = m.to_workspace();

    let list = WorkspaceList {
        workspaces: vec![ws.clone(), from_manifest],
    };
    list.save(out.as_ref())?;
    let reloaded = WorkspaceList::load_or_default(out.as_ref());
    assert_eq!(reloaded, list, "roundtrip");
    println!(
        "salvato e riletto: {} workspace; id del primo = {}",
        reloaded.workspaces.len(),
        ws.id.0
    );
    Ok(())
}
