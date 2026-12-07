//! Operazioni di massa: dialogo con anteprima e report.

use crate::{Tr, choose, strings};

strings! {
    bulk_create_branch => "Crea branch", "Create branch";
    bulk_checkout_branch => "Checkout branch", "Checkout branch";
    bulk_delete_branch => "Elimina branch", "Delete branch";
    bulk_merge => "Merge da un branch", "Merge from a branch";
    bulk_merge_note => "Unisce il branch indicato nel branch corrente di ogni repo. Vale il branch locale con quel nome; se manca, quello su origin (o sul primo remote). Si può indicare anche un branch remoto, es. origin/main. I repo già aggiornati e quelli dove il branch non esiste vengono saltati.", "Merges the given branch into each repo's current branch. The local branch with that name is used; if missing, the one on origin (or the first remote). A remote branch can also be given, e.g. origin/main. Repos already up to date and those where the branch doesn't exist are skipped.";
    bulk_merge_no_ff => "Crea sempre un commit di merge (--no-ff)", "Always create a merge commit (--no-ff)";
    bulk_merge_keep_conflicts => "In caso di conflitti, lascia il merge in corso da risolvere", "On conflicts, leave the merge in progress to resolve";
    bulk_merge_conflicts_note => "Di default, se un repo va in conflitto il suo merge viene annullato e il repo torna com'era: il report lo segnala.", "By default, if a repo hits conflicts its merge is aborted and the repo goes back to how it was: the report flags it.";
    bulk_merge_keep_warning => "I repo in conflitto resteranno con un merge in corso: andranno risolti uno per uno.", "Repos with conflicts will be left with a merge in progress: each must be resolved one by one.";
    bulk_stage_all => "Stage di tutte le modifiche", "Stage all changes";
    bulk_stage_all_note => "Mette in stage tutte le modifiche di ogni repo, compresi i file nuovi e quelli eliminati (come «Stage tutto» nella working copy). Saltati i repo senza modifiche e quelli con un merge, un rebase o dei conflitti in corso.", "Stages every change in each repo, including new and deleted files (like \"Stage all\" in the working copy). Repos without changes and those with a merge, rebase or conflicts in progress are skipped.";
    bulk_commit => "Commit coordinato", "Coordinated commit";
    bulk_tag => "Tag coordinato", "Coordinated tag";
    bulk_delete_tag => "Elimina tag", "Delete tag";
    bulk_clone_missing => "Clona i mancanti", "Clone missing";
    bulk_run_command => "Esegui comando", "Run command";
    bulk_add_remote => "Aggiungi remote", "Add remote";
    bulk_identity => "Imposta identità git", "Set git identity";
    bulk_identity_name => "Nome", "Name";
    bulk_identity_email => "Email", "Email";
    bulk_identity_note => "Scrive user.name e user.email nella configurazione di ogni repo (.git/config): valgono per i commit fatti da Harmonia e da terminale, al posto dell'identità globale. I repo che hanno già questa identità vengono saltati.", "Writes user.name and user.email into each repo's configuration (.git/config): they apply to commits made from Harmonia and from the terminal, instead of the global identity. Repos that already have this identity are skipped.";
    bulk_identity_remember => "Ricorda come identità del workspace (anche per i repo clonati in seguito)", "Remember as the workspace identity (also for repos cloned later)";
    plan_identity_check => "imposta, se diversa", "set, if different";
    bulk_remote_upstream => "Upstream di ogni repo", "Each repo's upstream";
    bulk_remote_note => "Con un remote scelto si usa il branch con lo stesso nome di quello corrente; i repo senza quel remote vengono saltati.", "With a chosen remote the branch with the same name as the current one is used; repos without that remote are skipped.";
    bulk_remote_template_note => "Nome del remote e URL. Nell'URL, {repo} diventa il nome della cartella di ogni repo e {name} il suo nome nel workspace. I repo che hanno già un remote con questo nome vengono saltati.", "Remote name and URL. In the URL, {repo} becomes each repo's folder name and {name} its name in the workspace. Repos that already have a remote with this name are skipped.";

    // Anteprima per repo
    plan_already_present => "già presente", "already present";
    plan_exists => "esiste già", "already exists";
    plan_then_checkout => ", poi checkout", ", then checkout";
    plan_deleted_unmerged => "eliminato anche se non unito", "deleted even if not merged";
    plan_deleted_if_merged => "eliminato se unito", "deleted if merged";
    plan_no_remote => "nessun remote", "no remote";
    plan_unknown => "stato non ancora letto", "status not read yet";
    plan_runs => "ESEGUE", "RUNS";
    plan_skips => "SALTA", "SKIPS";

    // Opzioni
    bulk_checkout_new => "Passa al nuovo branch", "Switch to the new branch";
    bulk_branch_from_current => "Il branch parte dal commit corrente di ogni repo.", "The branch starts from each repo's current commit.";
    bulk_missing_branch => "Dove il branch non esiste (né locale né remoto):", "Where the branch doesn't exist (neither local nor remote):";
    bulk_missing_skip => "salta il repo", "skip the repo";
    bulk_missing_create => "crealo dal commit corrente", "create it from the current commit";
    bulk_skip_dirty => "Salta i repo con modifiche locali", "Skip repos with local changes";
    bulk_delete_note => "Solo i branch locali; quelli remoti non vengono toccati. Il branch corrente non si elimina mai.", "Local branches only; remote ones are not touched. The current branch is never deleted.";
    bulk_force_delete => "Elimina anche se non unito (-D)", "Delete even if not merged (-D)";
    bulk_force_delete_warning => "I commit presenti solo su questi branch non saranno più raggiungibili (recuperabili per un po' dal reflog).", "Commits only on these branches will no longer be reachable (recoverable for a while from the reflog).";
    bulk_ff_only => "Solo fast-forward", "Fast-forward only";
    bulk_set_upstream => "Pubblica i branch senza upstream sul remote (origin o il primo)", "Push branches without upstream to the remote (origin or the first one)";
    bulk_push_never_forced => "Il push di massa non è mai forzato: per quello usa il Push del singolo repo.", "Bulk push is never forced: use the single repo's Push for that.";
    bulk_commit_message_hint => "Messaggio (stesso per tutti i repo)", "Message (same for all repos)";
    bulk_commit_note => "Ogni repo committa ciò che ha in stage.", "Each repo commits what it has staged.";
    bulk_tag_message_hint => "Messaggio (facoltativo: con messaggio il tag è annotato)", "Message (optional: with a message the tag is annotated)";
    bulk_push_tag => "Pubblica il tag sul remote", "Push the tag to the remote";
    bulk_delete_tag_note => "Elimina il tag locale nei repo che lo hanno; gli altri vengono saltati.", "Deletes the local tag in the repos that have it; the others are skipped.";
    bulk_delete_tag_remote => "Elimina anche sul remote (origin o il primo)", "Also delete on the remote (origin or the first one)";
    plan_tag_missing => "tag assente", "tag missing";
    plan_tag_deleted => "eliminato", "deleted";
    plan_tag_deleted_remote => "eliminato, anche sul remote", "deleted, also on the remote";
    bulk_clone_note => "Clona i repo del workspace che hanno un URL ma non sono sul disco.", "Clones workspace repos that have a URL but are not on disk.";
    bulk_command_hint => "es. cargo build, mvn -q test, npm ci", "e.g. cargo build, mvn -q test, npm ci";
    bulk_recent => "Recenti", "Recent";
    bulk_command_warning => "Il comando gira con la shell di sistema nella cartella di ogni repo, con i tuoi permessi.", "The command runs with the system shell in each repo's folder, with your permissions.";
    bulk_wait_status => "Attendi che lo stato di tutti i repo sia letto per poter eseguire.", "Wait until every repo's status has been read before running.";

    // Report
    report_close => "Chiudi", "Close";
    report_queued => "IN CODA", "QUEUED";
    report_running => "IN CORSO", "RUNNING";
    report_skipped => "SALTATO", "SKIPPED";
    report_error => "ERRORE", "ERROR";
}

impl Tr {
    pub fn bulk_label_merge(self, name: &str) -> String {
        choose!(self, format!("Merge di {name}"), format!("Merge {name}"))
    }

    pub fn plan_merge_into(self, source: &str, branch: &str, no_ff: bool) -> String {
        let commit = if no_ff { " (--no-ff)" } else { "" };
        choose!(
            self,
            format!("{source} → {branch}{commit}"),
            format!("{source} → {branch}{commit}")
        )
    }

    pub fn bulk_label_add_remote(self, name: &str) -> String {
        choose!(
            self,
            format!("Aggiungi remote {name}"),
            format!("Add remote {name}")
        )
    }

    pub fn plan_clone_from(self, url: &str) -> String {
        choose!(self, format!("clone da {url}"), format!("clone from {url}"))
    }

    pub fn plan_from(self, branch: &str, then_checkout: bool) -> String {
        let then = if then_checkout {
            self.plan_then_checkout()
        } else {
            ""
        };
        choose!(self, format!("da {branch}{then}"), format!("from {branch}{then}"))
    }

    pub fn plan_created_from(self, branch: &str) -> String {
        choose!(
            self,
            format!("creato da {branch}"),
            format!("created from {branch}")
        )
    }

    pub fn plan_to_integrate(self, n: u32) -> String {
        choose!(
            self,
            format!("{n} commit da integrare (all'ultimo fetch)"),
            format!(
                "{} to integrate (as of the last fetch)",
                self.n_commits(n as usize)
            )
        )
    }

    pub fn plan_push_commits(self, n: u32, upstream: &str) -> String {
        format!("{} → {upstream}", self.n_commits(n as usize))
    }

    pub fn plan_nothing_new(self, upstream: &str) -> String {
        choose!(
            self,
            format!("→ {upstream} (niente di nuovo all'ultimo fetch)"),
            format!("→ {upstream} (nothing new as of the last fetch)")
        )
    }

    pub fn plan_new_upstream(self, remote: &str, branch: &str) -> String {
        choose!(
            self,
            format!("nuovo: {remote}/{branch}"),
            format!("new: {remote}/{branch}")
        )
    }

    pub fn plan_pull_from(self, source: &str) -> String {
        choose!(self, format!("pull da {source}"), format!("pull from {source}"))
    }

    pub fn plan_push_as(self, target: &str, set_upstream: bool) -> String {
        let up = if set_upstream { " (upstream)" } else { "" };
        choose!(
            self,
            format!("push su {target}{up}"),
            format!("push to {target}{up}")
        )
    }

    pub fn plan_push_to(self, remote: &str) -> String {
        choose!(self, format!(", push su {remote}"), format!(", push to {remote}"))
    }

    pub fn plan_tag_on(self, branch: &str, push: &str) -> String {
        choose!(self, format!("su {branch}{push}"), format!("on {branch}{push}"))
    }

    pub fn bulk_label_create(self, name: &str) -> String {
        choose!(self, format!("Crea {name}"), format!("Create {name}"))
    }

    pub fn bulk_label_delete(self, name: &str) -> String {
        choose!(self, format!("Elimina {name}"), format!("Delete {name}"))
    }

    pub fn bulk_label_command(self, cmd: &str) -> String {
        choose!(self, format!("Comando: {cmd}"), format!("Command: {cmd}"))
    }

    pub fn bulk_preview_summary(self, runs: usize, skips: usize) -> String {
        choose!(
            self,
            format!(
                "Anteprima: {} · {}",
                self.n_repos_run(runs),
                self.n_skipped(skips)
            ),
            format!("Preview: {} · {}", self.n_repos_run(runs), self.n_skipped(skips))
        )
    }

    pub fn bulk_preview_loading(self, n: usize) -> String {
        choose!(self, format!(" · {n} in lettura"), format!(" · {n} loading"))
    }

    pub fn bulk_run_on(self, n: usize) -> String {
        choose!(
            self,
            format!("Esegui su {}", self.n_repos(n)),
            format!("Run on {}", self.n_repos(n))
        )
    }

    pub fn report_finished_in(self, seconds: f32) -> String {
        choose!(
            self,
            format!(" · finito in {seconds:.1} s"),
            format!(" · finished in {seconds:.1} s")
        )
    }
}
