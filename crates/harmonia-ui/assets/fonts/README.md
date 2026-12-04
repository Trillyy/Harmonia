# Font integrati

- `Phosphor.ttf`, `Phosphor-Fill.ttf` — [Phosphor Icons](https://phosphoricons.com/) (licenza MIT, © Phosphor Icons),
  presi dal crate `egui-phosphor` 0.14 (MIT OR Apache-2.0). Il crate non si usa come dipendenza perché richiede
  egui 0.36: i codepoint usati da Harmonia sono in `src/icons.rs`.
- `Inter.ttf` — [Inter](https://rsms.me/inter/) 4.1, peso Regular (`extras/ttf/Inter-Regular.ttf` della release),
  licenza SIL OFL 1.1: `Inter-OFL.txt`.
- `JetBrainsMono.ttf` — [JetBrains Mono](https://www.jetbrains.com/lp/mono/) 2.304, peso Regular
  (`fonts/ttf/JetBrainsMono-Regular.ttf` della release), licenza SIL OFL 1.1: `JetBrainsMono-OFL.txt`.

Font dei temi integrati, tutti da [google/fonts](https://github.com/google/fonts) (cartella `ofl/`), licenza SIL OFL
1.1 (testo in `<Nome>-OFL.txt`). I file sono quelli originali, non modificati: per i font variabili il peso Regular
si imposta all'avvio (`wght` = 400, in `src/fonts.rs`). IBM Plex ("Plex") e Source ("Source") hanno nomi riservati,
quindi non se ne possono distribuire versioni modificate.

| Tema | Testo | Codice |
|---|---|---|
| Harmonia Dark / Light | Inter | JetBrains Mono |
| Dracula | `FiraSans.ttf` (Fira Sans Regular) | `FiraCode.ttf` (Fira Code, variabile) |
| Nord | `IBMPlexSans.ttf` (IBM Plex Sans, variabile) | `IBMPlexMono.ttf` (IBM Plex Mono Regular) |
| Gruvbox Dark / Light | `SpaceGrotesk.ttf` (Space Grotesk, variabile) | `SpaceMono.ttf` (Space Mono Regular) |
| Solarized Dark / Light | `SourceSans3.ttf` (Source Sans 3, variabile) | `SourceCodePro.ttf` (Source Code Pro, variabile) |
| High Contrast Dark / Light | `AtkinsonHyperlegible.ttf` (Regular) | `AtkinsonHyperlegibleMono.ttf` (variabile) |
