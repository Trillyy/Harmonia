# Harmonia — Piano di progetto

> Client Git desktop in Rust, ispirato a SourceTree, pensato fin dall'inizio per gestire **più repository insieme**
> (es. un sistema a microservizi con un repo per servizio).

---

## 1. Visione e obiettivi

**Problema.** I client Git classici (SourceTree, GitKraken, Fork) ragionano "un repo alla volta". Chi lavora su
N microservizi deve aprire N tab, fare N fetch, creare N branch con lo stesso nome, controllare N stati a mano.

**Harmonia** offre:

1. Tutto ciò che ci si aspetta da un client Git grafico per **un singolo repo** (history graph, staging, diff, commit,
   branch, merge/rebase, stash, remote).
2. Un livello **Workspace**: un gruppo nominato di repository (es. `ecommerce-platform` = `api-gateway`, `orders`,
   `payments`, `catalog`, …) su cui fare **operazioni di massa** e avere una **dashboard di stato unificata**.

### Non-obiettivi (per la v1)

- Hosting/gestione Pull Request lato GitHub/GitLab (valutare in v2 come integrazione).
- Editor di codice integrato (solo diff/blame in sola lettura, più staging di hunk/righe).
- Supporto a VCS diversi da Git.

---

## 2. Funzionalità

### 2.1 Singolo repository (parità con SourceTree, priorità MVP)

| Area | Funzionalità |
|---|---|
| History | Grafo dei commit (lane colorate), virtualizzato per repo con 100k+ commit; filtro per branch/autore/testo/path |
| Dettaglio commit | Metadati, file modificati, diff, copia SHA |
| Working copy | Lista file modificati/staged/untracked, stage/unstage file, **hunk e singole righe**, discard |
| Commit | Messaggio (subject/body), amend, sign-off, GPG/SSH signing (delegato a git) |
| Branch | Crea, checkout, rinomina, elimina, tracking upstream, ahead/behind |
| Remote | Fetch, pull (merge/rebase), push (con/ senza force-with-lease), gestione remote |
| Merge/Rebase | Merge, rebase, cherry-pick, revert, abort/continue; risoluzione conflitti (ours/theirs + tool esterno) |
| Stash | Crea (anche parziale), applica, pop, drop, visualizza |
| Tag | Crea (lightweight/annotated), elimina, push |
| Altro | Blame, file history, submodule (sola visualizzazione in v1), `.gitignore` da UI |

### 2.2 Multi-repository (il differenziatore)

| Funzionalità | Descrizione |
|---|---|
| **Workspace** | Gruppo nominato di repo; un repo può stare in più workspace. Import da cartella (scan ricorsivo di `.git`), da lista di URL (clone in batch) o da file manifest |
| **Dashboard** | Tabella con una riga per repo: branch corrente, ahead/behind, dirty/clean, conflitti, ultimo fetch, ultimo commit. Ordinabile e filtrabile ("solo dirty", "solo behind") |
| **Fetch/Pull All** | Su tutti i repo del workspace in parallelo, con concorrenza limitata e report esiti |
| **Branch coordinati** | Crea / checkout / elimina lo stesso branch (es. `feature/JIRA-123`) su una selezione di repo |
| **Commit coordinato** | Stesso messaggio di commit su più repo (ognuno con il proprio staging) |
| **Push coordinato** | Push del branch corrente su tutti i repo selezionati |
| **Tag/Release coordinati** | Tag con lo stesso nome su più repo |
| **Ricerca cross-repo** | Cerca commit per messaggio/autore/SHA/ID ticket in tutti i repo del workspace |
| **Timeline unificata** | Vista cronologica dei commit di tutti i repo del workspace (utile per capire "cosa è cambiato ieri") |
| **Profili per workspace** | Identità git (nome/email), comandi custom |
| **Comandi custom** | Script utente eseguibili su ogni repo (es. `cargo build`, `mvn test`) con output aggregato. Comandi con nome e variabili d'ambiente (`JAVA_HOME`, `PATH = ${JAVA_HOME}/bin:${PATH}`) per workspace e per repo: il repo eredita dal workspace e sovrascrive. Su un repo l'output è in un pannello in tempo reale; sul workspace passano dal report di massa |
| **Manifest** | File `harmonia.toml` versionabile che descrive il workspace (repo, URL, branch di default), così un team può condividerlo |

Ogni operazione di massa produce un **report per repo** (✅ ok, ⚠️ skip con motivo, ❌ errore con dettaglio) e non si
blocca al primo fallimento. Le operazioni distruttive mostrano un'anteprima e chiedono conferma.

### 2.3 Personalizzazione e temi (requisito di primo livello)

La personalizzazione non è una rifinitura finale: il sistema di temi entra nell'architettura da M0 e **nessun colore,
font o spaziatura è scritto a mano nei widget**. Ogni widget legge i valori da token semantici del tema attivo.

| Funzionalità | Descrizione |
|---|---|
| **Temi integrati** | Almeno: Harmonia Light, Harmonia Dark, High Contrast, Solarized Light/Dark, Nord, Dracula, Gruvbox |
| **Temi utente** | File `.toml` nella cartella `themes/` della config dir; caricati all'avvio e **ricaricati a caldo** quando cambiano |
| **Ereditarietà** | Un tema può dichiarare `extends = "harmonia-dark"` e ridefinire solo alcuni token |
| **Editor di temi in-app** | Color picker per ogni token, anteprima live su una schermata campione (grafo, diff, dashboard), "Duplica e modifica", esporta/importa `.toml` |
| **Segui il sistema** | Cambio automatico chiaro/scuro in base all'OS, con un tema scelto per ciascuna modalità |
| **Tema per workspace** | Opzionale: un accento o tema diverso per workspace (riconoscere a colpo d'occhio "sto lavorando su infra") |
| **Tipografia** | Font UI e font monospace (diff, SHA) separati, dimensione, interlinea, legature on/off; caricamento di font utente |
| **Densità** | Compatta / normale / comoda (altezza righe, padding) |
| **Colori del dominio** | Palette delle lane del grafo, colori diff (aggiunte/rimozioni/intra-riga), badge di stato, colori dei ref (branch locali, remoti, tag, HEAD), tema di syntax highlighting (`syntect`) abbinato |
| **Layout** | Pannelli ridimensionabili, mostrabili o nascosti e riordinabili, salvati per workspace; colonne della dashboard configurabili |
| **Scorciatoie** | Tutte rimappabili (file `keybindings.toml` + UI), preset "SourceTree" e "VS Code" |
| **Icone** | Set di icone sostituibile (SVG), colorate dal tema |

Formato tema (bozza):

```toml
[meta]
name    = "Midnight Ocean"
author  = "…"
extends = "harmonia-dark"     # opzionale
kind    = "dark"              # dark | light

[palette]                     # colori base riutilizzabili nei token
bg0 = "#0b1220"
bg1 = "#111a2e"
fg0 = "#d8e1f0"
accent = "#4fb3ff"

[ui]                          # token semantici: si possono riferire alla palette con "$nome"
window_bg      = "$bg0"
panel_bg       = "$bg1"
text           = "$fg0"
text_muted     = "#7a879e"
accent         = "$accent"
selection_bg   = "#4fb3ff33"
border         = "#1f2a44"

[status]
dirty    = "#e5c07b"
ahead    = "#61afef"
behind   = "#c678dd"
conflict = "#e06c75"
ok       = "#98c379"

[diff]
added_bg     = "#98c37922"
removed_bg   = "#e06c7522"
added_word   = "#98c37955"
removed_word = "#e06c7555"
syntax_theme = "base16-ocean.dark"

[graph]
lanes = ["#61afef", "#c678dd", "#98c379", "#e5c07b", "#e06c75", "#56b6c2"]
head  = "$accent"

[typography]
ui_font    = "Inter"
mono_font  = "JetBrains Mono"
size       = 13.0
density    = "normal"         # compact | normal | comfortable

[shape]                       # raggi degli angoli, 0-16
control_radius = 6.0
radius         = 4.0
window_radius  = 6.0
```

Validazione: i temi utente non validi o incompleti non bloccano l'app. I token mancanti ricadono sul tema padre o su
quello di default, e gli errori compaiono nell'editor di temi. Un controllo di contrasto (WCAG AA) segnala le
combinazioni testo/sfondo poco leggibili.

---

## 3. Scelte tecnologiche

| Ambito | Scelta | Motivazione |
|---|---|---|
| Linguaggio | Rust stable (edition 2024) | Requisito; performance e sicurezza |
| i18n | Crate `harmonia-i18n` (tabelle Rust) + `sys-locale` | Deciso in M6 al posto di `fluent`: nessun costo per frame, traduzioni mancanti scoperte in compilazione |
| GUI | **`egui` / `eframe`** (backend `glow`, misurato in M0) | Puro Rust, cross-platform, ottimo per liste virtualizzate e disegno custom (grafo commit) tramite `Painter`, iterazione molto rapida. La UI resta un sottile strato sopra i crate di dominio, quindi sostituibile (es. Iced) senza toccare la logica |
| Git — lettura | **`gix` (gitoxide)** | Veloce, puro Rust, ottimo per revwalk, status, diff, lettura oggetti su repo grandi |
| Git — scrittura locale | **CLI `git`** (deciso in M3; `git2` non usato) | Hook, firme e filtri identici al terminale; nessuna dipendenza C. `gix` resta per tutte le letture |
| Git — rete e hook | **CLI `git`** invocata come processo | Rispetta al 100% la configurazione utente: SSH agent, credential manager, hook, signing, proxy. Evita di reimplementare l'autenticazione |
| Async / job | Pool di thread nativi (`harmonia-workspace::jobs`) | Esecuzione parallela su N repo senza bloccare il rendering. **Deciso in M2** al posto di `tokio`: il `GitBackend` è sincrono e la rete passa da processi `git`, quindi un runtime async non porterebbe vantaggi |
| File watching | `notify` (+ debounce) | Aggiornamento automatico di status/dashboard |
| Config & persistenza | `serde` + `toml`, `directories` | Config utente e lista workspace in `%APPDATA%\Harmonia` / `~/.config/harmonia` |
| Cache | `redb` (o SQLite via `rusqlite`) | Cache del grafo/indice di ricerca cross-repo |
| Errori | `thiserror` (librerie), `anyhow` (app) | Standard |
| Logging | `tracing` + `tracing-subscriber` (file rotanti) | Diagnostica |
| Syntax highlight diff | `syntect` (regex oniguruma) + `two-face` | Diff colorati per linguaggio, tema abbinato al tema UI; sintassi di `bat` per coprire TS/TOML/Dockerfile |
| Temi | Crate dedicato `harmonia-theme`: token → `egui::Visuals`/`Style` + token di dominio; hot-reload via `notify` | Personalizzazione profonda senza toccare i widget |
| Icone | SVG via `egui_extras` (`resvg`), tinta dal tema | Set di icone sostituibile |
| Test | `tempfile`, `insta` (snapshot), `rstest` | Repo fixture generati al volo |

> **Regola:** l'astrazione `GitBackend` nasconde quale implementazione (gix / git2 / CLI) serve ciascuna operazione.
> Si parte con quella più affidabile e si migra a `gix` man mano che copre più casi.

---

## 4. Architettura

### 4.1 Struttura della cargo workspace

```
harmonia/
├── Cargo.toml                 # [workspace]
├── PLAN.md
├── crates/
│   ├── harmonia-core/         # Tipi di dominio puri: RepoId, Commit, Branch, FileStatus, Diff, errori. Nessuna I/O
│   ├── harmonia-git/          # Trait GitBackend + impl (gix, git2, cli). Operazioni su UN repo
│   ├── harmonia-workspace/    # Workspace, manifest, orchestrazione multi-repo, job runner, report
│   ├── harmonia-watch/        # File watcher e invalidazione cache
│   ├── harmonia-store/        # Persistenza config, workspace, cache
│   ├── harmonia-theme/        # Modello tema, parsing/validazione TOML, ereditarietà, temi integrati, mappatura su egui
│   ├── harmonia-i18n/         # Testi it/en (UI, esiti, errori), lingua corrente
│   ├── harmonia-ui/           # App egui: viste, widget (grafo, diff, dashboard), stato UI. Usa SOLO token del tema
│   └── harmonia-cli/          # (opzionale) CLI headless: `harmonia ws fetch ecommerce`
├── app/                       # binario `harmonia` (main, packaging, icone)
└── tests/fixtures/            # script per generare repo di test
```

### 4.2 Flusso dei dati

```
 ┌───────────── UI (egui, thread principale) ─────────────┐
 │  Viste leggono uno snapshot immutabile di AppState      │
 │  Le azioni utente diventano Command inviati al runtime  │
 └───────────────▲───────────────────────────┬────────────┘
                 │ Event (progress, result)  │ Command
 ┌───────────────┴───────────────────────────▼────────────┐
 │  JobRunner (thread) — coda, concorrenza max N,          │
 │  cancellazione, timeout, un lock per repo               │
 └───────────────▲───────────────────────────┬────────────┘
                 │                           │
        harmonia-workspace           harmonia-git (GitBackend)
                 │                           │
            harmonia-watch  ◄──── filesystem / .git
```

Principi:

- **La UI non fa mai I/O.** Invia `Command`, riceve `Event`, ridisegna.
- **Un lock per repository**: due operazioni di scrittura sullo stesso repo sono serializzate; repo diversi lavorano
  in parallelo.
- **Operazioni di massa = fan-out di operazioni singole**, con report aggregato. Nessuna logica Git duplicata.
- **Cancellabili**: ogni job ha un `CancellationToken`; i processi `git` figli vengono terminati.

### 4.3 Interfacce chiave (bozza)

> **Deciso in M1:** il trait è **sincrono** (`crates/harmonia-git/src/lib.rs`). Concorrenza, code e annullamento
> stanno nel JobRunner; le operazioni lunghe ricevono un `Cancel` e consegnano i risultati a blocchi (callback).
> Così il trait resta usabile come `dyn GitBackend` e testabile senza runtime async. La bozza sotto è storica.

```rust
pub trait GitBackend: Send + Sync {
    fn status(&self, repo: &RepoHandle) -> Result<RepoStatus>;
    fn log(&self, repo: &RepoHandle, query: &LogQuery) -> Result<CommitPage>;
    fn diff(&self, repo: &RepoHandle, target: DiffTarget) -> Result<Diff>;
    fn stage(&self, repo: &RepoHandle, sel: &Selection) -> Result<()>;
    fn commit(&self, repo: &RepoHandle, msg: &CommitMessage, opts: CommitOpts) -> Result<Oid>;
    fn checkout(&self, repo: &RepoHandle, target: &RefName, opts: CheckoutOpts) -> Result<()>;
    async fn fetch(&self, repo: &RepoHandle, opts: FetchOpts, progress: ProgressSink) -> Result<FetchSummary>;
    async fn push(&self, repo: &RepoHandle, opts: PushOpts, progress: ProgressSink) -> Result<PushSummary>;
    // ...
}

pub struct Workspace {
    pub id: WorkspaceId,
    pub name: String,
    pub repos: Vec<RepoEntry>,       // path, alias, remote URL, default branch, tag/gruppi
    pub profile: Option<GitIdentity>,
}

pub enum BulkOp {
    Fetch, Pull(PullMode), Push(PushOpts),
    CreateBranch { name: String, from: BaseRef, checkout: bool },
    Checkout { branch: String, if_missing: MissingPolicy },
    Commit { message: CommitMessage },
    Tag { name: String, message: Option<String> },
    RunCommand { cmd: String },
}

pub struct BulkReport { pub results: Vec<(RepoId, Outcome)> }   // Ok | Skipped(reason) | Failed(error)
```

### 4.4 Formato manifest (`harmonia.toml`)

```toml
[workspace]
name = "ecommerce-platform"
root = "."                      # path relativo dei repo

[[repo]]
name   = "api-gateway"
url    = "git@github.com:acme/api-gateway.git"
path   = "api-gateway"
branch = "main"
tags   = ["edge"]

[[repo]]
name   = "orders"
url    = "git@github.com:acme/orders.git"
path   = "services/orders"
branch = "develop"
tags   = ["core"]
```

Comandi personalizzati e variabili d'ambiente **non** stanno nel manifest: dipendono dalla macchina (percorsi del JDK,
di Maven…) e si salvano in `workspaces.toml`, dentro ogni `[[workspace]]` (`env`, `commands`) e, per i repo, in
`[[repo_tools]]` con il percorso.

---

## 4.5 Performance (requisito di primo livello)

**Regola di processo:** prima di implementare qualcosa che può rallentare in modo sensibile l'app (avvio, frame,
refresh dello stato, operazioni di massa), lo si **segnala e se ne discutono le alternative prima di scrivere codice**.

Budget di riferimento (macchina di sviluppo media, cache calda):

| Scenario | Budget |
|---|---|
| Avvio a finestra utilizzabile | < 500 ms |
| Frame UI (scroll del grafo, dashboard) | < 8 ms (120 fps), mai lavoro I/O sul thread UI |
| Apertura history di un repo da 100k+ commit | prima pagina < 150 ms, il resto caricato in streaming |
| Status di un repo medio (~10k file) | < 100 ms |
| Dashboard di 50 repo | < 1 s con stato completo, prime righe subito |
| Apertura diff di un file | < 50 ms per i primi 1000 righe |
| Memoria a riposo con 1 workspace da 20 repo | < 200 MB |

Misure (Windows 11, 16 core, release, cache calda; ultimo aggiornamento M6):

| Scenario | Misurato | Esito |
|---|---|---|
| Avvio a finestra utilizzabile | primo frame 186–206 ms (`glow`, icone incluse) | ✅ |
| Frame UI | scroll del grafo con history caricata: media 1,1 ms, max 2 ms; durante lo streaming p95 2,5 ms | ✅ |
| History 100k+ commit | rust-lang/rust (355k): prima pagina 52 ms in topo-order (era 298 ms prima di visitare i tag a parte), history completa in streaming 2,7 s, ~60 MB | ✅ |
| Status | 10.000 file: 23 ms; docmost (1.558 file): 49–80 ms | ✅ |
| Dashboard | 46 repo reali: 190–290 ms; 60 repo × 3.000 file: 0,90–1,0 s, prime righe ~60 ms; 20 cloni di docmost: 0,40–0,45 s (erano 1,1–1,25 s prima dell'aggiornamento dell'indice) | ✅ a cache calda; primo caricamento dopo un clone 4–16 s, vedi sotto |
| Diff | highlighting 25–34 µs/riga (≈ 30 ms per 1000 righe), in background | ✅ |
| Memoria a riposo, 20 repo | 97–112 MB (working set), CPU a riposo nulla dopo il caricamento | ✅ |

Gli strumenti di misura sono gli example `history_bench`, `repo_bench` (harmonia-git), `dashboard_bench`,
`search_bench` (harmonia-workspace), `highlight_bench` (harmonia-syntax), più `HARMONIA_EXIT_AFTER_FIRST_FRAME` e
`HARMONIA_BENCH_SCROLL` nell'app. **Deciso in M6:** niente benchmark `criterion` per ora: i budget riguardano repo
reali grandi (rust-lang/rust, workspace da decine di repo) che non stanno in un benchmark ripetibile in CI; gli
example si lanciano a mano prima e dopo una modifica che tocca un percorso critico. Gli example usati una volta sola
per un'indagine (`*_probe`) sono stati rimossi.

Principi:

- **Repaint solo su eventi**: egui ridisegna solo su input o `Event` dal runtime, niente loop continuo a riposo.
- **Virtualizzazione ovunque**: grafo, liste file, diff, dashboard renderizzano solo le righe visibili.
- **Lavoro pigro e incrementale**: revwalk paginato, layout delle lane calcolato a blocchi e messo in cache,
  syntax highlighting solo delle righe visibili e in background.
- **Status economico**: sfruttare `core.untrackedCache` e `core.fsmonitor` dove disponibili; il watcher osserva
  `.git` e la working tree escludendo i path ignorati (`target/`, `node_modules/`, …).
- **Concorrenza limitata** nelle operazioni di massa (default = n. core, configurabile) per non saturare disco e rete.
- **Misurare, non indovinare**: `tracing` con span sui percorsi critici, benchmark `criterion` sui budget sopra,
  profiling con `cargo flamegraph` / Tracy prima di ottimizzare.

### Punti di attenzione già noti nel piano

| Punto | Rischio | Mitigazione prevista |
|---|---|---|
| Processi `git` CLI per fetch/pull/push | Su Windows avviare un processo costa ~10–30 ms; con molti repo si somma | Solo per operazioni di rete (già lente per natura); mai per status/log. `GIT_TERMINAL_PROMPT=0`, timeout 5 min, nessuna console su Windows. Limite noto: git riscrive `FETCH_HEAD` anche quando il fetch fallisce, quindi "ultimo fetch" può risultare troppo recente; da registrare in Harmonia l'ultimo fetch riuscito |
| Status con `git2` su working tree grandi (Windows) | Può richiedere secondi | Status via `gix` (o `git status --porcelain=v2` con fsmonitor), `git2` escluso dallo status |
| `syntect` su diff grandi | Highlighting lento (decine di ms per migliaia di righe) | In background, cache per blob, oltre 1 MB / 20.000 righe diff senza colori. **Misurato in M1**: con regex in puro Rust 76–230 µs/riga, con oniguruma 25–34 µs/riga. **Deciso**: oniguruma + sintassi di `bat` (`two-face`: TypeScript, TOML, Dockerfile…); TS a regime 64–81 µs/riga, +~20 ms al primo uso di un linguaggio |
| File watcher su molti repo | Molti handle e raffiche di eventi | Debounce 300 ms, eventi di `.git` classificati, eventi della working tree filtrati con `.gitignore` (fatto in M1); niente cache dei file-id (scansionerebbe l'albero). Da fare: pausa dei workspace non attivi, watch manuali che saltano le cartelle ignorate su Linux (inotify) |
| Ricerca e timeline cross-repo | Scansione di tutta la history di N repo | **Misurato in M5** su 355k commit (rust-lang/rust): `git log --all --grep` senza indice 2,2–3 s per ricerca; costruzione di un indice (sha, autore, data, oggetto) 2,4 s una tantum, ~40 MB di dati; ricerca sull'indice in memoria ~0,1 s. La timeline non richiede indice (visita per data fino alla data di inizio). **Deciso: ibrido.** Indice in memoria (SHA, data, autore, oggetto) costruito in background alla prima apertura, ricostruito per repo quando cambiano i ref: 2,2 s / ~38 MB / ricerca 30–50 ms su 355k commit. Corpo dei messaggi con `git log --grep` su richiesta. Indice su disco (`redb`) rimandato: si aggiunge senza cambiare l'interfaccia se l'indicizzazione iniziale diventa fastidiosa |
| Due backend Git (`gix` + `git2`) | Binario più grande, compilazione più lenta (non runtime) | Accettabile; `git2` rimovibile quando `gix` copre le scritture |
| Avvio di `wgpu` | Inizializzazione GPU può costare 100–300 ms | **Misurato in M0** (Windows 11, RTX 5060, release): primo frame `glow` ~170 ms, `wgpu` 360–490 ms. Scelto `glow` come default; `wgpu` resta feature opzionale (`--features wgpu`, `HARMONIA_RENDERER=wgpu`) |
| Hot-reload dei temi | Trascurabile | — |
| Indice "racy" dopo clone/checkout | **Trovato in M6.** Se i file hanno la stessa data dell'indice, lo status di `gix` ne rilegge il contenuto **a ogni chiamata**: `git status` aggiorna l'indice e il problema sparisce, `gix` non lo riscrive. Cloni appena creati di docmost: status sequenziale 220 ms → 58 ms dopo un `git status`; dashboard di 20 repo 1,1–1,25 s | **Deciso e fatto in M6:** quando lo status di `gix` segnala che l'indice è da aggiornare, `GixBackend` lancia `git update-index -q --refresh` su un thread a parte, al più ogni 30 s per repo (`gix_backend::IndexRefresh`). L'evento del watcher che ne segue fa ripartire uno status, ormai veloce, che non chiede altri aggiornamenti: non serve filtrarlo. Nei test è disattivato (`GixBackend::without_index_refresh`) perché si contenderebbe `index.lock` con le fixture. **Limite noto:** il *primo* status dopo un clone legge tutti i file appena scritti; con un solo thread per repo (scelta della dashboard, la migliore a cache calda: 0,40 s contro 0,55 s) costa 0,5–2 s a repo invece di ~0,2 s. Capita una volta per clone, quindi lo si accetta |

## 5. UI / UX

Layout principale (stile SourceTree):

```
┌──────────────┬─────────────────────────────────────────────────────────┐
│ WORKSPACES   │  Toolbar: Fetch  Pull  Push  Branch  Stash  ▸ Bulk ops  │
│ ▾ ecommerce  ├─────────────────────────────────────────────────────────┤
│   ● gateway  │                                                         │
│   ● orders ↑2│   Vista centrale:                                       │
│   ● payments*│    - Dashboard (workspace selezionato)                  │
│ ▸ infra      │    - History graph (repo selezionato)                   │
│──────────────│    - Working copy / staging                             │
│ BRANCHES     ├─────────────────────────────────────────────────────────┤
│ REMOTES      │   Pannello dettaglio: diff / commit info / report bulk  │
│ TAGS, STASH  │                                                         │
└──────────────┴─────────────────────────────────────────────────────────┘
│ Status bar: job in corso (3/12 fetch…) · notifiche                      │
```

- **Sidebar ad albero**: workspace → repo, con badge (↑ ahead, ↓ behind, `*` dirty, ⚠ conflitto).
- **Selezione multipla di repo** (Ctrl/Shift) abilita il menu "Bulk ops" sulla selezione.
- **Command palette** (Ctrl+K / Ctrl+Shift+P) per tutte le azioni, incluso "Cambia tema" con anteprima al passaggio.
- **Impostazioni → Aspetto**: selettore temi con miniature, editor di temi, font, densità, layout (vedi §2.3).
- i18n (it/en): tabelle Rust nel crate `harmonia-i18n` (deciso in M6, vedi roadmap).

---

## 6. Roadmap per milestone

Ogni milestone termina con una build utilizzabile e con l'audit dei test descritto al §7.

### M0 — Fondamenta (1–2 settimane)
- [x] Cargo workspace e crate vuoti, lint (`clippy -D warnings`, `rustfmt`), `cargo-deny`
- [x] CI GitHub Actions: build + clippy + test esistenti su Windows, macOS, Linux *(scritta; da verificare al primo push)*
- [x] Finestra `eframe` vuota, logging `tracing`, config dir
- [x] Misura del tempo di avvio con `wgpu` vs `glow` e scelta del backend grafico → **glow** (vedi §4.5)
- [x] **`harmonia-theme`**: modello token, parsing TOML, ereditarietà `extends`, fallback, mappatura su `egui::Visuals`
- [x] Temi integrati Harmonia Light e Harmonia Dark, "segui il sistema", hot-reload dei temi utente
- [x] Audit dei test di fine milestone (§7) → `docs/test-audit.md`

### M1 — Repo singolo in sola lettura (2–3 settimane)
- [x] Apri repo, `RepoStatus` (branch, ahead/behind, file modificati)
- [x] History con paginazione + **grafo commit** (algoritmo lane assignment) virtualizzato
- [x] Dettaglio commit + diff con syntax highlight
- [x] Sidebar branch/remote/tag/stash
- [x] File watcher → refresh automatico
- [x] Audit dei test di fine milestone (§7) → `docs/test-audit.md`

### M2 — Workspace e dashboard (2 settimane)
- [x] Modello `Workspace`, persistenza, CRUD da UI
- [x] Import: scan cartella, manifest `harmonia.toml`
- [x] Dashboard multi-repo con stato live, filtri e ordinamento
- [x] JobRunner con concorrenza limitata, progress, cancellazione
- [x] **Fetch All** con report
- [x] Audit dei test di fine milestone (§7) → `docs/test-audit.md`

> Misure M2 (workspace di prova con 46 repo, Windows, release): dashboard completa in 190–290 ms
> (budget < 1 s), Fetch All su 46 repo con remote locali in 0,9 s, scansione di una cartella con 45 repo in 11 ms.

### M3 — Working copy e commit (2–3 settimane)
- [x] Stage/unstage file, hunk, righe; discard
- [x] Commit, amend, firma (delegata a git)
- [x] Checkout, crea/rinomina/elimina branch
- [x] Pull (merge/rebase) e push con progress, gestione errori di autenticazione
- [x] Audit dei test di fine milestone (§7) → `docs/test-audit.md`

> **Deciso in M3:** tutte le scritture passano dalla CLI `git` (non da `git2`): hook, firme GPG/SSH, filtri di
> fine riga e configurazione dell'utente si comportano esattamente come da terminale, e non serve la dipendenza C
> `libgit2`. Lo staging parziale costruisce una patch (`harmonia-core::patch`) applicata con `git apply`. Costo:
> un processo per azione (~20–30 ms su Windows), accettabile per azioni avviate dall'utente; le operazioni su più
> file usano una sola chiamata.

### M4 — Operazioni di massa (2 settimane)
- [x] Branch coordinati (create/checkout/delete) con policy per repo dove il branch manca
- [x] Pull All, Push All, commit coordinato, tag coordinati
- [x] Gestione tag: elimina (locale e remoto, anche coordinato), tag su un commit qualsiasi, menu dei tag in sidebar
- [x] Clone in batch da manifest/lista URL
- [x] Comandi custom per repo con output aggregato
- [x] Anteprima + conferma per operazioni distruttive
- [x] Selezione multipla di repo nella dashboard (Ctrl/Maiusc+clic)
- [x] Audit dei test di fine milestone (§7) → `docs/test-audit.md`

> Regole di sicurezza delle operazioni di massa: anteprima per repo (aggiornata dal vivo, esecuzione bloccata
> finché lo stato non è letto); checkout e pull saltano di default i repo con modifiche locali; il push di massa
> non è mai forzato; il branch corrente non si elimina mai; un clone fallito non lascia cartelle a metà.

### M5 — Funzioni avanzate (3 settimane)
- [x] Merge, rebase, cherry-pick, revert, con abort/continue
- [x] UI risoluzione conflitti + integrazione merge tool esterno
- [x] Stash completo (anche parziale), blame, file history
- [x] Ricerca cross-repo e timeline unificata — soluzione ibrida: indice in memoria + `git log --grep` per il corpo
- [x] Audit dei test di fine milestone (§7)

### M5b — Personalizzazione completa (1–2 settimane)
- [x] Tutti i temi integrati (High Contrast chiaro/scuro, Solarized chiaro/scuro, Nord, Dracula, Gruvbox chiaro/scuro), ciascuno con il proprio tema di sintassi (two-face); contrasto WCAG AA verificato da test
- [x] Editor di temi in-app con anteprima live, duplica/esporta/importa, controllo contrasto WCAG — esporta/importa via appunti (TOML) e cartella temi, senza dialoghi di sistema
- [x] Font, densità, set di icone, tema per workspace — font utente da `fonts/` (nessuna dipendenza), icone Phosphor contorno/piene integrate (~0,94 MB, nessun costo misurabile all'avvio), "solo testo" come alternativa; il tema del workspace sostituisce quello globale
- [x] Layout dei pannelli salvato per workspace, colonne dashboard configurabili (mostra/nascondi, larghezze) — salvato a mouse rilasciato, al più una volta al secondo
- [x] Scorciatoie rimappabili con preset (Predefinito, Tasti funzione), conflitti segnalati
- [x] Audit dei test di fine milestone (§7)

### M6 — Rifinitura e rilascio 1.0 (2 settimane)
- [x] Performance: repo da 100k+ commit, workspace da 50+ repo (target: dashboard < 1 s a cache calda)
  - **Fatto (M6).** Dashboard 60 repo × 3.000 file: ~1,3 s → 0,94–1,0 s (status senza thread interni nelle letture di massa, 4 letture in parallelo). History rust-lang/rust in topo-order: prima pagina 298 → 52 ms (tag visitati a parte). Indice "racy" dopo clone/checkout aggiornato in background (dashboard 20 repo 1,1 → 0,45 s). Misure documentate al §4.5, example di indagine rimossi, test delle modifiche aggiunti (`docs/test-audit.md`). Tutti i budget rispettati a cache calda. Rimisura di rust-lang/rust e del workspace da 60 repo dopo le ultime modifiche rimandata (repo di prova non più su disco).
- [x] Command palette — Ctrl+K (Ctrl+Shift+P è il Push nel preset predefinito): azioni disponibili nel contesto con la loro scorciatoia, operazioni di massa, workspace, repo di tutti i workspace, temi con anteprima live sulla selezione (Esc ripristina), finestre di impostazione. Ricerca fuzzy per parole (inizi di parola e lettere consecutive pesano di più), recenti in cima, lista virtualizzata
- [x] i18n (it/en) — **Deciso in M6:** tabelle Rust al posto di `fluent`. Crate `harmonia-i18n`: ogni testo è un metodo di `Tr` con italiano e inglese affiancati (una traduzione mancante non compila); lingua globale in un atomico, lettura = un `match` senza allocazioni (la UI rilegge i testi a ogni frame; i `format!` valutano solo la lingua corrente). Tradotti UI, esiti delle operazioni di massa ed errori di `harmonia-git`/`harmonia-workspace` (circa 600 testi). Lingua in Aspetto → Lingua (sistema / Italiano / English), cambio immediato; default = lingua del sistema, inglese se non disponibile. Primo frame invariato (180–187 ms)
- [x] Packaging: MSI, `.dmg`, AppImage/`.deb`. **Deciso:** `cargo-packager`, l'unico dei candidati che copre tutti questi formati (`cargo-dist` non fa `.dmg`, AppImage né `.deb`; `cargo-wix` solo MSI). Fatto: configurazione in `app/Cargo.toml` (Windows MSI + setup NSIS per utente, macOS `.app`/`.dmg` arm64 e x86_64, Linux `.deb` con dipendenza da `git` + AppImage), icone in `app/icons/` (eseguibile Windows via `build.rs`/`winresource`, icona della finestra; avvio invariato, 178–200 ms), workflow `release.yml` che al tag `vX.Y.Z` crea una release in bozza, guida in `docs/packaging.md`. Verificato su Windows: MSI (8,5 MB) e setup NSIS (7,3 MB, testi italiani in `app/packaging/nsis/Italian.nsh`) costruiti; installazione silenziosa, avvio e disinstallazione provati, i dati utente restano. **Deciso:** `identifier` resta `dev.harmonia.desktop`; nessuna firma del codice per ora (SmartScreen e Gatekeeper avviseranno all'installazione). Manca solo la prima esecuzione del workflow (macOS e Linux non provati in locale), al primo push con un remote *(come la CI di M0: scritto, da verificare al primo push)*
- [x] Documentazione utente — guida in italiano in `docs/guida/` (installazione, primi passi, dashboard, repository, working copy, operazioni di massa, personalizzazione, riferimento con scorciatoie, manifest, file e cartelle, problemi comuni), verificata sul codice; `README.md` alla radice. Versione inglese da fare se servirà
- [x] Audit dei test di fine milestone (§7) → `docs/test-audit.md`

### M7 — Rifinitura dell'interfaccia
- [x] Remote multipli. Backend: `add_remote`, `rename_remote`, `set_remote_url` (anche URL di push separato), `remove_remote`, `fetch_remote` (un solo remote), `checkout_remote_branch` (`git switch --track`, non ambiguo con più remote), `config_get`/`config_set`. UI: «+» su REMOTES, menu contestuale (fetch, URL, rinomina, rimuovi con conferma), checkout e merge dei branch remoti, scelta del remote nel Push. Operazione di massa «Aggiungi remote» con URL da modello (`{repo}`, `{name}`) e anteprima
- [x] Working copy solo come scheda: tolta la sezione WORKING COPY dalla barra laterale; schede History / Working copy con icone
- [x] Finestra Impostazioni (Ctrl+,) a sezioni: Generale (lingua, avvio, date), Aspetto (ex menu Aspetto, + zoom), Git (identità globale e del repo, merge tool, pull/sign-off predefiniti, limite dell'oggetto), Diff (ignora spazi, righe di contesto), Rete e job (timeout, operazioni contemporanee), Operazioni di massa («salta modificati», profondità di scansione, cartella dei clone), Scorciatoie, Avanzate (cartelle, ripristino). **Deciso:** le costanti diventano impostazioni con gli stessi valori predefiniti; le viste le leggono da `prefs` (un `Arc` dietro un `RwLock`, letto per frame), il timeout di rete sta in `harmonia_workspace::ops` (atomico) perché lo usano le operazioni di dominio. **Scartato:** «a capo delle righe lunghe» nei diff, che richiede righe ad altezza variabile e romperebbe la lista virtualizzata (diff grandi più lenti)
- [x] Barra dei menu (File, Modifica, Visualizza, Repository, Workspace, Aiuto). Le voci producono gli stessi `Command` della palette. Toolbar alleggerita: tolti il campo del percorso (ora File → Apri repository…, Ctrl+O) e il menu Aspetto. Nuove azioni rimappabili: Impostazioni, Apri repository, Esci. Zoom con Ctrl +/− (quello di egui) salvato nelle impostazioni
- [x] Dialoghi nativi «Sfoglia…» per i percorsi (`rfd` 0.18, MIT; su Linux portale XDG). Richiede Rust 1.95
- [x] Proposte aggiuntive: Clona repository dal menu File (si apre a clone finito), Nuovo tag sul singolo repo, barra laterale nascondibile, Informazioni su Harmonia
- [x] Filtri della history (§2.1): messaggio o SHA, autore, branch, percorso. **Deciso:** il branch ricarica la history partendo solo da lì (`LogQuery::revs`), così il grafo resta valido; messaggio e autore filtrano le righe già in memoria, a blocchi di al più 4 ms per frame; il percorso usa `git log --all -- :(top,literal)percorso` in background, annullabile (`GitBackend::commits_touching`). Con questi tre filtri il grafo è nascosto. Il testo cerca solo l'oggetto del commit: il corpo resta alla Ricerca (che usa `git log --grep`)
- [x] Bisect guidato: avvio dal menu di un commit (buono) contro HEAD (cattivo), barra con commit da provare e passi stimati, Buono / Cattivo / Salta / Termina, commit trovato da mostrare nella history; durante il bisect il menu della history giudica un commit qualsiasi. **Deciso:** i comandi `git bisect` girano con `LC_ALL=C` perché se ne legge l'output; il commit in prova si legge da HEAD. Richiede una working copy pulita
- [x] Patch: «Salva come patch…» / «Copia come patch» dal menu di un commit (`git format-patch -1 --stdout`), «Applica patch…» nel menu Repository e nella palette: formato email → `git am --3way` (conflitti gestiti dalla barra dell'operazione in corso, ora anche con Salta), diff semplice → `git apply`
- [x] Submodule (§2.1): sezione SUBMODULES nella barra laterale (solo se ce ne sono) con stato aggiornato / commit diverso / non inizializzato, tooltip con URL e commit, clic per aprirlo come repository, «Inizializza e aggiorna» per uno o tutti (`git submodule update --init --recursive`). **Deciso:** la lettura usa gix (config, index e HEAD del submodule) a ogni aggiornamento dello stato, senza processi; nessun controllo dei file modificati dentro i submodule, che costerebbe uno status completo per ciascuno
- [x] Profili per workspace (§2.2), identità: operazione di massa «Imposta identità git» (scrive `user.name`/`user.email` locali, salta chi li ha già, il report dice cosa c'era prima), identità ricordata nel workspace e scritta nei repo clonati nel workspace, sottomenu «Identità git» del workspace (mostra, imposta, dimentica). **Deciso:** configurazione locale scritta nei repo invece di variabili d'ambiente al commit, così vale anche da terminale e si vede in Impostazioni → Git; l'identità non va nel manifest perché è personale. **Scartati:** i filtri salvati
- [x] Audit dei test di fine milestone (§7) → `docs/test-audit.md`: le quattro voci di M7 più reset, rebase interattivo, reflog, filtri della history, bisect, patch, submodule e identità del workspace (117 test)

> Misure M7: primo frame 178–202 ms (invariato).

- [x] Aiuti per il messaggio di commit: «Recenti» (ultimi 30 messaggi del branch, senza merge né doppioni), «Co-autore» (autori degli ultimi 1000 commit, un'email una volta, escluso l'utente, con ricerca, più i co-autori salvati in `settings.toml` (`git.co_authors`, validi in tutti i repository) creati dalla finestra «Nuovo co-autore», tolti con clic destro → Dimentica; stessa email = stessa persona; la riga va nel blocco dei trailer), modello `commit.template` proposto nel messaggio vuoto senza le righe `#`, commit disabilitato se il messaggio è ancora il modello. **Deciso:** messaggi recenti e co-autori letti in background solo alla prima apertura di uno dei due menu (due processi git; dopo un commit si rileggono alla successiva apertura); il modello una volta sola all'apertura della Working copy (un `git config`), perché deve comparire nel messaggio vuoto

### Dopo la 1.0 (backlog)
- [x] Aggiornamento automatico — crate `harmonia-update` su `cargo-packager-updater`. **Deciso:** endpoint `latest.json` dell'ultima release GitHub pubblicata (le bozze non contano); firma minisign con chiave pubblica in `crates/harmonia-update/updater.pub` e privata nei secret del repository; controllo sia automatico (all'avvio, ritardato di 5 s e al più ogni 24 h, disattivabile, solo nelle build release) sia manuale (menu Aiuto, palette, Impostazioni). Si aggiornano da sole le installazioni NSIS, `.app` e AppImage; con MSI e `.deb` si apre la pagina della release. Su Windows l'installer termina il processo (`exit(0)`): l'app salva impostazioni, layout e workspace prima di lanciarlo. **Costo:** reqwest + rustls + tokio (usati solo sul thread del controllo, nessun effetto sull'avvio). Guida in `docs/packaging.md`. **Da fare:** generare la chiave, impostare i secret, provare il primo aggiornamento reale da una release pubblicata
- Integrazione GitHub/GitLab/Azure DevOps (PR, CI status per repo nella dashboard)
- Git LFS, submodule completi, worktree
- Grafo delle dipendenze tra microservizi (da manifest)
- Plugin / scripting

---

## 7. Strategia di test

**Approccio: audit periodico, non test a ogni modifica.** Non si scrivono test insieme a ogni singola richiesta o
feature. Al termine di ogni milestone, o quando si sospetta una regressione, si fa un **audit dei test su tutta
l'applicazione**:

1. Mappare i moduli e le funzionalità esistenti e i test che li coprono (`cargo llvm-cov` per un report di copertura
   come supporto, non come obiettivo numerico).
2. Individuare i buchi **che contano**: logica Git che può corrompere o perdere dati (staging, commit, rebase, operazioni
   di massa, discard), algoritmi non banali (lane del grafo, parsing di diff e manifest, risoluzione dei temi),
   gestione degli errori parziali nelle operazioni multi-repo.
3. Scrivere i test **solo dove servono**. Codice di UI banale, getter e glue code non vanno testati per principio.
4. Annotare l'esito dell'audit (cosa è stato aggiunto e cosa è stato volutamente lasciato scoperto) in `docs/test-audit.md`.

Tipologie di test da usare quando l'audit le ritiene necessarie:

| Livello | Cosa | Come |
|---|---|---|
| Unit | Tipi di dominio, algoritmo lane del grafo, parser manifest | test puri, `insta` per snapshot del layout grafo |
| Temi | Parsing, ereditarietà, fallback, temi integrati validi e con contrasto sufficiente | test puri su `harmonia-theme` |
| Integrazione `harmonia-git` | Ogni operazione del `GitBackend` | Repo reali creati in `tempfile`, confronto con output `git` CLI |
| Integrazione multi-repo | Operazioni di massa, errori parziali, cancellazione | Workspace fixture con 5–10 repo + remote bare locali |
| UI | Logica di stato (Command → Event → AppState) | Test sul reducer, senza rendering |
| Performance | Repo grandi (es. clone di `linux` o `rust`) | Benchmark `criterion` su log/status/grafo |

Il generatore di repo fixture viene costruito al primo audit che ne ha bisogno, non in anticipo.

---

## 8. Rischi e mitigazioni

| Rischio | Mitigazione |
|---|---|
| `gix` non copre tutte le operazioni di scrittura | Astrazione `GitBackend` con fallback su `git2` / CLI |
| Autenticazione (SSH, HTTPS, 2FA, credential manager) complessa | Delegata interamente alla CLI `git` installata; Harmonia ne verifica la presenza all'avvio |
| Performance UI con grafi enormi | Virtualizzazione, paginazione del revwalk, cache del layout delle lane |
| Operazioni di massa che lasciano repo in stati misti | Pre-check (dirty, conflitti) prima di eseguire, report chiaro, nessuna azione distruttiva implicita |
| Colori scritti a mano che sfuggono al sistema di temi | Regola: i widget leggono solo token del tema; lint/grep in CI per `Color32::from_rgb` fuori da `harmonia-theme` |
| Temi utente rotti o illeggibili | Validazione con fallback, controllo contrasto, ripristino rapido del tema di default (anche da riga di comando) |
| Limiti di egui (testo ricco, accessibilità) | UI isolata nel crate `harmonia-ui`; logica e stato indipendenti dal framework |
| Differenze tra OS (path, line ending, case sensitivity) | CI su 3 OS fin da M0, test fixture con CRLF e nomi file unicode |

---

## 9. Convenzioni di sviluppo

- Branch `main` sempre compilabile; feature branch + PR con CI verde.
- Conventional Commits (`feat:`, `fix:`, `refactor:` …) per generare changelog.
- `#![deny(unsafe_code)]` nei crate di dominio; `unsafe` solo dove inevitabile e documentato.
- Nessun `unwrap()` fuori dai test; errori tipizzati con contesto.
- Licenza: **MIT** (decisa in M6, `LICENSE-MIT`). Le dipendenze hanno licenze compatibili, controllate da `cargo deny` (`deny.toml`).

---

## 10. Prossimi passi immediati

1. ~~`git init`, creazione della cargo workspace e dei crate vuoti (M0).~~ Fatto.
2. ~~Spike tecnico: grafo commit in egui su un repo grande con `gix`, **già colorato tramite token di tema**.~~
   Fatto, esito sotto.
3. ~~Definire i tipi di `harmonia-core`, il trait `GitBackend` e il modello token di `harmonia-theme`.~~ Fatto.
4. Avviare M1.

### Esito dello spike del grafo (dicembre 2026)

Repo di prova: `rust-lang/rust`, clone treeless (355.825 commit, 177 ref). Release, Windows 11, backend `glow`.

| Misura | Risultato | Budget |
|---|---|---|
| Prima pagina (200 commit) | 16–22 ms | < 150 ms ✅ |
| History completa in streaming | 2,7 s (`git log --all --date-order`: 2,6 s) | — |
| Heap della history caricata | ~60 MB (≈ 170 B/commit) | < 200 MB con 20 repo ⚠️ per repo enormi |
| Frame durante lo scroll, history caricata | media 1,1 ms, max 2 ms | < 8 ms ✅ |
| Frame durante lo streaming | media 1,4 ms, p95 2,5 ms; solo i primi 2 frame 11–25 ms (warm-up font) | < 8 ms ✅ |

Cosa è stato validato:
- **Layout incrementale delle lane** (`harmonia-core::graph`): linee verticali salvate come *span* (non per riga) +
  indice a blocchi, così la memoria non cresce con righe × lane attive.
- **Loader `gix` su thread dedicato** (`harmonia-git::history`): batch pubblicati sotto un `RwLock` tenuto per
  pochissimo; le strutture che crescono molto (insieme dei commit emessi) restano fuori dal lock.
- **egui + token del tema**: grafo, etichette dei ref e testo leggono solo da `Theme`.

Problemi trovati e decisioni da prendere in M1:
- **Ordine dei commit — misurato.** Prima pagina e larghezza del grafo (colonne occupate per riga):

  | rust-lang/rust | Prima pagina con commit-graph | senza | Larghezza mediana / p95 / max |
  |---|---|---|---|
  | Per data (`gix` ByCommitTime, streaming) | 17 ms | 16 ms | 161 / 212 / 226 |
  | `--date-order` (figli prima dei genitori) | 280 ms | 3,5 s | 163 / 266 / 284 |
  | `--topo-order` | 280 ms | 3,4 s | 121 / 143 / 149 |
  | *git CLI `--topo-order`, prime 200 righe* | *318 ms* | *1,96 s* | *90 / 132 / 149* |

  Su docmost (2.431 commit) tutti e tre gli ordini stanno sotto i 30 ms. Il topo-order raggruppa i commit di ogni
  PR sotto il suo merge ed è molto più leggibile; il costo è la preparazione iniziale (in-degree), che senza
  commit-graph richiede di esplorare tutta la history. Il layout ora coincide con `git log --graph` nei massimi;
  in mediana è più largo perché non compatta le colonne verso sinistra (da fare: richiede lane che cambiano colonna).
  L'ordine per data non garantisce i figli prima dei genitori: in quel caso si disegna un moncone.

  **Decisione:** ordine `Auto` di default (`harmonia-git::history::resolve_order`):
  - commit-graph presente → `--topo-order` (rust-lang/rust: prima pagina 265 ms, unico caso noto oltre il budget);
  - nessun commit-graph → sonda che conta i commit fino a 10.000 senza decodificarli: se il repo è più piccolo
    → `--topo-order` (docmost e repo di lavoro: 20–30 ms), altrimenti ordine per data in streaming
    (rust-lang/rust: 68 ms, di cui ~50 ms di sonda).
  L'ordine resta forzabile (`HARMONIA_COMMIT_ORDER=date|git-date|topo`, in futuro dalle impostazioni).
- **Costo dominante = decodifica di ogni commit** (autore, messaggio), non il walk: il commit-graph non aiuta.
  Possibile ottimizzazione: grafo da commit-graph (id, genitori, data) e testo decodificato solo per le righe
  visibili / in background.
- **Lock condiviso** al posto dello snapshot immutabile previsto al §4.2: accettabile per i dati in streaming,
  da formalizzare quando arriva il JobRunner.
- Da fare con la vista definitiva: curve al posto delle diagonali, colonna del grafo ridimensionabile,
  `oid → riga` per "vai al genitore" e ricerca.

