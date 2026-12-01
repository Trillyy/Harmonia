# Working copy

La scheda **Working copy** di un repository (Ctrl+2) mostra le modifiche non ancora committate e serve a
preparare i commit.

## Liste dei file

- **Non in stage**: file modificati, aggiunti, eliminati o non tracciati che non faranno parte del prossimo commit.
- **In stage**: file pronti per il commit.

Un clic su un file mostra il diff a destra. Per spostare i file:

- il pulsante **+** accanto a un file lo mette in stage, **−** lo toglie;
- **Stage tutto** / **Unstage tutto** in cima alle liste agiscono su tutti i file.

Tasto destro su un file per **History del file**, **Blame** e, per i file non in stage, **Scarta modifiche…**.
**Scarta…** in cima alla lista *Non in stage* scarta tutte le modifiche non in stage.

## Staging di blocchi e righe

Nel diff di un file puoi mettere in stage solo una parte delle modifiche:

- ogni blocco di modifiche ha i pulsanti **Stage blocco** (o **Unstage blocco**) e **Scarta blocco…**;
- per singole righe, fai clic su una riga per sceglierla e Maiusc+clic per un intervallo, poi **Stage righe**,
  **Unstage righe** o **Scarta righe…**. **Deseleziona** azzera la scelta.

I file binari, molto grandi o le cartelle si gestiscono solo per intero.

## Commit

Sotto le liste:

- **Oggetto**: la riga di riepilogo. Harmonia avvisa se supera i 72 caratteri.
- **Descrizione** (facoltativa): il resto del messaggio.
- **Amend**: sostituisce l'ultimo commit invece di crearne uno nuovo; il messaggio dell'ultimo commit viene
  caricato per modificarlo.
- **Sign-off**: aggiunge la riga `Signed-off-by` al messaggio.

**Commit** (Ctrl+Invio) crea il commit con i file in stage. Il commit passa da `git commit`: gli hook del
repository vengono eseguiti e, se nella configurazione di git è attiva la firma (GPG o SSH), il commit viene
firmato. Se un hook fallisce, Harmonia ne mostra l'output.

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
