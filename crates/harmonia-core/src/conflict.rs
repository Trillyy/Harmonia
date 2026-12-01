//! Blocchi di conflitto in un file (`<<<<<<<` / `|||||||` / `=======` / `>>>>>>>`) e loro risoluzione.
//!
//! Le righe mantengono il proprio terminatore (`\n` o `\r\n`), così il file ricomposto conserva i fine riga
//! originali. Marcatori malformati (blocco non chiuso, separatori fuori posto) fanno fallire la lettura: meglio
//! rifiutare che indovinare e scrivere un file sbagliato.

/// Un blocco in conflitto. I testi includono i terminatori di riga.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictBlock {
    /// Etichetta dopo `<<<<<<<` (di solito `HEAD`: la versione "nostra").
    pub ours_label: String,
    pub ours: String,
    /// Versione comune di partenza (solo con `merge.conflictStyle = diff3/zdiff3`).
    pub base: Option<String>,
    /// Etichetta dopo `>>>>>>>` (il branch o commit "loro").
    pub theirs_label: String,
    pub theirs: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    Common(String),
    Conflict(ConflictBlock),
}

/// Come risolvere un blocco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Ours,
    Theirs,
    /// Prima la nostra, poi la loro.
    OursThenTheirs,
    /// Prima la loro, poi la nostra.
    TheirsThenOurs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MalformedConflict(pub String);

impl std::fmt::Display for MalformedConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "marcatori di conflitto non validi: {}", self.0)
    }
}

impl std::error::Error for MalformedConflict {}

/// Etichetta se `line` è il marcatore `mark` (7 caratteri ripetuti, seguiti da spazio o fine riga).
fn marker(line: &str, mark: char) -> Option<&str> {
    let body = line.trim_end_matches(['\n', '\r']);
    let rest = body.strip_prefix(&mark.to_string().repeat(7))?;
    if rest.is_empty() {
        return Some("");
    }
    rest.strip_prefix(' ')
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Outside,
    Ours,
    Base,
    Theirs,
}

/// Divide il testo in parti comuni e blocchi in conflitto.
pub fn parse(text: &str) -> Result<Vec<Segment>, MalformedConflict> {
    let mut segments = Vec::new();
    let mut common = String::new();
    let mut block: Option<ConflictBlock> = None;
    let mut state = State::Outside;
    for (n, line) in text.split_inclusive('\n').enumerate() {
        let n = n + 1;
        match state {
            State::Outside => {
                if let Some(label) = marker(line, '<') {
                    if !common.is_empty() {
                        segments.push(Segment::Common(std::mem::take(&mut common)));
                    }
                    block = Some(ConflictBlock {
                        ours_label: label.to_owned(),
                        ours: String::new(),
                        base: None,
                        theirs_label: String::new(),
                        theirs: String::new(),
                    });
                    state = State::Ours;
                } else if marker(line, '=').is_some()
                    || marker(line, '>').is_some()
                    || marker(line, '|').is_some()
                {
                    return Err(MalformedConflict(format!(
                        "riga {n}: separatore fuori da un blocco"
                    )));
                } else {
                    common.push_str(line);
                }
            }
            State::Ours | State::Base | State::Theirs => {
                let Some(b) = block.as_mut() else {
                    return Err(MalformedConflict("stato incoerente".into()));
                };
                if marker(line, '|').is_some() && state == State::Ours {
                    b.base = Some(String::new());
                    state = State::Base;
                } else if marker(line, '=').is_some()
                    && line.trim_end_matches(['\n', '\r']).len() == 7
                    && state != State::Theirs
                {
                    state = State::Theirs;
                } else if let Some(label) = marker(line, '>') {
                    if state != State::Theirs {
                        return Err(MalformedConflict(format!(
                            "riga {n}: `>>>>>>>` prima di `=======`"
                        )));
                    }
                    b.theirs_label = label.to_owned();
                    if let Some(done) = block.take() {
                        segments.push(Segment::Conflict(done));
                    }
                    state = State::Outside;
                } else if marker(line, '<').is_some() {
                    return Err(MalformedConflict(format!("riga {n}: blocco annidato")));
                } else {
                    match state {
                        State::Ours => b.ours.push_str(line),
                        State::Base => b.base.get_or_insert_with(String::new).push_str(line),
                        State::Theirs => b.theirs.push_str(line),
                        State::Outside => {}
                    }
                }
            }
        }
    }
    if state != State::Outside {
        return Err(MalformedConflict("blocco non chiuso alla fine del file".into()));
    }
    if !common.is_empty() {
        segments.push(Segment::Common(common));
    }
    Ok(segments)
}

/// Il testo contiene ancora marcatori di inizio conflitto?
pub fn has_markers(text: &str) -> bool {
    text.split_inclusive('\n').any(|l| marker(l, '<').is_some())
}

/// Numero di blocchi in conflitto.
pub fn conflict_count(segments: &[Segment]) -> usize {
    segments
        .iter()
        .filter(|s| matches!(s, Segment::Conflict(_)))
        .count()
}

/// Ricompone il file. `choices[i]` vale per l'i-esimo blocco; `None` se qualche blocco non ha una scelta.
pub fn resolve(segments: &[Segment], choices: &[Option<Choice>]) -> Option<String> {
    let mut out = String::new();
    let mut i = 0;
    for segment in segments {
        match segment {
            Segment::Common(text) => out.push_str(text),
            Segment::Conflict(b) => {
                let choice = (*choices.get(i)?)?;
                i += 1;
                match choice {
                    Choice::Ours => out.push_str(&b.ours),
                    Choice::Theirs => out.push_str(&b.theirs),
                    Choice::OursThenTheirs => {
                        push_line_block(&mut out, &b.ours);
                        out.push_str(&b.theirs);
                    }
                    Choice::TheirsThenOurs => {
                        push_line_block(&mut out, &b.theirs);
                        out.push_str(&b.ours);
                    }
                }
            }
        }
    }
    Some(out)
}

/// Aggiunge un blocco di righe garantendo che finisca con un a-capo (prima di accodarne un altro).
fn push_line_block(out: &mut String, block: &str) {
    out.push_str(block);
    if !block.is_empty() && !block.ends_with('\n') {
        out.push('\n');
    }
}
