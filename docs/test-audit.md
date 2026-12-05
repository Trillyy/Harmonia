# Audit dei test

Registro degli audit periodici (PLAN.md §7): cosa è stato coperto, cosa è stato lasciato scoperto e perché.

## Audit M7 — 2026-12-05

Audit di fine milestone. Copre M7 (remote multipli, impostazioni, opzioni del diff) e le funzioni aggiunte dopo:
reset, rebase interattivo, reflog e annulla, filtri della history, bisect, patch, submodule, identità del
workspace. Nessuna di queste aveva test permanenti. Esito: **117 test** (19 nuovi, 2 estesi), tutti verdi;
`clippy --all-targets --all-features`, `fmt --check` e `cargo deny check` puliti. Nessun bug trovato.

### Aggiunti o estesi

| Area | Verifiche | Perché |
|---|---|---|
| Reset (`harmonia-git/tests/history_rewrite.rs`) | soft (modifiche in stage), mixed (nei file), hard (file e stage al commit, modifiche locali perse), keep (salva una modifica a un file non toccato, rifiuta senza spostare il branch se toccherebbe un file modificato) | Distruttivo: un modo sbagliato perde lavoro |
| Rebase interattivo (stesso file) | `rebase_commits` dal più recente con la base; riordino, reword su più righe, fixup, drop in un solo piano; dalla radice (`--root`) con squash; piani rifiutati (squash in testa, messaggio vuoto, base non antenata, oltre il limite) senza toccare il branch; conflitto → rebase in corso, annulla → branch com'era | Riscrive la storia con una todo generata e messaggi passati da file: la parte più fragile dell'app |
| Reflog per «Annulla» (stesso file) | voce del branch con azione e punta precedente dopo commit, amend e rebase (una voce sola); catena delle voci coerente; reset keep alla punta precedente; riferimento senza reflog → lista vuota | «Annulla ultima operazione» decide dove riportare il branch da questi dati |
| Bisect (`harmonia-git/tests/advanced.rs`) | da 8 commit trova il primo cattivo in al più 3 passi; il commit in prova è HEAD; termina → di nuovo su `main` alla punta; skip e giudizio su un commit esplicito | L'esito si legge dall'output di git (in inglese forzato): un cambio di formato lo romperebbe |
| Patch (stesso file) | `format-patch` in formato email; applicata in un altro repo diventa un commit con oggetto e autore originali; diff semplice → solo file, riapplicarlo è un errore; conflitto → `am` in corso, annulla → HEAD invariato | Scrive commit in un repo da un file esterno |
| Filtri della history (`harmonia-git/tests/backend.rs`) | visita da `HEAD`, da un altro branch, errore su revisione inesistente; commit che toccano una cartella in tutti i branch, un file con spazi nel percorso (e `/` finale), nessun glob | Il filtro per branch ricarica la history con punte diverse; il percorso passa per una pathspec letterale |
| Filtri della history, UI (`harmonia-ui/src/history_filter.rs`, test unitari) | parole tutte presenti senza maiuscole anche fuori dall'ASCII, prefisso SHA da 4 cifre; righe ricalcolate se cambiano i criteri e aggiunte in coda mentre arrivano commit; autore assente; percorso pronto o fallito; 200.000 righe confrontate su più frame, in ordine; «azzera» chiede di ricaricare solo se c'era un branch | Confronto incrementale con tetto di tempo per frame: un errore mostra righe sbagliate o perde quelle in arrivo |
| Submodule (`harmonia-git/tests/backend.rs`) | non inizializzati dopo un clone (URL e commit registrato letti, nessun checkout); aggiornati; commit diverso dopo un pull dentro il submodule; dopo `deinit` di nuovo non inizializzato; aggiornamento di uno solo (percorso con spazio) e di tutti; repo senza submodule → lista vuota | Lo stato si ricava da gix: la prima versione confondeva il commit registrato con quello in checkout (trovato durante lo sviluppo) |
| Remote (`harmonia-git/tests/working_copy.rs`, M7) | aggiunta e nome duplicato; fetch da un remote solo; checkout di un branch remoto con due remote (tracking corretto); URL di push separato da quello di fetch; rinomina (il tracking segue); rimozione (via anche i branch remoti), rimuovere due volte è un errore | Voce dell'audit M7 |
| Opzioni del diff (stesso file, M7) | contesto 10 → un blocco, 1 → tre, 0 portato a 1; con spazi ignorati la riga solo re-indentata sparisce; stage di righe da due blocchi diversi con contesto 1 | `git apply` riceve hunk con meno contesto del solito; voce dell'audit M7 |
| «Aggiungi remote» di massa (`harmonia-workspace/tests/coordinated.rs`, M7) | aggiunto con URL dal modello; saltato se esiste (URL non sovrascritto); URL inesistente → aggiunto ma fetch fallito, riportato come errore; cartella assente; senza fetch con `{name}` | Errori parziali: voce dell'audit M7 |
| Identità del workspace (stesso file) | scritta in `.git/config`, il report dice quella di prima; saltata se uguale; il clone con identità la riceve; validità di nome ed email | Scrive nella configurazione dei repo |
| Impostazioni vecchie (`harmonia-store/tests/settings.rs`, esteso, M7) | un `settings.toml` com'era a M6 (senza le sezioni general, git, diff, network, bulk) mantiene tema, zoom, job, layout, scorciatoie e comandi recenti; le sezioni nuove prendono i default | Un file scartato per intero farebbe perdere le preferenze all'aggiornamento; voce dell'audit M7 |
| Workspace salvati (`harmonia-workspace/tests/workspace.rs`, esteso) | identità nel roundtrip; un file senza identità si legge | Formato su disco cambiato |

### Lasciati scoperti, di proposito

| Area | Motivo |
|---|---|
| UI di bisect, patch, submodule e identità (banner, dialoghi, menu, dialoghi nativi dei file) | Glue di interfaccia sopra operazioni ora coperte; non verificata a schermo in questo audit |
| `git submodule update` che scarica da un URL | Con URL locali git lo blocca (`protocol.file.allow`), il backend giustamente non lo cambia; il test copre l'aggiornamento senza download e lo stato |
| Bisect con soli commit saltati («could be any of») | git esce con errore e il messaggio arriva così com'è all'utente; caso raro |
| Ricerca del percorso annullata a metà | Stesso meccanismo di annullamento di `grep_log`, già usato dalla Ricerca |
| `cargo llvm-cov` | Non installato, come negli audit precedenti; mappa della copertura fatta per area |

## Audit M6 — 2026-12-01

Audit di fine milestone. Le parti di M6 con logica (letture limitate, aggiornamento dell'indice, palette, lingua)
erano già state verificate durante la milestone (voci qui sotto); questo audit copre il resto: packaging,
documentazione e un controllo complessivo. Esito: **96 test** (1 nuovo), tutti verdi; `clippy --all-targets
--all-features`, `fmt --check` e `cargo deny check` (advisories, bans, licenses, sources) puliti; avvio della
build release senza avvisi nel log, primo frame 178–200 ms.

### Aggiunti

| Area | Verifiche | Perché |
|---|---|---|
| Esempio di tema della guida (`harmonia-theme/tests/themes.rs`, `user_guide_example_inherits_through_two_levels`) | il TOML di `docs/guida/personalizzazione.md` si carica senza diagnostica; catena su due livelli (utente → nord → harmonia-dark): la palette del figlio arriva ai token definiti in harmonia-dark (`ui.accent`, lane con `$accent`), il resto viene da nord | La guida promette questo comportamento agli utenti; prima l'ereditarietà era testata su un solo livello |

### Verificato a mano

- **Pacchetti Windows** (`cargo packager`): setup NSIS e MSI costruiti. Setup installato in modo silenzioso
  (`/S`): voce in App installate e nel menu Start, l'app installata si avvia e carica la dashboard; disinstallato:
  programma e collegamenti rimossi, `cache` e `data` di Harmonia (stessa cartella) lasciati intatti.
- **Setup in italiano**: prima pagina catturata a schermo con testi, icona e immagine laterale di Harmonia.
- **Icona** dell'eseguibile (risorse Windows) e della finestra, catturate a schermo.
- **Workflow di rilascio**: il controllo tag/versione accetta `v0.1.0` e rifiuta `v0.2.0` con la versione 0.1.0.
- **Guida utente**: ogni pagina confrontata con il codice; corretti colonne della dashboard, nomi dei pacchetti,
  comandi sui file della working copy, anteprima dei temi (solo nella palette) e controlli delle scorciatoie.
  L'esempio di manifest della guida è coperto da `manifest_resolves_paths_and_reports_missing_repos`.

### Lasciati scoperti, di proposito

| Area | Motivo |
|---|---|
| Pacchetti macOS e Linux, workflow `release.yml` | Non costruibili da Windows; si verificano alla prima esecuzione del workflow, dopo il primo push con un remote |
| MSI installato | Richiede permessi di amministratore; il pacchetto è costruito da WiX senza errori e contiene lo stesso eseguibile del setup NSIS |
| Errori dei crate di dominio in inglese | Cambiare la lingua globale in un test renderebbe instabili gli altri test dello stesso processo, che confrontano i testi italiani; verificato a schermo durante la milestone. Se servirà, un file di test dedicato (processo separato) |
| `app/build.rs`, icona della finestra | Glue di build: un errore blocca la compilazione o compare a schermo |
| `cargo llvm-cov` | Non installato, come negli audit precedenti; mappa della copertura fatta per area |

## Verifica M6, command palette e i18n — 2026-12-01

Esito: **95 test** (6 nuovi), tutti verdi; clippy pulito.

| Area | Verifiche | Perché |
|---|---|---|
| Ricerca della palette (`harmonia-ui/src/command_palette.rs`, test unitari) | sottosequenze senza maiuscole anche fuori dall'ASCII, parole in ordine; inizi di parola e lettere consecutive prima di quelle sparse; parità → ordine originale; recenti in cima e limitati a 5 | Ordinamento non banale: un peso sbagliato rende la palette inutile |
| Lingua (`harmonia-i18n`) | codici di lingua (`it-IT`, `en_US.UTF-8`, sconosciuti); il cambio di lingua cambia i testi | Lettura dell'impostazione e della lingua di sistema |

Verificato a schermo: palette (comandi con scorciatoie, ricerca di repo, anteprima di un tema sulla selezione con
ripristino), interfaccia in inglese inclusi gli esiti prodotti da `harmonia-workspace`.

Lasciati scoperti, di proposito: i ~600 testi uno per uno (la completezza la garantisce il compilatore: ogni metodo
ha entrambe le lingue); i test di dominio confrontano i testi italiani, la lingua predefinita nei test.

## Verifica M6, performance — 2026-12-01

Audit parziale, limitato alle ottimizzazioni di M6; quello completo arriva a fine milestone. Esito: **89 test**
(2 nuovi e 2 estesi), tutti verdi; clippy pulito.

### Aggiunti o estesi

| Area | Verifiche | Perché |
|---|---|---|
| Letture limitate (`harmonia-workspace/tests/jobs.rs`, `limited_bulk_caps_parallelism_keeps_order_and_can_be_cancelled`) | `Bulk::start_limited` con runner da 8 e limite 2: mai più di 2 repo insieme, partenza in ordine FIFO, tutti completati; con l'annullamento i repo ancora in coda risultano saltati e la catena delle corsie si chiude | Concorrenza scritta a mano (ogni repo finito accoda il successivo): un errore bloccherebbe la dashboard o ignorerebbe l'annullamento |
| Status sequenziale (`harmonia-git/tests/backend.rs`, `status_matches_git_short_status`) | `status_sequential` dà lo stesso `RepoStatus` di `status` | La dashboard usa la variante sequenziale: deve restare equivalente |
| Aggiornamento dell'indice (`outdated_index_is_refreshed_in_background`) | file riscritti con lo stesso contenuto: lo status non riporta modifiche e `.git/index` viene riscritto in background; verificato che il test fallisce con il refresh disattivato | Scrittura su `.git` partita da una lettura: deve avvenire davvero e non cambiare lo status |
| Commit raggiungibili solo da tag (`log_includes_tag_only_commits_once`, già in M6) | in tutti gli ordini, una sola volta, come `git rev-list --all` | La seconda visita dei tag poteva perdere o duplicare commit |

### Misurato

Vedi PLAN.md §4.5 (tabella delle misure). Problema trovato e risolto: indice "racy" dopo un clone, status di `gix`
3–4 volte più lento finché nessuno riscrive l'indice; ora lo aggiorna Harmonia in background (dashboard di 20 repo
1,1 → 0,45 s). Memoria a riposo con 20 repo: 97–112 MB.

### Lasciati scoperti, di proposito

| Area | Motivo |
|---|---|
| Costante `SNAPSHOT_PARALLELISM` della dashboard | Valore di taratura, verificato con `dashboard_bench` |
| Limite di 30 s tra due refresh dello stesso repo | Protezione contro i cicli; verificarla richiederebbe di attendere o di iniettare l'orologio |

## Audit M5b — 2026-12-01

Esito: **86 test** (5 nuovi, più l'estensione di due esistenti), tutti verdi; clippy (tutte le feature), fmt e
cargo-deny puliti; nessun `Color32::from_*` fuori da `harmonia-theme`.

### Aggiunti o estesi

| Area | Verifiche | Perché |
|---|---|---|
| Temi integrati (`harmonia-theme/tests/themes.rs`) | i 10 temi si caricano senza diagnostica e sono completi; contrasto WCAG AA di testo, stato, ref, lane **e testo sopra l'accento** su tutti i temi, con le stesse regole della scheda Contrasto dell'editor (`edit::contrast_report`) | Il test ha trovato due problemi reali in Solarized Dark (testo base sulle superfici, testo sull'accento), corretti |
| Temi di sintassi (`harmonia-syntax/tests/highlight.rs`) | ogni tema integrato indica un tema di sintassi esistente | Un nome sbagliato ricadrebbe in silenzio sul tema di riserva |
| Editor dei temi (`themes.rs`, `draft_duplicate_edit_save_and_import`) | duplicato identico all'originale e id senza conflitti; palette che cambia anche i token ereditati; token, liste di lane, azzeramento (la sezione vuota sparisce dal file); salvataggio e ricarica dalla cartella con risultato identico all'anteprima; origine dei valori (`raw`, `palette`); importazione con id nuovo, TOML non valido o senza nome rifiutato | L'editor scrive file che l'app poi carica: anteprima e file devono coincidere |
| Scorciatoie (`harmonia-ui/src/shortcuts.rs`, test unitari) | lettura e scrittura delle combinazioni (ordine dei modificatori libero, combinazioni non valide rifiutate); preset completi e senza conflitti; modifiche che sostituiscono, disattivano e creano conflitti segnalati; preset sconosciuto → predefinito | Logica pura, facile da rompere modificando i preset |

### Misurato

- Caricamento di sintassi e 32 temi di sintassi: 5 ms, in background.
- Font utente: due file installati in 0,6 ms; font di icone incluso nell'eseguibile (+0,94 MB): primo frame 186–192 ms
  con e senza icone, nessuna differenza misurabile.

### Verificato a schermo (cattura della sola finestra, senza input simulato)

- Nord, Gruvbox Light, Dracula come tema del workspace (sostituisce la modalità chiara globale).
- Editor dei temi: token con origine, anteprima live su tutta l'app, scheda Contrasto con le coppie sotto soglia.
  Durante la verifica è emerso un difetto di layout (righe disposte in orizzontale, finestra a tutto schermo), corretto.
- Icone Phosphor (contorno e piene) in toolbar, sidebar, banner; font utente (Segoe UI, Consolas).
- Layout per workspace: tre avvii senza modifiche danno valori identici (nessuna deriva delle misure); sidebar,
  larghezza e visibilità delle colonne ripristinate dalle impostazioni.
- Finestra delle scorciatoie con modifica, disattivazione e conflitto segnalato.

### Lasciati scoperti, di proposito

| Area | Motivo |
|---|---|
| `layout.rs` (salvataggio dimensioni) | Poche righe di stato; il rischio vero (deriva delle misure) dipende da egui ed è stato verificato con avvii ripetuti. Candidato a test se il meccanismo cresce |
| `fonts.rs` | Elenco della cartella e costruzione delle definizioni di egui; un font non valido viene scartato da egui con un avviso |
| Pulsanti "Salva e usa", "Elimina" dell'editor e cattura del tasto nella finestra scorciatoie | Interazioni di UI senza clic simulati; la logica sottostante (bozza, salvataggio, parsing) è testata |

## Audit M5 — 2026-12-01

Esito: **81 test** (11 nuovi), tutti verdi; clippy (tutte le feature), fmt e cargo-deny puliti.

### Aggiunti

| Area | Verifiche | Perché |
|---|---|---|
| Merge, rebase, cherry-pick, revert (`harmonia-git/tests/advanced.rs`) | esito pulito e con conflitti; continua dopo la risoluzione, annulla (stato ripristinato), salta; rebase che scarta un commit già applicato; revert senza editor | Operazioni che riscrivono la storia: un esito sbagliato perde lavoro |
| Stash | parziale per percorso, con i non tracciati, applica / pop / elimina; un pop con conflitti **non** elimina lo stash | Rischio di perdita dati |
| History del file e blame | `--follow` attraverso un rename; blame riga per riga con commit, autore e testo | Parsing di formati git |
| Conflitti (`harmonia-core::conflict`) | lettura dei blocchi (anche diff3 con base), CRLF preservato, marcatori malformati rifiutati, risoluzione per blocco in tutte le combinazioni | Il file risolto viene scritto su disco |
| Ricerca e timeline (`harmonia-workspace/tests/search.rs`) | indice senza doppioni tra branch; ricerca senza maiuscole su oggetto e autore, testo non ASCII, prefisso di SHA, limite, ordine dal più recente su più repo; il corpo lo trova solo `git log --grep`; timeline dalla data di inizio, repo vuoto, cartella mancante saltata | Funzione nuova, con un indice proprio |

### Misurato (rust-lang/rust, 355k commit)

- Indice: costruzione 2,2 s, ~38 MB; ricerca 29–49 ms (non ASCII la più lenta). Workspace di prova (46 repo): 345 ms.
- `git log --all --grep` senza indice: 2,2–3 s per ricerca, usato solo per il corpo dei messaggi e su richiesta.

### Verificato a schermo (cattura della sola finestra, senza input simulato)

- Banner di merge in corso, blocchi di conflitto con le scelte, commit bloccato finché restano conflitti.
- Scheda Ricerca (risultati da più repo, stato dell'indice) e scheda Timeline (56 commit da 46 repo).

### Lasciati scoperti, di proposito

| Area | Motivo |
|---|---|
| Merge tool esterno | Dipende dalla configurazione dell'utente; il comando è `git mergetool --no-prompt`, il resto è git |
| UI (pannello conflitti, finestra stash, viste file, ricerca) | La logica sta nel core e nel backend, testati; la UI è verificata a schermo |
| Riindicizzazione al cambio dei ref | Collegamento watcher → `invalidate`; da verificare a mano dopo un fetch. Candidata a test se la logica cresce |

## Audit M4 — 2026-12-01

Esito: **70 test** (4 nuovi, con molte verifiche ciascuno), tutti verdi.

### Aggiunti (`harmonia-workspace/tests/coordinated.rs`)

| Area | Verifiche | Perché |
|---|---|---|
| Branch coordinati | crea (salta dove esiste, porta con sé le modifiche); checkout che salta i repo con modifiche e lascia il loro branch invariato, "già attivo", branch solo remoto → locale che lo segue, branch assente saltato o creato da HEAD; elimina: mai il corrente, i non uniti solo con force, assente saltato | Operazioni su decine di repo insieme: un errore si moltiplica |
| Commit, tag, push, pull | commit coordinato solo dove c'è qualcosa in stage; tag annotato pubblicato sul remote, ripetuto → saltato; push senza upstream saltato o pubblicato con `-u`; pull che salta i repo con modifiche | |
| Clone in batch | clone riuscito, ripetuto → saltato, URL inesistente → errore **senza cartelle a metà**, voce senza URL → saltata | Un clone fallito non deve lasciare cartelle che poi sembrano repo |
| Comandi personalizzati | output raccolto, codice di uscita ≠ 0 → errore con il codice, annullamento di un comando lungo in meno di 10 s, cartella mancante → saltato | Processi esterni arbitrari |

### Verificato a schermo (cattura della sola finestra, senza input simulato)

- Dashboard con selezione, Pull All / Push All / Bulk ops… e "Clona i mancanti".
- Anteprima del checkout coordinato su 46 repo: motivi corretti per ogni repo (modifiche locali, conflitto,
  branch assente, cartella mancante, già attivo). Durante questa verifica è emerso un **bug**: l'anteprima aperta
  prima della lettura dello stato restava "congelata" e contava i repo non letti come eseguiti. Corretto: lo stato
  è letto a ogni frame e l'esecuzione è bloccata finché ci sono repo in lettura.

### Lasciati scoperti, di proposito

| Area | Motivo |
|---|---|
| Regole dell'anteprima (`BulkDialog::plan`) | Rispecchiano quelle delle operazioni, che sono testate; l'anteprima è informativa e l'operazione ricontrolla lo stato reale. Candidata a test se le regole divergono |
| Finestra "Aggiungi da URL", report con output dei comandi | UI |
| Processi lanciati dai comandi personalizzati dopo l'annullamento | Su Windows `kill` termina `cmd`, non sempre i suoi figli: limite noto, documentato nel codice |

### Da rivedere al prossimo audit (fine M5)

- Merge, rebase, cherry-pick, revert con abort/continue; risoluzione conflitti.
- Stash parziale, blame, file history; indice di ricerca cross-repo.

## Audit M3 — 2026-12-01

Esito: **66 test** (17 nuovi), tutti verdi. M3 è la prima milestone che modifica i repository dell'utente: i
test d'integrazione verificano lo stato risultante leggendolo con git stesso (`git show :file` per l'index, il
contenuto dei file per la working tree, `rev-parse` per i ref).

### Aggiunti

| Area | Test | Perché |
|---|---|---|
| Staging parziale (`harmonia-git/tests/working_copy.rs`) | stage, unstage e discard di singole righe nello stesso blocco; più blocchi con posizioni da ricalcolare; CRLF con `core.autocrlf=true` (index LF, file CRLF); file senza a-capo finale; stage di righe di un file non tracciato; stage parziale di una cancellazione | Un errore qui altera i dati dell'utente in modo silenzioso |
| Operazioni sui file | stage/unstage (anche in un repo senza commit), discard, cancellazione di non tracciati che risparmia gli ignorati, nomi con caratteri da pattern (`[a]+(b).txt`) | Pathspec e casi limite di git |
| Commit | messaggi con righe `#123`, amend senza commit in più, sign-off, errore senza nulla in stage | Perdita di testo del messaggio, commit duplicati |
| Branch | crea (con/senza checkout, da un punto), checkout, rinomina, elimina (rifiutato se non unito senza force) | |
| Pull / push | fast-forward, ff-only che rifiuta senza toccare nulla, rebase lineare, merge; push con `-u`, rifiuto non fast-forward, `--force-with-lease` | Rete via CLI `git` |
| Patch (`harmonia-core/tests/patch.rs`, 6) | lettura di `git diff` (marcatore "No newline", `\r`, binari, errori), selezione completa = originale, regole delle righe non scelte in avanti e al contrario, spostamento dei blocchi successivi, cancellazione parziale che non cancella il file, patch di un file nuovo | Logica pura alla base di tutto lo staging parziale |
| Errori di autenticazione (`cli.rs`, 2) | riconoscimento dei messaggi di HTTPS/SSH, nessun falso positivo su errori di rete o rifiuti | Messaggio comprensibile invece del testo grezzo di git |

### Lasciati scoperti, di proposito

| Area | Motivo |
|---|---|
| Vista working copy, finestre di branch, pull e push | UI. Verificata con cattura della sola finestra di Harmonia (vista working copy e diff); la selezione delle righe con il mouse e le finestre di dialogo non sono state provate a schermo (niente input simulato sul desktop), la logica sottostante è coperta dai test sopra |
| Hook che falliscono, firma GPG/SSH | Dipendono dalla configurazione della macchina; il codice si limita a inoltrare l'errore di git |
| Errori di autenticazione reali | Richiedono un remote con credenziali; coperto il riconoscimento dei messaggi |

### Da rivedere al prossimo audit (fine M4)

- Operazioni di massa con effetti (branch coordinati, commit coordinato, push all): errori parziali e anteprime.
- Clone in batch da manifest.

## Audit M2 — 2026-12-01

Esito: **49 test** (13 nuovi), tutti verdi.

### Aggiunti

| Area | Test | Perché |
|---|---|---|
| JobRunner (`harmonia-workspace/tests/jobs.rs`) | mai più di N job insieme; job esclusivi sullo stesso repo serializzati, repo diversi in parallelo; letture non bloccate dal lock; il pool sopravvive a un job in panic | Concorrenza: bug rari e difficili da riprodurre a mano, con effetti su dati (due scritture sullo stesso repo) |
| Operazioni di massa | esito per ogni repo senza fermarsi al primo errore, conteggi; annullamento che ferma il job in corso e salta quelli in coda; bulk vuoto | Requisito del §2.2 (report per repo, nessun blocco) |
| Scansione (`tests/workspace.rs`) | trova copie di lavoro (anche `.git` come file), non scende nei repo, salta `node_modules` e cartelle nascoste, rispetta la profondità, esclude i repo bare, annullabile | Import da cartella: un errore riempie il workspace di repo sbagliati |
| Manifest | percorsi relativi a `root`, cartella dal nome dell'URL, `..` risolti, repo presenti/da clonare, errori su chiavi sconosciute e repo senza `path`/`url` | File condiviso dal team: deve essere letto in modo prevedibile |
| Workspace e persistenza | deduplicazione per percorso (separatori, barra finale, maiuscole su Windows/macOS), id unici, roundtrip, file corrotto → vuoto con copia `.bak` | Bug trovato durante lo sviluppo (stesso repo aggiunto due volte con `/` e `\`) |
| Fetch (`harmonia-git/tests/backend.rs`) | branch remoti nuovi/aggiornati, progresso inoltrato, secondo fetch vuoto, annullamento, nessun remote, remote inesistente con messaggio di git; `commit_summary`, `last_fetch` | Prima operazione di rete, via CLI `git` |

### Lasciati scoperti, di proposito

| Area | Motivo |
|---|---|
| Dashboard, pannello workspace, finestre di dialogo, report | UI; verificati con screenshot su un workspace di 46 repo (stati misti, conflitto, remote irraggiungibile, repo da clonare) |
| Timeout del fetch | Richiederebbe un remote che non risponde: test lento e fragile; il codice è lo stesso percorso dell'annullamento, coperto |
| Prestazioni della dashboard | Misurate a mano (190–290 ms per 46 repo); benchmark automatici in M6 |

### Da rivedere al prossimo audit (fine M3)

- Staging di file, hunk e righe; discard; commit e amend: logica che modifica dati, va coperta a fondo.
- Pull (merge/rebase) e push, errori di autenticazione.

## Audit M1 — 2026-12-01

Esito: **36 test** (17 nuovi), tutti verdi. Costruito il generatore di repo fixture
(`crates/harmonia-git/tests/fixture/`): crea repository con la CLI `git`, isolata dalla configurazione
dell'utente e di sistema, con identità, date e `core.autocrlf` fissi.

### Aggiunti

| Area | Test | Perché |
|---|---|---|
| `GixBackend` (`tests/backend.rs`, 7) | status confrontato con `git status --short` (staged+non staged, cancellato, rename con origine, non tracciati e cartelle), conflitto di merge e operazione in corso, HEAD (senza commit, staccato, apertura da sottocartella, non-repo), refs (upstream con ahead/behind, `origin/HEAD` escluso, tag annotati sbucciati al commit, ordine degli stash, remote), `ignored` (cartelle ignorate, negazioni), dettaglio commit (radice, rename, cancellazione, binario, fuso dell'autore) e diff identico a `git show`, log (figli prima dei genitori in tutti gli ordini topologici, `Auto` → topo su repo piccolo, annullamento) | È la base di tutto ciò che Harmonia mostra e, da M3, di ciò che scrive |
| `unified_rows` (`harmonia-core/tests/unified_diff.rs`, 6) | contesto, fusione dei blocchi vicini, intestazioni `0,0` per file aggiunti/cancellati, bordi del file, numeri di riga, CRLF | Algoritmo non banale; il formato delle intestazioni aveva già un bug trovato confrontando con git |
| `harmonia-syntax` (3) | intervalli dentro la riga e su confini UTF-8 con CRLF, accenti ed emoji (Rust, TS, TSX, TOML); file sconosciuti o enormi; tema di sintassi inesistente | La UI taglia il testo con quegli intervalli: un errore sarebbe un panic |
| Watcher (`repo_watch`, 1) | classificazione degli eventi di `.git` (ref, index, lock, objects, log…) | Regole facili da rompere, effetti invisibili (refresh mancati o a raffica) |

### Lasciati scoperti, di proposito

| Area | Motivo |
|---|---|
| Viste egui (dettaglio, sidebar, status bar), `Task`, `ref_labels` | Glue e rendering; verificati con screenshot su repo di prova (conflitto, HEAD staccato, upstream, diff TS) |
| Watcher end-to-end (eventi reali del filesystem) | Dipendente dai tempi del SO, instabile in CI; verificato a mano (file normale → status, 200 file ignorati → niente, commit → ricarica completa) |
| Prestazioni | Misurate con gli example `history_bench`, `repo_bench`, `highlight_bench`; i benchmark `criterion` arriveranno con M6 |

### Da rivedere al prossimo audit (fine M2)

- JobRunner: concorrenza limitata, annullamento, errori parziali su più repo (fixture con 5–10 repo e remote bare).
- Manifest `harmonia.toml` e scansione delle cartelle.

## Audit M0 + spike del grafo — 2026-12-01

Copertura misurata a mano (`cargo llvm-cov` non installato). Esito: **19 test**, tutti verdi.

### Aggiunti

| Area | Test | Perché |
|---|---|---|
| `harmonia-theme` — risoluzione | `tests/themes.rs` (9): palette del figlio che ridefinisce i token del padre, fallback dei token non validi, base implicita per `kind`, `extends` sconosciuto e cicli, tema mancante, problemi di caricamento (TOML rotto, refusi, id riservati), formati colore | Algoritmo non banale; un errore qui rende l'app illeggibile o la fa partire con colori segnaposto |
| Temi integrati | completi (nessuna diagnostica) e con contrasto WCAG AA: testo 4.5:1, testo secondario e elementi grafici (stati, ref, lane) 3:1 | Requisito del §7; aggiunta `contrast_ratio` (servirà all'editor di temi, M5b) |
| `harmonia-core::graph` | `tests/graph_layout.rs` (7): snapshot `insta` in ASCII di storia lineare, feature branch, punte con genitore comune, riuso di lane, octopus, genitore fuori ordine; finestra visibile su span lunghi tra blocchi | Algoritmo non banale, già due bug durante lo spike |
| `harmonia-store` | `tests/settings.rs` (1): file mancante, roundtrip atomico, chiavi parziali, file non valido | Le impostazioni non devono mai bloccare l'avvio |
| `harmonia-ui` | `format_date` (calendario civile, anni bisestili, date negative) e separatore delle migliaia | Algoritmo facile da sbagliare, nessuna dipendenza esterna che lo verifichi |

### Bug trovati dall'audit

- `GraphLayout::max_cols()` sottostimava la larghezza: veniva misurata dopo aver liberato le lane in coda,
  escludendo i nodi che chiudono la propria lane nella stessa riga. Corretto; la UI non ne risentiva
  (calcola la larghezza dalle righe visibili), il benchmark e la status bar sì.

### Lasciati scoperti, di proposito

| Area | Motivo |
|---|---|
| `harmonia-git::history` (loader gix, ref, scelta dell'ordine) | Sola lettura, non può corrompere dati. Serve il generatore di repo fixture, da costruire in M1 insieme al trait `GitBackend` (che avrà test d'integrazione contro la CLI `git`) |
| `harmonia-watch` | Wrapper sottile di `notify`; test basati sui tempi del filesystem sarebbero instabili in CI. Verificato manualmente (hot-reload dei temi) |
| `harmonia-theme::egui_map`, vista history, app | Glue verso egui e rendering; verificati con screenshot e benchmark dei frame |
| `Oid`, `History` (interning autori) | Banali |

### Da rivedere al prossimo audit (fine M1)

- Generatore di repo fixture (`tests/fixtures/`) con CRLF, nomi unicode, merge, tag annotati, HEAD staccato.
- Test d'integrazione di `GitBackend` (status, log) contro l'output di `git`.
- Compattazione delle colonne del grafo, se implementata: nuovi snapshot.
