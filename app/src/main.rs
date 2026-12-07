//! Binario `harmonia`.
//!
//! Uso: `harmonia [percorso-repo]`.
//!
//! Variabili d'ambiente utili in sviluppo:
//! - `RUST_LOG` — filtro dei log (default `info`).
//! - `HARMONIA_RENDERER=wgpu|glow` — backend grafico, se compilati entrambi.
//! - `HARMONIA_EXIT_AFTER_FIRST_FRAME=1` — chiude dopo il primo frame (misura del tempo di avvio).
//! - `HARMONIA_CONFIG_DIR` — config dir alternativa.
//! - `HARMONIA_START_VIEW=working-copy` — apre il repo indicato direttamente sulla working copy.
//! - `HARMONIA_START_VIEW=search:<testo>` / `timeline` — apre la ricerca o la timeline dell'ultimo workspace.
//! - `HARMONIA_START_VIEW=theme-editor[:contrast]` — apre l'editor dei temi.
//! - `HARMONIA_START_VIEW=shortcuts` — apre la finestra delle scorciatoie.
//! - `HARMONIA_START_VIEW=palette[:testo]` — apre la command palette, con una ricerca già scritta.
//! - `HARMONIA_START_VIEW=settings[:sezione]` — apre le Impostazioni (`general`, `appearance`, `git`, `diff`,
//!   `network`, `bulk`, `shortcuts`, `advanced`).
//! - `HARMONIA_START_VIEW=bulk-checkout:<branch>` — apre l'anteprima del checkout coordinato sull'ultimo workspace.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::time::Instant;

use anyhow::{Context as _, anyhow};
use harmonia_store::AppDirs;
use harmonia_ui::{HarmoniaApp, LaunchOptions, MIN_WINDOW_SIZE};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::{EnvFilter, fmt};

fn main() -> anyhow::Result<()> {
    let started = Instant::now();
    let dirs = AppDirs::discover()?;
    dirs.ensure()?;
    let _log_guard = init_logging(&dirs)?;
    tracing::info!(version = env!("CARGO_PKG_VERSION"), config = %dirs.config.display(), "avvio di Harmonia");

    let launch = LaunchOptions {
        started,
        exit_after_first_frame: std::env::var_os("HARMONIA_EXIT_AFTER_FIRST_FRAME").is_some(),
        repo: std::env::args_os().nth(1).map(Into::into),
    };
    let renderer = pick_renderer()?;
    tracing::info!(?renderer, "backend grafico");

    let options = eframe::NativeOptions {
        renderer,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Harmonia")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size(MIN_WINDOW_SIZE)
            .with_icon(window_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "Harmonia",
        options,
        Box::new(move |cc| Ok(Box::new(HarmoniaApp::new(cc, dirs, launch)))),
    )
    .map_err(|e| anyhow!("errore della finestra: {e}"))
}

/// Icona della finestra (barra del titolo, taskbar su Linux). Su Windows l'eseguibile ha anche
/// l'icona nelle risorse (`build.rs`). Decodificare il PNG da 64 px costa meno di 1 ms.
fn window_icon() -> std::sync::Arc<eframe::egui::IconData> {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../icons/64x64.png")).unwrap_or_else(|e| {
        tracing::warn!("icona della finestra non valida: {e}");
        eframe::egui::IconData::default()
    });
    std::sync::Arc::new(icon)
}

fn pick_renderer() -> anyhow::Result<eframe::Renderer> {
    match std::env::var("HARMONIA_RENDERER").ok().as_deref() {
        None | Some("") => Ok(eframe::Renderer::default()),
        #[cfg(feature = "wgpu")]
        Some("wgpu") => Ok(eframe::Renderer::Wgpu),
        #[cfg(feature = "glow")]
        Some("glow") => Ok(eframe::Renderer::Glow),
        Some(other) => Err(anyhow!(
            "HARMONIA_RENDERER=`{other}` non supportato da questa build"
        )),
    }
}

/// Log su stderr e su file giornalieri rotanti (ultimi 7) nella cartella dei log.
fn init_logging(dirs: &AppDirs) -> anyhow::Result<tracing_appender::non_blocking::WorkerGuard> {
    let file = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("harmonia")
        .filename_suffix("log")
        .max_log_files(7)
        .build(&dirs.logs)
        .context("creazione del file di log")?;
    let (file_writer, guard) = tracing_appender::non_blocking(file);
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,wgpu_core=warn,wgpu_hal=warn,naga=warn"));
    tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_writer(std::io::stderr))
        .with(fmt::layer().with_ansi(false).with_writer(file_writer))
        .init();
    Ok(guard)
}
