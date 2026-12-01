//! The functions of magit that its users' code and other packages call, exported to the
//! registry by magit's names (edom decision 0184, docs/spec/packages/magit.md R54 to R57).
//! Each answers at once from what the package already has: the repository vc finds for the
//! current buffer, the `HEAD` file vc's mode line reads, and what the repository's status
//! buffer found when it was last read. None runs git: a function is answered on the
//! editor's thread, which never waits for a program (invariant 5).

use std::path::PathBuf;

use edom_api::{here, BufferId, Ed, Effect, Function, Value, WireError, BAD_INPUT};
use edom_vc::{git_head_branch, vc_error, Vc, VcStateAccess};

use crate::kind::{git_info, GitInfo, GitView};

/// Whether `value` is true as Lisp reads it: neither nil nor false.
fn truthy(value: Option<&Value>) -> bool {
    !matches!(value, None | Some(Value::Bool(false))) && !value.is_some_and(Value::is_nil)
}

/// Refuse an argument this package does not take, rather than ignore what the caller meant.
fn unsupported(name: &str, args: &[Value], taken: usize) -> Result<(), WireError> {
    match args.iter().skip(taken).position(|a| truthy(Some(a))) {
        Some(n) => Err(WireError::new(
            BAD_INPUT,
            format!("{name}: argument {} is not supported here", taken + n + 1),
        )),
        None => Ok(()),
    }
}

fn strs(names: &[String]) -> Value {
    Value::List(names.iter().cloned().map(Value::Str).collect())
}

fn or_nil(text: Option<&String>) -> Value {
    text.map_or_else(Value::nil, |t| Value::Str(t.clone()))
}

/// The git work tree the current buffer is in, as magit's commands find it.
fn toplevel(ed: &Ed, buffer: BufferId) -> Option<PathBuf> {
    ed.vc_root(buffer, ".git")
}

/// What the status buffer of the current buffer's repository found when last read: its own
/// when it is a git view, else that of a status buffer of the same work tree.
fn status_info(ed: &Ed, name: &str) -> Result<GitInfo, WireError> {
    let buffer = ed.current_buffer();
    let repo = toplevel(ed, buffer)
        .ok_or_else(|| vc_error(format!("{name}: not inside a git repository")))?;
    ed.vc_ref()
        .views
        .values()
        .find(|v| v.repo == repo && v.kind.get::<GitView>() == Some(&GitView::Status))
        .map(|v| git_info(&v.info).clone())
        .ok_or_else(|| {
            vc_error(format!(
                "{name}: the status of {} has not been read (magit-status reads it)",
                ed.abbreviate_path(&repo)
            ))
        })
}

/// A function of no arguments of edom's that gives a list the status found.
fn listing(
    ed: &mut Ed,
    name: &'static str,
    doc: &'static str,
    pick: fn(&GitInfo) -> &Vec<String>,
) -> Result<(), WireError> {
    ed.define_function(Function::new(name, doc, here!()).effect(Effect::Pure).run(
        move |ed, args| {
            unsupported(name, args, 0)?;
            Ok(strs(pick(&status_info(ed, name)?)))
        },
    ))
}

/// `BRANCH`, the first argument, names the branch checked out (or is nil): what the status
/// knows of upstreams and push targets is that branch's only.
fn current_only(name: &str, args: &[Value], info: &GitInfo) -> Result<(), WireError> {
    match args.first() {
        Some(Value::Str(branch)) if info.branch.as_ref() != Some(branch) => Err(WireError::new(
            BAD_INPUT,
            format!("{name}: only the branch checked out is known here, not {branch}"),
        )),
        _ => unsupported(name, args, 1),
    }
}

pub(crate) fn define(ed: &mut Ed) -> Result<(), WireError> {
    ed.define_function(
        Function::new(
            "magit-toplevel",
            "The top of the git work tree the current buffer is in, a directory name ending \
             in a slash, or nil outside one. magit's DIRECTORY is not taken.",
            here!(),
        )
        .effect(Effect::Pure)
        .run(|ed, args| {
            unsupported("magit-toplevel", args, 0)?;
            let buffer = ed.current_buffer();
            Ok(match toplevel(ed, buffer) {
                Some(root) => {
                    let mut text = root.to_string_lossy().into_owned();
                    if !text.ends_with('/') {
                        text.push('/');
                    }
                    Value::Str(text)
                }
                None => Value::nil(),
            })
        }),
    )?;
    ed.define_function(
        Function::new(
            "magit-get-current-branch",
            "The branch checked out in the current buffer's work tree, or nil when its head \
             is detached or it is in none. Read from the work tree's HEAD in a trusted \
             directory here; on a host, what its status buffer last found.",
            here!(),
        )
        .effect(Effect::Pure)
        .run(|ed, args| {
            unsupported("magit-get-current-branch", args, 0)?;
            let buffer = ed.current_buffer();
            let Some(root) = toplevel(ed, buffer) else {
                return Ok(Value::nil());
            };
            if let Some(branch) = git_head_branch(ed, &root) {
                return Ok(branch.map_or_else(Value::nil, Value::Str));
            }
            Ok(status_info(ed, "magit-get-current-branch")
                .map(|info| or_nil(info.branch.as_ref()))
                .unwrap_or_else(|_| Value::nil()))
        }),
    )?;
    ed.define_function(
        Function::new(
            "magit-get-upstream-branch",
            "The upstream of the branch checked out (\"origin/main\"), or nil when it has \
             none, as the repository's status buffer last found it. BRANCH, if given, must \
             be the branch checked out.",
            here!(),
        )
        .effect(Effect::Pure)
        .run(|ed, args| {
            let info = status_info(ed, "magit-get-upstream-branch")?;
            current_only("magit-get-upstream-branch", args, &info)?;
            Ok(or_nil(info.upstream.as_ref()))
        }),
    )?;
    ed.define_function(
        Function::new(
            "magit-get-push-branch",
            "Where the branch checked out is pushed (\"origin/main\"), or nil when git names \
             no target, as the repository's status buffer last found it. BRANCH, if given, \
             must be the branch checked out.",
            here!(),
        )
        .effect(Effect::Pure)
        .run(|ed, args| {
            let info = status_info(ed, "magit-get-push-branch")?;
            current_only("magit-get-push-branch", args, &info)?;
            Ok(or_nil(info.push.as_ref()))
        }),
    )?;
    listing(
        ed,
        "magit-list-local-branch-names",
        "The repository's local branches, as its status buffer last found them.",
        |info| &info.branches,
    )?;
    listing(
        ed,
        "magit-list-remote-branch-names",
        "The repository's remote-tracking branches (\"origin/main\"), as its status buffer \
         last found them. magit's REMOTE and RELATIVE are not taken.",
        |info| &info.remote_branches,
    )?;
    listing(
        ed,
        "magit-list-remotes",
        "The repository's remotes, as its status buffer last found them.",
        |info| &info.remotes,
    )?;
    listing(
        ed,
        "magit-list-tags",
        "The repository's tags, as its status buffer last found them.",
        |info| &info.tags,
    )?;
    Ok(())
}
