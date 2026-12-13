# Impostazioni e personalizzazione

Le impostazioni si aprono da **Modifica → Impostazioni…** (Ctrl+,) o dalla command palette. La finestra ha le
sezioni a sinistra e il loro contenuto a destra. Le modifiche si applicano subito e vengono salvate
automaticamente; fa eccezione l'identità git, che si salva con un pulsante perché scrive nella configurazione
di git.

## Generale

- **Lingua**: *Lingua del sistema*, *Italiano* o *English*. Il cambio è immediato. Con *Lingua del sistema*
  Harmonia usa l'italiano se il sistema è in italiano, altrimenti l'inglese.
- **All'avvio**: riaprire l'ultimo workspace oppure mostrare la schermata iniziale.
- **Date**: relative («3 min fa», «2 g fa») oppure sempre come data e ora.

## Aspetto

- **Modalità**: *Segui il sistema*, *Chiaro* o *Scuro*, anche da **Visualizza → Modalità**. Con *Segui il
  sistema* Harmonia cambia tema quando il sistema passa dal chiaro allo scuro.
- **Tema chiaro** e **Tema scuro**: il tema da usare in ciascuna modalità.
- **Caratteri e icone → Testo** e **Codice**: il carattere dell'interfaccia e quello a spaziatura fissa usato per
  codice, diff e SHA. Per aggiungerne uno, **Apri cartella font** e copiaci un file `.ttf` o `.otf`: compare
  nell'elenco con il nome del file.
- **Densità**: *Compatta*, *Normale* o *Ariosa* cambiano la spaziatura di liste e pulsanti. *Dal tema* usa quella
  del tema.
- **Icone**: *Contorno*, *Piene* o *Solo testo*.
- **Zoom**: ingrandisce o riduce tutta l'interfaccia. Si cambia anche con Ctrl++ e Ctrl+− o da
  **Visualizza → Ingrandisci / Riduci / Dimensione reale**.

Temi integrati: Harmonia Light e Dark, High Contrast chiaro e scuro, Solarized chiaro e scuro, Nord, Dracula,
Gruvbox chiaro e scuro. Ciascuno ha i propri colori per la sintassi nei diff, e tutti rispettano il contrasto
minimo WCAG AA.

Per provare i temi al volo usa la command palette (Ctrl+K): scrivi «tema» o il nome di un tema e scorri
l'elenco, la finestra li mostra in anteprima. Invio lo applica, Esc torna a quello di prima.

### Tema del workspace

Ogni workspace può avere un tema proprio, che sostituisce quello globale quando lavori in quel workspace: utile
per distinguere a colpo d'occhio, per esempio, il progetto di lavoro da quelli personali. Si sceglie da
**Workspace → Tema del workspace** o con il tasto destro sul nome del workspace; *Tema globale* torna
all'impostazione generale.

## Git

- **Identità**: nome ed email scritti nei commit (`user.name`, `user.email`). Si impostano **per tutti i
  repository** (configurazione globale di git) e, con un repository aperto, **solo per quel repository**: lasciare
  vuoti i campi del repository significa usare l'identità globale.
- **Merge tool**: lo strumento che si apre con *Apri merge tool* nei conflitti (`merge.tool` di git), per esempio
  `vscode`, `meld` o `kdiff3`.
- **Salva nella configurazione di git** scrive solo i valori cambiati. Sono gli stessi che leggono `git` da
  terminale e gli altri programmi.
- **Valori predefiniti**: la modalità di pull proposta (merge, rebase o solo fast-forward), il sign-off attivo nei
  nuovi commit, la lunghezza dell'oggetto del commit oltre cui compare un avviso (72 di default).

## Diff

- **Ignora gli spazi**: le righe che differiscono solo per spazi o tabulazioni non compaiono come modificate. Nella
  working copy, con questa opzione attiva, si mettono in stage solo file interi: blocchi e righe richiedono una
  patch identica al file.
- **Righe di contesto**: righe invariate mostrate attorno a ogni modifica (da 1 a 10, 3 di default). Valgono
  anche per i blocchi della working copy, quindi cambiano quanto sono grandi i blocchi da mettere in stage.

## Rete e job

- **Timeout di fetch, pull, push e clone**: oltre questo tempo l'operazione su un repository viene interrotta
  (300 secondi di default).
- **Operazioni contemporanee**: quanti repository Harmonia legge o aggiorna in parallelo. *Automatico* usa il
  numero di core. Vale dal prossimo avvio.

## Operazioni di massa

- **«Salta i repo con modifiche locali» attivo di default** nelle finestre di checkout e pull di massa.
- **Profondità della ricerca di repository**: quanti livelli di sottocartelle esaminare quando aggiungi i
  repository di una cartella (4 di default).
- **Cartella proposta per i clone**: compare già compilata in *Clona repository…* e *Aggiungi da URL…*.

## Scorciatoie

La stessa tabella che si apre da **Aiuto → Scorciatoie da tastiera**.

- Scegli un **preset**: *Predefinito* (combinazioni con Ctrl) o *Tasti funzione* (F2–F9).
- Per cambiare una scorciatoia premi **Cambia** e poi la combinazione desiderata (Esc annulla). **Nessuna** la
  toglie, **Preset** torna a quella del preset, **Ripristina tutto** toglie tutte le modifiche.
- La combinazione deve contenere Ctrl o Alt, oppure essere un tasto funzione: una lettera da sola non si potrebbe più
  scrivere nei campi di testo.
- Se due azioni hanno la stessa combinazione, Harmonia lo segnala.

L'elenco delle scorciatoie di ciascun preset è nel [Riferimento](riferimento.md#scorciatoie-da-tastiera).

## Avanzate

- Pulsanti per aprire le cartelle di configurazione, log e cache.
- **Mostra i tempi di caricamento nella status bar**: aggiunge i tempi di lettura dello stato e della history e
  altri dati tecnici (utile per segnalare un problema di lentezza). Disattivato di default.
- **Ripristina le impostazioni predefinite…**: tutte le impostazioni di questa finestra tornano ai valori di
  partenza (chiede conferma). Workspace, layout dei pannelli e temi personali restano.

## Editor dei temi

**Impostazioni → Aspetto → Apri l'editor dei temi…** (o dalla command palette) apre l'editor, con l'anteprima
applicata a tutta l'app mentre modifichi.

- I temi integrati non si modificano: **Duplica** ne crea una copia personale da cui partire.
- Le schede *Interfaccia*, *Stato e ref*, *Grafo*, *Testo* raccolgono i colori per area. In cima ci sono i
  **colori di base** (la palette): i token che li usano cambiano insieme.
- Accanto a ogni valore modificato, **eredita** toglie la modifica e torna al valore del tema di partenza.
- La scheda *Contrasto* elenca le coppie di colori testo/sfondo che non raggiungono il contrasto WCAG AA.
- **Salva e usa** salva il tema e lo attiva; **Annulla modifiche** torna all'ultima versione salvata.
- **Esporta** copia il tema negli appunti in formato TOML, **Importa…** crea un tema da un TOML incollato:
  così si condividono i temi con i colleghi.
- **Apri cartella temi** apre la cartella dei temi personali.

Dimensione del testo, interlinea e arrotondamento degli angoli fanno parte del tema e si cambiano nell'editor, scheda
*Testo*.

### Scrivere un tema a mano

I temi personali sono file `.toml` nella cartella dei temi (vedi [Riferimento](riferimento.md#file-e-cartelle)).
Harmonia li ricarica da solo quando li salvi. Un tema può ereditare da un altro e cambiarne solo una parte:

```toml
[meta]
name    = "Il mio Nord"
kind    = "dark"            # "dark" o "light"
extends = "nord"            # facoltativo: id del tema da cui ereditare

[palette]
accent = "#ff9e64"          # colori riutilizzabili con "$nome"

[ui]
selection_bg = "#ff9e6440"  # colori in formato #rrggbb o #rrggbbaa

[graph]
lanes = ["$blue", "$purple", "$green", "$accent"]
```

L'id di un tema è il nome del file senza estensione. Gli id dei temi integrati sono `harmonia-dark`,
`harmonia-light`, `high-contrast-dark`, `high-contrast-light`, `solarized-dark`, `solarized-light`, `nord`,
`dracula`, `gruvbox-dark` e `gruvbox-light`. Le sezioni disponibili sono `[palette]`, `[ui]`, `[status]`,
`[diff]`, `[refs]`, `[graph]`, `[typography]` e `[shape]` (raggi degli angoli, da 0 a 16: `control_radius`, `radius`,
`window_radius`): il modo più semplice per vederle tutte è esportare un tema
dall'editor. Un valore sbagliato non blocca nulla: quel colore ricade sul valore ereditato.

## Layout

Le dimensioni dei pannelli e le colonne della dashboard (visibili, larghezze) vengono ricordate per ogni
workspace: basta trascinare i bordi. **Visualizza → Barra laterale** nasconde o mostra la barra laterale.
