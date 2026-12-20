# Working copy

La scheda **Working copy** di un repository (Ctrl+2) mostra le modifiche non ancora committate e serve a
preparare i commit.

## Liste dei file

- **Non in stage**: file modificati, aggiunti, eliminati o non tracciati che non faranno parte del prossimo commit.
- **In stage**: file pronti per il commit.

Un clic su un file mostra il diff a destra, con l'evidenziazione della sintassi. Per spostare i file:

- il pulsante **+** accanto a un file lo mette in stage, **−** lo toglie;
- **Stage tutto** / **Unstage tutto** in cima alle liste agiscono su tutti i file.

**Più file insieme**: Ctrl+clic aggiunge o toglie un file dalla scelta, Maiusc+clic sceglie un intervallo (sempre
nella stessa lista). Con la tastiera: ↑ ↓ per spostarsi tra i file, Maiusc+↑ ↓ per estendere la scelta, Ctrl+A
per tutti i file della lista, Esc per tornare a un solo file. Con più file scelti i pulsanti in cima alla lista
diventano **Stage selezionati**, **Unstage selezionati** e **Scarta selezionati…**; anche **+**, **−** e
*Scarta modifiche…* su uno dei file scelti agiscono su tutti. Il diff mostra l'ultimo file cliccato.

Tasto destro su un file per **History del file**, **Blame** e, per i file non in stage, **Scarta modifiche…**.
**Scarta…** in cima alla lista *Non in stage* scarta tutte le modifiche non in stage.

## Ignorare file

Tasto destro su un file **non tracciato** → **Ignora**:

- **Solo** *nome del file*: ignora quel file (o quella cartella);
- **Tutti i file .*estensione***: per esempio tutti i `.log`;
- **Tutta la cartella** *cartella*`/`.

La regola viene aggiunta al **`.gitignore`** in un editor dove puoi controllarla e correggerla prima di
**Salva**. L'editor si apre anche da **Repository → Modifica .gitignore…** o dalla command palette. In alto
scegli quale file modificare:

- **`.gitignore`** alla radice del repository: entra nei commit e vale per chiunque cloni il repository (ricorda
  di fare stage e commit del file);
- **`.git/info/exclude`**: vale solo per la tua copia del repository e non entra nei commit, utile per file
  personali (configurazioni locali, appunti).

Una regola per riga: `*.log` per estensione, `build/` per una cartella, `/config.local` solo alla radice,
`!tieni.log` per un'eccezione, `#` per i commenti. I file già tracciati non vengono ignorati: per smettere di
tracciarli vanno prima rimossi dall'index.

## Staging di blocchi e righe

Nel diff di un file puoi mettere in stage solo una parte delle modifiche:

- ogni blocco di modifiche ha i pulsanti **Stage blocco** (o **Unstage blocco**) e **Scarta blocco…**;
- per singole righe, fai clic su una riga per sceglierla e Maiusc+clic per un intervallo, poi **Stage righe**,
  **Unstage righe** o **Scarta righe…**. **Deseleziona** azzera la scelta.

I file binari, molto grandi o le cartelle si gestiscono solo per intero. Di immagini, PDF, font e
audio si vede l'[anteprima](repository.md#anteprima-dei-file-binari).

## Commit

Sotto le liste:

- **Oggetto**: la riga di riepilogo. Harmonia avvisa se supera i 72 caratteri.
- **Descrizione** (facoltativa): il resto del messaggio.
- **Amend**: sostituisce l'ultimo commit invece di crearne uno nuovo; il messaggio dell'ultimo commit viene
  caricato per modificarlo.
- **Sign-off**: aggiunge la riga `Signed-off-by` al messaggio.

Accanto al titolo COMMIT:

- **Recenti**: i messaggi degli ultimi commit del branch, da riusare così come sono o da modificare.
- **Co-autore**: aggiunge in fondo al messaggio la riga `Co-authored-by: Nome <email>` per chi ha lavorato al
  commit con te; GitHub e GitLab mostrano anche questa persona come autrice. Il menu elenca prima i co-autori
  **salvati**, poi chi ha fatto commit nel repository; si può cercare per nome o email.
  - **Nuovo co-autore…** apre una finestra in cui scrivere nome ed email, per chi non ha mai fatto commit nel
    repository. **Salva e aggiungi** lo salva nelle impostazioni, così compare in tutti i repository, e lo
    aggiunge al messaggio. Perché il commit compaia sul profilo GitHub o GitLab della persona, l'email deve
    essere una di quelle del suo account.
  - Per togliere un co-autore salvato: clic destro sul nome → **Dimentica**.

Se nella configurazione di git c'è un modello di commit (`commit.template`), il messaggio vuoto parte da quel
testo, senza le righe di commento che iniziano con `#`. Finché il messaggio è uguale al modello il commit resta
disabilitato, come fa git.

**Commit** (Ctrl+Invio) crea il commit con i file in stage. Il commit passa da `git commit`: gli hook del
repository vengono eseguiti e, se nella configurazione di git è attiva la firma (GPG o SSH), il commit viene
firmato. Se un hook fallisce, Harmonia ne mostra l'output.

Puoi passare a un altro repository con un messaggio scritto a metà o un commit in corso: il messaggio si ritrova
tornando, e un eventuale errore compare comunque. Harmonia chiede conferma prima di uscire se c'è un messaggio
non ancora usato.

Il commit non è possibile finché ci sono conflitti da risolvere.

## Scartare le modifiche

**Scarta…** riporta i file all'ultimo commit. Prima di procedere Harmonia elenca cosa verrà perso:

- per i file tracciati, le modifiche non in stage;
- i file **non tracciati** vengono **cancellati dal disco**.

L'operazione non si può annullare.

## Conflitti

Dopo un merge, un rebase, un cherry-pick, un pull o l'applicazione di uno stash che va in conflitto, i file
interessati compaiono come **in conflitto**. Per ciascuno puoi:

- **Tutto nostro**: tenere la versione del branch corrente (*ours*);
- **Tutto loro**: tenere la versione che si sta integrando (*theirs*);
- risolvere **blocco per blocco**: per ogni conflitto scegli *Nostra*, *Loro*, *Nostra + loro* o *Loro + nostra*,
  vedendo anche la base comune; quando tutti i blocchi sono decisi, **Salva e segna come risolto**;
- **Apri merge tool**: apre lo strumento configurato in git (`merge.tool`); Harmonia aspetta che venga chiuso;
- modificare il file con il tuo editor e poi **Segna come risolto**: Harmonia controlla che non siano rimasti
  marcatori di conflitto (`<<<<<<<`, `=======`, `>>>>>>>`).

Quando tutti i file sono risolti, torna alla barra dell'operazione in corso e premi **Continua** (vedi
[Repository](repository.md#merge-rebase-cherry-pick-e-revert-in-corso)).
