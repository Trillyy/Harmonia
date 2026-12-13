//! Stato di un repository: HEAD, file modificati, riferimenti.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::Oid;

/// Repository aperto. Dati puri: il backend ne tiene in cache la rappresentazione interna.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RepoHandle {
    /// Cartella `.git` (o la cartella del repo, se bare).
    pub git_dir: PathBuf,
    /// Cartella con i dati comuni a tutti i worktree: ref, configurazione, `info/exclude`. Coincide con `git_dir`,
    /// tranne in un worktree collegato (`git worktree add`), dove è la `.git` del repository principale.
    pub common_dir: PathBuf,
    /// Working tree; `None` per i repo bare.
    pub work_dir: Option<PathBuf>,
}

impl RepoHandle {
    /// Nome da mostrare: la cartella della working tree o del repo bare.
    pub fn display_name(&self) -> String {
        let dir = self.work_dir.as_deref().unwrap_or(&self.git_dir);
        dir.file_name()
            .map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().into_owned())
    }
}

/// Path relativo alla radice del repo, con `/` come separatore.
///
/// Git tratta i path come byte: qui si conservano esatti (servono per stage/discard) e si convertono
/// in testo solo per la visualizzazione.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GitPath(Box<[u8]>);

impl GitPath {
    pub fn new(bytes: impl Into<Box<[u8]>>) -> Self {
        Self(bytes.into())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Testo per la UI (sequenze non UTF-8 sostituite).
    pub fn display(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(&self.0)
    }

    /// Percorso sul disco, con `dir` radice del repo.
    pub fn in_dir(&self, dir: &std::path::Path) -> PathBuf {
        dir.join(self.display().as_ref())
    }

    /// Ultimo componente del path.
    pub fn file_name(&self) -> std::borrow::Cow<'_, str> {
        let start = self.0.iter().rposition(|&b| b == b'/').map_or(0, |i| i + 1);
        String::from_utf8_lossy(&self.0[start..])
    }
}

impl fmt::Debug for GitPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.display())
    }
}

/// Tipo di modifica di un file, rispetto a HEAD (lato index) o all'index (lato working tree).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Added,
    Modified,
    Deleted,
    Renamed {
        from: GitPath,
    },
    Copied {
        from: GitPath,
    },
    /// Cambio di tipo (file ↔ symlink ↔ submodule).
    TypeChange,
    /// Mai aggiunto all'index.
    Untracked,
}

impl Change {
    /// Lettera stile `git status --short`.
    pub fn letter(&self) -> char {
        match self {
            Self::Added => 'A',
            Self::Modified => 'M',
            Self::Deleted => 'D',
            Self::Renamed { .. } => 'R',
            Self::Copied { .. } => 'C',
            Self::TypeChange => 'T',
            Self::Untracked => '?',
        }
    }
}

/// Stato di un file nella working copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStatus {
    pub path: GitPath,
    /// Modifica già nell'index (staged), rispetto a HEAD.
    pub staged: Option<Change>,
    /// Modifica nella working tree non ancora nell'index.
    pub unstaged: Option<Change>,
    /// In conflitto (merge, rebase, cherry-pick…).
    pub conflicted: bool,
}

/// Operazione lasciata a metà nel repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InProgress {
    Merge,
    Rebase,
    CherryPick,
    Revert,
    Bisect,
    /// `git am`.
    ApplyMailbox,
}

/// Branch remoto seguito da un branch locale, con divergenza.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upstream {
    /// Nome breve, es. `origin/main`.
    pub name: String,
    pub remote: String,
    pub branch: String,
    /// `None` se il ref di tracking non esiste (mai fatto fetch, o branch remoto cancellato).
    pub divergence: Option<Divergence>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Divergence {
    /// Commit locali non presenti sull'upstream.
    pub ahead: u32,
    /// Commit dell'upstream non presenti in locale.
    pub behind: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Head {
    /// HEAD punta a un branch con almeno un commit.
    Branch { name: String, target: Oid },
    /// HEAD punta a un branch senza commit (repo appena creato).
    Unborn { name: String },
    /// HEAD staccato su un commit.
    Detached(Oid),
}

impl Head {
    pub fn branch_name(&self) -> Option<&str> {
        match self {
            Self::Branch { name, .. } | Self::Unborn { name } => Some(name),
            Self::Detached(_) => None,
        }
    }
}

/// Stato della working copy, prodotto da `GitBackend::status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoStatus {
    pub head: Head,
    pub upstream: Option<Upstream>,
    pub in_progress: Option<InProgress>,
    /// Ordinati per path.
    pub files: Vec<FileStatus>,
}

impl RepoStatus {
    pub fn is_dirty(&self) -> bool {
        !self.files.is_empty()
    }

    pub fn conflicts(&self) -> usize {
        self.files.iter().filter(|f| f.conflicted).count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalBranch {
    /// Nome breve (`feature/x`).
    pub name: String,
    pub target: Oid,
    pub is_head: bool,
    pub upstream: Option<Upstream>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteBranch {
    pub remote: String,
    /// Nome senza il remote (`main` per `origin/main`).
    pub name: String,
    pub target: Oid,
}

impl RemoteBranch {
    pub fn full_name(&self) -> String {
        format!("{}/{}", self.remote, self.name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    /// Commit a cui punta (già sbucciato se il tag è annotato).
    pub target: Oid,
    pub annotated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stash {
    /// `n` di `stash@{n}`.
    pub index: usize,
    pub message: String,
    pub target: Oid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub fetch_url: Option<String>,
    pub push_url: Option<String>,
}

/// Tutti i riferimenti del repository, ordinati per nome (stash per indice).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Refs {
    pub local: Vec<LocalBranch>,
    pub remote: Vec<RemoteBranch>,
    pub tags: Vec<Tag>,
    pub stashes: Vec<Stash>,
    pub remotes: Vec<Remote>,
}

/// Richiesta di annullamento condivisa tra chi avvia un'operazione e chi la esegue.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Riassunto di un commit (dashboard): niente diff, solo intestazione.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitSummary {
    pub id: Oid,
    pub summary: String,
    pub author: String,
    /// Data del committer, secondi Unix.
    pub time: i64,
}

/// Esito di un fetch: riferimenti remoti cambiati (confronto prima/dopo, indipendente dall'output di git).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FetchSummary {
    pub new: u32,
    pub updated: u32,
    pub deleted: u32,
}

impl FetchSummary {
    pub fn is_empty(&self) -> bool {
        self.new + self.updated + self.deleted == 0
    }
}

/// Avanzamento di un'operazione lunga (es. una riga di progresso di `git fetch`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Progress {
    pub message: String,
    pub percent: Option<u8>,
}

/// Come integrare le novità del remote in un pull.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PullMode {
    /// `git pull --no-rebase`: commit di merge se le storie divergono.
    #[default]
    Merge,
    /// `git pull --rebase`: i commit locali vengono riapplicati sopra quelli del remote.
    Rebase,
    /// `git pull --ff-only`: solo avanzamento veloce, altrimenti errore senza toccare nulla.
    FastForwardOnly,
}

impl Upstream {
    pub fn target(&self) -> Option<RemoteTarget> {
        (!self.remote.is_empty() && !self.branch.is_empty()).then(|| RemoteTarget {
            remote: self.remote.clone(),
            branch: self.branch.clone(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Hash)]
pub struct RemoteTarget {
    pub remote: String,
    pub branch: String,
}

impl RemoteTarget {
    pub fn new(remote: impl Into<String>, branch: impl Into<String>) -> Self {
        Self {
            remote: remote.into(),
            branch: branch.into(),
        }
    }

    pub fn full_name(&self) -> String {
        format!("{}/{}", self.remote, self.branch)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PullOptions {
    pub mode: PullMode,
    pub source: Option<RemoteTarget>,
    pub set_upstream: bool,
}

impl PullOptions {
    pub fn upstream(mode: PullMode) -> Self {
        Self {
            mode,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PushOptions {
    /// `--force-with-lease`: sovrascrive il branch remoto solo se nessun altro lo ha aggiornato nel frattempo.
    pub force_with_lease: bool,
    /// Dove pubblicare il branch corrente (`<remote> HEAD:refs/heads/<branch>`). `None`: `git push` senza
    /// argomenti (upstream / `push.default`).
    pub target: Option<RemoteTarget>,
    pub set_upstream: bool,
}

/// Un branch locale e il suo corrispondente sul remote, per push e pull di più branch insieme.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BranchPair {
    /// Branch locale (`feature/x`).
    pub local: String,
    /// Branch sul remote, senza il nome del remote.
    pub remote_branch: String,
    /// Dopo l'operazione imposta `remote/remote_branch` come upstream di `local`.
    pub set_upstream: bool,
}

pub fn preferred_remote<'a, I>(names: I) -> Option<&'a str>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut first = None;
    for n in names {
        if n == "origin" {
            return Some(n);
        }
        first.get_or_insert(n);
    }
    first
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CommitOptions {
    pub amend: bool,
    /// Aggiunge `Signed-off-by:` (la firma GPG/SSH segue la configurazione di git).
    pub signoff: bool,
}

/// Dove applicare una patch della working copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchTarget {
    /// Nell'index (stage di hunk o righe).
    Stage,
    /// Al contrario nell'index (unstage).
    Unstage,
    /// Al contrario nei file (scarta le modifiche: distruttivo).
    Discard,
}

/// Esito di un'operazione che integra commit (merge, rebase, cherry-pick, revert, applicazione di uno stash).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Integration {
    Done,
    /// Si è fermata su conflitti: l'operazione resta in corso finché non viene continuata o annullata.
    Conflicts,
}

/// Azione su un'operazione in corso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sequence {
    Continue,
    /// Annulla tutta l'operazione e torna allo stato precedente (le risoluzioni fatte vanno perse).
    Abort,
    /// Solo rebase/cherry-pick: salta il commit corrente.
    Skip,
}

/// Submodule dichiarato in `.gitmodules`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submodule {
    pub name: String,
    /// Percorso nel repo padre.
    pub path: GitPath,
    pub url: Option<String>,
    /// Commit registrato dal repo padre (nell'index).
    pub recorded: Option<Oid>,
    /// Commit in checkout nel submodule; `None` se non è inizializzato.
    pub checked_out: Option<Oid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmoduleState {
    /// Mai scaricato (`git submodule update --init` non ancora eseguito).
    NotInitialized,
    /// In checkout il commit registrato dal padre.
    UpToDate,
    /// In checkout un commit diverso da quello registrato.
    Changed,
}

impl Submodule {
    pub fn state(&self) -> SubmoduleState {
        match self.checked_out {
            None => SubmoduleState::NotInitialized,
            Some(id) if Some(id) == self.recorded => SubmoduleState::UpToDate,
            Some(_) => SubmoduleState::Changed,
        }
    }
}

/// Giudizio sul commit in prova durante un bisect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BisectMark {
    /// Il problema non c'è.
    Good,
    /// Il problema c'è.
    Bad,
    /// Non si può provare (non compila…): git ne sceglie un altro vicino.
    Skip,
}

/// A che punto è un bisect dopo un passo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BisectStep {
    /// Git ha portato la working copy su `commit`, da provare. `remaining`: commit ancora possibili dopo questo;
    /// `steps`: passi stimati.
    Testing { commit: Oid, remaining: u32, steps: u32 },
    /// Trovato il primo commit con il problema.
    Found(Oid),
}

/// Come `git reset` sposta il branch corrente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetMode {
    /// Le modifiche dei commit tolti restano in stage.
    Soft,
    /// Le modifiche restano nei file, fuori dallo stage.
    Mixed,
    /// **Distruttivo**: file e stage tornano al commit scelto.
    Hard,
    /// Come `Hard`, ma si ferma invece di toccare file con modifiche locali.
    Keep,
}

/// Una voce del reflog: dove puntava un riferimento e perché.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReflogEntry {
    pub id: Oid,
    pub previous: Option<Oid>,
    /// Es. `commit: Fix lint`, `rebase (finish): refs/heads/main onto …`.
    pub message: String,
    pub time: i64,
}

impl ReflogEntry {
    /// Parte prima dei due punti (`commit`, `reset`, `rebase (finish)`…).
    pub fn action(&self) -> &str {
        self.message
            .split_once(": ")
            .map_or(self.message.as_str(), |(a, _)| a)
    }
}

/// Un commit proposto per il rebase interattivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RebaseCommit {
    pub summary: CommitSummary,
    pub message: String,
    pub is_merge: bool,
}

/// Cosa fare di un commit nel rebase interattivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RebaseAction {
    Pick,
    /// Tiene il commit con un nuovo messaggio.
    Reword(String),
    /// Unisce il commit al precedente (più vecchio); il messaggio del gruppo è quello del passo che lo apre.
    Squash,
    /// Unisce il commit al precedente tenendo il messaggio del precedente.
    Fixup,
    Drop,
}

/// Un passo del rebase interattivo, in ordine di applicazione (dal più vecchio).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RebaseStep {
    pub id: Oid,
    pub action: RebaseAction,
}

/// Commit che ha toccato un file (history del file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCommit {
    pub commit: CommitSummary,
    /// Percorso del file in quel commit (cambia con i rename).
    pub path: GitPath,
}

/// Una riga del blame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlameLine {
    pub commit: Oid,
    pub author: String,
    pub time: i64,
    pub summary: String,
    pub text: String,
}
