//! Spiegazioni dei concetti git, mostrate come tooltip sulle etichette che li usano.

use crate::strings;

strings! {
    // Branch e sincronizzazione
    help_head => "HEAD è il commit su cui stai lavorando: di solito la punta del branch corrente. I nuovi commit e i nuovi branch partono da qui.", "HEAD is the commit you are working on: usually the tip of the current branch. New commits and new branches start from here.";
    help_detached => "HEAD staccato: stai su un commit preciso, non su un branch. I commit fatti qui non appartengono a nessun branch e si perdono facilmente: crea un branch o passa a uno esistente.", "Detached HEAD: you are on a specific commit, not on a branch. Commits made here belong to no branch and are easily lost: create a branch or switch to an existing one.";
    help_upstream => "Upstream: il branch remoto che questo branch segue (es. origin/main). Pull scarica da lì, push pubblica lì, e ↑↓ si calcolano rispetto a lui.", "Upstream: the remote branch this branch tracks (e.g. origin/main). Pull downloads from it, push publishes to it, and ↑↓ are computed against it.";
    help_no_upstream => "Nessun upstream: il branch non è collegato a un branch remoto, quindi pull non sa da dove scaricare. Al primo push puoi pubblicarlo e collegarlo.", "No upstream: the branch is not linked to a remote branch, so pull doesn't know where to download from. On the first push you can publish and link it.";
    help_divergence => "↑ commit locali non ancora pubblicati (da inviare con push).\n↓ commit sul remote che non hai ancora (da integrare con pull).\nI numeri si aggiornano dopo un fetch.", "↑ local commits not pushed yet.\n↓ commits on the remote you don't have yet (to integrate with pull).\nThe numbers are updated after a fetch.";
    help_set_upstream => "Collega il branch locale a quello remoto (upstream): i prossimi pull e push sapranno dove andare.", "Links the local branch to the remote one (upstream): later pulls and pushes will know where to go.";

    // Integrare modifiche
    help_merge => "Merge: unisce l'altro branch nel corrente con un commit di merge che ha due genitori. Non riscrive la storia.", "Merge: joins the other branch into the current one with a merge commit that has two parents. History is not rewritten.";
    help_rebase => "Rebase: riapplica i commit del branch corrente uno a uno sopra l'altro, come se fossero partiti da lì. La storia resta lineare, ma i commit vengono riscritti (nuovi SHA).", "Rebase: replays the current branch's commits one by one on top of the other, as if they had started there. History stays linear, but the commits are rewritten (new SHAs).";
    help_cherry_pick => "Cherry-pick: copia le modifiche di questo commit in un nuovo commit sul branch corrente. L'originale resta dov'è.", "Cherry-pick: copies this commit's changes into a new commit on the current branch. The original stays where it is.";
    help_revert => "Revert: crea un nuovo commit che annulla le modifiche di questo. La storia non viene riscritta: è sicuro anche su branch già pubblicati.", "Revert: creates a new commit that undoes this one's changes. History is not rewritten: it is safe even on branches already pushed.";
    help_ff => "Fast-forward: se il tuo branch non ha commit propri, viene semplicemente spostato in avanti fino al remote, senza commit di merge. Con «solo fast-forward», se le storie divergono non si fa nulla.", "Fast-forward: if your branch has no commits of its own, it is simply moved forward to the remote, with no merge commit. With “fast-forward only”, nothing happens if the histories diverge.";
    help_force_lease => "--force-with-lease sovrascrive il branch remoto solo se è ancora dove l'hai visto all'ultimo fetch: se nel frattempo qualcun altro ha pubblicato, il push viene rifiutato invece di cancellare il suo lavoro.", "--force-with-lease overwrites the remote branch only if it is still where you saw it at the last fetch: if someone else pushed in the meantime, the push is rejected instead of erasing their work.";

    // Working copy
    help_staged => "In stage: le modifiche che entreranno nel prossimo commit.", "Staged: the changes that will go into the next commit.";
    help_unstaged => "Non in stage: modifiche presenti nei file ma escluse dal prossimo commit, finché non le metti in stage.", "Unstaged: changes present in the files but left out of the next commit, until you stage them.";
    help_amend => "Amend: invece di creare un nuovo commit, sostituisce l'ultimo con le modifiche in stage e il nuovo messaggio. Se l'ultimo commit è già pubblicato servirà un push forzato.", "Amend: instead of creating a new commit, replaces the last one with the staged changes and the new message. If the last commit is already pushed, a force push will be needed.";
    help_signoff => "Sign-off: aggiunge in fondo al messaggio la riga «Signed-off-by: nome <email>», con cui dichiari di avere il diritto di contribuire il codice. Alcuni progetti lo richiedono (DCO).", "Sign-off: adds the line “Signed-off-by: name <email>” at the end of the message, stating you have the right to contribute the code. Some projects require it (DCO).";

    // Stash, tag, eliminazione
    help_stash => "Stash: un ripiano dove mettere da parte le modifiche non committate, riportando i file all'ultimo commit. Si riapplicano quando vuoi, anche su un altro branch.", "Stash: a shelf where you set aside uncommitted changes, restoring files to the last commit. You reapply them whenever you want, even on another branch.";
    help_stash_apply => "Applica: riporta le modifiche nei file e lascia lo stash nell'elenco.", "Apply: brings the changes back into the files and keeps the stash in the list.";
    help_stash_pop => "Applica ed elimina: riporta le modifiche nei file e toglie lo stash dall'elenco (solo se non ci sono conflitti).", "Apply and delete: brings the changes back into the files and removes the stash from the list (only if there are no conflicts).";
    help_tag_annotated => "Con un messaggio il tag è «annotato»: memorizza autore, data e messaggio, ed è quello consigliato per le release. Senza messaggio è un semplice segnaposto su un commit.", "With a message the tag is “annotated”: it stores author, date and message, and is the recommended kind for releases. Without a message it is a plain marker on a commit.";
    help_force_delete => "Un branch è «non unito» se ha commit che non compaiono in nessun altro branch. -D lo elimina comunque: quei commit restano recuperabili per un po' dal reflog (il registro locale degli spostamenti di HEAD e dei branch), poi git li cancella.", "A branch is “not merged” if it has commits that appear in no other branch. -D deletes it anyway: those commits stay recoverable for a while from the reflog (the local log of where HEAD and branches have been), then git removes them.";

    // Conflitti e operazioni in corso
    help_base => "Base comune: il file com'era nell'ultimo commit condiviso dai due lati, prima che divergessero. Aiuta a capire cosa ha cambiato ciascuno.", "Common base: the file as it was in the last commit shared by both sides, before they diverged. It helps to see what each side changed.";
    help_continue => "Continua: dopo aver risolto i conflitti, prosegue l'operazione (crea il commit di merge o passa al commit successivo).", "Continue: after resolving the conflicts, carries on with the operation (creates the merge commit or moves to the next commit).";
    help_abort => "Annulla: interrompe l'operazione e riporta il repository allo stato in cui era prima di iniziarla.", "Abort: stops the operation and puts the repository back as it was before it started.";
    help_parents => "Genitori: i commit da cui questo deriva. Un commit normale ne ha uno; un commit di merge ne ha due (il branch corrente e quello unito).", "Parents: the commits this one derives from. A regular commit has one; a merge commit has two (the current branch and the merged one).";
}
