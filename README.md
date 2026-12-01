# Harmonia

Client Git desktop nativo per lavorare su molti repository insieme.

- **Workspace**: raggruppa i repository di un progetto, anche da un manifest `harmonia.toml` versionato.
- **Dashboard**: branch, modifiche, commit da pubblicare e da scaricare di tutti i repository, aggiornati dal vivo.
- **Operazioni di massa** con anteprima: fetch, pull, push, branch, commit, tag, clone e comandi su più repository.
- **Repository**: history con grafo, diff con evidenziazione della sintassi, staging per righe, merge, rebase,
  cherry-pick, risoluzione dei conflitti, stash, blame.
- **Ricerca e timeline** dei commit di tutto il workspace.
- **Personalizzazione**: 10 temi integrati, editor dei temi, font, densità, scorciatoie, italiano e inglese.

Scritto in Rust con [egui](https://github.com/emilk/egui); legge i repository con
[gitoxide](https://github.com/GitoxideLabs/gitoxide) e usa la CLI `git` per le scritture e la rete, così
autenticazione, hook e firme funzionano come da terminale.

## Documentazione

- [Guida utente](docs/guida/README.md)
- [Packaging e rilascio](docs/packaging.md)
- [Piano e architettura](PLAN.md)

## Compilare dai sorgenti

Serve Rust 1.90 o successivo e Git.

```sh
cargo run --release -p harmonia             # avvia l'app
cargo test --workspace                      # test
```

Su Linux servono anche le librerie di sviluppo di X11/Wayland e OpenGL (vedi `.github/workflows/ci.yml`).

## Licenza

[MIT](LICENSE-MIT).
