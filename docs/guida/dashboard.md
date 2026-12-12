# Dashboard

La dashboard mostra lo stato di tutti i repository del workspace. Si apre con un clic sul nome del workspace
nella barra laterale (Ctrl+D). In alto ci sono tre schede: **Stato**, **Ricerca** e **Timeline**.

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

- **Colonne**: tasto destro sull'intestazione per mostrarle o nasconderle; le larghezze si cambiano trascinando
  il bordo dell'intestazione. Le scelte vengono ricordate per workspace.
- **Ordinamento**: clic sull'intestazione di una colonna.
- **Filtro**: il campo di ricerca filtra per nome, branch o tag del repository (con più parole devono comparire
  tutte). Se nessun repository corrisponde, *Azzera filtro* lo svuota.
- **Doppio clic** su una riga apre il repository.

## Selezione

Ctrl+clic e Maiusc+clic selezionano più repository. *Tutti* (o Ctrl+A, fuori dai campi di testo) seleziona i
repository visibili, con il filtro applicato; *Nessuno* azzera la selezione.

Con una selezione attiva, Fetch All, Pull All, Push All e le [operazioni di massa](operazioni-di-massa.md)
agiscono solo sui repository selezionati; senza selezione agiscono su quelli visibili, cioè su tutto il workspace
se non c'è un filtro.

## Ricerca

Cerca nei commit di tutti i repository del workspace per oggetto, autore, SHA o ID di un ticket (per esempio
`JIRA-123`). I risultati arrivano mentre scrivi, dal più recente; in cima c'è il numero totale.

| Scrivi | Trova |
|---|---|
| `fix login` | commit con *entrambe* le parole, in qualsiasi ordine, nell'oggetto o nell'autore |
| `"remote helper"` | la frase esatta |
| `author:ada` | solo i commit di un autore che contiene «ada» |
| `repo:pagamenti` | solo nei repository il cui nome contiene «pagamenti» |
| `sha:3f2a9c` | solo i commit il cui SHA inizia così (anche senza `sha:` una sequenza esadecimale vale come SHA) |

Si possono combinare: `JIRA-123 author:ada repo:pagamenti`. Maiuscole e minuscole non contano.

- Alla prima apertura Harmonia indicizza i commit in background; nel frattempo la ricerca usa la parte già pronta.
- Con il check **Cerca anche nel corpo dei messaggi** attivo, a ogni pausa di digitazione si cerca anche nel
  testo completo dei messaggi (tutte le parole, rispettando `author:` e `repo:`); i risultati compaiono in una
  seconda lista. È più lento, perché interroga ogni repository con `git log --grep`: se riprendi a scrivere, la
  ricerca in corso viene interrotta.
- Doppio clic su un risultato apre il commit nel suo repository.

## Timeline

Tutti i commit dei repository del workspace in un'unica lista ordinata per data: utile per vedere cosa è
cambiato nel progetto, per esempio dopo un fetch. All'apertura mostra gli ultimi 7 giorni; con i calendari
**Da** e **A** scegli un altro intervallo (estremi inclusi, nell'ora locale del computer, come tutte le date dell'app). Più la data
*Da* è lontana, più commit vanno letti. La lista si aggiorna da sola quando cambiano i ref dei repository.
Doppio clic per aprire un commit. Si apre anche con Ctrl+T.
