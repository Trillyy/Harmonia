# Personalizzazione

Quasi tutto si regola dal menu **Aspetto**, a destra nella toolbar. Le modifiche si applicano subito e vengono
salvate automaticamente.

## Modalità e temi

- **Modalità**: *Segui il sistema*, *Chiaro* o *Scuro*. Con *Segui il sistema* Harmonia cambia tema quando il
  sistema passa dal chiaro allo scuro.
- **Tema chiaro** e **Tema scuro**: il tema da usare in ciascuna modalità.

Temi integrati: Harmonia Light e Dark, High Contrast chiaro e scuro, Solarized chiaro e scuro, Nord, Dracula,
Gruvbox chiaro e scuro. Ciascuno ha i propri colori per la sintassi nei diff, e tutti rispettano il contrasto
minimo WCAG AA.

Per provare i temi al volo usa la command palette (Ctrl+K): scrivi «tema» o il nome di un tema e scorri
l'elenco, la finestra li mostra in anteprima. Invio lo applica, Esc torna a quello di prima.

### Tema del workspace

Ogni workspace può avere un tema proprio, che sostituisce quello globale quando lavori in quel workspace: utile
per distinguere a colpo d'occhio, per esempio, il progetto di lavoro da quelli personali. Si sceglie con il tasto
destro sul nome del workspace → **Tema del workspace**; *Tema globale* torna all'impostazione generale.

## Editor dei temi

**Aspetto → Editor dei temi…** apre l'editor, con l'anteprima applicata a tutta l'app mentre modifichi.

- I temi integrati non si modificano: **Duplica** ne crea una copia personale da cui partire.
- Le schede *Interfaccia*, *Stato e ref*, *Grafo*, *Testo* raccolgono i colori per area. In cima ci sono i
  **colori di base** (la palette): i token che li usano cambiano insieme.
- Accanto a ogni valore modificato, **eredita** toglie la modifica e torna al valore del tema di partenza.
- La scheda *Contrasto* elenca le coppie di colori testo/sfondo che non raggiungono il contrasto WCAG AA.
- **Salva e usa** salva il tema e lo attiva; **Annulla modifiche** torna all'ultima versione salvata.
- **Esporta** copia il tema negli appunti in formato TOML, **Importa…** crea un tema da un TOML incollato:
  così si condividono i temi con i colleghi.
- **Apri cartella temi** apre la cartella dei temi personali.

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
`[diff]`, `[refs]`, `[graph]` e `[typography]`: il modo più semplice per vederle tutte è esportare un tema
dall'editor. Un valore sbagliato non blocca nulla: quel colore ricade sul valore ereditato.

## Caratteri, densità e icone

- **Caratteri e icone → Testo** e **Codice**: il carattere dell'interfaccia e quello a spaziatura fissa usato per
  codice, diff e SHA. Per aggiungerne uno, **Apri cartella font** e copiaci un file `.ttf` o `.otf`: compare
  nell'elenco alla successiva apertura del menu, con il nome del file.
- **Densità**: *Compatta*, *Normale* o *Ariosa* cambiano la spaziatura di liste e pulsanti. *Dal tema* usa quella
  del tema.
- **Icone**: *Contorno*, *Piene* o *Solo testo*.

Dimensione del testo e interlinea fanno parte del tema e si cambiano nell'editor dei temi, scheda *Testo*.

## Lingua

**Aspetto → Lingua**: *Lingua del sistema*, *Italiano* o *English*. Il cambio è immediato. Con *Lingua del
sistema* Harmonia usa l'italiano se il sistema è in italiano, altrimenti l'inglese.

## Scorciatoie da tastiera

**Aspetto → Scorciatoie da tastiera…** (anche dalla command palette).

- Scegli un **preset**: *Predefinito* (combinazioni con Ctrl) o *Tasti funzione* (F2–F9).
- Per cambiare una scorciatoia premi **Cambia** e poi la combinazione desiderata (Esc annulla). **Nessuna** la
  toglie, **Preset** torna a quella del preset, **Ripristina tutto** toglie tutte le modifiche.
- Se due azioni hanno la stessa combinazione, Harmonia lo segnala.

L'elenco delle scorciatoie di ciascun preset è nel [Riferimento](riferimento.md#scorciatoie-da-tastiera).

## Layout

Le dimensioni dei pannelli e le colonne della dashboard (visibili, larghezze) vengono ricordate per ogni
workspace: basta trascinare i bordi.
