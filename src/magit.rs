//! The rest of magit (VC-0008): branches, the commit menu, pushing, pulling and fetching
//! with remotes and upstreams, merging, rebasing, stashes, tags, cherry-picking, reverting,
//! resetting, the log menu, and staging or discarding the lines of a hunk selected in
//! evil's visual state. The menus themselves are data in [`crate::menus`]; each key of a
//! menu runs one of the commands here with the menu's arguments
//! ([`Ed::transient_args`]).
//!
//! Every command runs git through [`Ed::vc_act`]: on a worker thread, through the
//! process choke point, only in a trusted repository, written down in the process buffer.
//! Nothing asks for a password: `GIT_TERMINAL_PROMPT=0`, and git's own credential helper
//! (the system's keychain) answers or the push fails.

use std::path::{Path, PathBuf};

use edom_protocol::{BufferId, Effect, WireError};

use crate::git;
use crate::kind::{git_info, GitInfo, GitMessage, GitView};
use crate::Sequence;
use edom_api::here;
use edom_api::Command;
use edom_api::Ed;
use edom_api::{AfterPrompt, Candidate, Prompt, BAD_INPUT};
use edom_vc::diff;
use edom_vc::diffview::leave_visual;
use edom_vc::section::{face, Area, Line, Section, Thing};
use edom_vc::{vc_error, Step};

use edom_vc::{Vc, VcStateAccess};

/// The git directory of the repository `buffer` is of.
fn git_dir(ed: &Ed, buffer: BufferId) -> Option<PathBuf> {
    let repo = ed.vc_repository(buffer)?.to_owned();
    let info = info_of(ed, buffer);
    Some(info.git_dir.unwrap_or_else(|| repo.join(".git")))
}

/// What git is in the middle of in the repository at `git_dir`, read from the files it
/// keeps there; for a repository on a host, as last looked at there ([`after_read`]).
fn sequence_at(ed: &Ed, git_dir: &Path) -> Option<Sequence> {
    if is_remote(git_dir) {
        use crate::magit_ref;
        return magit_ref(ed)
            .remote_sequences
            .get(git_dir)
            .and_then(|(sequence, _)| *sequence);
    }
    let has = |name: &str| ed.files().metadata(&git_dir.join(name)).is_ok();
    if has("rebase-merge") || has("rebase-apply") {
        Some(Sequence::Rebase)
    } else if has("MERGE_HEAD") {
        Some(Sequence::Merge)
    } else if has("CHERRY_PICK_HEAD") {
        Some(Sequence::CherryPick)
    } else if has("REVERT_HEAD") {
        Some(Sequence::Revert)
    } else {
        None
    }
}

pub(crate) fn sequence(ed: &Ed, buffer: BufferId) -> Option<Sequence> {
    sequence_at(ed, &git_dir(ed, buffer)?)
}

pub(crate) fn rebasing(ed: &Ed, buffer: BufferId) -> bool {
    sequence(ed, buffer) == Some(Sequence::Rebase)
}
pub(crate) fn not_rebasing(ed: &Ed, buffer: BufferId) -> bool {
    !rebasing(ed, buffer)
}
pub(crate) fn merging(ed: &Ed, buffer: BufferId) -> bool {
    sequence(ed, buffer) == Some(Sequence::Merge)
}
pub(crate) fn not_merging(ed: &Ed, buffer: BufferId) -> bool {
    !merging(ed, buffer)
}
pub(crate) fn picking(ed: &Ed, buffer: BufferId) -> bool {
    sequence(ed, buffer) == Some(Sequence::CherryPick)
}
pub(crate) fn not_picking(ed: &Ed, buffer: BufferId) -> bool {
    !picking(ed, buffer)
}
pub(crate) fn reverting(ed: &Ed, buffer: BufferId) -> bool {
    sequence(ed, buffer) == Some(Sequence::Revert)
}
pub(crate) fn not_reverting(ed: &Ed, buffer: BufferId) -> bool {
    !reverting(ed, buffer)
}

/// After the status buffer is read: what is in progress, as a section after the head,
/// with the rest of a rebase's list of commits.
pub(crate) fn after_status(ed: &Ed, sections: &mut Vec<Section>, info: &mut GitInfo) {
    let Some(dir) = info.git_dir.clone() else {
        return;
    };
    info.sequence = sequence_at(ed, &dir);
    let Some(sequence) = info.sequence else {
        return;
    };
    let (keys, todo) = match sequence {
        Sequence::Rebase if is_remote(&dir) => {
            use crate::magit_ref;
            let todo = magit_ref(ed)
                .remote_sequences
                .get(&dir)
                .map(|(_, todo)| todo.clone())
                .unwrap_or_default();
            ("r r continue, r s skip, r a abort", todo)
        }
        Sequence::Rebase => {
            let todo = git::read_small(ed, &dir.join("rebase-merge").join("git-rebase-todo"))
                .unwrap_or_default();
            ("r r continue, r s skip, r a abort", todo)
        }
        Sequence::Merge => ("m m commit the merge, m a abort", String::new()),
        Sequence::CherryPick => ("A A continue, A s skip, A a abort", String::new()),
        Sequence::Revert => ("_ _ continue, _ s skip, _ a abort", String::new()),
    };
    let mut heading = Line::of(sequence.title(), Some(face::HEADING));
    heading.push(format!(" ({keys})"), Some(face::DIM));
    let mut section = Section::new("sequence", Thing::None, heading);
    for line in todo
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
    {
        section.body.push(Line::of(line.to_owned(), None));
    }
    let at = usize::from(!sections.is_empty());
    sections.insert(at, section);
}

/// Whether `path` names a directory on a host (a remote name's text).
fn is_remote(path: &Path) -> bool {
    path.to_str().is_some_and(edom_api::FileName::looks_remote)
}

/// What git keeps in its directory while it is in the middle of something, in the order
/// [`sequence_at`] looks.
const SEQUENCE_FILES: [(&str, Sequence); 5] = [
    ("rebase-merge", Sequence::Rebase),
    ("rebase-apply", Sequence::Rebase),
    ("MERGE_HEAD", Sequence::Merge),
    ("CHERRY_PICK_HEAD", Sequence::CherryPick),
    ("REVERT_HEAD", Sequence::Revert),
];

/// After a status of a repository on a host is read: look at its git directory there,
/// through the files service and off the editor's thread, for a rebase, merge,
/// cherry-pick or revert in progress and the rest of a rebase's list; when that is not
/// what the status showed, read it again (remote-files R202). Never connects.
pub(crate) fn after_read(ed: &mut Ed, buffer: BufferId) {
    use crate::magit_mut;
    let Ok(view) = ed.vc_view(buffer) else {
        return;
    };
    if view.kind != GitView::Status {
        return;
    }
    let Some(git_dir) = git_info(&view.info)
        .git_dir
        .clone()
        .filter(|d| is_remote(d))
    else {
        return;
    };
    let Ok(Some(dir)) = edom_vc::remote_name_of(ed, &git_dir) else {
        return;
    };
    if !magit_mut(ed).remote_looking.insert(git_dir.clone()) {
        return;
    }
    look_for_sequence(ed, buffer, git_dir, dir, 0);
}

fn look_for_sequence(
    ed: &mut Ed,
    buffer: BufferId,
    git_dir: PathBuf,
    dir: edom_api::RemoteName,
    at: usize,
) {
    let Some((name, sequence)) = SEQUENCE_FILES.get(at).copied() else {
        sequence_found(ed, buffer, git_dir, None, String::new());
        return;
    };
    ed.remote_file_kind(&dir.join(name), false, move |ed, kind| match kind {
        // Not looked at: what the status showed stays.
        Err(_) => {
            use crate::magit_mut;
            magit_mut(ed).remote_looking.remove(&git_dir);
        }
        Ok(None) => look_for_sequence(ed, buffer, git_dir, dir, at + 1),
        Ok(Some(_)) if name == "rebase-merge" => {
            let todo = dir.join("rebase-merge").join("git-rebase-todo");
            ed.remote_read_small(&todo, git::FILE_LIMIT, false, move |ed, read| {
                let text = match read {
                    Ok(Some(bytes)) => String::from_utf8_lossy(&bytes).replace("\r\n", "\n"),
                    _ => String::new(),
                };
                sequence_found(ed, buffer, git_dir, Some(sequence), text);
            });
        }
        Ok(Some(_)) => sequence_found(ed, buffer, git_dir, Some(sequence), String::new()),
    });
}

fn sequence_found(
    ed: &mut Ed,
    buffer: BufferId,
    git_dir: PathBuf,
    sequence: Option<Sequence>,
    todo: String,
) {
    use crate::magit_mut;
    let state = magit_mut(ed);
    state.remote_looking.remove(&git_dir);
    let found = (sequence, todo);
    let before = state.remote_sequences.insert(git_dir, found.clone());
    let shown = before.unwrap_or((None, String::new()));
    if shown != found && ed.vc_view(buffer).is_ok() {
        let _ = ed.vc_refresh(buffer);
    }
}

// ----- reading what is at point and what the repository has ------------------------------------

fn repo_of(ed: &Ed, buffer: BufferId) -> Result<PathBuf, WireError> {
    Ok(ed.vc_view(buffer)?.repo.clone())
}

/// What the status buffer of the repository of `buffer` knows: branches, remotes, the
/// upstream. The view's own when it is the status buffer.
pub(crate) fn info_of(ed: &Ed, buffer: BufferId) -> GitInfo {
    let Some(repo) = ed.vc_repository(buffer) else {
        return GitInfo::default();
    };
    ed.vc_ref()
        .views
        .values()
        .find(|v| v.repo == repo && v.kind == GitView::Status)
        .or_else(|| ed.vc_ref().views.get(&buffer))
        .map(|v| git_info(&v.info).clone())
        .unwrap_or_default()
}

/// The commit at point: a commit's line, a blame chunk, a stash.
pub(crate) fn commit_at_point(ed: &Ed, buffer: BufferId) -> Option<String> {
    ed.vc_things_at_point(buffer)
        .ok()?
        .into_iter()
        .find_map(|t| match t {
            Thing::Commit { hash } | Thing::Blame { hash, .. } => Some(hash),
            _ => None,
        })
        .or_else(|| match ed.vc_kind_of::<GitView>(buffer)? {
            GitView::Revision { hash } => Some(hash.clone()),
            _ => None,
        })
}

/// The stash at point.
fn stash_at_point(ed: &Ed, buffer: BufferId) -> Option<String> {
    ed.vc_things_at_point(buffer)
        .ok()?
        .into_iter()
        .find_map(|t| match t {
            Thing::Stash { name } => Some(name),
            _ => None,
        })
}

/// Branches, remote branches and tags, to complete a revision with.
pub(crate) fn refs(info: &GitInfo) -> Vec<String> {
    let mut refs = info.branches.clone();
    refs.extend(info.remote_branches.iter().cloned());
    refs.extend(info.tags.iter().cloned());
    refs
}

/// Split `origin/feature/x` into the remote and the branch, by the remotes there are.
fn split_remote(info: &GitInfo, target: &str) -> Option<(String, String)> {
    let mut remotes: Vec<&String> = info.remotes.iter().collect();
    remotes.sort_by_key(|r| std::cmp::Reverse(r.len()));
    remotes.into_iter().find_map(|remote| {
        let branch = target.strip_prefix(remote.as_str())?.strip_prefix('/')?;
        (!branch.is_empty()).then(|| (remote.clone(), branch.to_owned()))
    })
}

/// Refuse the parts of a name git is given that it would read as an option: every part
/// not typed whole (the branch of `REMOTE/BRANCH`, an upstream or push target from git's
/// configuration), as `ask` refuses a whole answer (R28, R36; vc's R60). A fetched branch
/// named `--upload-pack=PROGRAM` is never an option to `push`, `pull` or `fetch`.
// spec: packages/magit#R36
pub(crate) fn not_options(parts: &[&str]) -> Result<(), WireError> {
    match parts.iter().find(|part| part.starts_with('-')) {
        Some(part) => Err(vc_error(format!("Not a name: {part}"))),
        None => Ok(()),
    }
}

fn current_branch(info: &GitInfo) -> Result<String, WireError> {
    info.branch
        .clone()
        .ok_or_else(|| vc_error("No branch is checked out"))
}

/// Read an answer and give it, trimmed, not empty and not starting with `-`, to `then`. `candidates` complete it;
/// with `require` only one of them is taken. `initial` is what the input starts with.
pub(crate) fn ask(
    ed: &mut Ed,
    question: impl Into<String>,
    candidates: Vec<String>,
    require: bool,
    initial: Option<String>,
    then: impl Fn(&mut Ed, String) -> Result<(), WireError> + Send + Sync + 'static,
) -> Result<(), WireError> {
    let mut prompt = Prompt::call(question, move |ed, answer| {
        let answer = answer.trim();
        if answer.is_empty() {
            return Err(WireError::new(BAD_INPUT, "Nothing given"));
        }
        // Every answer names a revision, branch, tag, remote, stash or file: one starting
        // with `-` would be read by git as an option (R28).
        if answer.starts_with('-') {
            return Err(vc_error(format!("Not a name: {answer}")));
        }
        then(ed, answer.to_owned())?;
        Ok(AfterPrompt::Done)
    })
    .candidates(candidates.into_iter().map(Candidate::new).collect())
    .require_match(require);
    if let Some(initial) = initial {
        prompt = prompt.initial_input(initial);
    }
    ed.prompt(prompt)
}

/// The commit at point, or one read with the refs and recent commits to complete it.
fn with_commit(
    ed: &mut Ed,
    buffer: BufferId,
    question: &str,
    then: impl Fn(&mut Ed, String) -> Result<(), WireError> + Send + Sync + 'static,
) -> Result<(), WireError> {
    if let Some(hash) = commit_at_point(ed, buffer) {
        return then(ed, hash);
    }
    let candidates = refs(&info_of(ed, buffer));
    ask(ed, question, candidates, false, None, then)
}

/// Run `git ARGS` in the repository of `buffer`.
pub(crate) fn act(
    ed: &mut Ed,
    buffer: BufferId,
    args: Vec<String>,
    done: &str,
) -> Result<(), WireError> {
    let repo = repo_of(ed, buffer)?;
    let step = git::step(ed, &repo, args);
    ed.vc_act(&repo, vec![step], done);
    Ok(())
}

fn asking(
    ed: &mut Ed,
    buffer: BufferId,
    question: &str,
    args: Vec<String>,
    done: &str,
) -> Result<(), WireError> {
    let repo = repo_of(ed, buffer)?;
    let step = git::step(ed, &repo, args);
    ed.vc_act_asking(question, &repo, vec![step], done)
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// `git WORDS ARGS REST`.
fn line(words: &[&str], args: &[String], rest: &[&str]) -> Vec<String> {
    let mut all = strings(words);
    all.extend(args.iter().cloned());
    all.extend(strings(rest));
    all
}

// ----- staging the lines of a hunk ----------------------------------------------------------------

/// The hunk the visual selection is in and the lines of its body it covers, if there is a
/// selection in `buffer`.
fn selected_lines(ed: &Ed, buffer: BufferId) -> Option<(Area, String, std::ops::Range<usize>)> {
    let selection = ed.selection().filter(|s| s.buffer == buffer)?;
    let leaf = ed.buffer(buffer)?;
    let (first, last) = (
        leaf.line_of(selection.start),
        leaf.line_of(selection.end.saturating_sub(1).max(selection.start)),
    );
    let view = ed.vc_ref().views.get(&buffer)?;
    let mut node = view.rendered.node_at(first);
    while let Some(n) = node {
        let found = &view.rendered.nodes[n];
        if let Thing::Hunk { area, patch, .. } = &found.thing {
            let body_start = found.line + 1;
            let from = first.max(body_start) - body_start;
            let to = (last + 1).min(found.end).saturating_sub(body_start);
            return (to > from).then(|| (*area, patch.clone(), from..to));
        }
        node = found.parent;
    }
    None
}

/// `s`, `u` or `x` on the lines of a hunk selected in visual state. Returns `None` when
/// nothing is selected.
fn on_lines(ed: &mut Ed, buffer: BufferId, what: LinesAction) -> Option<Result<(), WireError>> {
    let (area, patch, range) = selected_lines(ed, buffer)?;
    leave_visual(ed);
    let reverse = what != LinesAction::Stage;
    let result = (|| {
        let flags: &[&str] = match (what, area) {
            (LinesAction::Stage, Area::Unstaged) => &["--cached"],
            (LinesAction::Unstage, Area::Staged) => &["--cached", "--reverse"],
            (LinesAction::Discard, Area::Unstaged) => &["--reverse"],
            (LinesAction::Discard, Area::Staged) => &["--reverse", "--index"],
            (LinesAction::Stage, _) => return Err(vc_error("Already staged")),
            (LinesAction::Unstage, _) => return Err(vc_error("Not staged")),
            (LinesAction::Discard, _) => return Err(vc_error("Nothing to discard here")),
        };
        let partial = diff::partial_patch(&patch, range, reverse)
            .ok_or_else(|| vc_error("No changed line selected"))?;
        let done = match what {
            LinesAction::Stage => "Staged lines",
            LinesAction::Unstage => "Unstaged lines",
            LinesAction::Discard => "Discarded lines",
        };
        if what == LinesAction::Discard {
            let mut args = strings(&["apply", "--whitespace=nowarn", "--recount"]);
            args.extend(strings(flags));
            return git::apply_asking(
                ed,
                buffer,
                "Discard the selected lines?",
                partial,
                args,
                done,
            );
        }
        let mut all = vec!["--recount"];
        all.extend_from_slice(flags);
        git::apply(ed, buffer, &partial, &all, done)
    })();
    Some(result)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinesAction {
    Stage,
    Unstage,
    Discard,
}

/// Before `s`, `u`, `x` act on what is at point: the selected lines, if there are any.
pub(crate) fn lines_first(
    ed: &mut Ed,
    buffer: BufferId,
    what: LinesAction,
) -> Option<Result<(), WireError>> {
    on_lines(ed, buffer, what)
}

// ----- commit ----------------------------------------------------------------------------------

/// The commit message buffer: `git commit` with `args` when it is finished. Reads the
/// last message for an amend, and git's message template (`commit.template`) for a new
/// commit; shows the staged diff beside it.
fn commit(
    ed: &mut Ed,
    buffer: BufferId,
    amend: bool,
    mut args: Vec<String>,
    start: Option<String>,
) -> Result<(), WireError> {
    let repo = repo_of(ed, buffer)?;
    // What is staged, as the status buffer lists it; from another view without a status
    // buffer, git says whether there is anything.
    let status = ed
        .vc_ref()
        .views
        .iter()
        .filter(|(_, v)| v.repo == repo && v.kind == GitView::Status)
        .map(|(id, _)| *id)
        .min();
    let staged = status
        .and_then(|s| crate::git::group_paths(ed, s, Area::Staged).ok())
        .unwrap_or_default();
    let all = args.iter().any(|a| a == "--all" || a == "--allow-empty");
    if status.is_some() && staged.is_empty() && !amend && !all && start.is_none() {
        return Err(vc_error("Nothing staged (stage with s, or commit with -a)"));
    }
    // `--only` is reword's: the message alone, not what is staged.
    let reword = args.iter().any(|a| a == "--only");
    let mut comments = String::from(
        "\n# Please enter the commit message for your changes. Lines starting\n\
         # with '#' will be ignored. C-c C-c commits, C-c C-k leaves.\n#\n",
    );
    if !staged.is_empty() && !reword {
        comments.push_str("# Changes to be committed:\n");
        for path in &staged {
            comments.push_str(&format!("#\t{path}\n"));
        }
    }
    args.retain(|a| a != "--verbose");
    let action = GitMessage::Commit {
        amend,
        args: args.clone(),
    };
    if amend {
        // The message to start from is the last commit's.
        let read = git::step(ed, &repo, ["log", "-1", "--format=%B"]);
        let at = repo.clone();
        let origin = ed.current_buffer();
        ed.vc_job(&at, vec![read], None, move |ed, result| {
            let outcome = result.and_then(|outputs| {
                let message = outputs.first().map_or("", |o| o.stdout.trim_end());
                let text = format!("{message}\n{comments}");
                // Shown only if the owner is still where it was asked from (vc R44).
                let (id, shown) = ed
                    .vc_message_answered("COMMIT_EDITMSG", &repo, &text, action.clone(), origin)
                    .map_err(|e| e.message)?;
                if !reword && shown {
                    vc_show_diff_beside(ed, id, origin, &repo);
                }
                Ok(())
            });
            if let Err(message) = outcome {
                ed.set_message(edom_vc::redact(&message));
            }
        });
        return Ok(());
    }
    // A new commit's buffer opens at once, so that what is typed next goes there; git's
    // message template (`commit.template`) is put at its top when git has said where it
    // is, if nothing has been typed yet.
    let message = start.map(|s| s.trim_end().to_owned()).unwrap_or_default();
    let text = format!("{message}\n{comments}");
    let origin = ed.current_buffer();
    let id = ed.vc_message("COMMIT_EDITMSG", &repo, &text, action)?;
    if message.is_empty() {
        ed.set_point(id, 0)?;
    }
    vc_show_diff_beside(ed, id, origin, &repo);
    if !message.is_empty() {
        return Ok(());
    }
    let config = git::may_fail(git::step(ed, &repo, ["config", "--get", "commit.template"]));
    let at = repo.clone();
    ed.vc_job(&at, vec![config], None, move |ed, result| {
        let Some(name) = result
            .ok()
            .and_then(|o| o.into_iter().next())
            .filter(edom_vc::Output::ok)
            .map(|o| o.stdout.trim().to_owned())
            .filter(|t| !t.is_empty())
        else {
            return;
        };
        // git printed it on the machine it ran on: a repository on a host names a file
        // there, which is not read from here, and never a file of this machine
        // (spec/platform/remote-files.md#R181, R88).
        if repo.to_str().is_some_and(edom_api::FileName::looks_remote) {
            return;
        }
        let path = match name.strip_prefix("~/") {
            Some(rest) => match ed.files().home_dir() {
                Some(home) => home.join(rest),
                None => return,
            },
            None => match edom_api::printed_path(&repo, &name) {
                Some(path) => path,
                None => return,
            },
        };
        // A template over 1 MiB is not used (vc R34).
        let Ok(template) = git::read_small(ed, &path) else {
            return;
        };
        let untouched = ed.buffer(id).is_some_and(|b| b.text() == text);
        if untouched && ed.vc_is_message(id) {
            ed.draw_buffer(id, |leaf| {
                let template = template.trim_end().to_owned();
                leaf.replace_all(&format!("{template}\n{comments}"));
                leaf.set_point(0);
            });
        }
    });
    Ok(())
}

fn commit_args(ed: &Ed) -> Vec<String> {
    ed.transient_args("magit-commit")
}

/// `git commit --fixup=HASH` or `--squash=HASH`, then with `instant` the autosquashing
/// rebase that folds it in.
fn fixup(ed: &mut Ed, buffer: BufferId, how: &'static str, instant: bool) -> Result<(), WireError> {
    let args = commit_args(ed);
    let repo = repo_of(ed, buffer)?;
    with_commit(ed, buffer, &format!("{how} commit: "), move |ed, hash| {
        let mut commit = vec!["commit".to_owned(), format!("--{how}={hash}")];
        commit.extend(args.iter().filter(|a| *a != "--verbose").cloned());
        if how == "squash" {
            commit.push("--no-edit".to_owned());
        }
        let mut steps = vec![git::step(ed, &repo, commit)];
        if instant {
            steps.push(git::step(
                ed,
                &repo,
                [
                    "rebase",
                    "--interactive",
                    "--autosquash",
                    "--autostash",
                    "--keep-empty",
                    &format!("{hash}~1"),
                ],
            ));
        }
        ed.vc_act(&repo, steps, if instant { "Rebased" } else { "Committed" });
        Ok(())
    })
}

// ----- branches ----------------------------------------------------------------------------------

/// The branch or commit at point, as a default for what to check out or start from.
fn ref_at_point(ed: &Ed, buffer: BufferId) -> Option<String> {
    commit_at_point(ed, buffer)
}

fn checkout(ed: &mut Ed, buffer: BufferId, local: bool) -> Result<(), WireError> {
    let info = info_of(ed, buffer);
    let candidates = if local {
        let mut c = info.branches.clone();
        c.extend(info.remote_branches.iter().cloned());
        c
    } else {
        refs(&info)
    };
    let initial = (!local).then(|| ref_at_point(ed, buffer)).flatten();
    let question = if local {
        "Checkout branch: "
    } else {
        "Checkout: "
    };
    ask(
        ed,
        question,
        candidates,
        local,
        initial,
        move |ed, target| {
            // A remote branch without a local one: a local branch that tracks it, as magit's
            // magit-branch-checkout does.
            let args = match split_remote(&info, &target) {
                Some((_, branch)) if !info.branches.contains(&branch) => {
                    not_options(&[&branch, &target])?;
                    strings(&["checkout", "-b", &branch, "--track", &target])
                }
                _ => {
                    not_options(&[&target])?;
                    strings(&["checkout", &target])
                }
            };
            act(ed, buffer, args, "")
        },
    )
}

fn create_branch(ed: &mut Ed, buffer: BufferId, and_checkout: bool) -> Result<(), WireError> {
    let info = info_of(ed, buffer);
    let initial = ref_at_point(ed, buffer).or_else(|| info.branch.clone());
    ask(
        ed,
        "Create branch starting at: ",
        refs(&info),
        false,
        initial,
        move |ed, start| {
            ask(
                ed,
                "Name for new branch: ",
                Vec::new(),
                false,
                None,
                move |ed, name| {
                    let args = if and_checkout {
                        strings(&["checkout", "-b", &name, &start])
                    } else {
                        strings(&["branch", &name, &start])
                    };
                    act(ed, buffer, args, "")
                },
            )
        },
    )
}

/// magit-branch-spinoff: a new branch where the current one is, checked out, and the
/// current one back where its upstream has it (the commits not pushed move to the new
/// branch).
fn spinoff(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let info = info_of(ed, buffer);
    let old = current_branch(&info)?;
    let repo = repo_of(ed, buffer)?;
    ask(
        ed,
        "Spin off branch: ",
        Vec::new(),
        false,
        None,
        move |ed, name| {
            let base = git::may_fail(git::step(
                ed,
                &repo,
                ["merge-base", old.as_str(), &format!("{old}@{{upstream}}")],
            ));
            let (repo, old) = (repo.clone(), old.clone());
            let at = repo.clone();
            ed.vc_job(&at, vec![base], None, move |ed, result| {
                let base = result
                    .ok()
                    .and_then(|o| o.into_iter().next())
                    .filter(edom_vc::Output::ok)
                    .map(|o| o.stdout.trim().to_owned())
                    .filter(|b| !b.is_empty());
                let mut steps = vec![git::step(ed, &repo, ["checkout", "-b", name.as_str()])];
                if let Some(base) = base {
                    steps.push(git::step(
                        ed,
                        &repo,
                        [
                            "update-ref",
                            "-m",
                            &format!("reset: moving to {base}"),
                            &format!("refs/heads/{old}"),
                            &base,
                        ],
                    ));
                }
                ed.vc_act(&repo, steps, "Spun off");
            });
            Ok(())
        },
    )
}

fn rename_branch(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let info = info_of(ed, buffer);
    ask(
        ed,
        "Rename branch: ",
        info.branches.clone(),
        true,
        info.branch.clone(),
        move |ed, old| {
            ask(
                ed,
                format!("Rename branch '{old}' to: "),
                Vec::new(),
                false,
                None,
                move |ed, new| {
                    act(
                        ed,
                        buffer,
                        strings(&["branch", "-m", &old, &new]),
                        "Renamed",
                    )
                },
            )
        },
    )
}

fn reset_branch(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let info = info_of(ed, buffer);
    let initial = ref_at_point(ed, buffer);
    ask(
        ed,
        "Reset branch: ",
        info.branches.clone(),
        true,
        info.branch.clone(),
        move |ed, branch| {
            let current = info.branch.clone();
            ask(
                ed,
                format!("Reset {branch} to: "),
                refs(&info),
                false,
                initial.clone(),
                move |ed, target| {
                    if current.as_deref() == Some(branch.as_str()) {
                        asking(
                            ed,
                            buffer,
                            &format!("Reset {branch} (checked out) hard to {target}?"),
                            strings(&["reset", "--hard", &target]),
                            "Reset",
                        )
                    } else {
                        act(
                            ed,
                            buffer,
                            strings(&["branch", "-f", &branch, &target]),
                            "Reset",
                        )
                    }
                },
            )
        },
    )
}

fn delete_branch(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let info = info_of(ed, buffer);
    let repo = repo_of(ed, buffer)?;
    let mut candidates = info.branches.clone();
    candidates.extend(info.remote_branches.iter().cloned());
    ask(
        ed,
        "Delete branch: ",
        candidates,
        true,
        None,
        move |ed, branch| {
            if let Some((remote, name)) = split_remote(&info, &branch) {
                if !info.branches.contains(&branch) {
                    not_options(&[&remote, &name])?;
                    return asking(
                        ed,
                        buffer,
                        &format!("Delete {name} on {remote}?"),
                        strings(&["push", &remote, "--delete", &name]),
                        "Deleted",
                    );
                }
            }
            let repo = repo.clone();
            let name = branch.clone();
            // git's own words, whatever the owner's locale, so that "not fully merged" is
            // known (R38).
            let mut step = git::step(ed, &repo, ["branch", "-d", branch.as_str()]);
            step.command = step.command.env("LC_ALL", "C");
            ed.confirm(&format!("Delete branch {branch}?"), move |ed| {
                let repo2 = repo.clone();
                let name = name.clone();
                ed.vc_act_then(&repo, vec![step.clone()], "Deleted", move |ed, result| {
                    // Not merged: ask again, then -D, as magit does.
                    if let Err(message) = result {
                        if message.contains("not fully merged") {
                            let step = git::step(ed, &repo2, ["branch", "-D", name.as_str()]);
                            let _ = ed.vc_act_asking(
                                &format!("{name} is not fully merged; delete it anyway?"),
                                &repo2,
                                vec![step],
                                "Deleted",
                            );
                        }
                    }
                });
                Ok(AfterPrompt::Done)
            })
        },
    )
}

// ----- push, pull, fetch ---------------------------------------------------------------------------

/// `git push ARGS REMOTE BRANCH:TARGET`, `target` being `remote/branch`.
fn push_to(
    ed: &mut Ed,
    buffer: BufferId,
    info: &GitInfo,
    branch: &str,
    target: &str,
    mut args: Vec<String>,
) -> Result<(), WireError> {
    let (remote, name) = split_remote(info, target)
        .ok_or_else(|| vc_error(format!("{target} is not on a remote")))?;
    not_options(&[&remote, branch])?;
    args.insert(0, "push".to_owned());
    args.insert(1, "-v".to_owned());
    args.push(remote);
    args.push(format!("{branch}:refs/heads/{name}"));
    act(ed, buffer, args, "Pushed")
}

fn remote_branch_candidates(info: &GitInfo, branch: &str) -> (Vec<String>, Option<String>) {
    let initial = info.remotes.first().map(|r| format!("{r}/{branch}"));
    (info.remote_branches.clone(), initial)
}

fn push(ed: &mut Ed, buffer: BufferId, to: PushTo) -> Result<(), WireError> {
    let info = info_of(ed, buffer);
    let args = ed.transient_args("magit-push");
    match to {
        PushTo::PushRemote | PushTo::Upstream => {
            let branch = current_branch(&info)?;
            let known = if to == PushTo::PushRemote {
                info.push.clone().or_else(|| info.upstream.clone())
            } else {
                info.upstream.clone()
            };
            match known {
                Some(target) => push_to(ed, buffer, &info, &branch, &target, args),
                None => {
                    // Nowhere yet: ask, and make it the upstream when that is what was asked.
                    let (candidates, initial) = remote_branch_candidates(&info, &branch);
                    let upstream = to == PushTo::Upstream;
                    ask(
                        ed,
                        format!("Push {branch} to: "),
                        candidates,
                        false,
                        initial,
                        move |ed, target| {
                            let mut args = args.clone();
                            if upstream && !args.iter().any(|a| a == "--set-upstream") {
                                args.push("--set-upstream".to_owned());
                            }
                            push_to(ed, buffer, &info, &branch, &target, args)
                        },
                    )
                }
            }
        }
        PushTo::Elsewhere => {
            let branch = current_branch(&info)?;
            let (candidates, initial) = remote_branch_candidates(&info, &branch);
            ask(
                ed,
                format!("Push {branch} to: "),
                candidates,
                false,
                initial,
                move |ed, t| push_to(ed, buffer, &info, &branch, &t, args.clone()),
            )
        }
        PushTo::Other => {
            let branches = info.branches.clone();
            ask(
                ed,
                "Push branch: ",
                branches,
                true,
                None,
                move |ed, branch| {
                    let (candidates, initial) = remote_branch_candidates(&info, &branch);
                    let (info, args) = (info.clone(), args.clone());
                    ask(
                        ed,
                        format!("Push {branch} to: "),
                        candidates,
                        false,
                        initial,
                        move |ed, t| push_to(ed, buffer, &info, &branch, &t, args.clone()),
                    )
                },
            )
        }
        PushTo::Tag | PushTo::Tags => {
            let remotes = info.remotes.clone();
            let first = remotes.first().cloned();
            if to == PushTo::Tags {
                return ask(
                    ed,
                    "Push tags to remote: ",
                    remotes,
                    true,
                    first,
                    move |ed, r| {
                        act(
                            ed,
                            buffer,
                            line(&["push"], &args, &[&r, "--tags"]),
                            "Pushed",
                        )
                    },
                );
            }
            let tags = info.tags.clone();
            ask(ed, "Push tag: ", tags, true, None, move |ed, tag| {
                let args = args.clone();
                ask(
                    ed,
                    format!("Push {tag} to remote: "),
                    remotes.clone(),
                    true,
                    first.clone(),
                    move |ed, r| {
                        let tag = format!("refs/tags/{tag}");
                        act(ed, buffer, line(&["push"], &args, &[&r, &tag]), "Pushed")
                    },
                )
            })
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PushTo {
    PushRemote,
    Upstream,
    Elsewhere,
    Other,
    Tag,
    Tags,
}

fn pull(ed: &mut Ed, buffer: BufferId, from: Option<bool>) -> Result<(), WireError> {
    let info = info_of(ed, buffer);
    let args = ed.transient_args("magit-pull");
    // `Some(true)`: the push remote; `Some(false)`: the upstream; `None`: ask.
    let known = match from {
        Some(true) => info.push.clone().or_else(|| info.upstream.clone()),
        Some(false) => info.upstream.clone(),
        None => None,
    };
    if from == Some(false) && known.is_some() {
        return act(ed, buffer, line(&["pull"], &args, &[]), "Pulled");
    }
    let pull_from = move |ed: &mut Ed, target: String| {
        let (remote, branch) = split_remote(&info, &target)
            .ok_or_else(|| vc_error(format!("{target} is not on a remote")))?;
        not_options(&[&remote, &branch])?;
        act(
            ed,
            buffer,
            line(&["pull"], &args, &[&remote, &branch]),
            "Pulled",
        )
    };
    match known {
        Some(target) => pull_from(ed, target),
        None => {
            let info = info_of(ed, buffer);
            ask(
                ed,
                "Pull from: ",
                info.remote_branches.clone(),
                false,
                None,
                pull_from,
            )
        }
    }
}

fn fetch(ed: &mut Ed, buffer: BufferId, from: FetchFrom) -> Result<(), WireError> {
    let info = info_of(ed, buffer);
    let args = ed.transient_args("magit-fetch");
    let remote_of = |target: &Option<String>| {
        target
            .as_deref()
            .and_then(|t| split_remote(&info, t))
            .map(|(remote, _)| remote)
    };
    match from {
        FetchFrom::All => act(
            ed,
            buffer,
            line(&["fetch", "-v"], &args, &["--all"]),
            "Fetched",
        ),
        FetchFrom::PushRemote | FetchFrom::Upstream => {
            let target = if from == FetchFrom::PushRemote {
                info.push.clone().or_else(|| info.upstream.clone())
            } else {
                info.upstream.clone()
            };
            match remote_of(&target) {
                Some(remote) => act(
                    ed,
                    buffer,
                    line(&["fetch", "-v"], &args, &[&remote]),
                    "Fetched",
                ),
                None => fetch(ed, buffer, FetchFrom::Elsewhere),
            }
        }
        FetchFrom::Elsewhere => {
            let remotes = info.remotes.clone();
            let first = remotes.first().cloned();
            ask(
                ed,
                "Fetch remote: ",
                remotes,
                true,
                first,
                move |ed, remote| {
                    act(
                        ed,
                        buffer,
                        line(&["fetch", "-v"], &args, &[&remote]),
                        "Fetched",
                    )
                },
            )
        }
        FetchFrom::Branch => {
            let candidates = info.remote_branches.clone();
            ask(
                ed,
                "Fetch branch: ",
                candidates,
                false,
                None,
                move |ed, target| {
                    let (remote, branch) = split_remote(&info, &target)
                        .ok_or_else(|| vc_error(format!("{target} is not on a remote")))?;
                    not_options(&[&remote, &branch])?;
                    act(
                        ed,
                        buffer,
                        line(&["fetch", "-v"], &args, &[&remote, &branch]),
                        "Fetched",
                    )
                },
            )
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FetchFrom {
    PushRemote,
    Upstream,
    Elsewhere,
    All,
    Branch,
}

// ----- merge, rebase, cherry-pick, revert, reset ---------------------------------------------------

fn merge(ed: &mut Ed, buffer: BufferId, extra: &'static [&'static str]) -> Result<(), WireError> {
    let info = info_of(ed, buffer);
    let args = ed.transient_args("magit-merge");
    let initial = ref_at_point(ed, buffer);
    ask(
        ed,
        "Merge: ",
        refs(&info),
        false,
        initial,
        move |ed, rev| {
            let mut all = strings(&["merge"]);
            if extra.is_empty() {
                all.push("--no-edit".to_owned());
            }
            all.extend(strings(extra));
            all.extend(args.iter().cloned());
            all.push(rev);
            act(ed, buffer, all, "Merged")
        },
    )
}

/// `m m` while merging: the commit message buffer with git's merge message.
fn commit_merge(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let message = git_dir(ed, buffer)
        .and_then(|dir| git::read_small(ed, &dir.join("MERGE_MSG")).ok())
        .map(|m| {
            m.lines()
                .filter(|l| !l.starts_with('#'))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    commit(ed, buffer, false, Vec::new(), Some(message))
}

fn rebase_onto(ed: &mut Ed, buffer: BufferId, onto: Option<bool>) -> Result<(), WireError> {
    let info = info_of(ed, buffer);
    let args = ed.transient_args("magit-rebase");
    let known = match onto {
        Some(true) => info.push.clone().or_else(|| info.upstream.clone()),
        Some(false) => info.upstream.clone(),
        None => None,
    };
    let run = move |ed: &mut Ed, target: String| {
        not_options(&[&target])?;
        if args.iter().any(|a| a == "--interactive") {
            let args: Vec<String> = args
                .iter()
                .filter(|a| *a != "--interactive")
                .cloned()
                .collect();
            return crate::rebase::start(ed, buffer, Some(target), args, None);
        }
        act(ed, buffer, line(&["rebase"], &args, &[&target]), "Rebased")
    };
    match known {
        Some(target) => run(ed, target),
        None => {
            let initial = ref_at_point(ed, buffer);
            ask(ed, "Rebase onto: ", refs(&info), false, initial, run)
        }
    }
}

/// `r i`, `r m`, `r k`: an interactive rebase from the commit at point (it included), with
/// that commit's line set to `preset` (`edit`, `drop`) when given.
fn rebase_from_commit(
    ed: &mut Ed,
    buffer: BufferId,
    preset: Option<&'static str>,
) -> Result<(), WireError> {
    crate::rebase::check_none(ed, buffer)?;
    let args: Vec<String> = ed
        .transient_args("magit-rebase")
        .into_iter()
        .filter(|a| a != "--interactive")
        .collect();
    with_commit(ed, buffer, "Rebase from commit: ", move |ed, hash| {
        crate::rebase::start(
            ed,
            buffer,
            Some(format!("{hash}^")),
            args.clone(),
            preset.map(|p| (hash.clone(), p)),
        )
    })
}

fn autosquash(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let info = info_of(ed, buffer);
    let args = ed.transient_args("magit-rebase");
    let run = move |ed: &mut Ed, base: String| {
        let mut all = strings(&["rebase", "--interactive", "--autosquash"]);
        all.extend(args.iter().filter(|a| *a != "--interactive").cloned());
        all.push(base);
        act(ed, buffer, all, "Rebased")
    };
    match info.upstream.clone() {
        Some(upstream) => run(ed, upstream),
        None => {
            let initial = commit_at_point(ed, buffer);
            ask(ed, "Autosquash onto: ", refs(&info), false, initial, run)
        }
    }
}

/// `--continue`, `--skip`, `--abort` of what is in progress; abort asks.
fn sequencer(ed: &mut Ed, buffer: BufferId, what: &str, step: &str) -> Result<(), WireError> {
    let args = strings(&[what, step]);
    if step == "--abort" {
        return asking(ed, buffer, &format!("Abort the {what}?"), args, "Aborted");
    }
    act(ed, buffer, args, "")
}

fn cherry_pick(ed: &mut Ed, buffer: BufferId, apply: bool) -> Result<(), WireError> {
    let mut args = ed.transient_args("magit-cherry-pick");
    if apply {
        args.retain(|a| a != "--ff");
        args.push("--no-commit".to_owned());
    }
    with_commit(ed, buffer, "Cherry-pick: ", move |ed, hash| {
        act(
            ed,
            buffer,
            line(&["cherry-pick"], &args, &[&hash]),
            "Picked",
        )
    })
}

/// magit-revert-no-commit: the commit at point's changes reverted, not committed.
pub(crate) fn revert_no_commit(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    revert(ed, buffer, false)
}

fn revert(ed: &mut Ed, buffer: BufferId, commit: bool) -> Result<(), WireError> {
    let mut args = ed.transient_args("magit-revert");
    if !commit {
        args.push("--no-commit".to_owned());
    } else if !args.iter().any(|a| a == "--edit" || a == "--no-edit") {
        args.push("--no-edit".to_owned());
    }
    with_commit(ed, buffer, "Revert: ", move |ed, hash| {
        act(ed, buffer, line(&["revert"], &args, &[&hash]), "Reverted")
    })
}

fn reset(ed: &mut Ed, buffer: BufferId, mode: &'static str) -> Result<(), WireError> {
    let info = info_of(ed, buffer);
    let run = move |ed: &mut Ed, target: String| match mode {
        "--hard" => asking(
            ed,
            buffer,
            &format!("Reset hard to {target}? Uncommitted changes are lost"),
            strings(&["reset", "--hard", &target]),
            "Reset",
        ),
        "index" => act(
            ed,
            buffer,
            strings(&["reset", &target, "--", "."]),
            "Reset the index",
        ),
        "worktree" => asking(
            ed,
            buffer,
            &format!("Make the working tree what {target} has? Uncommitted changes are lost"),
            strings(&["checkout", &target, "--", "."]),
            "Reset the working tree",
        ),
        _ => act(ed, buffer, strings(&["reset", mode, &target]), "Reset"),
    };
    let what = match mode {
        "--soft" => "Soft reset",
        "--hard" => "Hard reset",
        "--keep" => "Reset (keep)",
        "index" => "Reset index",
        "worktree" => "Reset worktree",
        _ => "Reset",
    };
    let initial = commit_at_point(ed, buffer).unwrap_or_else(|| "HEAD".to_owned());
    let question = format!("{what} {} to: ", info.branch.as_deref().unwrap_or("HEAD"));
    ask(ed, question, refs(&info), false, Some(initial), run)
}

fn reset_file(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let info = info_of(ed, buffer);
    let file = ed
        .vc_things_at_point(buffer)?
        .into_iter()
        .find_map(|t| match t {
            Thing::File { path, .. } | Thing::Hunk { path, .. } => Some(path),
            _ => None,
        });
    ask(
        ed,
        "Checkout from revision: ",
        refs(&info),
        false,
        Some("HEAD".to_owned()),
        move |ed, rev| {
            ask(
                ed,
                format!("Checkout file from {rev}: "),
                Vec::new(),
                false,
                file.clone(),
                move |ed, f| {
                    asking(
                        ed,
                        buffer,
                        &format!("Make {f} what {rev} has?"),
                        strings(&["checkout", &rev, "--", &f]),
                        "Checked out",
                    )
                },
            )
        },
    )
}

// ----- stashes and tags ----------------------------------------------------------------------------

fn stash(ed: &mut Ed, buffer: BufferId, how: &'static [&'static str]) -> Result<(), WireError> {
    let args = ed.transient_args("magit-stash");
    let repo = repo_of(ed, buffer)?;
    let prompt = Prompt::call("Stash message: ", move |ed, message| {
        let mut all = strings(&["stash", "push"]);
        all.extend(strings(how));
        all.extend(args.iter().cloned());
        if !message.trim().is_empty() {
            all.push("-m".to_owned());
            all.push(message.trim().to_owned());
        }
        let step = git::step(ed, &repo, all);
        ed.vc_act(&repo, vec![step], "Stashed");
        Ok(AfterPrompt::Done)
    });
    ed.prompt(prompt)
}

fn stash_names(ed: &Ed, buffer: BufferId) -> Vec<String> {
    let Some(repo) = ed.vc_repository(buffer) else {
        return Vec::new();
    };
    ed.vc_ref()
        .views
        .values()
        .filter(|v| v.repo == repo)
        .flat_map(|v| v.rendered.nodes.iter())
        .filter_map(|n| match &n.thing {
            Thing::Stash { name } => Some(name.clone()),
            _ => None,
        })
        .fold(Vec::new(), |mut names, name| {
            if !names.contains(&name) {
                names.push(name);
            }
            names
        })
}

/// The stash at point, or one read (`stash@{0}` first).
fn with_stash(
    ed: &mut Ed,
    buffer: BufferId,
    question: &str,
    then: impl Fn(&mut Ed, String) -> Result<(), WireError> + Send + Sync + 'static,
) -> Result<(), WireError> {
    if let Some(name) = stash_at_point(ed, buffer) {
        return then(ed, name);
    }
    let names = stash_names(ed, buffer);
    ask(
        ed,
        question,
        names,
        false,
        Some("stash@{0}".to_owned()),
        then,
    )
}

fn stash_use(ed: &mut Ed, buffer: BufferId, verb: &'static str) -> Result<(), WireError> {
    with_stash(ed, buffer, &format!("{verb} stash: "), move |ed, name| {
        let args = strings(&["stash", verb, "--index", &name]);
        match verb {
            "drop" => asking(
                ed,
                buffer,
                &format!("Drop {name}?"),
                strings(&["stash", "drop", &name]),
                "Dropped",
            ),
            _ => act(ed, buffer, args, ""),
        }
    })
}

fn stash_branch(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    with_stash(ed, buffer, "Branch from stash: ", move |ed, name| {
        ask(
            ed,
            "Name for new branch: ",
            Vec::new(),
            false,
            None,
            move |ed, branch| {
                act(
                    ed,
                    buffer,
                    strings(&["stash", "branch", &branch, &name]),
                    "",
                )
            },
        )
    })
}

fn tag_create(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let info = info_of(ed, buffer);
    let repo = repo_of(ed, buffer)?;
    let mut args = ed.transient_args("magit-tag");
    let annotate = args.iter().any(|a| a == "--annotate" || a == "--sign");
    args.retain(|a| a != "--annotate");
    let initial = commit_at_point(ed, buffer).or_else(|| info.branch.clone());
    ask(
        ed,
        "Tag name: ",
        Vec::new(),
        false,
        None,
        move |ed, name| {
            let (repo, args) = (repo.clone(), args.clone());
            ask(
                ed,
                format!("Place {name} on: "),
                refs(&info),
                false,
                initial.clone(),
                move |ed, target| {
                    if annotate {
                        let text = "\n# Write a message for the tag. Lines starting with '#' are \
                            removed.\n# C-c C-c tags, C-c C-k leaves.\n";
                        ed.vc_message(
                            "TAG_EDITMSG",
                            &repo,
                            text,
                            GitMessage::Tag {
                                name: name.clone(),
                                target,
                                args: args.clone(),
                            },
                        )?;
                        let id = ed.current_buffer();
                        ed.set_point(id, 0)?;
                        return Ok(());
                    }
                    act(
                        ed,
                        buffer,
                        line(&["tag"], &args, &[&name, &target]),
                        "Tagged",
                    )
                },
            )
        },
    )
}

fn tag_delete(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let tags = info_of(ed, buffer).tags;
    ask(ed, "Delete tag: ", tags, true, None, move |ed, tag| {
        asking(
            ed,
            buffer,
            &format!("Delete tag {tag}?"),
            strings(&["tag", "-d", &tag]),
            "Deleted",
        )
    })
}

// ----- log -----------------------------------------------------------------------------------------

fn log(ed: &mut Ed, buffer: BufferId, revs: &[&str]) -> Result<(), WireError> {
    let repo = repo_of(ed, buffer)?;
    let mut args = ed.transient_args("magit-log");
    args.extend(strings(revs));
    ed.vc_open(GitView::Log { args }, &repo).map(|_| ())
}

fn log_other(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let info = info_of(ed, buffer);
    let args = ed.transient_args("magit-log");
    let repo = repo_of(ed, buffer)?;
    let initial = commit_at_point(ed, buffer);
    ask(
        ed,
        "Log rev,s: ",
        refs(&info),
        false,
        initial,
        move |ed, revs| {
            let mut args = args.clone();
            args.extend(revs.split_whitespace().map(str::to_owned));
            ed.vc_open(GitView::Log { args }, &repo).map(|_| ())
        },
    )
}

/// magit-log-buffer-file: the log of the file the buffer visits.
fn log_buffer_file(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let file = ed
        .buffer_file(buffer)
        .map(Path::to_owned)
        .ok_or_else(|| vc_error("The buffer visits no file"))?;
    let root = ed
        .vc_root(buffer, ".git")
        .ok_or_else(|| vc_error("Not inside a git repository"))?;
    let relative = file
        .strip_prefix(&root)
        .map_err(|_| vc_error("The file is not in the repository"))?
        .to_string_lossy()
        .into_owned();
    let mut args = ed.transient_args("magit-log");
    args.extend(["--follow".to_owned(), "--".to_owned(), relative]);
    ed.vc_open(GitView::Log { args }, &root).map(|_| ())
}

fn show_commit(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let repo = crate::diff::repo_for(ed, buffer)?;
    // The diff menu's arguments when it ran this (R40).
    let args = crate::diff::args_for(ed, &repo);
    let info = info_of(ed, buffer);
    let initial = commit_at_point(ed, buffer);
    ask(
        ed,
        "Show commit: ",
        refs(&info),
        false,
        initial,
        move |ed, hash| {
            ed.vc_open_with(GitView::Revision { hash }, &repo, Some(args.clone()))
                .map(|_| ())
        },
    )
}

/// `a` (magit-apply): a stash at point is applied, a commit's changes are applied without
/// committing.
fn apply_thing(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    if stash_at_point(ed, buffer).is_some() {
        return stash_use(ed, buffer, "apply");
    }
    // A committed hunk or file is applied to the working tree (git apply), as magit-apply.
    match ed.vc_things_at_point(buffer)?.first() {
        Some(Thing::Hunk {
            area: Area::Revision,
            patch,
            ..
        }) => return git::apply(ed, buffer, &patch.clone(), &[], "Applied"),
        Some(Thing::File {
            area: Area::Revision,
            ..
        }) => {
            let (_, _, patch) = crate::diff::file_patch(ed, buffer)
                .ok_or_else(|| vc_error("Nothing to apply here"))?;
            return git::apply(ed, buffer, &patch, &[], "Applied");
        }
        _ => {}
    }
    match commit_at_point(ed, buffer) {
        Some(hash) => act(
            ed,
            buffer,
            strings(&["cherry-pick", "--no-commit", &hash]),
            "Applied",
        ),
        None => Err(vc_error("Nothing to apply here")),
    }
}

/// The sections of `git stash list`.
pub(crate) fn stash_sections(text: &str, key: &str) -> Vec<Section> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split('\x1f');
            let name = fields.next()?.to_owned();
            if name.is_empty() {
                return None;
            }
            let subject = fields.next().unwrap_or("");
            let age = fields.next().unwrap_or("");
            let mut heading = Line::of(name.clone(), Some(face::HASH));
            heading.push(format!(" {subject}"), None);
            if !age.is_empty() {
                heading.push(format!("  {age}"), Some(face::DIM));
            }
            Some(Section::new(
                format!("{key}:{name}"),
                Thing::Stash { name },
                heading,
            ))
        })
        .collect()
}

/// The steps that write `steps`' first command with `name` set to `value` in its
/// environment, replacing what was set before.
pub(crate) fn with_env(mut step: Step, name: &str, value: &str) -> Step {
    step.command.env.retain(|(n, _)| n != name);
    step.command.env.push((name.to_owned(), value.to_owned()));
    step
}

pub(crate) fn install(ed: &mut Ed) {
    use crate::{MAGIT_EMACS_LAYER as E, MAGIT_NORMAL_LAYER as N};
    use Effect::External;

    macro_rules! cmd {
        ($name:expr, $doc:expr, $keys:expr, $run:expr) => {
            ed.define_command(
                Command::new($name, External, $doc, here!())
                    .keys($keys)
                    .run($run),
            )
        };
    }

    // Commit.
    cmd!(
        "magit-commit-create",
        "Write a commit message in a buffer, with the staged diff beside it and git's \
         message template; C-c C-c commits with the commit menu's arguments (-a, -e, -n, \
         ...), C-c C-k leaves.",
        &[],
        |ed, inv| commit(ed, inv.buffer, false, commit_args(ed), None)
    );
    cmd!(
        "magit-commit-amend",
        "Edit the last commit's message in a buffer; C-c C-c amends the commit with it and \
         with what is staged.",
        &[],
        |ed, inv| commit(ed, inv.buffer, true, commit_args(ed), None)
    );
    cmd!(
        "magit-commit-extend",
        "Amend the last commit with what is staged, keeping its message (git commit --amend \
         --no-edit).",
        &[],
        |ed, inv| {
            let mut args = strings(&["commit", "--amend", "--no-edit"]);
            args.extend(commit_args(ed).into_iter().filter(|a| a != "--verbose"));
            act(ed, inv.buffer, args, "Extended")
        }
    );
    cmd!(
        "magit-commit-reword",
        "Edit the last commit's message only; what is staged stays staged (git commit \
         --amend --only).",
        &[],
        |ed, inv| {
            let mut args = commit_args(ed);
            args.push("--only".to_owned());
            commit(ed, inv.buffer, true, args, None)
        }
    );
    cmd!(
        "magit-commit-fixup",
        "Commit what is staged as a fixup of the commit at point, or of one read (git commit \
         --fixup).",
        &[],
        |ed, inv| fixup(ed, inv.buffer, "fixup", false)
    );
    cmd!(
        "magit-commit-squash",
        "Commit what is staged to be squashed into the commit at point, or into one read (git \
         commit --squash).",
        &[],
        |ed, inv| fixup(ed, inv.buffer, "squash", false)
    );
    cmd!(
        "magit-commit-instant-fixup",
        "Commit what is staged as a fixup of a commit and fold it in at once (git commit \
         --fixup, then git rebase --autosquash).",
        &[],
        |ed, inv| fixup(ed, inv.buffer, "fixup", true)
    );
    cmd!(
        "magit-commit-instant-squash",
        "Commit what is staged to be squashed into a commit and fold it in at once.",
        &[],
        |ed, inv| fixup(ed, inv.buffer, "squash", true)
    );

    // Branches.
    cmd!(
        "magit-checkout",
        "Check out a branch or revision, read with completion (the commit at point first).",
        &[],
        |ed, inv| checkout(ed, inv.buffer, false)
    );
    cmd!(
        "magit-branch-checkout",
        "Check out a local branch; a remote one gets a local branch that tracks it.",
        &[],
        |ed, inv| checkout(ed, inv.buffer, true)
    );
    cmd!(
        "magit-branch-and-checkout",
        "Create a branch at a revision read (the commit at point first) and check it out.",
        &[],
        |ed, inv| create_branch(ed, inv.buffer, true)
    );
    cmd!(
        "magit-branch-create",
        "Create a branch at a revision read, without checking it out.",
        &[],
        |ed, inv| create_branch(ed, inv.buffer, false)
    );
    cmd!(
        "magit-branch-spinoff",
        "Create a branch where the current one is and check it out; the current branch goes \
         back to where its upstream is, so the commits not pushed move to the new branch.",
        &[],
        |ed, inv| spinoff(ed, inv.buffer)
    );
    cmd!(
        "magit-branch-rename",
        "Rename a branch (git branch -m).",
        &[],
        |ed, inv| rename_branch(ed, inv.buffer)
    );
    cmd!(
        "magit-branch-reset",
        "Point a branch at another revision; the checked-out branch is reset hard after a yes.",
        &[],
        |ed, inv| reset_branch(ed, inv.buffer)
    );
    cmd!(
        "magit-branch-delete",
        "Delete a branch after a yes; one not merged after a second yes (git branch -d, -D), \
         a remote one with git push --delete.",
        &[],
        |ed, inv| delete_branch(ed, inv.buffer)
    );

    // Push, pull, fetch.
    for (name, to, doc) in [
        (
            "magit-push-current-to-pushremote",
            PushTo::PushRemote,
            "Push the current branch to where it is pushed (or its upstream); asks where when \
             git knows of nowhere.",
        ),
        (
            "magit-push-current-to-upstream",
            PushTo::Upstream,
            "Push the current branch to its upstream; without one, read where and make it the \
             upstream (--set-upstream).",
        ),
        (
            "magit-push-current",
            PushTo::Elsewhere,
            "Push the current branch to a remote branch read.",
        ),
        (
            "magit-push-other",
            PushTo::Other,
            "Push a branch read to a remote branch read.",
        ),
        (
            "magit-push-tag",
            PushTo::Tag,
            "Push a tag read to a remote.",
        ),
        (
            "magit-push-tags",
            PushTo::Tags,
            "Push every tag to a remote.",
        ),
    ] {
        ed.define_command(
            Command::new(name, External, doc, here!()).run(move |ed, inv| push(ed, inv.buffer, to)),
        );
    }
    cmd!(
        "magit-pull-from-pushremote",
        "Pull into the current branch from where it is pushed.",
        &[],
        |ed, inv| pull(ed, inv.buffer, Some(true))
    );
    cmd!(
        "magit-pull-from-upstream",
        "Pull into the current branch from its upstream (git pull with the menu's arguments).",
        &[],
        |ed, inv| pull(ed, inv.buffer, Some(false))
    );
    cmd!(
        "magit-pull-branch",
        "Pull a remote branch read into the current branch.",
        &[],
        |ed, inv| pull(ed, inv.buffer, None)
    );
    for (name, from, doc) in [
        (
            "magit-fetch-from-pushremote",
            FetchFrom::PushRemote,
            "Fetch from the remote the current branch is pushed to.",
        ),
        (
            "magit-fetch-from-upstream",
            FetchFrom::Upstream,
            "Fetch from the remote of the current branch's upstream.",
        ),
        (
            "magit-fetch-other",
            FetchFrom::Elsewhere,
            "Fetch from a remote read.",
        ),
        (
            "magit-fetch-all",
            FetchFrom::All,
            "Fetch from every remote (git fetch --all).",
        ),
        (
            "magit-fetch-branch",
            FetchFrom::Branch,
            "Fetch one branch of a remote.",
        ),
    ] {
        ed.define_command(
            Command::new(name, External, doc, here!())
                .run(move |ed, inv| fetch(ed, inv.buffer, from)),
        );
    }

    // Merge.
    cmd!(
        "magit-merge-plain",
        "Merge a revision read (the commit at point first) into the current branch, with \
         git's message.",
        &[],
        |ed, inv| merge(ed, inv.buffer, &[])
    );
    cmd!(
        "magit-merge-nocommit",
        "Merge a revision without committing (git merge --no-commit --no-ff).",
        &[],
        |ed, inv| merge(ed, inv.buffer, &["--no-commit", "--no-ff"])
    );
    cmd!(
        "magit-merge-squash",
        "Squash a revision's changes into the working tree and index (git merge --squash).",
        &[],
        |ed, inv| merge(ed, inv.buffer, &["--squash"])
    );
    cmd!(
        "magit-merge-commit",
        "While merging: write the merge's commit message (git's MERGE_MSG) and commit.",
        &[],
        |ed, inv| commit_merge(ed, inv.buffer)
    );
    cmd!(
        "magit-merge-abort",
        "Abort the merge after a yes (git merge --abort).",
        &[],
        |ed, inv| sequencer(ed, inv.buffer, "merge", "--abort")
    );

    // Rebase.
    cmd!(
        "magit-rebase-onto-pushremote",
        "Rebase the current branch onto where it is pushed.",
        &[],
        |ed, inv| rebase_onto(ed, inv.buffer, Some(true))
    );
    cmd!(
        "magit-rebase-onto-upstream",
        "Rebase the current branch onto its upstream; with -i, edit the list first.",
        &[],
        |ed, inv| rebase_onto(ed, inv.buffer, Some(false))
    );
    cmd!(
        "magit-rebase-branch",
        "Rebase the current branch onto a revision read.",
        &[],
        |ed, inv| rebase_onto(ed, inv.buffer, None)
    );
    cmd!(
        "magit-rebase-interactive",
        "Rebase interactively from the commit at point (it included): edit the list of \
         commits in a buffer, then C-c C-c.",
        &[],
        |ed, inv| rebase_from_commit(ed, inv.buffer, None)
    );
    cmd!(
        "magit-rebase-edit-commit",
        "Rebase to stop at the commit at point for amending it.",
        &[],
        |ed, inv| rebase_from_commit(ed, inv.buffer, Some("edit"))
    );
    cmd!(
        "magit-rebase-remove-commit",
        "Rebase to drop the commit at point.",
        &[],
        |ed, inv| rebase_from_commit(ed, inv.buffer, Some("drop"))
    );
    cmd!(
        "magit-rebase-autosquash",
        "Fold the fixup! and squash! commits into their targets (git rebase -i --autosquash), \
         from the upstream or a revision read.",
        &[],
        |ed, inv| autosquash(ed, inv.buffer)
    );
    cmd!(
        "magit-rebase-continue",
        "Go on with the rebase after resolving or amending (git rebase --continue).",
        &[],
        |ed, inv| sequencer(ed, inv.buffer, "rebase", "--continue")
    );
    cmd!(
        "magit-rebase-skip",
        "Skip the commit the rebase stopped at (git rebase --skip).",
        &[],
        |ed, inv| sequencer(ed, inv.buffer, "rebase", "--skip")
    );
    cmd!(
        "magit-rebase-abort",
        "Abort the rebase after a yes (git rebase --abort).",
        &[],
        |ed, inv| sequencer(ed, inv.buffer, "rebase", "--abort")
    );
    cmd!(
        "magit-rebase-edit",
        "Edit the rest of the running rebase's list of commits in a buffer.",
        &[],
        |ed, inv| crate::rebase::edit_running(ed, inv.buffer)
    );

    // Cherry-pick and revert.
    cmd!(
        "magit-cherry-copy",
        "Cherry-pick the commit at point, or one read, onto the current branch.",
        &[],
        |ed, inv| cherry_pick(ed, inv.buffer, false)
    );
    cmd!(
        "magit-cherry-apply",
        "Apply the changes of the commit at point without committing (git cherry-pick \
         --no-commit).",
        &[],
        |ed, inv| cherry_pick(ed, inv.buffer, true)
    );
    for (what, verb) in [("cherry-pick", "sequencer"), ("revert", "revert")] {
        let _ = verb;
        for (step, title) in [
            ("--continue", "continue"),
            ("--skip", "skip"),
            ("--abort", "abort"),
        ] {
            let name = format!(
                "magit-{}-{title}",
                if what == "cherry-pick" {
                    "cherry-pick"
                } else {
                    "revert"
                }
            );
            ed.define_command(
                Command::new(
                    &name,
                    External,
                    format!("The {what} in progress: git {what} {step} (abort asks first)."),
                    here!(),
                )
                .run(move |ed, inv| sequencer(ed, inv.buffer, what, step)),
            );
        }
    }
    cmd!(
        "magit-revert-and-commit",
        "Revert the commit at point, or one read, with a commit (git revert --no-edit).",
        &[],
        |ed, inv| revert(ed, inv.buffer, true)
    );
    cmd!(
        "magit-revert-no-commit",
        "Revert the changes of the commit at point in the working tree and index, without \
         committing (git revert --no-commit).",
        // `-` is magit-reverse, which on a commit runs this (magit's `v`); this is `v` in
        // the revert menu.
        &[],
        |ed, inv| revert(ed, inv.buffer, false)
    );

    // Reset.
    for (name, mode, doc) in [
        (
            "magit-reset-mixed",
            "--mixed",
            "Reset HEAD and the index to a revision.",
        ),
        (
            "magit-reset-soft",
            "--soft",
            "Reset HEAD only to a revision.",
        ),
        (
            "magit-reset-hard",
            "--hard",
            "Reset HEAD, the index and the working tree to a revision, after a yes.",
        ),
        (
            "magit-reset-keep",
            "--keep",
            "Reset HEAD and the index, keeping uncommitted changes (git reset --keep).",
        ),
        (
            "magit-reset-index",
            "index",
            "Reset the index only to a revision.",
        ),
        (
            "magit-reset-worktree",
            "worktree",
            "Make the working tree what a revision has, after a yes; the index stays.",
        ),
    ] {
        ed.define_command(
            Command::new(name, External, doc, here!())
                .run(move |ed, inv| reset(ed, inv.buffer, mode)),
        );
    }
    cmd!(
        "magit-file-checkout",
        "Make a file what a revision has, after a yes (git checkout REV -- FILE).",
        &[],
        |ed, inv| reset_file(ed, inv.buffer)
    );

    // Stashes.
    for (name, how, doc) in [
        (
            "magit-stash-both",
            &[][..],
            "Stash the index and the working tree, with a message read (git stash push).",
        ),
        (
            "magit-stash-index",
            &["--staged"][..],
            "Stash what is staged only (git stash push --staged).",
        ),
        (
            "magit-stash-keep-index",
            &["--keep-index"][..],
            "Stash everything but leave the index as it is (git stash push --keep-index).",
        ),
    ] {
        ed.define_command(
            Command::new(name, External, doc, here!())
                .run(move |ed, inv| stash(ed, inv.buffer, how)),
        );
    }
    for (name, verb, doc) in [
        (
            "magit-stash-apply",
            "apply",
            "Apply the stash at point, or one read, keeping it (git stash apply --index).",
        ),
        (
            "magit-stash-pop",
            "pop",
            "Apply the stash at point, or one read, and drop it (git stash pop --index).",
        ),
        (
            "magit-stash-drop",
            "drop",
            "Drop the stash at point, or one read, after a yes.",
        ),
    ] {
        ed.define_command(
            Command::new(name, External, doc, here!())
                .run(move |ed, inv| stash_use(ed, inv.buffer, verb)),
        );
    }
    cmd!(
        "magit-stash-list",
        "List the stashes; RET shows one, x drops it, a applies it.",
        &[],
        |ed, inv| {
            let repo = repo_of(ed, inv.buffer)?;
            ed.vc_open(GitView::Stashes, &repo).map(|_| ())
        }
    );
    cmd!(
        "magit-stash-show",
        "Show the stash at point, or one read.",
        &[],
        |ed, inv| {
            let repo = crate::diff::repo_for(ed, inv.buffer)?;
            let args = crate::diff::args_for(ed, &repo);
            with_stash(ed, inv.buffer, "Show stash: ", move |ed, name| {
                ed.vc_open_with(GitView::Revision { hash: name }, &repo, Some(args.clone()))
                    .map(|_| ())
            })
        }
    );
    cmd!(
        "magit-stash-branch",
        "Create a branch from a stash's commit, apply the stash there and drop it.",
        &[],
        |ed, inv| stash_branch(ed, inv.buffer)
    );

    // Tags.
    cmd!(
        "magit-tag-create",
        "Create a tag on the commit at point or a revision read; with -a (or -s), write its \
         message in a buffer.",
        &[],
        |ed, inv| tag_create(ed, inv.buffer)
    );
    cmd!(
        "magit-tag-delete",
        "Delete a tag after a yes (git tag -d).",
        &[],
        |ed, inv| tag_delete(ed, inv.buffer)
    );

    // Log and diff.
    cmd!(
        "magit-log-current",
        "Show the log of the current branch with its graph and the log menu's arguments; RET \
         shows a commit.",
        &[],
        |ed, inv| log(ed, inv.buffer, &[])
    );
    cmd!("magit-log-head", "Show the log of HEAD.", &[], |ed, inv| {
        log(ed, inv.buffer, &["HEAD"])
    });
    cmd!(
        "magit-log-other",
        "Show the log of revisions read.",
        &[],
        |ed, inv| log_other(ed, inv.buffer)
    );
    cmd!(
        "magit-log-branches",
        "Show the log of every local branch.",
        &[],
        |ed, inv| log(ed, inv.buffer, &["--branches"])
    );
    cmd!(
        "magit-log-all-branches",
        "Show the log of every local and remote branch.",
        &[],
        |ed, inv| log(ed, inv.buffer, &["--branches", "--remotes"])
    );
    cmd!(
        "magit-log-all",
        "Show the log of every reference.",
        &[],
        |ed, inv| log(ed, inv.buffer, &["--all"])
    );
    ed.define_command(
        Command::new(
            "magit-log-buffer-file",
            External,
            "Show the log of the file the buffer visits, following renames.",
            here!(),
        )
        .run(|ed, inv| log_buffer_file(ed, inv.buffer)),
    );
    cmd!(
        "magit-show-commit",
        "Show a commit read (the one at point first).",
        &[],
        |ed, inv| show_commit(ed, inv.buffer)
    );
    cmd!(
        "magit-apply",
        "Apply the thing at point: a stash (kept), a commit's changes without committing, or a \
         committed hunk or file to the working tree (git apply).",
        &[(N, "a"), (E, "a")],
        |ed, inv| apply_thing(ed, inv.buffer)
    );
}

/// Show the staged changes in a window beside the message buffer `message`, which is
/// shown in the selected window. The window goes when the message buffer does.
pub(crate) fn vc_show_diff_beside(ed: &mut Ed, message: BufferId, origin: BufferId, repo: &Path) {
    let from = ed.selected_window();
    let Ok(side) = ed.split_window(from, edom_api::Direction::Right, None) else {
        return;
    };
    if ed.select_window(side).is_err() {
        return;
    }
    let shown = ed.vc_open(
        GitView::Diff {
            what: crate::GitDiffWhat::Staged { rev: None },
        },
        repo,
    );
    let _ = ed.select_window(from);
    let _ = ed.switch_to_buffer(message);
    if shown.is_err() {
        let _ = ed.delete_window(side);
        return;
    }
    if let Some(edit) = ed.vc_mut().messages.get_mut(&message) {
        edit.side = Some((side, from));
        edit.origin = origin;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: packages/magit#R36, packages/vc#R60
    #[test]
    fn name_parts_git_would_take_for_options_are_refused() {
        assert!(super::not_options(&["origin", "main", "a-b"]).is_ok());
        let error = super::not_options(&["origin", "--upload-pack=touch x"]).unwrap_err();
        assert_eq!(error.message, "Not a name: --upload-pack=touch x");
        assert!(super::not_options(&["-o"]).is_err());
    }

    // spec: packages/magit#R33
    #[test]
    fn remote_branches_are_split_by_the_remotes_there_are() {
        let info = GitInfo {
            remotes: vec!["origin".into(), "origin/x".into()],
            ..GitInfo::default()
        };
        assert_eq!(
            split_remote(&info, "origin/feature/a"),
            Some(("origin".to_owned(), "feature/a".to_owned()))
        );
        assert_eq!(
            split_remote(&info, "origin/x/b"),
            Some(("origin/x".to_owned(), "b".to_owned()))
        );
        assert_eq!(split_remote(&info, "main"), None);
    }

    // spec: packages/magit#R4
    #[test]
    fn stashes_are_listed_with_their_names() {
        let sections = stash_sections(
            "stash@{0}\x1fWIP on main: abc First\x1f2 minutes ago\n",
            "s",
        );
        assert_eq!(sections.len(), 1);
        assert_eq!(
            sections[0].thing,
            Thing::Stash {
                name: "stash@{0}".into()
            }
        );
        assert_eq!(
            sections[0].heading.text,
            "stash@{0} WIP on main: abc First  2 minutes ago"
        );
    }
}
