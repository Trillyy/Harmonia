//! Patch della working copy: lettura dell'output di `git diff` e costruzione di patch **parziali** (singoli
//! hunk o singole righe) da applicare con `git apply` per stage, unstage e discard.
//!
//! Le righe sono conservate come byte esatti (compreso un eventuale `\r` finale), così la patch prodotta
//! coincide carattere per carattere con il contenuto del file.
//!
//! ## Selezione di righe
//!
//! Applicando in avanti (stage: index ← working tree) le righe **non** scelte diventano:
//! - `+` non scelta → scartata (non entra nell'index);
//! - `-` non scelta → contesto (la riga resta nell'index).
//!
//! Applicando al contrario (unstage: index → HEAD, discard: working tree → index) il ruolo si inverte:
//! - `+` non scelta → contesto (la riga resta);
//! - `-` non scelta → scartata (non viene ripristinata).
//!
//! In entrambi i casi il lato su cui la patch si appoggia (vecchio in avanti, nuovo al contrario) resta identico
//! all'originale, quindi la patch si applica esattamente dove deve.

use std::collections::BTreeSet;

use crate::diff::{DiffContent, DiffLine, DiffRow, FileDiff, LineKind};
use crate::repo::GitPath;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchLine {
    pub kind: LineKind,
    /// Contenuto senza il `\n` finale (un eventuale `\r` resta).
    pub content: Vec<u8>,
    /// Seguita da `\ No newline at end of file`.
    pub no_newline: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchHunk {
    pub old_start: u32,
    pub old_len: u32,
    pub new_start: u32,
    pub new_len: u32,
    /// Testo dopo il secondo `@@` (es. la funzione che contiene il blocco).
    pub context: String,
    pub lines: Vec<PatchLine>,
}

/// Diff di un file come prodotto da `git diff` (un solo file).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FilePatch {
    /// Righe d'intestazione da `diff --git` fino al primo `@@` (escluso).
    pub header: Vec<Vec<u8>>,
    pub hunks: Vec<PatchHunk>,
    /// Il file non ha un diff per righe: si gestisce solo per intero, per questo motivo.
    pub whole: Option<Whole>,
}

/// Perché un elemento della working copy si gestisce solo per intero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whole {
    Binary,
    /// Oltre [`FileDiff::MAX_BYTES`].
    TooLarge {
        size: u64,
    },
    /// Cartella non tracciata: i primi [`Whole::FOLDER_LIMIT`] file non ignorati che contiene, `more` gli altri.
    Folder {
        files: Vec<FolderEntry>,
        more: usize,
    },
    /// Cartella non tracciata che è a sua volta un repository: va aggiunta come submodule, non con `git add`.
    NestedRepo,
}

impl Whole {
    /// File elencati al massimo per una cartella non tracciata.
    pub const FOLDER_LIMIT: usize = 500;
}

/// File non tracciato dentro una cartella non tracciata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderEntry {
    /// Dalla radice del repository.
    pub path: GitPath,
    pub size: Option<u64>,
    /// Repository annidato (`path` è la sua cartella).
    pub repo: bool,
}

/// Errore di lettura dell'output di `git diff`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchParseError(pub String);

impl std::fmt::Display for PatchParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "diff non interpretabile: {}", self.0)
    }
}

impl std::error::Error for PatchParseError {}

fn parse_range(s: &str) -> Option<(u32, u32)> {
    match s.split_once(',') {
        Some((start, len)) => Some((start.parse().ok()?, len.parse().ok()?)),
        None => Some((s.parse().ok()?, 1)),
    }
}

/// `@@ -a,b +c,d @@ contesto`
fn parse_hunk_header(line: &str) -> Option<(u32, u32, u32, u32, String)> {
    let rest = line.strip_prefix("@@ -")?;
    let (ranges, context) = rest.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let (os, ol) = parse_range(old)?;
    let (ns, nl) = parse_range(new)?;
    Some((os, ol, ns, nl, context.trim_start().to_owned()))
}

/// Legge l'output di `git diff` per **un** file. Output vuoto → patch vuota (nessuna differenza).
pub fn parse_git_diff(output: &[u8]) -> Result<FilePatch, PatchParseError> {
    let mut patch = FilePatch::default();
    let mut lines = output.split(|&b| b == b'\n').peekable();
    while let Some(line) = lines.peek() {
        if line.starts_with(b"@@") {
            break;
        }
        let line = lines.next().unwrap_or_default();
        if line.is_empty() && lines.peek().is_none() {
            break;
        }
        if line.starts_with(b"Binary files") || line.starts_with(b"GIT binary patch") {
            patch.whole = Some(Whole::Binary);
        }
        if patch.header.len() > 1 && line.starts_with(b"diff --git") {
            return Err(PatchParseError("più file nello stesso output".into()));
        }
        patch.header.push(line.to_vec());
    }
    let mut current: Option<PatchHunk> = None;
    for line in lines {
        match line.first() {
            Some(b'@') => {
                let text = String::from_utf8_lossy(line);
                let (old_start, old_len, new_start, new_len, context) = parse_hunk_header(&text)
                    .ok_or_else(|| PatchParseError(format!("intestazione `{text}`")))?;
                patch.hunks.extend(current.take());
                current = Some(PatchHunk {
                    old_start,
                    old_len,
                    new_start,
                    new_len,
                    context,
                    lines: Vec::new(),
                });
            }
            Some(&c @ (b' ' | b'+' | b'-')) => {
                let hunk = current
                    .as_mut()
                    .ok_or_else(|| PatchParseError("riga fuori da un blocco".into()))?;
                let kind = match c {
                    b'+' => LineKind::Added,
                    b'-' => LineKind::Removed,
                    _ => LineKind::Context,
                };
                hunk.lines.push(PatchLine {
                    kind,
                    content: line[1..].to_vec(),
                    no_newline: false,
                });
            }
            Some(b'\\') => {
                if let Some(last) = current.as_mut().and_then(|h| h.lines.last_mut()) {
                    last.no_newline = true;
                }
            }
            None => {} // riga vuota finale
            Some(_) => {
                return Err(PatchParseError(format!(
                    "riga inattesa `{}`",
                    String::from_utf8_lossy(line)
                )));
            }
        }
    }
    patch.hunks.extend(current);
    Ok(patch)
}

/// Patch che crea `path` con tutto il contenuto `data` (file non tracciato).
pub fn new_file_patch(path: &GitPath, data: &[u8]) -> FilePatch {
    let p = path.as_bytes();
    let header = vec![
        [b"diff --git a/".as_slice(), p, b" b/", p].concat(),
        b"new file mode 100644".to_vec(),
        b"--- /dev/null".to_vec(),
        [b"+++ b/".as_slice(), p].concat(),
    ];
    if data.is_empty() {
        return FilePatch {
            header,
            hunks: Vec::new(),
            whole: None,
        };
    }
    let ends_with_newline = data.ends_with(b"\n");
    let body = if ends_with_newline {
        &data[..data.len() - 1]
    } else {
        data
    };
    let mut lines: Vec<PatchLine> = body
        .split(|&b| b == b'\n')
        .map(|l| PatchLine {
            kind: LineKind::Added,
            content: l.to_vec(),
            no_newline: false,
        })
        .collect();
    if let Some(last) = lines.last_mut() {
        last.no_newline = !ends_with_newline;
    }
    let n = u32::try_from(lines.len()).unwrap_or(u32::MAX);
    let hunk = PatchHunk {
        old_start: 0,
        old_len: 0,
        new_start: 1,
        new_len: n,
        context: String::new(),
        lines,
    };
    FilePatch {
        header,
        hunks: vec![hunk],
        whole: None,
    }
}

/// Righe scelte di un hunk: tutto il blocco o un sottoinsieme (indici in `PatchHunk::lines`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HunkSelection {
    All,
    Lines(BTreeSet<usize>),
}

/// Direzione in cui la patch verrà applicata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// `git apply --cached`: stage.
    Forward,
    /// `git apply --reverse` (con o senza `--cached`): unstage o discard.
    Reverse,
}

fn range(start: u32, len: u32) -> String {
    if len == 1 {
        start.to_string()
    } else {
        format!("{start},{len}")
    }
}

impl FilePatch {
    /// Elemento senza diff per righe.
    pub fn whole(whole: Whole) -> Self {
        Self {
            whole: Some(whole),
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.hunks.is_empty() && self.whole.is_none()
    }

    /// Toglie la rinomina dall'intestazione: la patch diventa una modifica del file col nome nuovo. Così togliere
    /// dallo stage alcune righe non annulla anche la rinomina.
    pub fn forget_rename(&mut self) {
        // Senza blocchi (sola rinomina) non c'è niente da applicare.
        let new = self.header.iter().find(|l| l.starts_with(b"+++ ")).cloned();
        self.header = new.map_or_else(Vec::new, |new| {
            let new_name = &new[4..];
            // `b/nome` o, con caratteri speciali, `"b/nome"`.
            let mut old_name = new_name.to_vec();
            if let Some(i) = old_name.iter().position(|&b| b == b'b') {
                old_name[i] = b'a';
            }
            let bare = |name: &[u8]| name.strip_suffix(b"\t").unwrap_or(name).to_vec();
            vec![
                [b"diff --git ", bare(&old_name).as_slice(), b" ", &bare(new_name)].concat(),
                [b"--- ", old_name.as_slice()].concat(),
                new.clone(),
            ]
        });
    }

    /// Costruisce la patch con le sole parti scelte. `None` se la selezione non contiene modifiche.
    pub fn select(&self, selection: &[(usize, HunkSelection)], direction: Direction) -> Option<Vec<u8>> {
        let mut body: Vec<u8> = Vec::new();
        let mut partial = false;
        // Righe aggiunte (o tolte, se negativo) dai blocchi già emessi al lato che cambia.
        let mut delta: i64 = 0;
        for (index, sel) in selection {
            let hunk = self.hunks.get(*index)?;
            let mut lines: Vec<(u8, &PatchLine)> = Vec::new();
            for (i, line) in hunk.lines.iter().enumerate() {
                let chosen = match sel {
                    HunkSelection::All => true,
                    HunkSelection::Lines(set) => set.contains(&i),
                };
                let mark = match (line.kind, chosen, direction) {
                    (LineKind::Context, _, _) => Some(b' '),
                    (LineKind::Added, true, _) => Some(b'+'),
                    (LineKind::Removed, true, _) => Some(b'-'),
                    (LineKind::Added, false, Direction::Forward)
                    | (LineKind::Removed, false, Direction::Reverse) => None,
                    (LineKind::Added, false, Direction::Reverse)
                    | (LineKind::Removed, false, Direction::Forward) => Some(b' '),
                };
                if !chosen && line.kind != LineKind::Context {
                    partial = true;
                }
                if let Some(mark) = mark {
                    lines.push((mark, line));
                }
            }
            if !lines.iter().any(|(m, _)| *m != b' ') {
                continue;
            }
            let old_len = u32::try_from(lines.iter().filter(|(m, _)| *m != b'+').count()).unwrap_or(u32::MAX);
            let new_len = u32::try_from(lines.iter().filter(|(m, _)| *m != b'-').count()).unwrap_or(u32::MAX);
            // Il lato su cui la patch si appoggia (vecchio in avanti, nuovo al contrario) è identico all'originale e
            // tiene la sua posizione; l'altro lato parte dalla stessa riga, spostata di quanto hanno aggiunto o tolto
            // i blocchi precedenti di questa patch.
            let (old_start, new_start) = match direction {
                Direction::Forward => {
                    let first = first_line(hunk.old_start, old_len) + delta;
                    (hunk.old_start, start_from_first(first, new_len))
                }
                Direction::Reverse => {
                    let first = first_line(hunk.new_start, new_len) + delta;
                    (start_from_first(first, old_len), hunk.new_start)
                }
            };
            delta += match direction {
                Direction::Forward => i64::from(new_len) - i64::from(old_len),
                Direction::Reverse => i64::from(old_len) - i64::from(new_len),
            };
            body.extend_from_slice(
                format!(
                    "@@ -{} +{} @@",
                    range(old_start, old_len),
                    range(new_start, new_len)
                )
                .as_bytes(),
            );
            if !hunk.context.is_empty() {
                body.push(b' ');
                body.extend_from_slice(hunk.context.as_bytes());
            }
            body.push(b'\n');
            for (mark, line) in lines {
                body.push(mark);
                body.extend_from_slice(&line.content);
                body.push(b'\n');
                if line.no_newline {
                    body.extend_from_slice(b"\\ No newline at end of file\n");
                }
            }
        }
        if body.is_empty() {
            return None;
        }
        let mut out = Vec::new();
        for line in &self.header {
            // Una cancellazione applicata solo in parte non cancella più il file: il file resta, con meno righe.
            if partial && line.starts_with(b"deleted file mode") {
                continue;
            }
            if partial && line.as_slice() == b"+++ /dev/null" {
                let a = self
                    .header
                    .iter()
                    .find_map(|l| l.strip_prefix(b"--- a/"))
                    .unwrap_or_default();
                out.extend_from_slice(b"+++ b/");
                out.extend_from_slice(a);
                out.push(b'\n');
                continue;
            }
            out.extend_from_slice(line);
            out.push(b'\n');
        }
        out.extend_from_slice(&body);
        Some(out)
    }

    /// Righe per la vista del diff, con i numeri di riga dei due lati.
    pub fn to_file_diff(&self, path: GitPath) -> FileDiff {
        if let Some(whole) = &self.whole {
            let content = match whole {
                Whole::TooLarge { size } => DiffContent::TooLarge { size: *size },
                Whole::Binary | Whole::Folder { .. } | Whole::NestedRepo => DiffContent::Binary {
                    old_size: None,
                    new_size: None,
                },
            };
            return FileDiff {
                path,
                content,
                old_text: None,
                new_text: None,
            };
        }
        let mut rows = Vec::new();
        let (mut additions, mut deletions) = (0, 0);
        for hunk in &self.hunks {
            rows.push(DiffRow::Hunk(format!(
                "@@ -{} +{} @@ {}",
                range(hunk.old_start, hunk.old_len),
                range(hunk.new_start, hunk.new_len),
                hunk.context
            )));
            let (mut old, mut new) = (hunk.old_start, hunk.new_start);
            for line in &hunk.lines {
                let text: Box<str> = String::from_utf8_lossy(&line.content)
                    .trim_end_matches('\r')
                    .into();
                let (old_no, new_no) = match line.kind {
                    LineKind::Context => {
                        old += 1;
                        new += 1;
                        (Some(old - 1), Some(new - 1))
                    }
                    LineKind::Removed => {
                        deletions += 1;
                        old += 1;
                        (Some(old - 1), None)
                    }
                    LineKind::Added => {
                        additions += 1;
                        new += 1;
                        (None, Some(new - 1))
                    }
                };
                rows.push(DiffRow::Line(DiffLine {
                    kind: line.kind,
                    old_no,
                    new_no,
                    text,
                    changed: Box::default(),
                }));
            }
        }
        crate::inline::mark_inline_changes(&mut rows);
        FileDiff {
            path,
            content: DiffContent::Text {
                rows,
                additions,
                deletions,
                truncated: false,
            },
            old_text: None,
            new_text: None,
        }
    }

    /// La patch crea o cancella il file: contiene già tutto il testo dei due lati.
    pub fn covers_whole_file(&self) -> bool {
        self.header
            .iter()
            .any(|l| l.starts_with(b"new file mode") || l.starts_with(b"deleted file mode"))
    }

    /// Testo dei due lati (vecchio, nuovo) dall'inizio del file all'ultima riga del diff, con fine riga `\n`.
    /// `new_text` è il contenuto del lato nuovo: il vecchio si ricava dalla patch. Può mancare solo se
    /// [`Self::covers_whole_file`]. `None` se testo e patch non corrispondono (file cambiato nel frattempo).
    pub fn sides(&self, new_text: Option<&str>) -> Option<(String, String)> {
        let mut file = new_text.map(str::lines);
        let (mut old, mut new) = (String::new(), String::new());
        let (mut old_lines, mut new_lines) = (0_i64, 0_i64);
        let push = |side: &mut String, line: &str| {
            side.push_str(line);
            side.push('\n');
        };
        for hunk in &self.hunks {
            // Righe uguali nei due lati prima del blocco: non sono nella patch.
            let before = first_line(hunk.new_start, hunk.new_len) - 1;
            while new_lines < before {
                let line = file.as_mut()?.next()?.trim_end_matches('\r');
                push(&mut old, line);
                push(&mut new, line);
                old_lines += 1;
                new_lines += 1;
            }
            if new_lines != before || old_lines != first_line(hunk.old_start, hunk.old_len) - 1 {
                return None;
            }
            for line in &hunk.lines {
                let text = String::from_utf8_lossy(&line.content);
                let text = text.trim_end_matches('\r');
                if line.kind != LineKind::Added {
                    push(&mut old, text);
                    old_lines += 1;
                }
                if line.kind != LineKind::Removed {
                    if let Some(file) = &mut file
                        && file.next()?.trim_end_matches('\r') != text
                    {
                        return None;
                    }
                    push(&mut new, text);
                    new_lines += 1;
                }
            }
        }
        Some((old, new))
    }

    /// Posizione di ogni riga di `to_file_diff` nella patch: `(hunk, riga)` per le righe, `None` per le intestazioni.
    pub fn row_positions(&self) -> Vec<Option<(usize, usize)>> {
        let mut out = Vec::new();
        for (h, hunk) in self.hunks.iter().enumerate() {
            out.push(None);
            out.extend((0..hunk.lines.len()).map(|l| Some((h, l))));
        }
        out
    }
}

/// Prima riga interessata da un lato `start,len` (in un lato vuoto `start` indica la riga *precedente*).
fn first_line(start: u32, len: u32) -> i64 {
    i64::from(start) + i64::from(len == 0)
}

/// Inverso di [`first_line`].
fn start_from_first(first: i64, len: u32) -> u32 {
    let start = if len == 0 { first - 1 } else { first };
    u32::try_from(start.max(0)).unwrap_or(0)
}
