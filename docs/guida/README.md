# Guida di Harmonia

Harmonia è un client Git desktop pensato per chi lavora su molti repository insieme, per esempio un'architettura
a microservizi. Raggruppa i repository in **workspace**, ne mostra lo stato in una dashboard e permette di
eseguire le operazioni comuni su tutti in una volta, con anteprima. Per il singolo repository offre history con
grafo, diff, staging per righe, commit, branch, merge, rebase e risoluzione dei conflitti.

## Indice

1. [Installazione](installazione.md)
2. [Primi passi](primi-passi.md): workspace, repository, layout della finestra
3. [Dashboard](dashboard.md): stato dei repository, filtri, ricerca e timeline
4. [Repository](repository.md): history, commit, branch, remote, tag, stash, merge e rebase
5. [Working copy](working-copy.md): staging, commit, scarto delle modifiche, conflitti
6. [Operazioni di massa](operazioni-di-massa.md): fetch, pull, push, branch, commit, tag e comandi su più repo
7. [Impostazioni e personalizzazione](personalizzazione.md): impostazioni, temi, editor dei temi, font, lingua, scorciatoie
8. [Riferimento](riferimento.md): scorciatoie, manifest `harmonia.toml`, file e cartelle

## In breve

- Harmonia legge i repository direttamente e usa la CLI `git` installata per tutto ciò che scrive o va in rete.
  Autenticazione, chiavi SSH, credential manager, hook e firma dei commit funzionano quindi come da terminale.
- Le operazioni su più repository mostrano sempre un'anteprima di cosa succederà in ciascuno prima di partire.
- **Ctrl+K** apre la command palette: da lì si raggiunge ogni azione, workspace, repository o tema.
- Su macOS, dove questa guida dice Ctrl si intende Cmd.
