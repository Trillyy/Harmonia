//! Lavoro in background con risultato da ritirare dal thread UI.

use std::sync::{Arc, Mutex};

/// Lavoro eseguito su un thread a parte; il risultato si ritira con [`Task::take`].
#[derive(Debug)]
pub struct Task<T> {
    slot: Arc<Mutex<Option<T>>>,
}

impl<T: Send + 'static> Task<T> {
    pub fn spawn(name: &str, ctx: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> Self {
        let slot = Arc::new(Mutex::new(None));
        let (out, ctx) = (Arc::clone(&slot), ctx.clone());
        let spawned = std::thread::Builder::new().name(name.into()).spawn(move || {
            let value = work();
            *out.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(value);
            ctx.request_repaint();
        });
        if let Err(error) = spawned {
            tracing::error!(%error, name, "avvio di un thread fallito");
        }
        Self { slot }
    }

    /// Ritira il risultato di `task` e lo mette a `None`; finché non è pronto non cambia niente.
    pub fn poll(task: &mut Option<Self>) -> Option<T> {
        let value = task.as_ref()?.take()?;
        *task = None;
        Some(value)
    }

    pub fn take(&self) -> Option<T> {
        self.slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }
}
