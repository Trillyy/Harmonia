//! `topo_probe <repo>`: dove va il tempo prima del primo commit in topo-order (gix).

use std::time::Instant;

use gix::revision::walk::Sorting;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("uso: topo_probe <repo>")?;
    let only = std::env::args().nth(2).unwrap_or_default(); // "" = tutti i ref, "head", "branches"
    for sorting in [Sorting::TopoOrder, Sorting::BreadthFirst] {
        let t = Instant::now();
        let repo = gix::open(&path)?;
        let open = t.elapsed();
        let tips: Vec<gix::ObjectId> = repo
            .references()?
            .all()?
            .filter_map(Result::ok)
            .filter(|r| match only.as_str() {
                "head" => {
                    r.name().as_bstr() == "refs/heads/master" || r.name().as_bstr() == "refs/heads/main"
                }
                "branches" => {
                    r.name().as_bstr().starts_with(b"refs/heads/")
                        || r.name().as_bstr().starts_with(b"refs/remotes/")
                }
                _ => true,
            })
            .filter_map(|mut r| r.peel_to_id().ok().map(gix::Id::detach))
            .collect();
        let refs = t.elapsed();
        let tips_n = tips.len();
        let mut walk = repo.rev_walk(tips).sorting(sorting).all()?;
        let prepared = t.elapsed();
        let first = walk.next();
        let first_at = t.elapsed();
        let mut n = 1;
        for _ in walk.by_ref().take(199) {
            n += 1;
        }
        println!(
            "{sorting:?} [{} tip]: open {open:?}, ref {:?}, preparazione {:?}, primo commit {:?}, {n} commit {:?} (ok={})",
            tips_n,
            refs - open,
            prepared - refs,
            first_at - prepared,
            t.elapsed() - first_at,
            first.is_some_and(|f| f.is_ok())
        );
    }
    Ok(())
}
