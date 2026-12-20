# Harmonia

Client Git desktop nativo per lavorare su molti repository insieme. Per Windows, macOS e Linux.

![Dashboard di un workspace con lo stato di tutti i repository](docs/immagini/dashboard.png)

## Funzionalità

### Workspace e dashboard

- **Workspace**: raggruppa i repository di un progetto, scansionando una cartella, da URL o da un manifest
  `harmonia.toml` versionato. Ogni workspace può avere un tema e un'identità git propri.
- **Repository singoli**: si aprono e si tengono nella barra laterale anche fuori da un workspace.
- **Dashboard**: branch, modifiche, conflitti, commit da pubblicare e da scaricare di tutti i repository, aggiornati
  quando i file cambiano, con filtri per nome, branch o tag.
- **Ricerca** per oggetto, autore, SHA o ticket e **timeline** dei commit di tutto il workspace.

### Operazioni di massa

Ogni operazione che modifica i repository mostra prima un'anteprima: cosa verrà eseguito, cosa verrà saltato e perché.
Alla fine resta un report per repository.

- Fetch, pull e push.
- Creazione, checkout, eliminazione e merge di un branch.
- Stage di tutte le modifiche e commit con lo stesso messaggio.
- Creazione ed eliminazione di tag, aggiunta di un remote, identità git.
- Clone dei repository mancanti ed esecuzione di un comando.

![Anteprima di un checkout su più repository](docs/immagini/operazioni-di-massa.png)

### Repository

- **History** con grafo, caricata mentre scorri, e filtri per messaggio, autore, branch e percorso.
- **Diff** con evidenziazione della sintassi e delle parole cambiate, e anteprima prima/dopo di immagini, PDF, font e audio.
- **Branch, remote, tag, stash e submodule** dalla barra laterale.
- **Merge, rebase, cherry-pick, revert e bisect**, da continuare o annullare se si fermano.
- **Confronto** tra branch, tag o commit, **history di un file**, **blame**, **reflog** e **patch** da salvare o
  applicare.

![History di un repository con il grafo dei branch](docs/immagini/history.png)

### Working copy

- **Staging** di file, blocchi o singole righe.
- **Commit** con amend, sign-off, co-autori, messaggi recenti e modello di `commit.template`.
- **Conflitti** risolti blocco per blocco o con il merge tool configurato in git.
- **Editor del `.gitignore`**, con le regole proposte a partire dai file non tracciati.

![Working copy con il diff di un file](docs/immagini/working-copy.png)

### Comandi e terminale

- **Comandi con nome** per workspace o per repository, per esempio build e test, da lanciare sul repository aperto o su
  tutto il workspace.
- **Variabili d'ambiente** globali, del workspace e del repository, che possono citarsi tra loro (`${JAVA_HOME}`).
- **Output in tempo reale** con i colori ANSI, da copiare per riga o per intero; il comando continua anche se passi a un
  altro repository.
- **Terminale esterno** aperto nella cartella del repository o del workspace, con le stesse variabili.

![Output di un comando sotto la history del repository](docs/immagini/comandi.png)

### Personalizzazione

- **10 temi integrati**, chiari e scuri, e un editor dei temi con anteprima dal vivo e controllo del contrasto.
- **Font, densità, icone, zoom** e disposizione dei pannelli, ricordata per workspace.
- **Scorciatoie** rimappabili e **command palette** (Ctrl+K) per raggiungere ogni azione, repository o tema.
- Interfaccia in **italiano e inglese**.

![Editor dei temi](docs/immagini/editor-temi.png)

## Installazione

I pacchetti sono nelle [release](https://github.com/Trillyy/Harmonia/releases): setup e MSI per Windows, `.dmg` per macOS,
`.deb` e AppImage per Linux. Serve [Git](https://git-scm.com) nel `PATH`.

Harmonia controlla se ci sono nuove versioni; con il setup per Windows, il `.dmg` e l'AppImage le scarica, ne verifica la
firma e le installa. I dettagli sono nella [guida all'installazione](docs/guida/installazione.md).

## Documentazione

- [Guida utente](docs/guida/README.md)
- [Packaging e rilascio](docs/packaging.md)
- [Regole per chi modifica il codice](AGENTS.md)

## Compilare dai sorgenti

Serve Rust 1.95 o successivo e Git.

```sh
cargo run --release -p harmonia             # avvia l'app
cargo test --workspace --all-features       # test
```

Su Linux servono anche le librerie di sviluppo di X11/Wayland e OpenGL (vedi `.github/workflows/ci.yml`).

Harmonia è scritta in Rust con [egui](https://github.com/emilk/egui). Legge i repository con
[gitoxide](https://github.com/GitoxideLabs/gitoxide) e usa la CLI `git` per le scritture e la rete, così
autenticazione, hook e firme funzionano come da terminale.

## Licenza

[MIT](LICENSE-MIT).
