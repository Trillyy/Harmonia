# Installazione

## Requisiti

- **Git** installato e raggiungibile dal `PATH`: Harmonia lo usa per commit, rete, hook e firme.
  - Windows: [Git for Windows](https://git-scm.com/download/win).
  - macOS: Xcode Command Line Tools (`xcode-select --install`) oppure Homebrew (`brew install git`).
  - Linux: il pacchetto `.deb` lo installa come dipendenza; con l'AppImage installalo dal gestore pacchetti.
- Una scheda grafica con OpenGL 3 (qualsiasi computer recente).

## Windows

Sono disponibili due pacchetti:

| Pacchetto | Quando usarlo |
|---|---|
| `harmonia_<versione>_x64-setup.exe` | Uso personale. Installa per l'utente corrente, senza permessi di amministratore, in `%LOCALAPPDATA%\Harmonia`. Il setup segue la lingua del sistema (italiano o inglese) |
| `harmonia_<versione>_x64_en-US.msi` | Installazioni gestite da un amministratore o da strumenti di distribuzione aziendale |

Harmonia compare nel menu Start. Si disinstalla da *Impostazioni → App → App installate*; le impostazioni, i
workspace e i temi personali restano sul disco (vedi [Riferimento](riferimento.md#file-e-cartelle)).

## macOS

Apri il `.dmg` (`aarch64` per i Mac con Apple Silicon, `x64` per quelli Intel) e trascina Harmonia in
*Applicazioni*. Serve macOS 11 o successivo.

## Linux

- **Debian, Ubuntu e derivate**: `sudo apt install ./harmonia_<versione>_amd64.deb`.
- **Altre distribuzioni**: rendi eseguibile l'AppImage (`chmod +x harmonia_<versione>_x86_64.AppImage`) e avviala.

## Aggiornamenti

Harmonia non si aggiorna da solo: per passare a una nuova versione installa il nuovo pacchetto sopra quello
esistente. Impostazioni e workspace vengono mantenuti.

## Installazione portable

Se imposti la variabile d'ambiente `HARMONIA_CONFIG_DIR`, Harmonia tiene impostazioni, workspace, temi, font,
log e cache in quella cartella invece che in quelle di sistema. È utile per una copia su chiavetta o per tenere
separate due configurazioni.
