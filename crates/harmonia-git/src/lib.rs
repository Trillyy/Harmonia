//! Operazioni Git su **un singolo** repository, dietro il trait [`GitBackend`].
//!
//! Lettura via `gix`, scritture locali via `git2` dove `gix` non arriva, rete e hook via CLI `git`.
//! Il trait è **sincrono**: concorrenza, code e annullamento dei job stanno sopra (JobRunner, M2). Le
//! operazioni lunghe ricevono un [`Cancel`] e consegnano i risultati a blocchi.

mod advanced;
mod cli;
pub mod failures;
mod gix_backend;
pub mod history;
mod write;

use std::path::{Path, PathBuf};

use harmonia_core::Oid;
use harmonia_core::diff::{CommitDetail, Comparison, DiffOptions, FileBytes, FileChange, FileDiff};
use harmonia_core::history::{CommitInput, CommitOrder};
use harmonia_core::patch::FilePatch;
use harmonia_core::repo::{
    BisectMark, BisectStep, BlameLine, BranchPair, Cancel, CommitOptions, CommitSummary, Divergence,
    FetchSummary, FileCommit, GitPath, Head, InProgress, Integration, PatchTarget, Progress, PullOptions,
    PushOptions, RebaseCommit, RebaseStep, ReflogEntry, Refs, RepoHandle, RepoStatus, ResetMode, Sequence,
    Submodule,
};

pub use cli::redact as redact_credentials;
pub use gix_backend::{DIVERGENCE_CAP, GixBackend};
use harmonia_i18n::tr;

/// Versione della CLI `git` installata (`git version 2.47.1.windows.1`). Avvia un processo: da non chiamare sul
/// thread UI.
pub fn git_version() -> Result<String, GitError> {
    cli::run_text(Path::new("."), &["--version"]).map(|out| out.trim().to_owned())
}

/// Ambito della configurazione di git.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigScope {
    /// `~/.gitconfig`: vale per tutti i repository dell'utente.
    Global,
    /// `.git/config` del repository.
    Local,
}

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("{}", tr().err_not_a_repository(.0.display()))]
    NotARepository(PathBuf),
    #[error("{}", tr().err_open(.0))]
    Open(String),
    #[error("{}", tr().err_refs(.0))]
    Refs(String),
    #[error("{}", tr().err_status(.0))]
    Status(String),
    #[error("{}", tr().err_walk(.0))]
    Walk(String),
    /// Un comando `git` esterno è fallito: messaggio d'errore di git (ultime righe di stderr).
    #[error("{0}")]
    Command(String),
    #[error("{}", tr().err_git_not_found(.0))]
    GitNotFound(String),
    /// Il remote ha rifiutato le credenziali o non è stato possibile chiederle.
    #[error("{}", tr().err_auth(.0))]
    Auth(String),
    #[error("{}", tr().err_no_remote())]
    NoRemote,
    #[error("{}", tr().err_cancelled())]
    Cancelled,
    #[error("{}", tr().err_timeout(*.0))]
    Timeout(u64),
}

/// Da usare in `map_err`: conservano solo il testo dell'errore d'origine.
impl GitError {
    pub(crate) fn open(e: impl std::fmt::Display) -> Self {
        Self::Open(e.to_string())
    }

    pub(crate) fn refs(e: impl std::fmt::Display) -> Self {
        Self::Refs(e.to_string())
    }

    pub(crate) fn status(e: impl std::fmt::Display) -> Self {
        Self::Status(e.to_string())
    }

    pub(crate) fn walk(e: impl std::fmt::Display) -> Self {
        Self::Walk(e.to_string())
    }

    pub(crate) fn command(e: impl std::fmt::Display) -> Self {
        Self::Command(e.to_string())
    }
}

/// Parametri di una visita della history.
#[derive(Debug, Clone)]
pub struct LogQuery {
    pub order: CommitOrder,
    /// Dimensione del primo blocco: piccola, perché la UI mostri subito qualcosa.
    pub first_batch: usize,
    pub batch: usize,
    /// Revisioni da cui partire (branch, tag, `HEAD`, SHA). `None`: tutti i branch, i remote, i tag e HEAD.
    pub revs: Option<Vec<String>>,
}

impl Default for LogQuery {
    fn default() -> Self {
        Self {
            order: CommitOrder::Auto,
            first_batch: 200,
            batch: 1024,
            revs: None,
        }
    }
}

/// Esito di una visita completata o annullata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogOutcome {
    /// Ordine effettivamente usato (risolto se era `Auto`).
    pub order: CommitOrder,
    pub cancelled: bool,
}

/// Come eseguire un comando `git` lungo (di solito di rete): il processo termina se `cancel` scatta o dopo
/// `timeout`; le righe di avanzamento arrivano a `progress`.
pub struct Net<'a> {
    pub timeout: std::time::Duration,
    pub cancel: &'a Cancel,
    pub progress: &'a mut dyn FnMut(Progress),
}

impl<'a> Net<'a> {
    pub fn new(
        timeout: std::time::Duration,
        cancel: &'a Cancel,
        progress: &'a mut dyn FnMut(Progress),
    ) -> Self {
        Self {
            timeout,
            cancel,
            progress,
        }
    }
}

impl std::fmt::Debug for Net<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Net")
            .field("timeout", &self.timeout)
            .field("cancel", &self.cancel)
            .finish_non_exhaustive()
    }
}

/// Operazioni Git su un repository. Implementazioni: [`GixBackend`]; in futuro `git2` e CLI per le scritture
/// e la rete, dietro la stessa interfaccia.
pub trait GitBackend: Send + Sync + std::fmt::Debug {
    /// Trova il repository che contiene `path` (anche una sottocartella della working tree).
    fn open(&self, path: &Path) -> Result<RepoHandle, GitError>;

    /// HEAD corrente. Economico: non legge la working tree.
    fn head(&self, repo: &RepoHandle) -> Result<Head, GitError>;

    /// HEAD, upstream con ahead/behind, operazione in corso e file modificati (staged, non staged, untracked).
    fn status(&self, repo: &RepoHandle) -> Result<RepoStatus, GitError>;

    /// Come [`Self::status`], ma senza parallelismo interno: per leggere molti repo insieme (dashboard), dove la
    /// concorrenza la dà il chiamante. Misurato in M6 (60 repo × 3.000 file, Windows): i thread interni di ogni
    /// status in competizione tra loro rallentano la lettura complessiva del 20–30%.
    fn status_sequential(&self, repo: &RepoHandle) -> Result<RepoStatus, GitError> {
        self.status(repo)
    }

    /// Branch locali (con upstream e ahead/behind), remoti, tag, stash e remote configurati.
    fn refs(&self, repo: &RepoHandle) -> Result<Refs, GitError>;

    /// Intestazione di un commit (oggetto, autore, data) senza calcolare il diff.
    fn commit_summary(&self, repo: &RepoHandle, id: &Oid) -> Result<CommitSummary, GitError>;

    /// Momento dell'ultimo fetch (modifica di `FETCH_HEAD`), se mai eseguito.
    fn last_fetch(&self, repo: &RepoHandle) -> Option<std::time::SystemTime>;

    /// `git fetch --all` con la CLI (autenticazione, proxy e hook dell'utente). Senza remote configurati: [`GitError::NoRemote`].
    fn fetch(&self, repo: &RepoHandle, net: &mut Net<'_>) -> Result<FetchSummary, GitError>;

    // --- Working copy (scritture locali, via CLI `git`) ---

    /// Diff di un file della working copy. `staged`: HEAD → index; altrimenti index → file. `untracked`: il file
    /// non è nell'index e viene mostrato come aggiunta completa.
    fn working_patch(
        &self,
        repo: &RepoHandle,
        path: &GitPath,
        staged: bool,
        untracked: bool,
    ) -> Result<FilePatch, GitError> {
        self.working_patch_with(repo, path, staged, untracked, &DiffOptions::default())
    }

    /// Come [`Self::working_patch`], con righe di contesto e spazi ignorati a scelta. Con
    /// `ignore_whitespace` la patch non corrisponde al contenuto reale: serve solo a mostrarla.
    fn working_patch_with(
        &self,
        repo: &RepoHandle,
        path: &GitPath,
        staged: bool,
        untracked: bool,
        options: &DiffOptions,
    ) -> Result<FilePatch, GitError>;

    /// Diff in stage di un file rinominato da `from`: solo le righe cambiate, come modifica del file `path`.
    fn renamed_patch(
        &self,
        repo: &RepoHandle,
        from: &GitPath,
        path: &GitPath,
        options: &DiffOptions,
    ) -> Result<FilePatch, GitError>;

    /// Contenuto del lato nuovo del diff di un file della working copy: l'index se `staged`, altrimenti il file sul
    /// disco. `None` se non è un file normale o supera `max_bytes`.
    fn working_text(
        &self,
        repo: &RepoHandle,
        path: &GitPath,
        staged: bool,
        max_bytes: u64,
    ) -> Result<Option<String>, GitError>;

    /// Contenuto dei due lati del diff di un file della working copy: HEAD e index se `staged`, altrimenti index e
    /// file sul disco. `from`: nome che aveva in HEAD un file rinominato in stage. Non legge oltre `max_bytes` per lato.
    fn working_bytes(
        &self,
        repo: &RepoHandle,
        path: &GitPath,
        from: Option<&GitPath>,
        staged: bool,
        max_bytes: u64,
    ) -> Result<[FileBytes; 2], GitError>;

    /// Aggiunge all'index (anche cancellazioni e file non tracciati).
    fn stage(&self, repo: &RepoHandle, paths: &[GitPath]) -> Result<(), GitError>;

    /// Riporta l'index allo stato di HEAD per questi file (le modifiche restano nei file). Di una rinomina vanno
    /// passati entrambi i nomi: con il solo nome nuovo quello vecchio resterebbe cancellato nell'index.
    fn unstage(&self, repo: &RepoHandle, paths: &[GitPath]) -> Result<(), GitError>;

    /// **Distruttivo**: riporta i file allo stato dell'index, perdendo le modifiche non in stage.
    fn discard(&self, repo: &RepoHandle, paths: &[GitPath]) -> Result<(), GitError>;

    /// **Distruttivo**: cancella file e cartelle non tracciati (mai quelli ignorati).
    fn remove_untracked(&self, repo: &RepoHandle, paths: &[GitPath]) -> Result<(), GitError>;

    /// Applica una patch costruita con [`FilePatch::select`] (stage/unstage/discard di hunk o righe).
    fn apply_patch(&self, repo: &RepoHandle, patch: Vec<u8>, target: PatchTarget) -> Result<(), GitError>;

    /// Crea un commit con ciò che è in stage (hook e firme secondo la configurazione di git).
    fn create_commit(&self, repo: &RepoHandle, message: &str, options: CommitOptions)
    -> Result<(), GitError>;

    /// Messaggio completo di un commit (per l'amend).
    fn commit_message(&self, repo: &RepoHandle, id: &Oid) -> Result<String, GitError>;
    /// Aiuti per scrivere il messaggio di commit: messaggi recenti e co-autori possibili.
    /// Un repo senza commit dà liste vuote, non un errore.
    fn commit_helpers(&self, repo: &RepoHandle) -> Result<CommitHelpers, GitError>;
    /// Testo del modello di commit (`commit.template`), senza le righe di commento (`#`) e senza spazi in fondo;
    /// `None` se non c'è o è vuoto.
    fn commit_template(&self, repo: &RepoHandle) -> Result<Option<String>, GitError>;

    // --- Branch ---

    fn checkout(&self, repo: &RepoHandle, branch: &str) -> Result<(), GitError>;
    /// Passa al commit di un tag, con HEAD staccato.
    fn checkout_tag(&self, repo: &RepoHandle, tag: &str) -> Result<(), GitError>;
    fn create_branch(
        &self,
        repo: &RepoHandle,
        name: &str,
        start: Option<&str>,
        checkout: bool,
    ) -> Result<(), GitError>;
    fn rename_branch(&self, repo: &RepoHandle, old: &str, new: &str) -> Result<(), GitError>;
    /// Senza `force` git rifiuta di eliminare un branch non unito.
    fn delete_branch(&self, repo: &RepoHandle, name: &str, force: bool) -> Result<(), GitError>;

    /// Nomi dei branch locali e remoti (`origin/x`), senza calcolare la divergenza: economico.
    fn branch_names(&self, repo: &RepoHandle) -> Result<BranchNames, GitError>;

    /// Crea un tag su `target` (HEAD se `None`): annotato se c'è un messaggio, leggero altrimenti.
    fn create_tag(
        &self,
        repo: &RepoHandle,
        name: &str,
        message: Option<&str>,
        target: Option<&str>,
    ) -> Result<(), GitError>;
    /// Elimina il tag locale (sul remote resta: vedi [`Self::delete_remote_tag`]).
    fn delete_tag(&self, repo: &RepoHandle, name: &str) -> Result<(), GitError>;

    /// Crea il branch locale `local` che segue il branch remoto (`origin/x`) e ci passa. Con più remote che hanno
    /// lo stesso branch, `checkout x` sarebbe ambiguo: qui il remote è esplicito.
    fn checkout_remote_branch(
        &self,
        repo: &RepoHandle,
        remote_branch: &str,
        local: &str,
    ) -> Result<(), GitError>;

    // --- Remote e configurazione ---

    fn add_remote(&self, repo: &RepoHandle, name: &str, url: &str) -> Result<(), GitError>;
    fn rename_remote(&self, repo: &RepoHandle, old: &str, new: &str) -> Result<(), GitError>;
    /// Cambia l'URL di fetch (`push = false`) o quello di push, se diverso.
    fn set_remote_url(&self, repo: &RepoHandle, name: &str, url: &str, push: bool) -> Result<(), GitError>;
    /// **Distruttivo**: rimuove il remote, i suoi branch remoti e il tracking dei branch locali collegati.
    fn remove_remote(&self, repo: &RepoHandle, name: &str) -> Result<(), GitError>;
    /// Valore di una chiave di configurazione in un ambito (`None` se non impostata lì). `repo` serve per
    /// l'ambito locale; per quello globale può mancare.
    fn config_get(
        &self,
        repo: Option<&RepoHandle>,
        scope: ConfigScope,
        key: &str,
    ) -> Result<Option<String>, GitError>;
    /// Imposta una chiave; con `value` vuoto la rimuove dall'ambito.
    fn config_set(
        &self,
        repo: Option<&RepoHandle>,
        scope: ConfigScope,
        key: &str,
        value: &str,
    ) -> Result<(), GitError>;

    // --- Integrazione di commit e conflitti ---

    /// `git merge <target>` nel branch corrente; `no_ff` forza un commit di merge.
    fn merge(&self, repo: &RepoHandle, target: &str, no_ff: bool) -> Result<Integration, GitError>;
    /// **Riscrive la storia**: riapplica i commit del branch corrente sopra `onto`.
    fn rebase(&self, repo: &RepoHandle, onto: &str) -> Result<Integration, GitError>;
    fn cherry_pick(&self, repo: &RepoHandle, commit: &Oid) -> Result<Integration, GitError>;
    /// Crea un commit che annulla le modifiche di `commit`.
    fn revert(&self, repo: &RepoHandle, commit: &Oid) -> Result<Integration, GitError>;
    /// Sposta il branch corrente (o HEAD staccato) su `target`. Con [`ResetMode::Hard`] è **distruttivo**.
    fn reset(&self, repo: &RepoHandle, target: &str, mode: ResetMode) -> Result<(), GitError>;
    /// Commit da HEAD fino a `base` incluso (solo primo genitore), dal più recente, al massimo `limit`. Errore se
    /// `base` non è un antenato di HEAD o se i commit sono più di `limit`.
    fn rebase_commits(
        &self,
        repo: &RepoHandle,
        base: &Oid,
        limit: usize,
    ) -> Result<Vec<RebaseCommit>, GitError>;
    /// **Riscrive la storia**: rebase interattivo a partire da `base` (incluso) con i passi indicati, in ordine di
    /// applicazione. Si ferma sui conflitti come [`Self::rebase`].
    fn rebase_interactive(
        &self,
        repo: &RepoHandle,
        base: &Oid,
        steps: &[RebaseStep],
    ) -> Result<Integration, GitError>;
    /// Avvia un bisect: `bad` ha il problema, `good` no (di solito un antenato). Git porta la working copy (HEAD
    /// staccato) sul commit a metà strada. Per terminarlo: [`Self::sequence`] con [`InProgress::Bisect`] e
    /// [`Sequence::Abort`], che riporta HEAD dov'era.
    fn bisect_start(&self, repo: &RepoHandle, bad: &str, good: &str) -> Result<BisectStep, GitError>;
    /// Giudica il commit in prova (o `commit`, se dato) e passa al successivo.
    fn bisect_mark(
        &self,
        repo: &RepoHandle,
        mark: BisectMark,
        commit: Option<&str>,
    ) -> Result<BisectStep, GitError>;
    /// Submodule del repository (vuoto se non c'è `.gitmodules`). Legge solo configurazione, index e HEAD di
    /// ogni submodule: non controlla le modifiche nei loro file.
    fn submodules(&self, repo: &RepoHandle) -> Result<Vec<Submodule>, GitError>;
    /// Scarica (se serve) e porta i submodule indicati (tutti se `paths` è vuoto) sul commit registrato dal repo
    /// padre, anche quelli annidati: `git submodule update --init --recursive`.
    fn submodule_update(&self, repo: &RepoHandle, paths: &[GitPath]) -> Result<(), GitError>;
    /// Il commit come patch in formato email (`git format-patch`), da applicare altrove con
    /// [`Self::apply_patch_file`] o `git am`.
    fn format_patch(&self, repo: &RepoHandle, commit: &Oid) -> Result<String, GitError>;
    /// Applica un file di patch. In formato email (da `git format-patch`) diventa un commit con autore e messaggio
    /// originali (`git am --3way`, si ferma sui conflitti come [`Self::cherry_pick`]); un diff semplice modifica
    /// solo i file (`git apply`).
    fn apply_patch_file(&self, repo: &RepoHandle, path: &std::path::Path) -> Result<Integration, GitError>;
    /// Continua, annulla o salta l'operazione in corso.
    fn sequence(&self, repo: &RepoHandle, op: InProgress, action: Sequence) -> Result<Integration, GitError>;
    /// Risolve i conflitti prendendo la versione nostra (`ours`) o loro, e segna i file come risolti.
    fn take_side(&self, repo: &RepoHandle, paths: &[GitPath], ours: bool) -> Result<(), GitError>;
    /// Apre il merge tool configurato in git sul file e aspetta che venga chiuso.
    fn mergetool(&self, repo: &RepoHandle, path: &GitPath, cancel: &Cancel) -> Result<(), GitError>;

    // --- Stash ---

    /// Mette da parte le modifiche (solo `paths` se non vuoto; con `include_untracked` anche i file nuovi).
    fn stash_push(
        &self,
        repo: &RepoHandle,
        message: Option<&str>,
        paths: &[GitPath],
        include_untracked: bool,
    ) -> Result<(), GitError>;
    /// Riapplica `stash@{index}`; con `pop` lo elimina se l'applicazione riesce senza conflitti.
    fn stash_apply(&self, repo: &RepoHandle, index: usize, pop: bool) -> Result<Integration, GitError>;
    /// **Distruttivo**: elimina `stash@{index}`.
    fn stash_drop(&self, repo: &RepoHandle, index: usize) -> Result<(), GitError>;

    // --- Ricerca e timeline ---

    /// Commit con data tra `since` e `until` (secondi Unix, inclusi), di tutti i ref, dal più recente, al
    /// massimo `limit`.
    fn commits_between(
        &self,
        repo: &RepoHandle,
        since: i64,
        until: i64,
        limit: usize,
    ) -> Result<Vec<CommitSummary>, GitError>;

    /// Commit il cui messaggio **completo** (anche il corpo) contiene tutte le `words`, senza distinzione di
    /// maiuscole; con `authors`, solo di un autore che ne contiene uno. Annullabile (il processo git viene chiuso).
    fn grep_log(
        &self,
        repo: &RepoHandle,
        words: &[String],
        authors: &[String],
        limit: usize,
        cancel: &Cancel,
    ) -> Result<Vec<CommitSummary>, GitError>;

    /// Commit di tutti i ref che hanno modificato `path` (file o cartella, relativo alla radice del repo), come
    /// `git log --all -- path`. Annullabile (il processo git viene chiuso).
    fn commits_touching(&self, repo: &RepoHandle, path: &str, cancel: &Cancel) -> Result<Vec<Oid>, GitError>;

    // --- File ---

    /// Commit che hanno toccato il file (seguendo i rename), al massimo `limit`: quelli raggiungibili da HEAD e, se
    /// indicato, anche da `at` (un file visto in un commit può stare su un altro branch).
    fn file_history(
        &self,
        repo: &RepoHandle,
        path: &GitPath,
        at: Option<&Oid>,
        limit: usize,
    ) -> Result<Vec<FileCommit>, GitError>;
    /// Blame del file in HEAD (o in `at`).
    fn blame(
        &self,
        repo: &RepoHandle,
        path: &GitPath,
        at: Option<&Oid>,
        cancel: &Cancel,
    ) -> Result<Vec<BlameLine>, GitError>;

    // --- Rete ---

    /// Come [`Self::fetch`], ma solo dal remote indicato.
    fn fetch_remote(
        &self,
        repo: &RepoHandle,
        remote: &str,
        net: &mut Net<'_>,
    ) -> Result<FetchSummary, GitError>;

    fn divergence_between(&self, repo: &RepoHandle, local: &str, other: &str) -> Option<Divergence>;

    /// Reflog di `reference` (`HEAD`, `refs/heads/main`…), dalla voce più recente, al massimo `limit`. Vuoto se il
    /// riferimento non ha reflog.
    fn reflog(&self, repo: &RepoHandle, reference: &str, limit: usize) -> Result<Vec<ReflogEntry>, GitError>;

    /// Pubblica un tag sul remote indicato.
    fn push_tag(&self, repo: &RepoHandle, remote: &str, tag: &str, net: &mut Net<'_>)
    -> Result<(), GitError>;

    /// **Distruttivo**: elimina il tag dal remote indicato (chi lo ha già scaricato lo conserva).
    fn delete_remote_tag(
        &self,
        repo: &RepoHandle,
        remote: &str,
        tag: &str,
        net: &mut Net<'_>,
    ) -> Result<(), GitError>;

    /// `git clone url dest` (eventualmente su `branch`). Non richiede un repository esistente.
    fn clone_repo(
        &self,
        url: &str,
        dest: &Path,
        branch: Option<&str>,
        net: &mut Net<'_>,
    ) -> Result<(), GitError>;

    fn pull(&self, repo: &RepoHandle, options: &PullOptions, net: &mut Net<'_>) -> Result<(), GitError>;

    fn push(&self, repo: &RepoHandle, options: &PushOptions, net: &mut Net<'_>) -> Result<(), GitError>;

    /// Pubblica più branch locali su `remote` con un solo `git push`; quelli con `set_upstream` diventano tracciati.
    #[allow(clippy::too_many_arguments)]
    fn push_branches(
        &self,
        repo: &RepoHandle,
        remote: &str,
        branches: &[BranchPair],
        force_with_lease: bool,
        net: &mut Net<'_>,
    ) -> Result<(), GitError>;

    /// Aggiorna in solo fast-forward branch locali **non estratti** dai loro branch su `remote`, con un solo
    /// `git fetch remote b:refs/heads/l…`. Un branch che non avanza in fast-forward resta invariato e fa fallire
    /// l'operazione (gli altri vengono comunque aggiornati).
    fn fast_forward_branches(
        &self,
        repo: &RepoHandle,
        remote: &str,
        branches: &[BranchPair],
        net: &mut Net<'_>,
    ) -> Result<(), GitError>;

    /// Per ogni path (relativo alla working tree) dice se è escluso da `.gitignore`, `info/exclude` o
    /// `core.excludesFile`, anche quando è dentro una cartella esclusa. Serve a filtrare gli eventi del file watcher.
    fn ignored(&self, repo: &RepoHandle, paths: &[PathBuf]) -> Result<Vec<bool>, GitError>;

    /// Metadati di un commit e file cambiati rispetto al primo genitore (rename riconosciuti).
    fn commit(&self, repo: &RepoHandle, id: &Oid) -> Result<CommitDetail, GitError>;

    /// Confronta due revisioni qualsiasi (branch, tag, SHA, `HEAD~2`...): file cambiati da `base` a `target`
    /// (dal loro punto di divergenza con `from_merge_base`) e commit presenti su un solo lato, al massimo `limit`
    /// per lato. I diff dei singoli file si leggono con [`Self::file_diff`].
    fn compare(
        &self,
        repo: &RepoHandle,
        base: &str,
        target: &str,
        from_merge_base: bool,
        limit: usize,
    ) -> Result<Comparison, GitError>;

    /// Diff di un file di un commit o di un confronto (vedi [`GitBackend::commit`], [`GitBackend::compare`]).
    fn file_diff(&self, repo: &RepoHandle, change: &FileChange) -> Result<FileDiff, GitError> {
        self.file_diff_with(repo, change, &DiffOptions::default())
    }

    /// Contenuto di un blob (vedi [`FileChange::old`] e [`FileChange::new`]), se non supera `max_bytes`.
    fn blob_bytes(&self, repo: &RepoHandle, id: &Oid, max_bytes: u64) -> Result<FileBytes, GitError>;

    /// Come [`Self::file_diff`], con le opzioni dell'utente.
    fn file_diff_with(
        &self,
        repo: &RepoHandle,
        change: &FileChange,
        options: &DiffOptions,
    ) -> Result<FileDiff, GitError>;

    /// Visita la history di tutti i ref, dal più recente, consegnando i commit a blocchi a `sink`.
    fn log(
        &self,
        repo: &RepoHandle,
        query: &LogQuery,
        cancel: &Cancel,
        sink: &mut dyn FnMut(LogEvent),
    ) -> Result<LogOutcome, GitError>;
}

/// Vedi [`GitBackend::commit_helpers`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommitHelpers {
    /// Messaggi completi degli ultimi commit (senza merge) di HEAD, dal più recente, senza doppioni.
    pub recent: Vec<String>,
    /// `Nome <email>` di chi ha fatto commit di recente, dal più recente, un'email una volta sola, escluso l'utente.
    pub co_authors: Vec<String>,
}

/// Branch di un repository, solo i nomi.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BranchNames {
    pub local: Vec<String>,
    /// Nomi completi dei branch remoti (`origin/main`), senza `HEAD`.
    pub remote: Vec<String>,
    /// Remote configurati.
    pub remotes: Vec<String>,
    pub tags: Vec<String>,
}

impl BranchNames {
    pub fn has_local(&self, name: &str) -> bool {
        self.local.iter().any(|b| b == name)
    }

    /// Esiste un branch remoto con questo nome breve (es. `feature/x` → `origin/feature/x`).
    pub fn has_remote(&self, name: &str) -> bool {
        self.remote
            .iter()
            .any(|b| b.split_once('/').is_some_and(|(_, n)| n == name))
    }

    pub fn has_tag(&self, name: &str) -> bool {
        self.tags.iter().any(|t| t == name)
    }

    /// Remote preferito: `origin` se esiste, altrimenti il primo.
    pub fn preferred_remote(&self) -> Option<&str> {
        harmonia_core::repo::preferred_remote(self.remotes.iter().map(String::as_str))
    }
}

/// Eventi prodotti da [`GitBackend::log`], in quest'ordine: `Started`, poi zero o più `Batch`.
#[derive(Debug)]
pub enum LogEvent {
    /// L'ordine è stato deciso; i commit stanno per arrivare.
    Started {
        order: CommitOrder,
    },
    Batch(Vec<CommitInput>),
}
