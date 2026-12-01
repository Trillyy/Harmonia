# Primi passi

## La finestra

```
┌──────────────┬──────────────────────────────────────────────────────────┐
│ WORKSPACE    │ Toolbar: Fetch · Pull · Push · Stash · Bulk ops · Aspetto │
│ ▾ ecommerce  ├──────────────────────────────────────────────────────────┤
│   gateway    │                                                          │
│   orders  ↑2 │  Vista centrale: dashboard del workspace                 │
│   payments * │  oppure history / working copy del repository aperto     │
│ ▸ infra      │                                                          │
│              ├──────────────────────────────────────────────────────────┤
│              │  Dettaglio: commit, diff, report delle operazioni        │
└──────────────┴──────────────────────────────────────────────────────────┘
  Barra di stato: operazioni in corso e notifiche
```

- **Barra laterale**: i workspace e, sotto ciascuno, i suoi repository. Un clic sul nome del workspace apre la
  sua dashboard, un clic su un repository lo apre.
- **Toolbar**: i comandi agiscono sul repository aperto o, nella dashboard, su tutto il workspace (o sui repo
  selezionati). A destra c'è il menu **Aspetto**.
- **Pannelli**: si ridimensionano trascinandone il bordo. Le dimensioni vengono ricordate per ogni workspace.

## Creare un workspace

Un workspace è un gruppo di repository su cui lavori insieme. Premi **+** in cima alla barra laterale e indica:

- **Nome** del workspace;
- una **cartella da scansionare** (facoltativa): Harmonia aggiunge tutti i repository Git che trova dentro;
- un **manifest `harmonia.toml`** (facoltativo): un file versionabile che elenca i repository del progetto, con
  URL e percorso. Se il nome è vuoto si usa quello del manifest. Il formato è descritto nel
  [Riferimento](riferimento.md#manifest-harmoniatoml).

Puoi indicare entrambi o nessuno dei due e aggiungere i repository dopo.

## Aggiungere e togliere repository

Fai clic con il tasto destro sul nome del workspace:

- **Aggiungi repo da cartella…**: cerca i repository in una cartella e li aggiunge.
- **Aggiungi da URL…**: un URL per riga (HTTPS o SSH) e una cartella di destinazione. I repository vengono
  aggiunti e clonati.
- **Importa da manifest…**: aggiunge i repository di un `harmonia.toml`. Quelli che non sono ancora sul disco
  si clonano con *Bulk ops → Clona i mancanti*.
- **Rinomina…**, **Tema del workspace** (vedi [Personalizzazione](personalizzazione.md)) ed
  **Elimina workspace…**. Eliminare un workspace non tocca i repository sul disco.

Per togliere un repository dal workspace, tasto destro sul repository → **Rimuovi dal workspace**. Anche qui la
cartella resta dov'è.

## Aprire un repository singolo

Senza creare un workspace puoi aprire un repository scrivendone il percorso nel campo della toolbar e premendo
**Apri** (o Invio). Puoi anche avviare Harmonia con il percorso come argomento: `harmonia C:\progetti\orders`.

## Command palette

**Ctrl+K** apre la command palette. Scrivi qualche lettera di ciò che cerchi: azioni (con la loro scorciatoia),
operazioni di massa, workspace, repository di tutti i workspace, temi e finestre di impostazione. Non serve
scrivere le parole per intero: `pa` trova *Push All*, `ord` trova il repository *orders*.

- Frecce su/giù per scegliere, Invio per eseguire, Esc per chiudere.
- Mentre scorri i temi la finestra li mostra in anteprima; Esc torna al tema di prima.
- I comandi usati di recente compaiono in cima.

## Aggiornamento automatico dello stato

Harmonia osserva le cartelle dei repository e aggiorna stato e dashboard quando i file cambiano, anche per
modifiche fatte da altri programmi o dal terminale. **Aggiorna** (F5) rilegge comunque tutto.
