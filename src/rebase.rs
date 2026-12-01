//! Interactive rebase (VC-0011): the list of commits is edited in a buffer of ordinary
//! text, `git-rebase-todo: proj`, one `pick HASH subject` line per commit, oldest first, as
//! git writes it. evil-collection's keys set a line's action (`p` pick, `r` reword, `e`
//! edit, `s` squash, `f` fixup, `d` drop) and `M-k`/`M-j` move a commit; any other edit is
//! an edit of text, undone with `u`. `C-c C-c` (`Z Z`) starts `git rebase -i` with the list
//! as written; `C-c C-k` (`Z Q`) leaves it.
//!
//! git asks its sequence editor for the list. The editor here is `cp` of the file the
//! buffer was written to over the one git asks about: git runs it as it runs any
//! `sequence.editor` (through `sh`, with the file's name after it), edom runs no shell.
//! While a rebase is in progress, `r e` edits the rest of its list the same way and writes
//! it back to git's file.
//!
//! git takes the messages of `reword` and `squash` commits as they are, since there is no
//! editor to ask (`GIT_EDITOR=true`); a message is changed when the rebase stops with
//! `edit` (`c w` reword, then `r r`).

use std::path::{Path, PathBuf};

use edom_protocol::{BufferId, Effect, Op, TxnSource, WireError};

use crate::git;
use crate::{magit_mut, magit_ref};
use edom_api::evil::EvilState;
use edom_api::here;
use edom_api::Command;
use edom_api::Ed;
use edom_vc::vc_error;
#[allow(unused_imports)]
use edom_vc::{Vc, VcHeads, VcProcessLog, VcStateAccess};

/// The actions a line can have.
const ACTIONS: [&str; 12] = [
    "pick",
    "reword",
    "edit",
    "squash",
    "fixup",
    "drop",
    "exec",
    "break",
    "label",
    "reset",
    "merge",
    "update-ref",
];

/// A list of commits being written.
#[derive(Debug, Clone)]
pub(crate) struct Todo {
    pub repo: PathBuf,
    /// What to rebase onto (`HASH^`, `--root`), or `None` for the list of a rebase that is
    /// running, which is written back to `file`.
    pub base: Option<String>,
    pub args: Vec<String>,
    /// Where the list is written for git.
    pub file: PathBuf,
    /// The buffer to go back to.
    pub origin: BufferId,
    /// For a running rebase, the list as `r e` read it: it is written back only over that
    /// (spec/packages/magit.md#R52).
    pub read: Option<String>,
}

/// The text of a rebase list read from `bytes`: refused when it is not UTF-8, so that
/// nothing is written back with its bytes changed (spec/packages/vc.md#R81).
fn list_text(bytes: &[u8]) -> Result<String, WireError> {
    std::str::from_utf8(bytes)
        .map(|text| text.replace("\r\n", "\n"))
        .map_err(|_| vc_error("git-rebase-todo is not UTF-8: not written"))
}

/// The message when the running list changed since `r e` read it.
fn list_changed() -> WireError {
    vc_error("The rebase list changed since r e read it: r e again")
}

fn instructions(base: &str) -> String {
    format!(
        "\n# Rebase onto {base}.\n#\n\
         # p pick = use the commit       r reword = use it, keep its message\n\
         # e edit = stop to amend it     s squash = meld it into the one before\n\
         # f fixup = like squash, dropping its message\n\
         # d drop = remove the commit    M-k, M-j move it up or down\n\
         #\n# C-c C-c (Z Z) rebases with this list, C-c C-k (Z Q) leaves it.\n"
    )
}

/// Single quotes around `text` for `sh`.
fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// Open the list of the commits after `base` for an interactive rebase onto it. With
/// `preset`, that commit's line starts with that action.
pub(crate) fn start(
    ed: &mut Ed,
    buffer: BufferId,
    base: Option<String>,
    args: Vec<String>,
    preset: Option<(String, &'static str)>,
) -> Result<(), WireError> {
    let repo = ed.vc_view(buffer)?.repo.clone();
    if args
        .iter()
        .any(|a| a == "--rebase-merges" || a.starts_with("--rebase-merges="))
    {
        // The list holds picks only: git's label, reset and merge lines would be lost (R27).
        return Err(vc_error(
            "An interactive rebase of merges is not supported (leave -r off)",
        ));
    }
    vc_todo_check_none(ed, &repo)?;
    let base = base.ok_or_else(|| vc_error("Nothing to rebase onto"))?;
    let range = format!("{base}..HEAD");
    // `HASH^`: when HASH has no parent, everything is rebased (`--root`), and only then
    // (R25).
    let commit = base.strip_suffix('^').map(str::to_owned);
    let mut list = vec![git::step(
        ed,
        &repo,
        [
            "log",
            "--reverse",
            "--no-merges",
            "--format=%h%x1f%H%x1f%s",
            range.as_str(),
        ],
    )];
    if let Some(commit) = &commit {
        list[0].may_fail = true;
        list.push(git::may_fail(git::step(
            ed,
            &repo,
            ["rev-parse", "--verify", "--quiet", base.as_str()],
        )));
        list.push(git::may_fail(git::step(
            ed,
            &repo,
            ["rev-parse", "--verify", "--quiet", commit.as_str()],
        )));
        list.push(git::step(
            ed,
            &repo,
            [
                "log",
                "--reverse",
                "--no-merges",
                "--format=%h%x1f%H%x1f%s",
                "HEAD",
            ],
        ));
    }
    let git_dir = crate::magit::info_of(ed, buffer)
        .git_dir
        .unwrap_or_else(|| repo.join(".git"));
    let at = repo.clone();
    ed.vc_job(&at, list, None, move |ed, result| {
        let outcome = result.and_then(|outputs| {
            let ok = |i: usize| outputs.get(i).is_some_and(edom_vc::Output::ok);
            let (text, onto) = if ok(0) {
                (outputs[0].stdout.clone(), base.clone())
            } else if commit.is_some() && !ok(1) && ok(2) {
                (
                    outputs.get(3).map(|o| o.stdout.clone()).unwrap_or_default(),
                    "--root".to_owned(),
                )
            } else {
                // git's own message: an unknown revision opens no list.
                let said = outputs.first().map_or("", |o| o.stderr.trim());
                return Err(if said.is_empty() {
                    format!("No commits to rebase after {base}")
                } else {
                    edom_vc::redact(said)
                });
            };
            let mut todo = String::new();
            for line in text.lines() {
                let f: Vec<&str> = line.split('\x1f').collect();
                if f.len() < 3 {
                    continue;
                }
                let action = match &preset {
                    Some((hash, action)) if f[1].starts_with(hash.as_str()) => *action,
                    _ => "pick",
                };
                todo.push_str(&format!("{action} {} {}\n", f[0], f[2]));
            }
            if todo.is_empty() {
                return Err(format!("No commits to rebase after {base}"));
            }
            todo.push_str(&instructions(&onto));
            vc_todo_open(
                ed,
                &todo,
                Todo {
                    repo: repo.clone(),
                    base: Some(onto),
                    args: args.clone(),
                    file: git_dir.join("EDOM_REBASE_TODO"),
                    origin: buffer,
                    read: None,
                },
            )
            .map_err(|e| e.message)
        });
        if let Err(message) = outcome {
            ed.set_message(message);
        }
    });
    Ok(())
}

/// Fail with `A rebase list is open`, showing it, when the repository of `buffer` has one
/// open (R24): checked before a commit is asked for, and again when its commits arrive.
pub(crate) fn check_none(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let repo = ed.vc_view(buffer)?.repo.clone();
    vc_todo_check_none(ed, &repo)
}

/// `r e` while rebasing: the rest of the running rebase's list.
pub(crate) fn edit_running(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let repo = ed.vc_view(buffer)?.repo.clone();
    vc_todo_check_none(ed, &repo)?;
    let git_dir = crate::magit::info_of(ed, buffer)
        .git_dir
        .unwrap_or_else(|| repo.join(".git"));
    let file = git_dir.join("rebase-merge").join("git-rebase-todo");
    // On a host the list is read there, through the files service (remote-files R202).
    if let Some(name) = edom_vc::remote_name_of(ed, &file)? {
        ed.set_message("Reading the rebase list...");
        ed.remote_read_small(&name, git::FILE_LIMIT, true, move |ed, read| {
            let opened = match read {
                Ok(Some(bytes)) => list_text(&bytes).and_then(|text| {
                    vc_todo_open(
                        ed,
                        &text,
                        Todo {
                            repo,
                            base: None,
                            args: Vec::new(),
                            file,
                            origin: buffer,
                            read: Some(text.clone()),
                        },
                    )
                }),
                Ok(None) => Err(vc_error("No interactive rebase is in progress")),
                Err(e) if e.kind == edom_api::fs::FsErrorKind::TooLarge => {
                    Err(vc_error("git-rebase-todo is larger than 1 MiB"))
                }
                Err(e) => Err(WireError::new(edom_api::FILE_ERROR, e.message)),
            };
            if let Err(error) = opened {
                ed.set_message(edom_vc::redact(&error.message));
            }
        });
        return Ok(());
    }
    let text = read_running(ed, &file)?;
    vc_todo_open(
        ed,
        &text,
        Todo {
            repo,
            base: None,
            args: Vec::new(),
            file,
            origin: buffer,
            read: Some(text.clone()),
        },
    )
}

/// The running rebase's list here, as text (R81: not UTF-8 is refused).
fn read_running(ed: &Ed, file: &Path) -> Result<String, WireError> {
    match ed.files().read(file, git::FILE_LIMIT) {
        Ok(bytes) => list_text(&bytes),
        Err(e) if e.kind == edom_api::fs::FsErrorKind::TooLarge => {
            Err(vc_error("git-rebase-todo is larger than 1 MiB"))
        }
        Err(_) => Err(vc_error("No interactive rebase is in progress")),
    }
}

/// After the list of `todo` is written to its file (`file`, as the program that reads it
/// names it: on a host, its path there): start the rebase with it, or tell the running one.
fn todo_started(ed: &mut Ed, todo: &Todo, file: Option<PathBuf>) -> Result<(), WireError> {
    let Some(base) = &todo.base else {
        // The running rebase reads its file again when it goes on.
        ed.set_message("Rebase list written; r r goes on");
        ed.vc_refresh_repo(&todo.repo);
        return Ok(());
    };
    let file = file.ok_or_else(|| vc_error("The rebase list has no path"))?;
    let mut args = vec!["rebase".to_owned(), "--interactive".to_owned()];
    args.extend(todo.args.iter().cloned());
    args.push(base.clone());
    let editor = format!("cp -- {}", shell_quote(&file.to_string_lossy()));
    let step = crate::magit::with_env(
        git::step(ed, &todo.repo, args),
        "GIT_SEQUENCE_EDITOR",
        &editor,
    );
    ed.vc_act(&todo.repo, vec![step], "Rebased");
    Ok(())
}

pub(crate) fn install(ed: &mut Ed) {
    use crate::{GIT_REBASE_LAYER as R, GIT_REBASE_NORMAL_LAYER as N};
    for (key, action) in [
        ("p", "pick"),
        ("r", "reword"),
        ("e", "edit"),
        ("s", "squash"),
        ("f", "fixup"),
        ("d", "drop"),
    ] {
        ed.define_command(
            Command::new(
                format!("git-rebase-{action}"),
                Effect::Local,
                format!(
                    "Make the commit on this line {action} in the rebase, then go to the next."
                ),
                here!(),
            )
            .keys(&[(N, key)])
            .run(move |ed, inv| vc_todo_set(ed, inv.buffer, action)),
        );
    }
    ed.define_command(
        Command::new(
            "git-rebase-move-line-up",
            Effect::Local,
            "Move the commit on this line up: it is rebased earlier.",
            here!(),
        )
        .keys(&[(N, "M-k"), (R, "M-p")])
        .run(|ed, inv| vc_todo_move(ed, inv.buffer, -1)),
    );
    ed.define_command(
        Command::new(
            "git-rebase-move-line-down",
            Effect::Local,
            "Move the commit on this line down: it is rebased later.",
            here!(),
        )
        .keys(&[(N, "M-j"), (R, "M-n")])
        .run(|ed, inv| vc_todo_move(ed, inv.buffer, 1)),
    );
    ed.define_command(
        Command::new(
            "git-rebase-finish",
            Effect::External,
            "Start the rebase with the list as written (git rebase -i), or write the list of the \
             running rebase back.",
            here!(),
        )
        .keys(&[(R, "C-c C-c"), (N, "Z Z")])
        .run(|ed, inv| vc_todo_finish(ed, inv.buffer)),
    );
    ed.define_command(
        Command::new(
            "git-rebase-cancel",
            Effect::Local,
            "Leave the list without rebasing.",
            here!(),
        )
        .keys(&[(R, "C-c C-k"), (N, "Z Q")])
        .run(|ed, inv| {
            vc_todo_close(ed, inv.buffer)?;
            ed.set_message("Rebase cancelled");
            Ok(())
        }),
    );
}

/// Fail with `A rebase list is open`, showing it, when `repo` has a list open (R24).
pub(crate) fn vc_todo_check_none(ed: &mut Ed, repo: &Path) -> Result<(), WireError> {
    let open = magit_ref(ed)
        .todos
        .iter()
        .filter(|(_, todo)| todo.repo == repo)
        .map(|(id, _)| *id)
        .min();
    if let Some(id) = open {
        if ed.buffer(id).is_some() {
            ed.switch_to_buffer(id)?;
        }
        return Err(vc_error("A rebase list is open"));
    }
    Ok(())
}

pub(crate) fn vc_todo_open(ed: &mut Ed, text: &str, todo: Todo) -> Result<(), WireError> {
    // Two lists asked for at once: the second is refused when its commits arrive.
    vc_todo_check_none(ed, &todo.repo)?;
    // The basename cleaned as a view's is (vc R50).
    let base = todo.repo.file_name().map_or_else(
        || "/".to_owned(),
        |n| edom_vc::shown_base(&n.to_string_lossy()),
    );
    let name = format!("git-rebase-todo: {base}");
    let id = ed.create_text_node(ed.current_workspace(), &name, text)?;
    // What it holds runs as git's commands (`exec` lines among them): only the owner's
    // edits (magit.md D14).
    ed.set_buffer_owner_edits_only(id, true)?;
    // An edited list is unsaved work: killing it and quitting ask first (R37).
    ed.set_buffer_unsaved_work(id, true)?;
    ed.mark_saved(id);
    // Shown only if the owner is still where it was asked from (vc R44).
    let show = ed.current_buffer() == todo.origin;
    magit_mut(ed).todos.insert(id, todo);
    if show {
        ed.switch_to_buffer(id)?;
    } else {
        ed.set_message(format!("{name} is ready"));
    }
    if ed.evil_enabled() {
        ed.evil_set_state_of(id, EvilState::Normal);
    }
    Ok(())
}

pub(crate) fn vc_todo<'e>(ed: &'e Ed<'_>, buffer: BufferId) -> Result<&'e Todo, WireError> {
    magit_ref(ed)
        .todos
        .get(&buffer)
        .ok_or_else(|| WireError::new(edom_vc::NOT_VC, "Not a rebase list"))
}

/// Give the commit line point is on the action `action`, then go to the next line.
pub(crate) fn vc_todo_set(ed: &mut Ed, buffer: BufferId, action: &str) -> Result<(), WireError> {
    vc_todo(ed, buffer)?;
    let leaf = ed.buf(buffer)?;
    let line = leaf.line_of(leaf.point());
    let start = leaf.line_start(line);
    let text = leaf
        .substring(start, leaf.line_end(line))
        .unwrap_or_default();
    let word = text.split_whitespace().next().unwrap_or("");
    let known = ACTIONS.contains(&word)
        || ACTIONS
            .iter()
            .any(|a| a.starts_with(word) && word.len() == 1);
    if !known || word.is_empty() {
        return Err(vc_error("Not a commit line"));
    }
    let end = start + text.find(word).unwrap_or(0) + word.chars().count();
    let next = if line + 1 < leaf.len_lines() {
        leaf.line_start(line + 1) + action.chars().count() - word.chars().count()
    } else {
        start
    };
    ed.apply_ops(
        buffer,
        &[
            Op::Delete {
                start: start as u64,
                end: end as u64,
            },
            Op::Insert {
                pos: start as u64,
                text: action.to_owned(),
            },
            Op::SetPoint { pos: next as u64 },
        ],
        TxnSource::User,
        None,
    )?;
    Ok(())
}

/// Move the line point is on up (`by` < 0) or down one line; point stays on it.
pub(crate) fn vc_todo_move(ed: &mut Ed, buffer: BufferId, by: i64) -> Result<(), WireError> {
    vc_todo(ed, buffer)?;
    let leaf = ed.buf(buffer)?;
    let line = leaf.line_of(leaf.point());
    let other = if by < 0 {
        line.checked_sub(1)
    } else {
        Some(line + 1).filter(|l| *l < leaf.len_lines())
    };
    let Some(other) = other else {
        return Ok(());
    };
    let text_of = |l: usize| {
        leaf.substring(leaf.line_start(l), leaf.line_end(l))
            .unwrap_or_default()
    };
    if text_of(other).starts_with('#') || text_of(other).trim().is_empty() {
        return Ok(());
    }
    let (first, second) = (line.min(other), line.max(other));
    let (a, b) = (text_of(first), text_of(second));
    let start = leaf.line_start(first);
    let end = leaf.line_end(second);
    let swapped = format!("{b}\n{a}");
    let moved_to = if by < 0 {
        start
    } else {
        start + b.chars().count() + 1
    };
    ed.apply_ops(
        buffer,
        &[
            Op::Delete {
                start: start as u64,
                end: end as u64,
            },
            Op::Insert {
                pos: start as u64,
                text: swapped,
            },
            Op::SetPoint {
                pos: moved_to as u64,
            },
        ],
        TxnSource::User,
        None,
    )?;
    Ok(())
}

pub(crate) fn vc_todo_close(ed: &mut Ed, buffer: BufferId) -> Result<Todo, WireError> {
    let todo = vc_todo(ed, buffer)?.clone();
    if ed.buffer(todo.origin).is_some() {
        ed.switch_to_buffer(todo.origin)?;
    }
    ed.remove_buffer(buffer)?;
    magit_mut(ed).todos.remove(&buffer);
    Ok(todo)
}

/// `C-c C-c`: rebase with the list as written.
pub(crate) fn vc_todo_finish(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let text = ed.buf(buffer)?.text();
    let todo = vc_todo(ed, buffer)?.clone();
    // On a host the list is written there, atomically, through the files service, and
    // the buffer is closed and the rebase started only once it is (remote-files R202).
    if let Some(name) = edom_vc::remote_name_of(ed, &todo.file)? {
        if magit_ref(ed).writing.contains(&buffer) {
            return Err(vc_error("The rebase list is being written"));
        }
        magit_mut(ed).writing.insert(buffer);
        ed.set_message("Writing the rebase list...");
        let target = name.clone();
        // A running rebase's list is written back only over the list `r e` read (R52).
        if let Some(read) = todo.read.clone().filter(|_| todo.base.is_none()) {
            let file = name.clone();
            ed.remote_read_small(&file, git::FILE_LIMIT, true, move |ed, now| {
                let same = matches!(&now, Ok(Some(bytes)) if list_text(bytes).ok().as_deref() == Some(read.as_str()));
                if !same {
                    magit_mut(ed).writing.remove(&buffer);
                    ed.set_message(list_changed().message);
                    return;
                }
                magit_mut(ed).writing.remove(&buffer);
                let mut todo = todo.clone();
                todo.read = None;
                let _ = magit_write_remote_list(ed, buffer, name, target, text, todo);
            });
            return Ok(());
        }
        return magit_write_remote_list(ed, buffer, name, target, text, todo);
    }
    // A running rebase's list is written back only over the list `r e` read (R52).
    if let (None, Some(read)) = (&todo.base, &todo.read) {
        if read_running(ed, &todo.file).ok().as_deref() != Some(read.as_str()) {
            return Err(list_changed());
        }
    }
    edom_vc::write_in_repo(ed, &todo.file, text.as_bytes())?;
    vc_todo_close(ed, buffer)?;
    todo_started(ed, &todo, Some(todo.file.clone()))
}

/// Write the list `text` of `buffer` to `target` on its host; once written, close it
/// and start the rebase (remote-files R202).
fn magit_write_remote_list(
    ed: &mut Ed,
    buffer: BufferId,
    name: edom_api::RemoteName,
    target: edom_api::RemoteName,
    text: String,
    todo: Todo,
) -> Result<(), WireError> {
    {
        magit_mut(ed).writing.insert(buffer);
        ed.remote_write_file(&target, text.into_bytes(), move |ed, written| {
            magit_mut(ed).writing.remove(&buffer);
            if let Err(error) = written {
                // The list stays open, as the owner wrote it.
                ed.set_message(edom_vc::redact(&error.message));
                return;
            }
            // Killed meanwhile (asked first, R37): nothing is started.
            if vc_todo(ed, buffer).is_err() {
                return;
            }
            if let Err(error) = vc_todo_close(ed, buffer) {
                ed.set_message(error.message);
                return;
            }
            let local = name.absolute().map(|p| p.to_path_buf());
            if let Err(error) = todo_started(ed, &todo, local) {
                ed.set_message(error.message);
            }
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: packages/magit#R11, packages/magit#R12
    #[test]
    fn paths_are_quoted_for_sh() {
        assert_eq!(shell_quote("/a b/it's"), "'/a b/it'\\''s'");
    }
}
