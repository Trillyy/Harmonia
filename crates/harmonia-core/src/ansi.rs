//! Sequenze ANSI nell'output dei comandi: colori e stili del testo (SGR) da mostrare, il resto da togliere.
//!
//! I colori sono indici della tavolozza a 16 colori del terminale (0–7 normali, 8–15 chiari): chi disegna li
//! traduce nei colori del tema. I colori a 256 e a 24 bit si riportano al più vicino dei 16, così ogni colore
//! viene dal tema. Lo sfondo si ignora: un fondo deciso dal programma non si accorderebbe con il tema.

/// Stile di un pezzo di testo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    /// Indice 0–15 del colore del testo; `None` è il colore normale.
    pub fg: Option<u8>,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
}

/// Pezzo di una riga con lo stesso stile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

/// Legge le righe in ordine: lo stile impostato in una riga continua nelle successive, come in un terminale.
#[derive(Debug, Default)]
pub struct Parser {
    style: Style,
}

impl Parser {
    /// Pezzi di testo di `line` (senza `\n`), senza sequenze di controllo né caratteri di controllo (tranne
    /// tabulazione e `\r`, che decide chi mostra la riga).
    pub fn line(&mut self, line: &str) -> Vec<Span> {
        let mut spans = Vec::new();
        let mut text = String::new();
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            if c != '\u{1b}' {
                if !c.is_control() || c == '\t' || c == '\r' {
                    text.push(c);
                }
                continue;
            }
            match chars.next() {
                // CSI: ESC [ parametri, carattere finale tra @ e ~. Solo `m` (SGR) cambia lo stile.
                Some('[') => {
                    let mut params = String::new();
                    let mut last = None;
                    for c in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&c) {
                            last = Some(c);
                            break;
                        }
                        params.push(c);
                    }
                    if last == Some('m') {
                        flush(&mut spans, &mut text, self.style);
                        self.sgr(&params);
                    }
                }
                // OSC (titolo della finestra, link): fino a BEL o a ESC \.
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' {
                            break;
                        }
                        if c == '\u{1b}' {
                            chars.next();
                            break;
                        }
                    }
                }
                // Altre sequenze di due caratteri (ESC =, ESC 7…): si tolgono.
                _ => {}
            }
        }
        flush(&mut spans, &mut text, self.style);
        spans
    }

    /// Applica i parametri di una sequenza SGR. Sono separati da `;`; un parametro con `:` porta i suoi
    /// sottoparametri (`38:2::r:g:b`, `4:3`), da leggere a parte per non scambiarli per codici.
    fn sgr(&mut self, params: &str) {
        let groups: Vec<&str> = params.split(';').collect();
        let number = |g: &str| g.parse::<u16>().unwrap_or(0);
        let mut i = 0;
        while i < groups.len() {
            if groups[i].contains(':') {
                self.sgr_colon(groups[i]);
            } else {
                match number(groups[i]) {
                    // Colore esteso: 38;5;n oppure 38;2;r;g;b. Per lo sfondo (48) si saltano solo i parametri.
                    code @ (38 | 48) => {
                        let rest: Vec<u16> = groups[i + 1..].iter().map(|g| number(g)).collect();
                        let (color, used) = extended(&rest);
                        if code == 38 && color.is_some() {
                            self.style.fg = color;
                        }
                        i += used;
                    }
                    code => self.code(code),
                }
            }
            i += 1;
        }
    }

    /// Un parametro con sottoparametri: `38:5:n`, `38:2:[spazio colore]:r:g:b`, `4:n` (tipo di sottolineatura).
    fn sgr_colon(&mut self, group: &str) {
        let sub: Vec<Option<u16>> = group.split(':').map(|p| p.parse().ok()).collect();
        let byte = |i: usize| {
            sub.get(i)
                .copied()
                .flatten()
                .map(|v| u8::try_from(v).unwrap_or(u8::MAX))
        };
        match sub.first().copied().flatten() {
            Some(code @ (38 | 48)) => {
                let color = match byte(1) {
                    Some(5) => byte(2).map(from_256),
                    // Con lo spazio colore (anche vuoto) r, g, b partono dal quarto.
                    Some(2) if sub.len() >= 6 => Some(nearest(
                        byte(3).unwrap_or(0),
                        byte(4).unwrap_or(0),
                        byte(5).unwrap_or(0),
                    )),
                    Some(2) => Some(nearest(
                        byte(2).unwrap_or(0),
                        byte(3).unwrap_or(0),
                        byte(4).unwrap_or(0),
                    )),
                    _ => None,
                };
                if code == 38 && color.is_some() {
                    self.style.fg = color;
                }
            }
            Some(4) => self.style.underline = byte(1) != Some(0),
            Some(code) => self.code(code),
            None => {}
        }
    }

    /// Un codice SGR semplice.
    fn code(&mut self, code: u16) {
        let s = &mut self.style;
        match code {
            0 => *s = Style::default(),
            1 => s.bold = true,
            2 => s.dim = true,
            3 => s.italic = true,
            4 => s.underline = true,
            22 => {
                s.bold = false;
                s.dim = false;
            }
            23 => s.italic = false,
            24 => s.underline = false,
            n @ 30..=37 => s.fg = Some(n as u8 - 30),
            39 => s.fg = None,
            n @ 90..=97 => s.fg = Some(n as u8 - 90 + 8),
            _ => {}
        }
    }
}

fn flush(spans: &mut Vec<Span>, text: &mut String, style: Style) {
    if !text.is_empty() {
        spans.push(Span {
            text: std::mem::take(text),
            style,
        });
    }
}

/// Colore dopo un 38/48 e quanti parametri occupa.
fn extended(rest: &[u16]) -> (Option<u8>, usize) {
    let byte = |i: usize| rest.get(i).map(|&v| u8::try_from(v).unwrap_or(u8::MAX));
    match rest.first() {
        Some(5) => (byte(1).map(from_256), 2),
        Some(2) => match (byte(1), byte(2), byte(3)) {
            (Some(r), Some(g), Some(b)) => (Some(nearest(r, g, b)), 4),
            _ => (None, rest.len()),
        },
        _ => (None, 0),
    }
}

/// Indice 0–15 per un colore della tavolozza a 256.
fn from_256(n: u8) -> u8 {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    match n {
        0..=15 => n,
        16..=231 => {
            let i = n - 16;
            nearest(
                LEVELS[usize::from(i / 36)],
                LEVELS[usize::from(i / 6 % 6)],
                LEVELS[usize::from(i % 6)],
            )
        }
        _ => {
            let v = 8 + 10 * (n - 232);
            nearest(v, v, v)
        }
    }
}

/// Indice del colore più vicino tra i 16 standard di xterm.
fn nearest(r: u8, g: u8, b: u8) -> u8 {
    const BASE: [(u8, u8, u8); 16] = [
        (0, 0, 0),
        (205, 0, 0),
        (0, 205, 0),
        (205, 205, 0),
        (0, 0, 238),
        (205, 0, 205),
        (0, 205, 205),
        (229, 229, 229),
        (127, 127, 127),
        (255, 0, 0),
        (0, 255, 0),
        (255, 255, 0),
        (92, 92, 255),
        (255, 0, 255),
        (0, 255, 255),
        (255, 255, 255),
    ];
    let dist = |(br, bg, bb): (u8, u8, u8)| {
        let d = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
        d(r, br) + d(g, bg) + d(b, bb)
    };
    (0u8..16).min_by_key(|&i| dist(BASE[usize::from(i)])).unwrap_or(0)
}

/// `text` senza sequenze ANSI, con le righe al loro posto: per l'output mostrato come testo semplice.
pub fn strip(text: &str) -> String {
    let mut parser = Parser::default();
    text.split('\n')
        .map(|line| parser.line(line).into_iter().map(|s| s.text).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str, style: Style) -> Span {
        Span {
            text: text.into(),
            style,
        }
    }

    #[test]
    fn colors_and_reset() {
        let mut p = Parser::default();
        let green = Style {
            fg: Some(2),
            bold: true,
            ..Style::default()
        };
        assert_eq!(
            p.line("\u{1b}[1;32mBUILD SUCCESS\u{1b}[0m ok"),
            [span("BUILD SUCCESS", green), span(" ok", Style::default())]
        );
    }

    #[test]
    fn style_continues_on_the_next_line() {
        let mut p = Parser::default();
        p.line("\u{1b}[91merrore:");
        let red = Style {
            fg: Some(9),
            ..Style::default()
        };
        assert_eq!(p.line("dettaglio"), [span("dettaglio", red)]);
    }

    #[test]
    fn extended_colors_map_to_the_16() {
        let mut p = Parser::default();
        assert_eq!(p.line("\u{1b}[38;5;196mx")[0].style.fg, Some(9));
        assert_eq!(p.line("\u{1b}[38;2;0;200;0mx")[0].style.fg, Some(2));
        // Lo sfondo si ignora ma i suoi parametri non diventano codici.
        assert_eq!(
            p.line("\u{1b}[0;48;5;1;4mx")[0].style,
            Style {
                underline: true,
                ..Style::default()
            }
        );
    }

    #[test]
    fn colon_subparameters_are_not_codes() {
        let mut p = Parser::default();
        // Spazio colore vuoto: r, g, b sono gli ultimi tre; l'1 finale non è un grassetto.
        let style = p.line("\u{1b}[38:2::0:200:1mx")[0].style;
        assert_eq!((style.fg, style.bold), (Some(2), false));
        assert_eq!(p.line("\u{1b}[0;38:5:196mx")[0].style.fg, Some(9));
        assert!(p.line("\u{1b}[4:3mx")[0].style.underline);
        assert!(!p.line("\u{1b}[4:0mx")[0].style.underline);
    }

    #[test]
    fn other_sequences_and_controls_are_removed() {
        assert_eq!(strip("\u{1b}[2K\u{1b}]0;titolo\u{7}a\u{8}b\tc\r"), "ab\tc\r");
        assert_eq!(strip("\u{1b}[31mx\ny\u{1b}[0m"), "x\ny");
    }
}
