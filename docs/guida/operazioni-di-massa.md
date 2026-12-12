# Operazioni di massa

Le operazioni di massa agiscono su più repository del workspace in una volta. Si avviano dalla dashboard: dalla
toolbar (**Fetch All**, **Pull All**, **Push All**), dal menu **Bulk ops** o da **Workspace → Operazioni di
massa**, oppure dalla command palette.

Agiscono sui repository **selezionati** nella dashboard (Ctrl+clic, Maiusc+clic) o, senza selezione, su quelli
visibili: tutto il workspace, o solo i repository che passano il filtro. I repository che non sono presenti sul disco vengono saltati.

## Anteprima

Tutte le operazioni, tranne Fetch All, aprono prima una finestra di anteprima: per ogni repository dice se
l'operazione verrà eseguita (**ESEGUE**) o saltata (**SALTA**) e perché. L'anteprima si aggiorna mentre cambi le
opzioni, e l'esecuzione resta bloccata finché lo stato di tutti i repository non è stato letto.

Durante l'esecuzione la stessa finestra mostra per ogni repository *in coda*, *in corso*, l'esito o l'errore.
Le operazioni girano in parallelo e si possono annullare. Alla fine il report resta consultabile da **Mostra il
report** nella barra di stato.

Regole di sicurezza valide per tutte le operazioni:

- i repository con un merge, un rebase o dei conflitti in corso vengono saltati;
- checkout e pull saltano di default i repository con modifiche locali;
- il push di massa non è mai forzato: per forzare usa il Push del singolo repository;
- il branch corrente non viene mai eliminato;
- un clone non riuscito non lascia cartelle a metà.

## Fetch All

**Fetch All** (Ctrl+Shift+F) scarica le novità da tutti i remote di ogni repository, senza toccare i file. Parte
subito, senza anteprima; a fine operazione la dashboard mostra cosa c'è da integrare.

## Pull All

Integra le novità del remote nel branch corrente di ogni repository (Ctrl+Shift+L). L'anteprima indica quanti
commit verranno integrati. Opzioni: **Solo fast-forward** e **Salta i repo con modifiche locali**. Vengono saltati
i repository senza upstream o con HEAD staccato.

## Push All

Pubblica il branch corrente di ogni repository (Ctrl+Shift+P). L'anteprima indica quanti commit verranno
pubblicati. Con **Pubblica i branch senza upstream** anche i branch che non sono ancora sul remote vengono
pubblicati (su `origin` o sul primo remote configurato).

## Branch coordinati

- **Crea branch**: crea lo stesso branch in tutti i repository, dal commit corrente di ciascuno. Con *Passa al
  nuovo branch* fa anche il checkout. I repository in cui il branch esiste già vengono saltati.
- **Checkout branch**: passa allo stesso branch in tutti i repository. Se il branch esiste solo sul remote viene
  creato in locale. Per i repository in cui non esiste da nessuna parte scegli se **saltare il repo** o
  **crearlo dal commit corrente**.
- **Elimina branch**: elimina il branch locale nei repository che lo hanno; i branch remoti non vengono toccati.
  Di default elimina solo i branch già uniti; *Elimina anche se non unito* forza l'eliminazione (i commit
  presenti solo su quel branch restano recuperabili per un po' dal reflog).

## Merge da un branch

Unisce lo stesso branch nel branch corrente di ogni repository, per esempio `develop` nei branch di feature. Vale
il branch locale con quel nome; se manca, quello su `origin` (o sul primo remote). Si può indicare anche un branch
remoto per esteso, come `origin/main`. L'anteprima mostra, per ogni repository, cosa viene unito e dove.

Vengono saltati i repository in cui il branch non esiste, quelli in cui è il branch corrente, quelli con HEAD
staccato e, di default, quelli con modifiche locali. I repository già aggiornati risultano riusciti senza fare
nulla. Con **Crea sempre un commit di merge** il merge non è mai fast-forward (`--no-ff`).

Se un repository va in conflitto, di default il suo merge viene annullato e il repository torna com'era; il
report lo segnala come errore. Con **In caso di conflitti, lascia il merge in corso da risolvere** il merge resta
aperto in quei repository: si risolve poi dalla working copy di ciascuno.

## Stage di tutte le modifiche

Mette in stage tutte le modifiche di ogni repository, compresi i file nuovi e quelli eliminati: è lo stesso
**Stage tutto** della working copy, su più repository in una volta. L'anteprima indica quanti file verranno messi
in stage. Vengono saltati i repository senza modifiche e quelli con un merge, un rebase o dei conflitti in corso
(lì lo stage segnerebbe i conflitti come risolti).

## Commit coordinato

Crea un commit con lo stesso messaggio in tutti i repository che hanno qualcosa in stage: ogni repository
committa ciò che ha in stage. Prepara lo stage nella working copy di ciascun repository, oppure con **Stage di
tutte le modifiche**, poi avvia il commit coordinato. Disponibile anche il *Sign-off*.

## Tag coordinato

Crea lo stesso tag sul commit corrente di ogni repository. Con un messaggio il tag è annotato, senza è leggero.
**Pubblica il tag sul remote** lo invia anche al remote. I repository in cui il tag esiste già vengono saltati.

## Elimina tag

Elimina un tag in tutti i repository che lo hanno; gli altri vengono saltati. Con **Elimina anche sul remote** il
tag viene tolto anche da `origin` (o dal primo remote): attenzione a release e pipeline che lo usano.

## Clona i mancanti

Clona i repository del workspace che hanno un URL (da manifest o aggiunti da URL) ma non sono ancora sul disco.

## Aggiungi remote

Aggiunge lo stesso remote a ogni repository: per esempio `upstream` che punta al progetto originale, o il remote
del tuo fork. Indica il nome del remote e un modello dell'URL, dove `{repo}` diventa il nome della cartella di
ogni repository e `{name}` il suo nome nel workspace:

```
git@github.com:mio-fork/{repo}.git
```

L'anteprima mostra l'URL risolto per ogni repository. I repository che hanno già un remote con quel nome vengono
saltati. Con *Fetch dopo l'aggiunta* Harmonia ne scarica subito i branch.

## Imposta identità git

Scrive nome ed email (`user.name` e `user.email`) nella configurazione di ogni repo selezionato. Valgono per i
commit fatti da Harmonia e da terminale, al posto dell'identità globale: utile, per esempio, per usare l'email di
lavoro solo nei repo di un cliente. I repo che hanno già questa identità vengono saltati; il report dice quale
identità c'era prima.

Con **Ricorda come identità del workspace** (attivo di default) il workspace la ricorda: la ripropone la volta
successiva e la scrive anche nei repo clonati dopo nel workspace (con **Clona i mancanti** o aggiungendo URL).

La stessa operazione si apre col tasto destro sul workspace → **Identità git** → **Imposta nei repo…**. Da lì si
vede l'identità ricordata e con **Dimentica** la si toglie dal workspace; i repo dove era già scritta la
mantengono.

## Esegui comando

Esegue un comando nella cartella di ogni repository, per esempio `cargo build`, `mvn -q test` o `npm ci`, e ne
raccoglie l'output nel report, repository per repository. Il comando gira con la shell di sistema e con i tuoi
permessi. I comandi usati di recente si richiamano dall'elenco *Recenti*.
