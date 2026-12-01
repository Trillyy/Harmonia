# Packaging

I pacchetti di installazione si costruiscono con [cargo-packager](https://github.com/crabnebula-dev/cargo-packager).
La configurazione sta in `app/Cargo.toml`, sezione `[package.metadata.packager]`.

| Sistema | Formati | Note |
|---|---|---|
| Windows | `.msi` (WiX), `-setup.exe` (NSIS) | L'MSI serve alle installazioni gestite. Il setup NSIS installa per l'utente corrente in `%LOCALAPPDATA%\Harmonia`, senza permessi di amministratore, in inglese o italiano (lingua del sistema) |
| macOS | `.app`, `.dmg` | macOS 11 o successivo, build separate per arm64 e x86_64 |
| Linux | `.deb`, AppImage | Il `.deb` dipende da `git`. Costruiti su Ubuntu 22.04 per compatibilità con glibc più vecchie |

Harmonia usa la CLI `git` per rete, commit e hook: su Windows e macOS deve essere installata a parte
(Git for Windows, Xcode Command Line Tools o Homebrew).

## In locale

```sh
cargo install cargo-packager --locked
cd app
cargo packager --release --formats nsis     # Windows; oppure wix, app,dmg, deb,appimage
```

`cargo packager` esegue prima `cargo build --release -p harmonia` e mette i pacchetti in `target/packages/`.
Ogni sistema costruisce solo i propri formati. WiX, NSIS e linuxdeploy vengono scaricati da cargo-packager
al primo uso. Su Windows il setup si prova senza finestre con `harmonia_<versione>_x64-setup.exe /S` e si
rimuove con `%LOCALAPPDATA%\Harmonia\uninstall.exe /S`.

Il setup NSIS installa nella stessa cartella dove Harmonia tiene `cache` e `data`: il disinstallatore
rimuove solo i propri file e lascia i dati (verificato). Per questo `appdataPaths` non va impostato senza
rivedere la cosa.

## Rilascio

1. Aggiorna `version` in `[workspace.package]` del `Cargo.toml` alla radice.
2. Crea e pubblica il tag: `git tag v0.2.0 && git push origin v0.2.0`.
3. Il workflow `.github/workflows/release.yml` controlla che il tag corrisponda alla versione, costruisce i
   pacchetti sui quattro runner e li allega a una release GitHub **in bozza**.
4. Controlla la bozza e pubblicala a mano.

Il workflow si può avviare anche a mano (*Run workflow*): in quel caso produce solo gli artifact, senza release.

## Icone

Le icone in `app/icons/` si rigenerano con `python app/icons/generate.py app/icons` (serve Pillow).
`app/build.rs` incorpora `icon.ico` nell'eseguibile Windows. La finestra usa `64x64.png`. Lo stesso script
genera le immagini del setup NSIS in `app/packaging/nsis/`, dove sta anche `Italian.nsh` con i testi
italiani dei messaggi che cargo-packager aggiunge al setup.

## Decisioni

Per ora `identifier` resta `dev.harmonia.desktop` e i pacchetti non sono firmati. Note per quando si rivedranno:

- **`identifier`** (`dev.harmonia.desktop`): determina il bundle id macOS e l'upgrade code dell'MSI.
  Cambiarlo dopo il primo rilascio rompe gli aggiornamenti delle installazioni esistenti.
- **Firma del codice**: senza firma Windows SmartScreen avvisa all'installazione e macOS Gatekeeper blocca
  l'app scaricata. Servono un certificato Authenticode (`windows.certificate-thumbprint` o `sign-command`)
  e un Apple Developer ID con notarizzazione (`macos.signing-identity`).

L'aggiornamento automatico non c'è: è nel backlog di PLAN.md, per ora si aggiorna reinstallando.
