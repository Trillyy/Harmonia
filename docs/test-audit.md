# Audit dei test

Registro degli audit periodici (PLAN.md §7): cosa è stato coperto, cosa è stato lasciato scoperto e perché.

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
