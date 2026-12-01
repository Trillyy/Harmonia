//! `highlight_bench <file>...`: tempo di caricamento delle definizioni e di highlighting per file.

fn main() {
    let started = std::time::Instant::now();
    harmonia_syntax::preload();
    println!("preload: {:?}", started.elapsed());
    for path in std::env::args().skip(1) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let started = std::time::Instant::now();
        let result = harmonia_syntax::highlight(&text, &path.replace('\\', "/"), "base16-ocean.dark");
        let elapsed = started.elapsed();
        let lines = text.lines().count();
        #[allow(clippy::cast_precision_loss)]
        let per_line = elapsed.as_secs_f64() * 1e6 / lines.max(1) as f64;
        match result {
            Some(h) => println!(
                "{path}: {lines} righe, {} KB in {elapsed:?} ({per_line:.1} µs/riga, {} span)",
                text.len() / 1024,
                h.lines.iter().map(Vec::len).sum::<usize>()
            ),
            None => println!("{path}: {lines} righe, non colorato ({elapsed:?})"),
        }
    }
}
