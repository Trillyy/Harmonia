# Riferimento

## Scorciatoie da tastiera

Su macOS Ctrl corrisponde a Cmd. Le scorciatoie si cambiano in *Impostazioni → Scorciatoie*
(vedi [Impostazioni e personalizzazione](personalizzazione.md#scorciatoie)).

| Azione | Predefinito | Tasti funzione |
|---|---|---|
| Command palette | Ctrl+K | Ctrl+K |
| Aggiorna | F5 | F5 |
| Fetch / Fetch All | Ctrl+Shift+F | F6 |
| Pull / Pull All | Ctrl+Shift+L | F7 |
| Push / Push All | Ctrl+Shift+P | F8 |
| Stash | Ctrl+Shift+S | F9 |
| Dashboard del workspace | Ctrl+0 | F2 |
| History del repo | Ctrl+1 | F3 |
| Working copy del repo | Ctrl+2 | F4 |
| Ricerca nel workspace | Ctrl+F | Ctrl+F |
| Timeline del workspace | Ctrl+T | Shift+F2 |
| Commit (nella working copy) | Ctrl+Invio | Ctrl+Invio |
| Impostazioni | Ctrl+, | Ctrl+, |
| Apri repository | Ctrl+O | Ctrl+O |
| Esci | Ctrl+Q | Ctrl+Q |

Nella dashboard Fetch, Pull e Push diventano le versioni di massa (Fetch All, Pull All, Push All).

Altri tasti:

| Dove | Tasto | Effetto |
|---|---|---|
| Command palette | ↑ ↓, Invio, Esc | Scegli, esegui, chiudi |
| Dashboard | Ctrl+clic, Maiusc+clic, Ctrl+A | Selezione multipla dei repository, tutti quelli visibili |
| File nella working copy | Ctrl+clic, Maiusc+clic, ↑ ↓, Maiusc+↑ ↓, Ctrl+A, Esc | Scegli più file, spostati, estendi, tutti, uno solo |
| Diff nella working copy | clic, Maiusc+clic | Scegli una riga, un intervallo di righe |
| Ovunque | Ctrl++, Ctrl+− | Ingrandisci, riduci l'interfaccia (non rimappabili) |

## Manifest `harmonia.toml`

Il manifest descrive un workspace in un file che si può versionare e condividere con il team, per esempio nella
radice di un repository "ombrello". Si usa alla creazione del workspace o con *Importa da manifest…*.

```toml
[workspace]
name = "ecommerce-platform"
root = "."                          # facoltativo: cartella base dei repo, relativa al manifest

[[repo]]
name   = "orders"                   # facoltativo: nome mostrato in Harmonia
url    = "git@github.com:acme/orders.git"
path   = "services/orders"          # facoltativo: relativo a root
branch = "develop"                  # facoltativo: branch da usare al clone
tags   = ["core"]                   # facoltativo: etichette, usabili nel filtro della dashboard

[[repo]]
url = "https://github.com/acme/payments.git"   # senza path: cartella "payments" sotto root
```

Ogni repository deve avere almeno `url` o `path`. Senza `path` la cartella prende il nome dall'URL, come fa
`git clone`. I repository che non sono ancora sul disco si clonano con *Bulk ops → Clona i mancanti*. Campi non
previsti vengono segnalati come errore, così un refuso non passa inosservato.

## File e cartelle

| Contenuto | Windows | macOS | Linux |
|---|---|---|---|
| Impostazioni (`settings.toml`), workspace (`workspaces.toml`), `themes/`, `fonts/` | `%APPDATA%\Harmonia\config` | `~/Library/Application Support/Harmonia` | `~/.config/harmonia` |
| Log (ultimi 7 giorni) | `%LOCALAPPDATA%\Harmonia\data\logs` | `~/Library/Application Support/Harmonia/logs` | `~/.local/share/harmonia/logs` |
| Cache | `%LOCALAPPDATA%\Harmonia\cache` | `~/Library/Caches/Harmonia` | `~/.cache/harmonia` |

Con la variabile d'ambiente `HARMONIA_CONFIG_DIR` tutto va in quella cartella, con `logs/` e `cache/` dentro
(vedi [Installazione portable](installazione.md#installazione-portable)).

Le impostazioni si modificano dall'app; se `settings.toml` diventa illeggibile Harmonia parte comunque con i
valori predefiniti e lo segnala nel log. Per ripartire da zero basta chiudere Harmonia e cancellare la cartella
delle impostazioni: i repository non vengono toccati.

## Problemi comuni

- **Il fetch, il pull o il push chiedono credenziali o falliscono per autenticazione**: Harmonia usa la CLI `git`,
  quindi vale la configurazione del terminale. Verifica che `git fetch` funzioni da terminale nella cartella del
  repository (credential manager, agente SSH, chiavi).
- **Un commit fallisce per un hook**: l'output dell'hook compare nel messaggio d'errore. Correggi il problema
  segnalato e ripeti il commit.
- **Un repository compare come non disponibile**: la cartella è stata spostata o cancellata. Toglilo dal workspace
  o riaggiungilo dalla nuova posizione.
- **Per segnalare un problema**: allega il log del giorno (vedi *File e cartelle*).
