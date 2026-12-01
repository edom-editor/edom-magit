//! The menus of edom's magit, as data (VC-0007). Each is a [`Menu`] for
//! [`Ed::define_transient`], bound to the key that opens it. The keys, flags and command
//! names are the interface magit's users know (with the changes evil users expect, from
//! evil-collection); the group titles and descriptions are edom's own, written from what
//! each command does.

use crate::magit::{
    merging, not_merging, not_picking, not_rebasing, not_reverting, picking, rebasing, reverting,
};
use edom_api::here;
use edom_api::transient::{Arg, Group, Menu};
use edom_api::Ed;

fn sw(key: &str, desc: &str, flag: &str) -> Arg {
    Arg::switch(key, desc, flag)
}

fn opt(key: &str, desc: &str, flag: &str, choices: &[&str]) -> Arg {
    Arg::option(key, desc, flag, choices)
}

pub(crate) fn install(ed: &mut Ed) {
    use crate::{MAGIT_EMACS_LAYER as E, MAGIT_NORMAL_LAYER as N};

    // ----- magit ---------------------------------------------------------------------------

    ed.define_transient(
        Menu::new("magit-commit")
            .args(vec![
                sw("-a", "Include every tracked change", "--all"),
                sw(
                    "-e",
                    "Permit a commit that changes nothing",
                    "--allow-empty",
                ),
                sw("-n", "Skip the commit hooks", "--no-verify"),
                sw("-R", "Make me the author, dated now", "--reset-author"),
                sw("-s", "Sign off in the message", "--signoff"),
                opt("=A", "Author to record", "--author=", &[]),
            ])
            .group(Group::new(
                "New",
                &[("c", "commit the staged changes", "magit-commit-create")],
            ))
            .group(Group::new(
                "Change the last commit",
                &[
                    (
                        "e",
                        "add the staged changes, same message",
                        "magit-commit-extend",
                    ),
                    (
                        "a",
                        "add the staged changes, edit the message",
                        "magit-commit-amend",
                    ),
                    ("w", "edit only the message", "magit-commit-reword"),
                ],
            ))
            .group(Group::new(
                "Fold into an older commit",
                &[
                    (
                        "f",
                        "fixup commit (its message dropped)",
                        "magit-commit-fixup",
                    ),
                    (
                        "s",
                        "squash commit (its message kept)",
                        "magit-commit-squash",
                    ),
                ],
            ))
            .group(Group::new(
                "Fold in now, by rebasing",
                &[
                    (
                        "F",
                        "fixup and rebase at once",
                        "magit-commit-instant-fixup",
                    ),
                    (
                        "S",
                        "squash and rebase at once",
                        "magit-commit-instant-squash",
                    ),
                ],
            )),
        "The commit menu (magit-commit): commit, amend, extend, reword, fixup and squash, \
         with switches such as -a (--all) toggled first.",
        here!(),
        &[(N, "c"), (E, "c")],
    );
    ed.define_transient(
        Menu::new("magit-branch")
            .group(Group::new(
                "Switch to",
                &[
                    ("b", "a branch or revision", "magit-checkout"),
                    ("l", "a local branch", "magit-branch-checkout"),
                    ("c", "a new branch", "magit-branch-and-checkout"),
                    (
                        "s",
                        "a spin-off of the unpushed commits",
                        "magit-branch-spinoff",
                    ),
                ],
            ))
            .group(Group::new(
                "Make without switching",
                &[("n", "a branch", "magit-branch-create")],
            ))
            // evil-collection: x deletes, X resets (magit's k and x).
            .group(Group::new(
                "Change",
                &[
                    ("m", "give a branch a new name", "magit-branch-rename"),
                    ("X", "point a branch elsewhere", "magit-branch-reset"),
                    ("x", "delete a branch", "magit-branch-delete"),
                ],
            )),
        "The branch menu (magit-branch): check out, create, spin off, rename, reset and delete \
         branches.",
        here!(),
        &[(N, "b"), (E, "b")],
    );
    ed.define_transient(
        Menu::new("magit-push")
            .args(vec![
                sw(
                    "-f",
                    "Overwrite if unchanged since fetching",
                    "--force-with-lease",
                ),
                sw("-F", "Overwrite", "--force"),
                sw("-h", "Skip the push hooks", "--no-verify"),
                sw("-n", "Only show what would be sent", "--dry-run"),
                sw("-u", "Record it as the upstream", "--set-upstream"),
                sw("-t", "Send reachable annotated tags too", "--follow-tags"),
            ])
            .group(Group::new(
                "Send this branch to",
                &[
                    (
                        "p",
                        "where it is pushed",
                        "magit-push-current-to-pushremote",
                    ),
                    (
                        "u",
                        "the branch it tracks",
                        "magit-push-current-to-upstream",
                    ),
                    ("e", "a branch you name", "magit-push-current"),
                ],
            ))
            .group(Group::new(
                "Send",
                &[
                    ("o", "some other branch", "magit-push-other"),
                    ("T", "one tag", "magit-push-tag"),
                    ("t", "every tag", "magit-push-tags"),
                ],
            )),
        "The push menu (magit-push). The remote's credentials come from git's credential \
         helper; nothing asks for a password.",
        here!(),
        // evil-collection binds p as well as P.
        &[(N, "P"), (N, "p"), (E, "P")],
    );
    ed.define_transient(
        Menu::new("magit-pull")
            .args(vec![
                sw("-f", "Only if no merge is needed", "--ff-only"),
                sw("-r", "Replay my commits on top", "--rebase"),
                sw("-A", "Stash and restore local changes", "--autostash"),
                sw("-F", "Overwrite local refs", "--force"),
            ])
            .group(Group::new(
                "Bring into this branch from",
                &[
                    ("p", "where it is pushed", "magit-pull-from-pushremote"),
                    ("u", "the branch it tracks", "magit-pull-from-upstream"),
                    ("e", "a branch you name", "magit-pull-branch"),
                ],
            )),
        "The pull menu (magit-pull).",
        here!(),
        &[(N, "F"), (E, "F")],
    );
    ed.define_transient(
        Menu::new("magit-fetch")
            .args(vec![
                sw("-p", "Forget branches gone from the remote", "--prune"),
                sw("-t", "Every tag too", "--tags"),
                sw("-F", "Overwrite local refs", "--force"),
            ])
            .group(Group::new(
                "Download from",
                &[
                    ("p", "the remote pushed to", "magit-fetch-from-pushremote"),
                    ("u", "the tracked remote", "magit-fetch-from-upstream"),
                    ("e", "a remote you name", "magit-fetch-other"),
                    ("a", "every remote", "magit-fetch-all"),
                ],
            ))
            .group(Group::new(
                "Download",
                &[("o", "a single branch", "magit-fetch-branch")],
            )),
        "The fetch menu (magit-fetch).",
        here!(),
        &[(N, "f"), (E, "f")],
    );
    ed.define_transient(
        Menu::new("magit-merge")
            .args(vec![
                sw("-f", "Only if no merge commit is needed", "--ff-only"),
                sw("-n", "Always make a merge commit", "--no-ff"),
                opt(
                    "-s",
                    "Strategy for the merge",
                    "--strategy=",
                    &["ort", "recursive", "resolve", "octopus", "ours", "subtree"],
                ),
                opt(
                    "-X",
                    "Option for the strategy",
                    "--strategy-option=",
                    &["ours", "theirs", "patience"],
                ),
                sw(
                    "-b",
                    "Treat runs of spaces as equal",
                    "-Xignore-space-change",
                ),
                sw("-w", "Disregard all whitespace", "-Xignore-all-space"),
            ])
            .group(
                Group::new(
                    "Merge in",
                    &[
                        ("m", "a branch, committing", "magit-merge-plain"),
                        (
                            "n",
                            "a branch, stopping before the commit",
                            "magit-merge-nocommit",
                        ),
                        ("s", "a branch as staged changes", "magit-merge-squash"),
                    ],
                )
                .when(not_merging),
            )
            .group(
                Group::new(
                    "Merge under way",
                    &[
                        ("m", "finish with a commit", "magit-merge-commit"),
                        ("a", "give up the merge", "magit-merge-abort"),
                    ],
                )
                .when(merging),
            ),
        "The merge menu (magit-merge); while merging, commit or abort the merge.",
        here!(),
        &[(N, "m"), (E, "m")],
    );
    ed.define_transient(
        Menu::new("magit-rebase")
            .args(vec![
                sw("-k", "Keep commits that change nothing", "--keep-empty"),
                sw("-r", "Recreate merge commits", "--rebase-merges"),
                sw(
                    "-u",
                    "Move branches that point into the range",
                    "--update-refs",
                ),
                sw(
                    "-d",
                    "Committer date from the author date",
                    "--committer-date-is-author-date",
                ),
                sw("-t", "Author date set to now", "--ignore-date"),
                sw("-a", "Fold in fixup! and squash! commits", "--autosquash"),
                sw("-A", "Stash and restore local changes", "--autostash"),
                sw("-i", "Edit the plan first", "--interactive"),
                sw("-h", "Skip the hooks", "--no-verify"),
            ])
            .defaults(&["--autostash"])
            .group(
                Group::new(
                    "Replay this branch onto",
                    &[
                        ("p", "where it is pushed", "magit-rebase-onto-pushremote"),
                        ("u", "the branch it tracks", "magit-rebase-onto-upstream"),
                        ("e", "a revision you name", "magit-rebase-branch"),
                    ],
                )
                .when(not_rebasing),
            )
            .group(
                Group::new(
                    "Rewrite history",
                    &[
                        (
                            "i",
                            "from a commit, with a plan to edit",
                            "magit-rebase-interactive",
                        ),
                        (
                            "m",
                            "stopping at a commit to change it",
                            "magit-rebase-edit-commit",
                        ),
                        ("k", "dropping a commit", "magit-rebase-remove-commit"),
                        ("f", "folding in the fixups", "magit-rebase-autosquash"),
                    ],
                )
                .when(not_rebasing),
            )
            .group(
                Group::new(
                    "Rebase under way",
                    &[
                        ("r", "go on", "magit-rebase-continue"),
                        ("s", "leave this commit out", "magit-rebase-skip"),
                        ("e", "change the rest of the plan", "magit-rebase-edit"),
                        ("a", "give up and restore", "magit-rebase-abort"),
                    ],
                )
                .when(rebasing),
            ),
        "The rebase menu (magit-rebase): onto the upstream or elsewhere, interactively from \
         the commit at point; while rebasing, continue, skip, edit the list or abort.",
        here!(),
        &[(N, "r"), (E, "r")],
    );
    ed.define_transient(
        Menu::new("magit-stash")
            .args(vec![
                sw("-u", "Include new files", "--include-untracked"),
                sw("-a", "Include new and ignored files", "--all"),
            ])
            .group(Group::new(
                "Put away",
                &[
                    ("z", "the index and the worktree", "magit-stash-both"),
                    ("i", "the staged changes only", "magit-stash-index"),
                    (
                        "x",
                        "everything, leaving the staged in place",
                        "magit-stash-keep-index",
                    ),
                ],
            ))
            .group(Group::new(
                "Bring back",
                &[
                    ("a", "apply, keeping the stash", "magit-stash-apply"),
                    ("p", "apply and drop", "magit-stash-pop"),
                    ("k", "throw a stash away", "magit-stash-drop"),
                ],
            ))
            .group(Group::new(
                "Look",
                &[
                    ("l", "all stashes", "magit-stash-list"),
                    ("v", "one stash's changes", "magit-stash-show"),
                ],
            ))
            .group(Group::new(
                "Turn into",
                &[("b", "a new branch", "magit-stash-branch")],
            )),
        "The stash menu (magit-stash): stash, apply, pop, drop, list.",
        here!(),
        // As with evil-collection-magit-use-z-for-folds off: z is magit's.
        &[(N, "z"), (E, "z")],
    );
    ed.define_transient(
        Menu::new("magit-tag")
            .args(vec![
                sw("-f", "Replace an existing tag", "--force"),
                sw("-a", "With a message", "--annotate"),
                sw("-s", "Signed with GPG", "--sign"),
            ])
            .group(Group::new("New", &[("t", "a new tag", "magit-tag-create")]))
            .group(Group::new(
                "Remove",
                &[("x", "an existing tag", "magit-tag-delete")],
            )),
        "The tag menu (magit-tag).",
        here!(),
        &[(N, "t"), (E, "t")],
    );
    ed.define_transient(
        Menu::new("magit-cherry-pick")
            .args(vec![
                sw("-F", "Fast-forward when possible", "--ff"),
                sw("-x", "Note the original commit in the message", "-x"),
                opt(
                    "-m",
                    "Mainline parent of a merge",
                    "--mainline=",
                    &["1", "2"],
                ),
            ])
            .group(
                Group::new(
                    "Copy commits here",
                    &[
                        ("A", "as new commits", "magit-cherry-copy"),
                        ("a", "as uncommitted changes", "magit-cherry-apply"),
                    ],
                )
                .when(not_picking),
            )
            .group(
                Group::new(
                    "Pick under way",
                    &[
                        ("A", "go on", "magit-cherry-pick-continue"),
                        ("s", "leave this commit out", "magit-cherry-pick-skip"),
                        ("a", "give up and restore", "magit-cherry-pick-abort"),
                    ],
                )
                .when(picking),
            ),
        "The cherry-pick menu (magit-cherry-pick).",
        here!(),
        &[(N, "A"), (E, "A")],
    );
    ed.define_transient(
        Menu::new("magit-revert")
            .args(vec![
                sw("-E", "Keep the generated message", "--no-edit"),
                opt(
                    "-m",
                    "Mainline parent of a merge",
                    "--mainline=",
                    &["1", "2"],
                ),
            ])
            // evil-collection: _ for magit's V.
            .group(
                Group::new(
                    "Undo commits",
                    &[
                        ("_", "with new commits", "magit-revert-and-commit"),
                        ("v", "as uncommitted changes", "magit-revert-no-commit"),
                    ],
                )
                .when(not_reverting),
            )
            .group(
                Group::new(
                    "Revert under way",
                    &[
                        ("_", "go on", "magit-revert-continue"),
                        ("s", "leave this commit out", "magit-revert-skip"),
                        ("a", "give up and restore", "magit-revert-abort"),
                    ],
                )
                .when(reverting),
            ),
        "The revert menu (magit-revert).",
        here!(),
        &[(N, "_"), (E, "V")],
    );
    ed.define_transient(
        Menu::new("magit-reset")
            .group(Group::new(
                "Restore",
                &[
                    ("b", "a branch to a revision", "magit-branch-reset"),
                    ("f", "a file from a revision", "magit-file-checkout"),
                ],
            ))
            .group(Group::new(
                "To the commit at point",
                &[
                    (
                        "m",
                        "mixed: move HEAD, reset the index",
                        "magit-reset-mixed",
                    ),
                    ("s", "soft: move HEAD only", "magit-reset-soft"),
                    (
                        "h",
                        "hard: move HEAD, reset the index and files",
                        "magit-reset-hard",
                    ),
                    (
                        "k",
                        "keep: like hard, keeping local changes",
                        "magit-reset-keep",
                    ),
                    ("i", "index: reset only the index", "magit-reset-index"),
                    (
                        "w",
                        "worktree: reset only the files",
                        "magit-reset-worktree",
                    ),
                ],
            )),
        "The reset menu (magit-reset): soft, mixed, hard (asks first) and more, to the commit \
         at point or a revision read.",
        here!(),
        // evil-collection: O for magit's X.
        &[(N, "O"), (E, "X")],
    );
    ed.define_transient(
        Menu::new("magit-log")
            .args(vec![
                opt("-n", "At most this many commits", "-n", &["256", "1024"]),
                opt("-A", "By this author", "--author=", &[]),
                opt("-F", "Message matches", "--grep=", &[]),
                opt("-G", "Diff matches regexp", "-G", &[]),
                opt("-S", "Changes the count of a string", "-S", &[]),
                sw("-m", "Leave out merges", "--no-merges"),
                sw("-p", "Follow first parents only", "--first-parent"),
                sw(
                    "-D",
                    "Only tips of branches and tags",
                    "--simplify-by-decoration",
                ),
            ])
            .group(Group::new(
                "Show the history of",
                &[
                    ("l", "this branch", "magit-log-current"),
                    ("h", "the checked-out commit", "magit-log-head"),
                    ("o", "a revision you name", "magit-log-other"),
                    ("L", "the local branches", "magit-log-branches"),
                    ("b", "every branch", "magit-log-all-branches"),
                    ("a", "every ref", "magit-log-all"),
                ],
            )),
        "The log menu (magit-log), with the limit and filters toggled first.",
        here!(),
        &[(N, "l"), (E, "l")],
    );
    // The diff menus, magit-diff and magit-diff-refresh, are crate::diff's: they open
    // with the arguments remembered for the repository.
    ed.define_transient(
        Menu::new("magit-blame")
            .args(vec![
                sw("-w", "Disregard whitespace", "-w"),
                sw("-r", "Blame root commits too", "--root"),
                sw("-P", "First parents only", "--first-parent"),
                sw("-M", "Find lines moved within a file", "-M"),
                sw("-C", "Find lines moved from other files", "-C"),
            ])
            .defaults(&["-w"])
            .group(Group::new(
                "Blame",
                &[("b", "who added each line", "magit-blame-addition")],
            )),
        "The blame menu (magit-blame).",
        here!(),
        // As magit's: no key of its own in magit's buffers, where `B` is bisect (not in
        // edom yet); it is `B` in magit-file-dispatch.
        &[],
    );
    ed.define_transient(
        Menu::new("magit-file-dispatch")
            .group(Group::new(
                "Who wrote it",
                &[
                    ("B", "blame, with options", "magit-blame"),
                    ("b", "blame", "magit-blame-addition"),
                ],
            ))
            .group(Group::new(
                "History and changes",
                &[
                    ("L", "history, with options", "magit-log"),
                    ("l", "this file's history", "magit-log-buffer-file"),
                    ("d", "this file's changes", "magit-diff-buffer-file"),
                    ("D", "changes, with options", "magit-diff"),
                ],
            ))
            .group(Group::new(
                "Whole repository",
                &[
                    ("c", "the commit menu", "magit-commit"),
                    ("g", "the status buffer", "magit-status"),
                ],
            )),
        "magit-file-dispatch: what magit does for the file the buffer visits (its blame \
         menu among them), on C-c M-g as magit's global key.",
        here!(),
        &[(edom_api::GLOBAL_LAYER, "C-c M-g")],
    );
    ed.define_transient(
        Menu::new("magit-dispatch")
            .group(Group::new(
                "Menus",
                &[
                    ("A", "cherry-picks", "magit-cherry-pick"),
                    ("b", "branches", "magit-branch"),
                    ("c", "commits", "magit-commit"),
                    ("d", "diffs", "magit-diff"),
                    ("D", "this diff's options", "magit-diff-refresh"),
                    ("f", "fetching", "magit-fetch"),
                    ("F", "pulling", "magit-pull"),
                    ("l", "history", "magit-log"),
                    ("m", "merging", "magit-merge"),
                    ("P", "pushing", "magit-push"),
                    ("r", "rebasing", "magit-rebase"),
                    ("t", "tags", "magit-tag"),
                    ("_", "reverting", "magit-revert"),
                    ("O", "resetting", "magit-reset"),
                    ("z", "stashes", "magit-stash"),
                ],
            ))
            .group(Group::new(
                "The change at point",
                &[
                    ("a", "apply to the worktree", "magit-apply"),
                    ("v", "undo in the worktree", "magit-reverse"),
                    ("x", "throw away", "magit-discard"),
                    ("s", "add to the index", "magit-stage"),
                    ("u", "take out of the index", "magit-unstage"),
                    ("S", "add every tracked change", "magit-stage-modified"),
                    ("U", "empty the index", "magit-unstage-all"),
                ],
            ))
            .group(Group::new(
                "Other",
                &[
                    ("g", "redraw from git", "edom-vc-refresh"),
                    ("`", "git's output", "edom-vc-process-buffer"),
                ],
            )),
        "magit-dispatch: every menu and the staging commands, with their keys.",
        here!(),
        &[(N, "?"), (N, "h"), (E, "?"), (E, "h")],
    );
}
