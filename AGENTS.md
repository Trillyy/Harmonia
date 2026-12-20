# Regole per chi modifica Harmonia

Valgono per persone e agenti.

## Prima di scrivere una funzione

1. **Cerca se c'è già.** Guarda le tabelle qui sotto, poi cerca nel codice (il nome, il testo `tr()`, la chiamata
   egui o gli argomenti di `git` che useresti).
2. **Se c'è, usala.** Se manca un dettaglio, aggiungi un parametro solo se serve davvero a chi la chiama e la firma
   resta leggibile; altrimenti componi i pezzi più piccoli (`modal` + `answer_row` invece di `ask`).
3. **Se non c'è, scrivila dove serve.** Quando lo stesso pezzo compare una seconda volta *con lo stesso significato*,
   spostalo in un punto comune e fai passare di lì **tutti** gli usi, nella stessa modifica.
4. **Non accorpare ciò che si somiglia soltanto.** Se due pezzi possono cambiare per motivi diversi, o se per unirli
   servono flag e casi speciali, restano separati.
5. **Correggi nel punto comune.** Un difetto di una funzione condivisa si corregge lì, dopo aver guardato chi la usa,
   non aggirandolo in una vista.

### Dove mettere una funzione condivisa

| Cosa fa | Dove |
|---|---|
| Serve a una sola vista | Nel file della vista, privata |
| Widget, finestra o campo usato in più viste | `harmonia-ui/src/widgets.rs` |
| Disposizione, larghezze, testi accorciati | `harmonia-ui/src/layout.rs` |
| Righe, colonne e intestazioni di una lista | `harmonia-ui/src/rows.rs` |
| Comando git su **un** repository | `harmonia-git`, dietro il trait `GitBackend` |
| Regola o operazione su **più** repository | `harmonia-workspace` (`rules.rs`, `ops.rs`, `coordinated.rs`) |
| Tipo di dominio senza I/O | `harmonia-core` |
| Testo mostrato all'utente | `harmonia-i18n` |
| Colore, spaziatura, stile | `harmonia-theme` |

I crate di dominio non dipendono da `harmonia-ui`. Visibilità minima: privata, poi `pub(crate)`, poi `pub`. Ogni
funzione condivisa ha un commento `///` in italiano che dice cosa fa, cosa restituisce e, se non è ovvio, quando usarla.

## Interfaccia (`crates/harmonia-ui/src`)

### Pulsanti, menu, testi

| Ti serve | Usa |
|---|---|
| Pulsante spento durante una scrittura nel repo | `widgets::busy_button`, `busy_small_button` |
| Voce di menu, anche spenta con il motivo | `widgets::menu_item`; il motivo «scrittura in corso» è `while_writing(busy)` |
| Voce della barra dei menu con scorciatoia | `item` in `menu_bar.rs` |
| Voci per lanciare i comandi configurati (repo o workspace) | `menu_bar::command_items` con `CommandScope` |
| Motivo di un comando spento: scrittura in corso o altro | `repo_view::why_disabled` |
| × che chiude una scheda o un riquadro | `widgets::close_button` |
| Frecce ▲▼ per riordinare le righe di una lista | `widgets::move_buttons` |
| Icona, o icona e testo | `icons::Icon::rich`, `icons::label` (pulsanti, menu), `icons::text` (etichette) |
| Nota, avviso, esito in piccolo | `widgets::small_label` |
| Più stili nella stessa etichetta | `widgets::append_text`; riga cliccabile: `widgets::row_label` |
| Testo accorciato con «…» | `layout::truncated_label`; con il `painter`: `layout::elided_text` |
| Scelta merge / rebase / fast-forward | `widgets::pull_mode_choice` |
| Contatori ahead/behind | `repo_view::divergence_labels` |
| «3 giorni fa» | `dashboard_view::ago_unix`, `now_unix` |

### Campi e finestre

| Ti serve | Usa |
|---|---|
| Campo a riga singola | `widgets::text_field` |
| Primo campo di una finestra (cursore all'apertura, Invio) | `widgets::first_field` |
| Altro `TextEdit` | `.text_menu()` (`TextMenuExt`): **ogni** campo ha il menu contestuale |
| Nome di branch, tag o remote | `names::check` con `NameKind` |
| Percorso con «Sfoglia…» | `browse::path_row`, `browse::button` |
| Data | `date_picker::date_picker` |
| Conferma | `widgets::ask`, poi `widgets::confirmed` sul dato in attesa |
| Finestra con campi | `widgets::modal` + `submit_row` + `closes` |
| Pulsanti in fondo a una finestra | `widgets::answer_row`, `submit_row` |
| Chiusura con modifiche non salvate | `widgets::confirm_discard` |
| Lista dentro una finestra | `layout::modal_list_height` |
| Comandi e variabili di un workspace o di un repo, variabili globali | `tools_window::ToolsWindow`, aperta con `HarmoniaApp::open_tools` |

Esc e un clic fuori chiudono una finestra solo se non si perde testo scritto dall'utente: se ne occupa `closes`.

### Liste, tabelle, pannelli

| Ti serve | Usa |
|---|---|
| Righe di una lista lunga | `ScrollArea::show_rows` + `rows::RowArea` |
| Intestazione e separatori delle colonne | `rows::HeaderArea`, `rows::column_separator` |
| Colonne che si adattano alla larghezza | `layout::fit_columns` |
| Colonne dei commit | `history_view::{Column, place, header, CommitCells}` |
| Frecce della tastiera | `list_nav`: `arrow` per la lista principale, `arrow_secondary` per le altre, `Step::target`, `scroll_to` |
| Altezza delle righe fatte di pulsanti | `layout::button_row_height` |
| Riga che va a capo | `layout::wrapped`, `wrapped_header`; titolo e pulsanti a destra: `header_row` |
| Pannello che ricorda la misura | `layout::{left, top, bottom}` + `remember_width` / `remember_height`; `layout::side_panel` |

### Diff e file

| Ti serve | Usa |
|---|---|
| Diff calcolato in background, con colori e attesa | `diff_pane::DiffPane` |
| Disegnare un diff già pronto | `detail_view::diff_view` |
| Riga di diff in una vista propria | `detail_view::{line_style, line_job, DiffLinePainter}` |
| Anteprima di un file che non è testo (immagine, PDF, font, audio), prima e dopo | `preview::FilePreview`, se `preview::Kind::of` riconosce il file |
| Percorso in testa a un diff, messaggio, file troppo grande | `detail_view::{path_title, pane_note, too_large_note}` |
| Menu contestuale di un file | `file_menu::items`, `file_menu::log_items` |
| Percorso da mostrare o copiare | `file_menu::on_disk` (separatori del sistema) |
| Aprire o mostrare un percorso | `open_in_file_manager` in `lib.rs`, `file_menu::reveal` |
| Aprire un terminale in un repo o workspace | `HarmoniaApp::open_terminal` con `TerminalTarget`; voce spenta: `terminal::blocked` |
| Colore del tipo di modifica | `file_menu::change_color` |

### Letture e scritture

- **Niente I/O sul thread dell'interfaccia.** Una lettura è un `Task::spawn(nome, ctx, …)`, ritirata con `Task::poll`.
  Non creare thread a mano.
- Attesa ed errore di una lettura si mostrano con `widgets::loaded`.
- **Le scritture di una vista passano da `WorkingCopyView::submit`** (o `submit_msg` per scegliere il messaggio
  d'esito): garantiscono una scrittura alla volta per repository, l'esito nella vista e gli errori raccolti.
  Per un checkout c'è `submit_checkout`, per la rete dentro una scrittura `with_net` (`repo_view.rs`).
- Un avviso per un comando non partito è `HarmoniaApp::warn`.
- Un comando personalizzato sul repo aperto (non git) parte con `HarmoniaApp::run_repo_command` (`command_panel.rs`),
  non con `submit`: non blocca le scritture e il suo output resta nel pannello anche cambiando repo.

## Git (`crates/harmonia-git/src`)

La CLI `git` si lancia solo da questo crate e solo con le funzioni di `cli.rs`, che impostano ambiente, log,
credenziali mascherate ed errori:

| Ti serve | Usa |
|---|---|
| Conta solo se riesce | `cli::run_ok` |
| Lo stdout come testo | `cli::run_text` |
| Byte, o dati sullo standard input | `cli::run_local` |
| Variabili d'ambiente in più | `cli::run_local_env` |
| Comando che può fallire per scelta | `cli::run_probe` |
| Rete, con avanzamento e annullamento | `cli::run` |
| Cartella da cui lanciarlo | `write::work_dir` (serve la working tree), `write::repo_dir` (anche bare) |
| Elenco di file come argomenti | `write::with_paths`: regge anche migliaia di percorsi |
| Un file come argomento | `write::literal`: niente caratteri jolly |
| Merge, rebase e simili, che possono fermarsi su conflitti | `integrate` in `advanced.rs` |
| Leggere commit da `git log` | `LOG_FORMAT` + `log_commit` in `advanced.rs` |
| Convertire un errore | `GitError::{status, refs, walk}` (letture), `GitError::command` (comandi) |

Status, history, ref e diff dei commit si leggono con `gix` (`gix_backend/`): avviare un processo costa. Per una lettura
la CLI va bene solo su richiesta dell'utente e dove è già usata così: patch della working copy, blame, history di un
file, ricerca nei messaggi.

## Più repository (`crates/harmonia-workspace/src`)

- **Se un'operazione si può fare su un repository lo decide `rules.rs`**, una volta sola: la usano sia l'anteprima sia
  l'esecuzione. Non ripetere il controllo nella finestra. Una regola nuova restituisce `Skip` con `skip(tr().…())`.
- Le operazioni girano con `Bulk::start` e restituiscono `Outcome`. Dentro un'operazione: `ops::with_repo` per aprire il
  repository, `ops::outcome` per tradurre il risultato di git.
- Il tempo massimo della rete è `ops::network_timeout()`, mai una costante.
- Un comando della shell (non git) si lancia con `command::run` e `command::Spec`; l'output si legge mentre gira con
  `command::Output`, l'annullamento termina anche i processi figli. Le variabili si risolvono con
  `tools::resolve_env`, nell'ordine globali, workspace, repo (nella UI: `HarmoniaApp::command_env`, senza repo per il workspace), i comandi di un repo con `tools::commands_for`.
- Un terminale esterno si apre con `terminal::open` (nella UI: `HarmoniaApp::open_terminal`), non con `command::run`. La
  cartella di un workspace è `Workspace::terminal_dir`: quella scelta dall'utente o quella comune ai repo.
- Due percorsi si confrontano con `model::same_path` (maiuscole e minuscole su Windows e macOS), non con `==`.

## Tipi comuni, file, testi

| Ti serve | Usa |
|---|---|
| Lock di `Mutex` e `RwLock` | `harmonia_core::sync::{lock, read, write}`, mai `.lock().unwrap()` |
| Colori e stili ANSI nell'output di un comando | `harmonia_core::ansi` (`Parser`, `strip`); colori: `theme.terminal.ansi(i)` |
| Percorso di un file nel repository | `GitPath` (`display`, `file_name`, `in_dir`), non `String` |
| Nome di un repository | `RepoHandle::display_name` |
| Leggere e salvare file TOML | `load_toml`, `save_toml`, `write_atomic` in `harmonia-store` |
| Testo dell'interfaccia | `tr().nome()`; italiano e inglese insieme, nei moduli di `harmonia-i18n/src` |
| Testo con parametri | Metodo di `Tr` con `choose!` |
| «1 file», «3 file» | `tr().n_files(n)` e gli altri `counts!` in `ui/common.rs` |

Prima di aggiungere un testo cerca se esiste già (`cancel`, `back`, `confirm`, …).

## Vincoli sempre validi

- **Colori e stile solo dai token del tema** (`theme.ui.…`): `Color32::from_rgb` e simili non compilano con clippy fuori
  da `harmonia-theme`. Un colore che manca è un token nuovo.
- **Prestazioni prima di tutto.** Se una modifica può rallentare avvio, frame, refresh o operazioni di massa, segnalalo e
  discutine **prima** di scriverla ([budget](#budget-di-prestazioni)). Nelle liste si disegnano solo le righe visibili.
- **Niente `unwrap()`, `expect()`, `todo!` o `unsafe`** fuori dai test.
- **Test:** non a ogni modifica, ma con un controllo periodico di tutta l'app
  ([docs/test-audit.md](docs/test-audit.md)). Quelli esistenti devono passare.
- Commenti e documentazione in italiano. I commenti dicono il perché, non ripetono il codice.

### Budget di prestazioni

Macchina di sviluppo media, cache calda:

| Scenario | Budget |
|---|---|
| Avvio a finestra utilizzabile | < 500 ms |
| Frame dell'interfaccia (scroll del grafo, dashboard) | < 8 ms, mai I/O sul thread dell'interfaccia |
| History di un repo da 100.000 commit o più | prima pagina < 150 ms, il resto in streaming |
| Status di un repo medio (circa 10.000 file) | < 100 ms |
| Dashboard di 50 repo | < 1 s con lo stato completo, prime righe subito |
| Diff di un file | < 50 ms per le prime 1000 righe |
| Memoria a riposo con un workspace da 20 repo | < 200 MB |

Se tocchi un percorso critico, misura prima e dopo, in release, con gli example `history_bench` e `repo_bench`
(`harmonia-git`), `dashboard_bench` e `search_bench` (`harmonia-workspace`), `highlight_bench` (`harmonia-syntax`), o con
le variabili `HARMONIA_EXIT_AFTER_FIRST_FRAME` e `HARMONIA_BENCH_SCROLL` dell'app.

## Prima di consegnare

```sh
cargo fmt --all
cargo clippy --workspace --all-targets --all-features
cargo test --workspace --all-features
```

In CI gli avvisi sono errori. Se aggiungi, rinomini o togli una funzione condivisa, aggiorna questo file nella stessa
modifica.
