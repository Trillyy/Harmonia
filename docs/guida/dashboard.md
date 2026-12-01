# Dashboard

La dashboard mostra lo stato di tutti i repository del workspace. Si apre con un clic sul nome del workspace
nella barra laterale (Ctrl+0). In alto ci sono tre schede: **Stato**, **Ricerca** e **Timeline**.

## Stato

Ogni riga è un repository, con queste colonne:

| Colonna | Contenuto |
|---|---|
| Repo | Nome del repository |
| Branch | Branch corrente, oppure il commit se l'HEAD è staccato |
| Stato | *pulito*, numero di file modificati, conflitti, operazione in corso (merge, rebase…) |
| Sync | Commit da pubblicare (↑) e da scaricare (↓) rispetto all'upstream; *nessun upstream* se il branch non ne ha |
| Ultimo fetch | Quanto tempo fa sono state scaricate le novità dal remote |
| Ultimo commit | Data e oggetto dell'ultimo commit |

Lo stato si aggiorna da solo quando i file cambiano. Le stesse indicazioni compaiono come badge nella barra
laterale: ↑ da pubblicare, ↓ da scaricare, `*` modifiche locali, ⚠ conflitti.

- **Colonne**: dal menu *Colonne* puoi mostrarle o nasconderle; le larghezze si cambiano trascinando il bordo
  dell'intestazione. Le scelte vengono ricordate per workspace.
- **Ordinamento**: clic sull'intestazione di una colonna.
- **Filtri**: il campo di ricerca filtra per nome, branch o tag del repository; i pulsanti *Con modifiche*,
  *Indietro*, *Avanti* e *Problemi* mostrano solo i repository in quella situazione.
- **Doppio clic** su una riga apre il repository.

## Selezione

Ctrl+clic e Maiusc+clic selezionano più repository. *Tutti* seleziona i repository visibili (con i filtri
applicati), *Nessuno* azzera la selezione.

Con una selezione attiva, Fetch All, Pull All, Push All e le [operazioni di massa](operazioni-di-massa.md)
agiscono solo sui repository selezionati; senza selezione agiscono su tutto il workspace.

## Ricerca

Cerca nei commit di tutti i repository del workspace per oggetto, autore, SHA o ID di un ticket (per esempio
`JIRA-123`). I risultati arrivano mentre scrivi.

- Alla prima apertura Harmonia indicizza i commit in background; nel frattempo la ricerca usa la parte già pronta.
- **Cerca anche nel corpo dei messaggi** cerca anche nel testo completo dei messaggi. È più lento, perché
  interroga ogni repository con `git log --grep`.
- Doppio clic su un risultato apre il commit nel suo repository.

## Timeline

Tutti i commit dei repository del workspace in un'unica lista ordinata per data: utile per vedere cosa è
cambiato nel progetto, per esempio dopo un fetch. Si può limitare alle ultime 24 ore, agli ultimi 7 o 30 giorni.
Doppio clic per aprire un commit. Si apre anche con Ctrl+T.
