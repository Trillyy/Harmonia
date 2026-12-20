# Repository

Un repository si apre con un clic nella barra laterale, con un doppio clic nella dashboard o dalla command
palette. La vista ha due schede: **History** (Ctrl+1) e **Working copy** (Ctrl+2, vedi
[Working copy](working-copy.md)). Accanto compare una scheda **File** quando apri la history di un file e una
scheda **Confronto** quando confronti due branch o commit.

Sulla sinistra della vista ci sono i branch locali, i remote con i loro branch, i tag e gli stash.

## History

La history mostra i commit con il **grafo** dei branch: ogni linea colorata è un ramo di sviluppo, i nodi sono i
commit, le etichette indicano branch locali, branch remoti, tag e la posizione di HEAD. La lista si carica a
pagine mentre scorri, quindi anche i repository con centinaia di migliaia di commit si aprono subito.

L'ordine **automatico** tiene insieme i commit di ciascun ramo (come `git log --topo-order`); **per data** li
ordina solo per data.

### Filtri

Sopra la lista c'è la barra dei filtri. I filtri si combinano: un commit compare solo se li passa tutti.

- **Messaggio o SHA**: commit il cui oggetto (la prima riga del messaggio) contiene tutte le parole scritte,
  senza badare alle maiuscole. Se scrivi almeno 4 cifre esadecimali trovi anche il commit con lo SHA che inizia
  così. Per cercare nel corpo del messaggio usa la scheda **Ricerca**.
- **Autore**: solo i commit di un autore.
- **Branch**: solo i commit raggiungibili dal branch scelto (anche remoto) o da HEAD. È l'unico filtro che lascia
  visibile il grafo.
- **File o cartella**: scrivi un percorso dalla radice del repo (per esempio `src/main.rs` o `docs`) e premi
  Invio. Restano i commit che l'hanno modificato, in qualunque branch. Nei repository grandi la ricerca può
  richiedere qualche secondo; intanto compare un indicatore di attesa.

Con i filtri su messaggio, autore o percorso il grafo viene nascosto, perché i commit mostrati non sono uno di
seguito all'altro. La barra di stato indica quanti commit restano su quelli totali. **Azzera filtri** li toglie
tutti. I filtri restano attivi quando la history si aggiorna dopo un commit, un fetch o un checkout.

Un clic su un commit ne mostra il dettaglio nel pannello sotto: autore, data, genitori, messaggio completo e i
file cambiati. Scegli un file per vederne il diff, con l'evidenziazione della sintassi e le parole cambiate
messe in risalto. Per i commit di merge i file sono confrontati con il primo genitore.

#### Anteprima dei file binari

Per immagini, PDF, font e audio, al posto del diff si vedono le versioni **Prima** e **Dopo** affiancate (una sola se
il file è stato aggiunto o eliminato). Vale per i commit, i confronti, gli stash, la history di un file e la working
copy, per file fino a 64 MB.

| Tipo | Formati | Cosa si vede |
|---|---|---|
| Immagini | PNG, JPEG, GIF, WebP, BMP, ICO, TIFF, TGA, PNM (PBM, PGM, PPM, PAM) | L'immagine, rimpicciolita se è grande, con le misure. Di GIF e TIFF il primo fotogramma o la prima pagina |
| PDF | PDF senza password | Una pagina alla volta, la stessa per le due versioni: si cambia con le frecce in alto |
| Font | TTF, OTF, TTC, OTC | Un testo di esempio a più grandezze (o i primi caratteri, per i font di icone e simboli), nome, stile e numero di glifi |
| Audio | MP3, WAV, FLAC, OGG, Opus, M4A, AAC, AIFF, WavPack, APE, Musepack, Speex, DSD | Formato, durata e qualità (bitrate, frequenza, canali) |

I file SVG sono testo: se ne vede il diff.

#### Azioni su un commit

Tasto destro su un commit:

- **Nuovo branch da qui…**
- **Cherry-pick nel branch corrente**: riapplica le modifiche del commit sul branch corrente.
- **Revert**: crea un nuovo commit che annulla le modifiche di quello scelto. Cherry-pick e revert non sono
  disponibili sui commit di merge.
- **Rebase del branch corrente su questo…**
- **Confronta con HEAD** e, se un altro commit è selezionato, **Confronta con il commit selezionato** (vedi
  [Confronto](#confronto)).
- **Copia SHA**
- **Salva come patch…** e **Copia come patch**: il commit come testo in formato `git format-patch`, da applicare
  in un altro repository (vedi [Patch](#patch)).
- **Bisect: trova dove è nato un problema…** (vedi [Bisect](#bisect)).

## Confronto

La scheda **Confronto** mostra le differenze tra due branch, tag o commit qualsiasi. Si apre:

- dal menu **Repository → Confronta branch o commit…** o dalla command palette;
- col tasto destro su un branch locale, un branch remoto o un tag: **Confronta con** *branch corrente*;
- col tasto destro su un commit della history: **Confronta con HEAD**, oppure selezioni un commit, fai tasto destro
  su un altro e scegli **Confronta con il commit selezionato**.

In cima alla scheda scegli i due lati, **Da** e **A**: scrivi un branch, un tag, uno SHA (anche abbreviato) o
un'espressione come `HEAD~3`, oppure sceglilo dal menu ▾. **⇄** scambia i lati. Invio o **Confronta** aggiornano
il confronto (anche quando i branch nel frattempo sono andati avanti).

- **Dal punto di divergenza** (attivo all'inizio): mostra solo le modifiche fatte sul lato *A* dopo che le due
  storie si sono separate, come in una pull request (`git diff Da...A`). Spento: tutte le differenze tra i due
  stati, comprese quelle arrivate nel frattempo sul lato *Da* (`git diff Da A`).
- A sinistra: i commit presenti **solo in A** e **solo in Da** (al massimo 500 per lato); un clic su un commit lo
  mostra nella history. Sotto, i file che cambiano: scegline uno per vederne il diff.

## History di un file e blame

Dal dettaglio di un commit o dalla working copy, con un file selezionato:

- **History del file** apre la scheda *File* con i commit che hanno modificato quel file; scegli un commit per
  vedere come lo ha cambiato.
- **Blame** mostra per ogni riga del file il commit e l'autore che l'hanno modificata per ultimi. Aperto da un
  commit mostra il file com'era in quel commit; dalla working copy, com'è nell'ultimo commit.

## Branch

- **Nuovo branch da HEAD**: crea un branch dal commit corrente; con *Passa al nuovo branch* fa anche il checkout.
- **Doppio clic** su un branch locale per passarci (checkout).
- Se git rifiuta il checkout (tipicamente: modifiche locali che verrebbero sovrascritte) si apre una finestra con
  l'errore e, se ci sono modifiche, il pulsante **Stash e checkout**: mette tutto in uno stash (anche i file non
  tracciati) e cambia branch. Lo stash resta nell'elenco STASH, da riapplicare quando serve.
- Tasto destro su un branch:
  - **Checkout**
  - **Confronta con** *branch corrente* (vedi [Confronto](#confronto))
  - **Nuovo branch da qui…**
  - **Merge nel branch corrente**
  - **Rebase del corrente su questo…**
  - **Rinomina…**
  - **Elimina…**: elimina il branch locale; quello remoto non viene toccato. Se il branch non è unito serve
    *Elimina anche se non è unito*.

Harmonia rifiuta i nomi che git non accetta (spazi, `..`, `~`, `^`, `:` e simili) prima ancora di provarci.

## Remote

La sezione **REMOTES** della barra laterale elenca i remote del repository, ciascuno con i suoi branch. Un
repository può avere più remote: per esempio `origin` per il tuo fork e `upstream` per il progetto originale.

- **+** accanto a *REMOTES* (o **Repository → Aggiungi remote…**): nome e URL del nuovo remote. Con *Fetch dopo
  l'aggiunta* Harmonia ne scarica subito i branch.
- Tasto destro su un remote:
  - **Fetch di questo remote**: scarica le novità solo da quel remote;
  - **Modifica URL…**: URL di fetch e, se serve, un URL di push diverso (vuoto = uguale a quello di fetch);
  - **Rinomina…**;
  - **Rimuovi…**: toglie il remote e i suoi branch remoti. I branch locali che lo seguivano restano, ma senza
    upstream.
- Doppio clic su un branch remoto, o tasto destro → **Checkout (crea branch locale)**: crea il branch locale che
  lo segue e ci passa. Dal tasto destro anche *Nuovo branch da qui…* e *Merge nel branch corrente*.

Per aggiungere lo stesso remote a tutti i repository di un workspace c'è l'operazione di massa
[Aggiungi remote](operazioni-di-massa.md#aggiungi-remote).

## Tag

**Repository → Nuovo tag…** (o il **+** accanto a TAGS nella barra laterale) crea un tag sul commit corrente: con
un messaggio il tag è annotato, senza è leggero. Con *Pubblica il tag sul remote* viene inviato anche a `origin`
(o al primo remote). Per mettere un tag su un commit qualsiasi, tasto destro sul commit nella history →
*Nuovo tag qui…*.

Nella sezione TAGS della barra laterale, un clic su un tag mostra il suo commit nella history; il passaggio del
mouse dice se è annotato o leggero. Dal tasto destro:

- **Checkout**: passa al commit del tag, con HEAD staccato (per lavorarci crea poi un branch).
- **Nuovo branch da qui…**: crea un branch che parte dal tag.
- **Pubblica su origin**: invia il tag al remote.
- **Copia nome**.
- **Elimina…**: elimina il tag locale e, se scegli *Elimina anche su origin*, anche quello sul remote. Chi ha già
  scaricato il tag lo conserva.

Lo stesso *Elimina il tag…* è nel menu del commit nella history, per ogni tag che punta a quel commit.

## Fetch, pull e push

Dalla toolbar, con un repository aperto:

- **Fetch** (Ctrl+Shift+F): scarica le novità da tutti i remote senza toccare i tuoi file.
- **Pull** (Ctrl+Shift+L): integra le novità del remote nel branch corrente. La modalità proposta si sceglie
  nelle [Impostazioni](personalizzazione.md#git). Puoi scegliere tra
  - *Merge*: crea un commit di merge se le storie sono divergenti;
  - *Rebase*: riapplica i tuoi commit locali sopra quelli remoti;
  - *Solo fast-forward*: aggiorna solo se non ci sono commit locali, altrimenti non tocca nulla.
- **Push** (Ctrl+Shift+P): pubblica il branch corrente. Se il branch non ha ancora un upstream, Harmonia lo
  imposta; con più remote scegli su quale. **Forza** usa `--force-with-lease`: sovrascrive il branch remoto, ma git rifiuta l'operazione se
  qualcun altro lo ha aggiornato dopo il tuo ultimo fetch.

L'avanzamento compare nella barra di stato; a operazione finita l'esito arriva come notifica in basso a destra,
che sparisce da sola dopo qualche secondo (passaci sopra col mouse per trattenerla, cliccala per chiuderla). Se
l'operazione fallisce si apre invece il report con l'errore completo. Se l'autenticazione non riesce, Harmonia mostra il messaggio di git:
le credenziali si configurano come per il terminale (credential manager, agente SSH).

## Merge, rebase, cherry-pick e revert in corso

Se un'operazione si ferma per dei conflitti, in cima alla vista compare una barra con lo stato:

- risolvi i conflitti nella [Working copy](working-copy.md#conflitti);
- poi **Continua**;
- durante un rebase o un cherry-pick puoi anche **Saltare** il commit corrente;
- **Annulla operazione…** riporta il repository a com'era prima di iniziare.

Il rebase riscrive i commit: se il branch era già pubblicato servirà un push forzato, e chi lo usa dovrà
riallinearsi.

## Bisect

Il bisect trova il commit che ha introdotto un problema, provando pochi commit invece di tutti.

1. Tasto destro su un commit vecchio in cui il problema **non** c'era: **Bisect: trova dove è nato un problema…**.
   HEAD è il commit con il problema. Prima servono una working copy senza modifiche (fai un commit o uno stash).
2. Git porta la working copy su un commit a metà strada (HEAD staccato). In cima alla vista una barra dice quale
   commit provare e quanti passi mancano, circa.
3. Prova il programma e scegli **Buono** (il problema non c'è) o **Cattivo** (c'è). **Salta** serve per un commit
   che non si può provare, per esempio perché non compila.
4. Quando git ha finito la barra mostra il primo commit con il problema. **Mostra nella history** lo seleziona.
5. **Termina bisect…** riporta la working copy dove era prima di iniziare.

Durante il bisect, col tasto destro su un commit della history puoi anche segnarlo direttamente come buono o
cattivo.

## Patch

- **Salvare un commit come patch**: tasto destro sul commit, **Salva come patch…** (o **Copia come patch** per
  incollarla, per esempio in una mail o in una chat).
- **Applicare una patch**: menu **Repository → Applica patch…** (anche dalla command palette) e scegli il file.
  Una patch salvata da Harmonia o con `git format-patch` diventa un commit con l'autore e il messaggio
  originali. Un diff semplice (`.diff`, `git diff`) modifica solo i file, senza commit. Se la patch va in
  conflitto compare la barra dell'operazione in corso, come per un cherry-pick: risolvi, poi **Continua**,
  **Salta** o **Annulla operazione…**.

## Submodule

Se il repository ha dei submodule, nella barra laterale compare la sezione **SUBMODULES** con uno per riga:

- senza note: il submodule è sul commit registrato da questo repository;
- **commit diverso**: nel submodule è in checkout un altro commit (per esempio dopo un pull fatto dentro il
  submodule, o dopo un checkout nel repository principale);
- **non inizializzato**: il submodule non è ancora stato scaricato, come succede subito dopo un clone.

Il tooltip mostra l'URL, il commit registrato e quello in checkout. Un clic apre il submodule come repository.
Tasto destro: **Apri come repository**, **Inizializza e aggiorna** (lo scarica se serve e lo porta sul commit
registrato, insieme ai suoi submodule) e **Copia percorso**. Il pulsante accanto al titolo della sezione fa lo
stesso per tutti i submodule.

Harmonia non controlla se dentro un submodule ci sono file modificati: per vederlo aprilo come repository.

## Stash

**Stash** nella toolbar (Ctrl+Shift+S) mette da parte le modifiche e riporta i file all'ultimo commit. Puoi
aggiungere una descrizione, includere i file non tracciati e scegliere solo alcuni file.

Gli stash compaiono nella colonna di sinistra. Per ciascuno:

- **Mostra**: le modifiche salvate;
- **Applica**: le riporta nei file lasciando lo stash;
- **Applica ed elimina**: le riporta e cancella lo stash;
- **Elimina…**: lo cancella senza applicarlo (le modifiche salvate vanno perse).
