//! Aggiornamenti dell'app: controllo automatico all'avvio e manuale (menu Aiuto, palette, Impostazioni),
//! finestra con le novità, download con avanzamento e installazione.
//!
//! Rete e verifica della firma girano su thread a parte ([`Task`]). Il controllo automatico parte
//! [`AUTO_DELAY`] dopo l'avvio, per non contendere CPU e disco alla prima lettura dei repository, e al più una
//! volta ogni [`AUTO_INTERVAL`]. L'installazione la esegue l'app ([`Event::Install`]), dopo aver salvato lo stato.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use egui::RichText;
use harmonia_i18n::tr;
use harmonia_store::UpdateSettings;
use harmonia_theme::Theme;
use harmonia_update::{Available, Downloaded, InstallKind};

use crate::icons::Icon;
use crate::task::Task;
use crate::toast::{self, Toasts};

const AUTO_DELAY: Duration = Duration::from_secs(5);
const AUTO_INTERVAL: i64 = 24 * 60 * 60;

/// Byte scaricati e totali (0 = sconosciuto), scritti dal thread del download.
#[derive(Debug, Default)]
struct Progress {
    done: AtomicU64,
    total: AtomicU64,
}

impl Progress {
    /// Frazione scaricata, se il server ha indicato la dimensione.
    fn fraction(&self) -> Option<f32> {
        let total = self.total.load(Ordering::Relaxed);
        #[allow(clippy::cast_precision_loss)]
        (total > 0).then(|| (self.done.load(Ordering::Relaxed) as f32 / total as f32).min(1.0))
    }
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Idle,
    Checking {
        task: Task<Result<Option<Available>, String>>,
        /// Chiesto dall'utente: mostra anche «nessun aggiornamento» e gli errori.
        manual: bool,
    },
    UpToDate,
    CheckFailed(String),
    Available(Available),
    Downloading {
        available: Available,
        task: Task<Result<Downloaded, String>>,
        progress: Arc<Progress>,
    },
    DownloadFailed(Available, String),
    Ready(Option<Downloaded>),
    InstallFailed(String),
}

/// Cosa l'app deve fare.
#[derive(Debug)]
pub enum Event {
    /// Salvare lo stato e installare (su Windows il processo termina durante l'installazione).
    Install(Downloaded),
}

#[derive(Debug, Default)]
pub struct Updater {
    state: State,
    /// Finestra visibile.
    open: bool,
    /// Controllo automatico già valutato in questa sessione.
    auto_done: bool,
}

impl Updater {
    fn window_id() -> egui::Id {
        egui::Id::unique("update-window")
    }

    /// Apre la finestra; se è già aperta ma coperta da un'altra, la porta davanti.
    fn open_window(&mut self, ctx: &egui::Context) {
        self.open = true;
        ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, Self::window_id()));
    }

    /// Controllo automatico: una volta per sessione, dopo [`AUTO_DELAY`], se attivo e se l'ultimo è vecchio.
    /// Nelle build di sviluppo solo con un endpoint di prova (`HARMONIA_UPDATE_ENDPOINT`).
    pub fn auto_check(&mut self, ctx: &egui::Context, settings: &UpdateSettings, started: Instant) {
        if self.auto_done {
            return;
        }
        let allowed =
            cfg!(not(debug_assertions)) || std::env::var_os(harmonia_update::ENDPOINT_ENV).is_some();
        let due = settings
            .last_check
            .is_none_or(|last| crate::dashboard_view::now_unix() - last >= AUTO_INTERVAL);
        if !(allowed && settings.check_automatically && harmonia_update::is_configured() && due) {
            self.auto_done = true;
            return;
        }
        let elapsed = started.elapsed();
        if elapsed < AUTO_DELAY {
            ctx.request_repaint_after(AUTO_DELAY - elapsed);
            return;
        }
        self.auto_done = true;
        if matches!(self.state, State::Idle) {
            self.state = State::Checking {
                task: spawn_check(ctx),
                manual: false,
            };
        }
    }

    /// Controllo chiesto dall'utente: apre la finestra; non ricomincia se un download è in corso o pronto.
    pub fn check_now(&mut self, ctx: &egui::Context) {
        self.open_window(ctx);
        match &mut self.state {
            State::Downloading { .. } | State::Ready(Some(_)) => {}
            State::Checking { manual, .. } => *manual = true,
            _ => {
                self.state = State::Checking {
                    task: spawn_check(ctx),
                    manual: true,
                };
            }
        }
    }

    /// Ritira i risultati dei thread. Restituisce `true` se `settings` è cambiato (da salvare).
    pub fn poll(&mut self, settings: &mut UpdateSettings, toasts: &mut Toasts) -> bool {
        let mut changed = false;
        match &mut self.state {
            State::Checking { task, manual } => {
                let manual = *manual;
                if let Some(result) = task.take() {
                    self.state = match result {
                        Ok(found) => {
                            settings.last_check = Some(crate::dashboard_view::now_unix());
                            changed = true;
                            match found {
                                Some(a)
                                    if manual || settings.skipped_version.as_deref() != Some(&a.version) =>
                                {
                                    tracing::info!(version = %a.version, "aggiornamento disponibile");
                                    if !manual {
                                        toasts.push(
                                            toast::Kind::Success,
                                            tr().update_status_available(&a.version),
                                            tr().update_toast_detail(),
                                        );
                                    }
                                    State::Available(a)
                                }
                                Some(_) => State::Idle,
                                None if manual => State::UpToDate,
                                None => State::Idle,
                            }
                        }
                        Err(error) if manual => State::CheckFailed(error),
                        Err(error) => {
                            tracing::warn!(%error, "controllo automatico degli aggiornamenti fallito");
                            State::Idle
                        }
                    };
                }
            }
            State::Downloading { available, task, .. } => {
                if let Some(result) = task.take() {
                    self.state = match result {
                        Ok(downloaded) => {
                            self.open = true;
                            State::Ready(Some(downloaded))
                        }
                        Err(error) => {
                            tracing::error!(%error, "download dell'aggiornamento fallito");
                            self.open = true;
                            State::DownloadFailed(available.clone(), error)
                        }
                    };
                }
            }
            _ => {}
        }
        changed
    }

    /// Installazione rimandata dall'utente: l'aggiornamento scaricato resta pronto.
    pub fn postpone(&mut self, downloaded: Downloaded) {
        self.state = State::Ready(Some(downloaded));
    }

    /// Installazione fallita (l'app non si è chiusa).
    pub fn install_failed(&mut self, error: String) {
        tracing::error!(%error, "installazione dell'aggiornamento fallita");
        self.state = State::InstallFailed(error);
        self.open = true;
    }

    /// Voce nella barra di stato, se c'è qualcosa da segnalare: un clic apre la finestra.
    pub fn status_bar(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let text = match &self.state {
            State::Available(a) | State::DownloadFailed(a, _) => tr().update_status_available(&a.version),
            State::Downloading { progress, .. } => {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let percent = progress.fraction().map(|f| (f * 100.0).round() as u64);
                tr().update_status_downloading(percent)
            }
            State::Ready(Some(_)) => tr().update_status_ready().to_owned(),
            _ => return,
        };
        // La barra di stato dispone da destra: il separatore, aggiunto prima, resta tra questa voce e il tema.
        ui.separator();
        let style = ui.style().clone();
        let label = crate::icons::text(
            &style,
            Icon::Fetch,
            RichText::new(text).color(theme.ui.accent).small(),
        );
        if ui.add(egui::Button::new(label).frame(false)).clicked() {
            self.open_window(ui.ctx());
        }
    }

    /// Finestra degli aggiornamenti.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        theme: &Theme,
        settings: &mut UpdateSettings,
    ) -> (Option<Event>, bool) {
        if !self.open {
            return (None, false);
        }
        let mut event = None;
        let mut changed = false;
        let mut open = true;
        let mut close = false;
        let mut next: Option<State> = None;
        let muted = theme.ui.text_muted;
        let current = harmonia_update::current_version();
        egui::Window::new(tr().update_title())
            .id(Self::window_id())
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                ui.set_width(460.0);
                match &mut self.state {
                    State::Idle | State::Checking { .. } => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(tr().update_checking());
                        });
                    }
                    State::UpToDate => {
                        ui.label(tr().update_up_to_date(current));
                        ui.add_space(8.0);
                        if ui.button(tr().report_close()).clicked() {
                            close = true;
                        }
                    }
                    State::CheckFailed(error) => {
                        ui.label(RichText::new(tr().update_failed()).color(theme.ui.error));
                        let detail = if !harmonia_update::is_configured() {
                            tr().update_not_configured().to_owned()
                        } else {
                            error.clone()
                        };
                        ui.label(RichText::new(detail).small().color(muted));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button(tr().update_retry()).clicked() {
                                next = Some(State::Checking {
                                    task: spawn_check(ctx),
                                    manual: true,
                                });
                            }
                            if ui.button(tr().report_close()).clicked() {
                                close = true;
                            }
                        });
                    }
                    State::Available(a) => {
                        release_info(ui, a, current, muted);
                        ui.add_space(8.0);
                        let kind = harmonia_update::install_kind();
                        if kind == InstallKind::Manual {
                            ui.label(RichText::new(tr().update_manual_note()).small().color(muted));
                            ui.add_space(4.0);
                        }
                        ui.horizontal(|ui| {
                            match kind {
                                InstallKind::SelfUpdate => {
                                    if ui.button(tr().update_install()).clicked() {
                                        next = Some(start_download(ctx, a.clone()));
                                    }
                                }
                                InstallKind::Manual => {
                                    if ui.button(tr().update_open_page()).clicked() {
                                        ctx.open_url(egui::OpenUrl::new_tab(harmonia_update::RELEASES_PAGE));
                                    }
                                }
                            }
                            if ui.button(tr().update_skip()).clicked() {
                                settings.skipped_version = Some(a.version.clone());
                                changed = true;
                                next = Some(State::Idle);
                                close = true;
                            }
                            if ui.button(tr().update_later()).clicked() {
                                close = true;
                            }
                        });
                    }
                    State::Downloading {
                        available, progress, ..
                    } => {
                        ui.label(tr().update_available(&available.version, current));
                        ui.add_space(6.0);
                        ui.label(tr().update_downloading());
                        match progress.fraction() {
                            Some(f) => {
                                ui.add(egui::ProgressBar::new(f).show_percentage());
                            }
                            None => {
                                ui.spinner();
                            }
                        }
                    }
                    State::DownloadFailed(a, error) => {
                        ui.label(RichText::new(tr().update_download_failed()).color(theme.ui.error));
                        ui.label(RichText::new(error.as_str()).small().color(muted));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button(tr().update_retry()).clicked() {
                                next = Some(start_download(ctx, a.clone()));
                            }
                            if ui.button(tr().update_open_page()).clicked() {
                                ctx.open_url(egui::OpenUrl::new_tab(harmonia_update::RELEASES_PAGE));
                            }
                            if ui.button(tr().report_close()).clicked() {
                                close = true;
                            }
                        });
                    }
                    State::Ready(downloaded) => {
                        if let Some(d) = downloaded {
                            ui.label(tr().update_available(d.version(), current));
                        }
                        ui.label(tr().update_ready());
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(downloaded.is_some(), egui::Button::new(tr().update_restart()))
                                .clicked()
                            {
                                event = downloaded.take().map(Event::Install);
                            }
                            if ui.button(tr().update_later()).clicked() {
                                close = true;
                            }
                        });
                    }
                    State::InstallFailed(error) => {
                        ui.label(RichText::new(tr().update_install_failed()).color(theme.ui.error));
                        ui.label(RichText::new(error.as_str()).small().color(muted));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button(tr().update_open_page()).clicked() {
                                ctx.open_url(egui::OpenUrl::new_tab(harmonia_update::RELEASES_PAGE));
                            }
                            if ui.button(tr().report_close()).clicked() {
                                close = true;
                            }
                        });
                    }
                }
            });
        if let Some(state) = next {
            self.state = state;
        }
        if !open || close {
            self.open = false;
            // Esiti già letti: non restano nella barra di stato.
            if matches!(
                self.state,
                State::UpToDate | State::CheckFailed(_) | State::InstallFailed(_)
            ) {
                self.state = State::Idle;
            }
        }
        (event, changed)
    }
}

/// Versione, data e novità della release.
fn release_info(ui: &mut egui::Ui, a: &Available, current: &str, muted: egui::Color32) {
    ui.label(RichText::new(tr().update_available(&a.version, current)).strong());
    if let Some(date) = &a.date {
        ui.label(RichText::new(tr().update_published(date)).small().color(muted));
    }
    if let Some(notes) = &a.notes {
        ui.add_space(6.0);
        ui.label(RichText::new(tr().update_notes()).strong());
        egui::ScrollArea::vertical()
            .max_height(220.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.add(egui::Label::new(notes.as_str()).wrap());
            });
    }
}

fn spawn_check(ctx: &egui::Context) -> Task<Result<Option<Available>, String>> {
    Task::spawn("update-check", ctx, || {
        harmonia_update::check().map_err(|e| e.to_string())
    })
}

fn start_download(ctx: &egui::Context, available: Available) -> State {
    let progress = Arc::new(Progress::default());
    let (p, a, repaint) = (Arc::clone(&progress), available.clone(), ctx.clone());
    let task = Task::spawn("update-download", ctx, move || {
        a.download(|done, total| {
            p.done.store(done, Ordering::Relaxed);
            p.total.store(total.unwrap_or(0), Ordering::Relaxed);
            // Al più ~10 ridisegni al secondo per la barra di avanzamento.
            repaint.request_repaint_after(Duration::from_millis(100));
        })
        .map_err(|e| e.to_string())
    });
    State::Downloading {
        available,
        task,
        progress,
    }
}
