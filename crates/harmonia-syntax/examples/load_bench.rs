//! Tempo di caricamento di sintassi e temi (`cargo run --release -p harmonia-syntax --example load_bench`).
fn main() {
    let started = std::time::Instant::now();
    harmonia_syntax::preload();
    println!(
        "caricamento: {:?}, {} temi di sintassi",
        started.elapsed(),
        harmonia_syntax::theme_names().len()
    );
}
