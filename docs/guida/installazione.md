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

All'avvio Harmonia controlla, al più una volta al giorno, se è uscita una nuova versione. Quando ne trova una
mostra una notifica e una voce nella barra di stato: un clic apre la finestra con le novità. Puoi cercare anche
a mano da *Aiuto → Cerca aggiornamenti…*, dalla command palette o da *Impostazioni → Generale*, dove si spegne
anche il controllo all'avvio. Il controllo legge le release di Harmonia su GitHub: GitHub vede il tuo indirizzo
IP e la versione in uso.

- **Setup per Windows, macOS, AppImage**: *Scarica e installa* scarica l'aggiornamento e ne verifica la firma.
  Poi *Riavvia e aggiorna* chiude Harmonia, installa e la riapre. Su Windows compare per qualche secondo la
  barra di avanzamento del setup. Su macOS, se Harmonia sta in una cartella che richiede permessi, il sistema
  chiede la password di amministratore.
- **MSI e `.deb`**: Harmonia segnala la nuova versione e apre la pagina della release. Installa il nuovo
  pacchetto sopra quello esistente (con il `.deb`, `sudo apt install ./harmonia_<versione>_amd64.deb`).

*Salta questa versione* non la segnala più nei controlli automatici; quella successiva sì. Impostazioni e
workspace restano in ogni caso.

## Installazione portable

Se imposti la variabile d'ambiente `HARMONIA_CONFIG_DIR`, Harmonia tiene impostazioni, workspace, temi, font,
log e cache in quella cartella invece che in quelle di sistema. È utile per una copia su chiavetta o per tenere
separate due configurazioni.
