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

## Aggiornamenti automatici

L'app (crate `harmonia-update`, basato su `cargo-packager-updater`) legge
`https://github.com/Trillyy/Harmonia/releases/latest/download/latest.json`. Le release in bozza non contano
come «latest»: gli utenti vedono un aggiornamento solo quando la release viene pubblicata. Si aggiornano da sole
le installazioni dal setup NSIS (riconosciuto da `uninstall.exe` accanto all'eseguibile), dal bundle `.app` e
dall'AppImage. Con MSI e `.deb` l'app segnala la nuova versione e apre la pagina della release.

Ogni pacchetto è firmato con una chiave minisign, diversa dalla firma del codice di Windows e macOS. L'app
accetta solo pacchetti firmati con la chiave privata che corrisponde alla chiave pubblica compilata dentro di
lei.

### Chiave di firma (una volta sola)

```sh
cargo install cargo-packager --locked
cargo packager signer generate --path ~/.harmonia/updater.key   # chiede una password
```

- Copia il contenuto di `updater.key.pub` in `crates/harmonia-update/updater.pub` e committalo. Se il file è
  vuoto, gli aggiornamenti sono disattivati: l'app non controlla e la ricerca manuale lo dice.
- In *Settings → Secrets and variables → Actions* del repository crea `CARGO_PACKAGER_SIGN_PRIVATE_KEY`, con il
  contenuto di `updater.key`, e `CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD`.
- Conserva la chiave privata e la password fuori dal repository, con un backup. **Se le perdi, le installazioni
  esistenti non accetteranno più aggiornamenti**: bisognerà reinstallare a mano una versione con la nuova chiave.

### Cosa fa il workflow

Con il secret impostato, `cargo packager` scrive accanto a ogni pacchetto un `<file>.sig` e comprime
`Harmonia.app` in un `.tar.gz`, che il workflow rinomina per architettura
(`Harmonia_<versione>_arm64.app.tar.gz`, `..._x86_64.app.tar.gz`). Il job `release` compone `latest.json` con
versione, note (gli oggetti dei commit dal tag precedente), data e, per `windows-x86_64` (setup NSIS),
`macos-aarch64`, `macos-x86_64` (`.app.tar.gz`) e `linux-x86_64` (AppImage), l'URL del pacchetto e la sua firma.
I file `.sig` restano negli artifact del workflow e non vanno tra gli allegati della release, perché le firme
sono già dentro `latest.json`. Senza il secret la release esce senza `latest.json` e con un avviso nel log.

### Provare in locale

`HARMONIA_UPDATE_ENDPOINT=http://127.0.0.1:8000/latest.json` sostituisce l'indirizzo e abilita il controllo
all'avvio anche nelle build di sviluppo, che altrimenti non controllano da sole. Per provare l'installazione
serve una copia installata dal setup: una build di `cargo run` non si aggiorna da sola e propone solo la
pagina della release. Ogni pacchetto si firma anche a mano con
`cargo packager signer sign --private-key <chiave> <file>`.
