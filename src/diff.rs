//! magit's diffs (decision 0171, VC-0023): the diff menu (`magit-diff`) and its arguments,
//! remembered per repository for the session; the refresh menu (`magit-diff-refresh`) that
//! changes a shown diff's; the diff commands (dwim, a range, two paths, the working tree
//! against a commit, the index, the working tree against the index, a commit, a stash, the
//! visited file's); what a git diff buffer reads and shows; and the commands of a diff
//! buffer that are magit's names for the `vc` package's shared diff view (context,
//! refinement, the diffstat, visiting in the other window or the working tree).
//!
//! What the owner types (a range, a revision, a path) never reaches git as an option: a
//! range's sides and a revision are refused when they start with `-`, paths go after `--`,
//! and of the menu's arguments only those listed here, with values they allow, are passed.

use std::path::{Path, PathBuf};

use edom_protocol::{BufferId, Effect, WireError};

use crate::kind::{GitDiffWhat, GitInfo, GitView};
use edom_api::here;
use edom_api::transient::{Arg, Group, Menu};
use edom_api::Command;
use edom_api::Ed;
use edom_api::{AfterPrompt, Candidate, PathCompletion, Prompt, BAD_INPUT};
use edom_vc::diff::{self as vcdiff, file_sections};
use edom_vc::diffview::{self, count, leave_visual, VisitHow};
use edom_vc::section::{Area, Line, Section, Thing};
use edom_vc::{vc_error, Output, Side, Step, ViewKind, STAT_ARG};
use edom_vc::{ContextChange, Vc, VcDiff, VcStateAccess};

use crate::git;
use crate::{magit_mut, magit_ref};

/// The diff menu, and the command that opens it.
pub(crate) const DIFF_MENU: &str = "magit-diff";
/// The menu that changes the arguments of the diff shown.
pub(crate) const REFRESH_MENU: &str = "magit-diff-refresh";

/// The arguments a repository's diffs start with until the owner uses others: magit's
/// (`--stat`; `--no-ext-diff` is always on, R21).
pub(crate) const DEFAULT_ARGS: &[&str] = &[STAT_ARG];

/// The longest range or revision read (characters, R44).
pub(crate) const RANGE_LIMIT: usize = 1024;

/// The setting that says how much of a diff is refined (magit's `magit-diff-refine-hunk`).
pub(crate) const REFINE_SETTING: &str = "edom-magit-diff-refine-hunk";

/// The diff algorithms `--diff-algorithm=` takes.
const ALGORITHMS: &[&str] = &["default", "minimal", "patience", "histogram", "myers"];
/// The values `--ignore-submodules=` takes.
const SUBMODULES: &[&str] = &["untracked", "dirty", "all"];
/// The switches of the menus that are passed to git as they are.
const SWITCHES: &[&str] = &[
    "--ignore-space-change",
    "--ignore-all-space",
    "--function-context",
    "-M",
    "-C",
];
/// The flag of the files a diff is limited to: `-- PATH,PATH` as the menu keeps it.
const PATHS_FLAG: &str = "-- ";

/// The menus' arguments, as magit's diff transient has them.
fn diff_args_menu() -> Vec<Arg> {
    vec![
        Arg::option("--", "Only these files (a,b)", PATHS_FLAG, &[]),
        Arg::switch(
            "-b",
            "Treat runs of spaces as equal",
            "--ignore-space-change",
        ),
        Arg::switch("-w", "Disregard all whitespace", "--ignore-all-space"),
        Arg::option("-U", "Lines of context", "-U", &["0", "1", "3", "5", "10"]),
        Arg::switch("-W", "Whole functions as context", "--function-context"),
        Arg::option("-A", "Algorithm", "--diff-algorithm=", ALGORITHMS),
        Arg::switch("-M", "Find renamed files", "-M"),
        Arg::switch("-C", "Find copied files", "-C"),
        Arg::option(
            "-i",
            "Leave out submodules",
            "--ignore-submodules=",
            SUBMODULES,
        ),
        Arg::switch("-s", "With counts per file", STAT_ARG),
    ]
}

/// The options git is given for the menus' arguments `args`, and the files the diff is
/// limited to (R41): an argument not listed, or with a value not allowed (`-Ux`, a context
/// past 10,000 lines, an algorithm git has not), is left out; `--stat` is `vc`'s.
pub(crate) fn git_options(args: &[String]) -> (Vec<String>, Vec<String>) {
    let mut options = Vec::new();
    let mut paths = Vec::new();
    for arg in args {
        if let Some(list) = arg.strip_prefix(PATHS_FLAG) {
            paths.extend(
                list.split(',')
                    .map(str::trim)
                    .filter(|p| !p.is_empty() && !p.contains('\0'))
                    .map(str::to_owned),
            );
        } else if let Some(n) = arg.strip_prefix("-U") {
            if n.parse::<u32>().is_ok_and(|n| n <= diffview::CONTEXT_MAX) {
                options.push(arg.clone());
            }
        } else if let Some(value) = arg.strip_prefix("--diff-algorithm=") {
            if ALGORITHMS.contains(&value) {
                options.push(arg.clone());
            }
        } else if let Some(value) = arg.strip_prefix("--ignore-submodules=") {
            if SUBMODULES.contains(&value) {
                options.push(arg.clone());
            }
        } else if SWITCHES.contains(&arg.as_str()) {
            options.push(arg.clone());
        }
    }
    (options, paths)
}

/// What `git apply` is given besides its patch in a view read with `args`: a patch of a
/// diff that ignored white space applies ignoring it; one with no context needs
/// `--unidiff-zero` (as magit does).
pub(crate) fn apply_flags(args: &[String]) -> Vec<String> {
    let mut flags = Vec::new();
    if args
        .iter()
        .any(|a| a == "--ignore-all-space" || a == "--ignore-space-change")
    {
        flags.push("--ignore-whitespace".to_owned());
    }
    if diffview::context_of(args, "-U") == Some(0) {
        flags.push("--unidiff-zero".to_owned());
    }
    flags
}

/// `text`, a range or revision typed by the owner, as what it compares (R42): `A..B` and
/// `A...B` (either side may be empty: `HEAD`), or one revision: the working tree against
/// it, as magit-diff-range takes it.
pub(crate) fn parse_range(text: &str) -> Result<GitDiffWhat, WireError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(WireError::new(BAD_INPUT, "Nothing given"));
    }
    if text.chars().count() > RANGE_LIMIT {
        return Err(vc_error(format!(
            "A range is at most {RANGE_LIMIT} characters"
        )));
    }
    let not_a_range = || vc_error(format!("Not a range: {text}"));
    if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(not_a_range());
    }
    let (from, to, symmetric) = match text.split_once("...") {
        Some((from, to)) => (from, to, true),
        None => match text.split_once("..") {
            Some((from, to)) => (from, to, false),
            None => {
                if text.starts_with('-') {
                    return Err(vc_error(format!("Not a name: {text}")));
                }
                return Ok(GitDiffWhat::WorkTree {
                    rev: text.to_owned(),
                });
            }
        },
    };
    if to.contains("..") || (from.is_empty() && to.is_empty()) {
        return Err(not_a_range());
    }
    if let Some(side) = [from, to].into_iter().find(|s| s.starts_with('-')) {
        return Err(vc_error(format!("Not a name: {side}")));
    }
    Ok(GitDiffWhat::Range {
        from: from.to_owned(),
        to: to.to_owned(),
        symmetric,
    })
}

/// A revision as a range's side shows it: `HEAD` for an empty one.
fn side(rev: &str) -> &str {
    if rev.is_empty() {
        "HEAD"
    } else {
        rev
    }
}

/// What the buffer of `what` says first: what is compared (magit's header line).
pub(crate) fn title(what: &GitDiffWhat, paths: &[String]) -> String {
    let mut title = match what {
        GitDiffWhat::Unstaged => "Unstaged changes".to_owned(),
        GitDiffWhat::Staged { rev: None } => "Staged changes".to_owned(),
        GitDiffWhat::Staged { rev: Some(rev) } => format!("Changes from {rev} to the index"),
        GitDiffWhat::WorkTree { rev } => format!("Changes from {rev} to the working tree"),
        GitDiffWhat::Range {
            from,
            to,
            symmetric: false,
        } => format!("Changes from {} to {}", side(from), side(to)),
        GitDiffWhat::Range {
            from,
            to,
            symmetric: true,
        } => format!(
            "Changes on {} since it forked from {}",
            side(to),
            side(from)
        ),
        GitDiffWhat::Paths { a, b } => {
            format!("Changes from {} to {}", a.display(), b.display())
        }
    };
    if !paths.is_empty() {
        title.push_str(" in ");
        title.push_str(&paths.join(", "));
    }
    edom_api::unicode::shown_name(&title, 400)
}

/// The steps a diff buffer of `what` is read with, with the view's arguments `args`.
pub(crate) fn steps(ed: &Ed, what: &GitDiffWhat, repo: &Path, args: &[String]) -> Vec<Step> {
    let (options, paths) = git_options(args);
    let mut all: Vec<String> = vec!["diff".to_owned()];
    all.extend(git::DIFF_OPTIONS.map(str::to_owned));
    all.extend(options);
    let mut last: Vec<String> = Vec::new();
    match what {
        GitDiffWhat::Unstaged => {}
        GitDiffWhat::Staged { rev } => {
            all.push("--cached".to_owned());
            all.extend(rev.clone());
        }
        GitDiffWhat::WorkTree { rev } => all.push(rev.clone()),
        GitDiffWhat::Range {
            from,
            to,
            symmetric,
        } => all.push(format!(
            "{from}{}{to}",
            if *symmetric { "..." } else { ".." }
        )),
        GitDiffWhat::Paths { a, b } => {
            all.push("--no-index".to_owned());
            last = vec![
                a.to_string_lossy().into_owned(),
                b.to_string_lossy().into_owned(),
            ];
        }
    }
    // What follows is never an option (R43).
    all.push("--".to_owned());
    if last.is_empty() {
        all.extend(paths);
    } else {
        all.extend(last);
    }
    let mut step = git::step(ed, repo, all);
    // `git diff --no-index` says 1 when the files differ.
    step.may_fail = matches!(what, GitDiffWhat::Paths { .. });
    let mut steps = vec![step];
    if let GitDiffWhat::Range {
        from,
        to,
        symmetric: true,
    } = what
    {
        // The old side of `A...B` is their merge base: for visiting its lines (vc R66).
        steps.push(git::may_fail(git::step(
            ed,
            repo,
            ["merge-base", "--", side(from), side(to)],
        )));
    }
    steps
}

/// The old and the new side of what `what` compares, for `RET` (vc R66).
pub(crate) fn sides(what: &GitDiffWhat, base: Option<&str>) -> (Side, Side) {
    match what {
        GitDiffWhat::Unstaged => (Side::Index, Side::WorkTree),
        GitDiffWhat::Staged { rev } => (
            Side::Rev(rev.clone().unwrap_or_else(|| "HEAD".to_owned())),
            Side::Index,
        ),
        GitDiffWhat::WorkTree { rev } => (Side::Rev(rev.clone()), Side::WorkTree),
        GitDiffWhat::Range {
            from,
            to,
            symmetric,
        } => {
            let old = match (symmetric, base) {
                (true, Some(base)) => base.to_owned(),
                _ => side(from).to_owned(),
            };
            (Side::Rev(old), Side::Rev(side(to).to_owned()))
        }
        GitDiffWhat::Paths { a, b } => (Side::Path(a.clone()), Side::Path(b.clone())),
    }
}

/// The sections of a diff buffer of `what`, read with `args`, from its steps' outputs.
pub(crate) fn build(
    what: &GitDiffWhat,
    args: &[String],
    outputs: &[Output],
) -> Result<(Vec<Section>, GitInfo), String> {
    let Some(read) = outputs.first() else {
        return Err("git printed nothing".to_owned());
    };
    if matches!(what, GitDiffWhat::Paths { .. }) && !matches!(read.code, Some(0 | 1)) {
        let said = read.stderr.trim();
        return Err(if said.is_empty() {
            "git diff --no-index failed".to_owned()
        } else {
            said.chars().take(400).collect()
        });
    }
    let area = match what {
        GitDiffWhat::Unstaged => Area::Unstaged,
        GitDiffWhat::Staged { rev: None } => Area::Staged,
        _ => Area::Revision,
    };
    let (_, paths) = git_options(args);
    let files = vcdiff::parse(&git::without_combined(&read.stdout));
    let mut sections = vec![vcdiff::title_section(&title(what, &paths))];
    if files.is_empty() {
        sections.push(Section::new(
            "none",
            Thing::None,
            Line::of("(no changes)", Some(edom_vc::section::face::DIM)),
        ));
    } else {
        if args.iter().any(|a| a == STAT_ARG) {
            sections.push(vcdiff::stat_section(&files, area));
        }
        sections.extend(file_sections(
            &files,
            area,
            "diff",
            vcdiff::fold_large(&files),
        ));
    }
    let base = outputs
        .get(1)
        .filter(|o| o.ok())
        .map(|o| o.stdout.trim().to_owned())
        .filter(|b| !b.is_empty() && !b.starts_with('-'));
    let info = GitInfo {
        diff_sides: Some(sides(what, base.as_deref())),
        ..GitInfo::default()
    };
    Ok((sections, info))
}

/// The diffstat for a revision's view read with `args`, and its sides.
pub(crate) fn revision_extras(
    hash: &str,
    args: &[String],
    diff_text: &str,
) -> (Option<Section>, (Side, Side)) {
    let stat = args.iter().any(|a| a == STAT_ARG).then(|| {
        let files = vcdiff::parse(diff_text);
        vcdiff::stat_section(&files, Area::Revision)
    });
    (
        stat,
        (Side::Rev(format!("{hash}^")), Side::Rev(hash.to_owned())),
    )
}

/// git's program that reads `path` as `rev` has it (or the index, for `None`): `git
/// cat-file blob REV:PATH`, the plumbing that runs no filter (vc R67).
pub(crate) fn blob_step(
    ed: &Ed,
    repo: &Path,
    rev: Option<&str>,
    path: &str,
) -> Result<Step, WireError> {
    let spec = match rev {
        Some(rev) if rev.starts_with('-') => {
            return Err(vc_error(format!("Not a name: {rev}")));
        }
        Some(rev) => format!("{rev}:{path}"),
        None => format!(":{path}"),
    };
    Ok(git::step(
        ed,
        repo,
        ["cat-file".to_owned(), "blob".to_owned(), spec],
    ))
}

// ----- the arguments, remembered per repository ---------------------------------------------------

/// The diff arguments the owner last used in `repo` this session, or magit's defaults.
pub(crate) fn remembered(ed: &Ed, repo: &Path) -> Vec<String> {
    magit_ref(ed).diff.args(repo, DEFAULT_ARGS)
}

/// The arguments a diff command uses: those of the diff menu when one of its keys ran it
/// (and then remembered for `repo`, as transient remembers a menu's values), else the
/// remembered ones (R40).
pub(crate) fn args_for(ed: &mut Ed, repo: &Path) -> Vec<String> {
    let from_menu = ed.transient_suffix_args(DIFF_MENU);
    magit_mut(ed).diff.chosen(repo, from_menu, DEFAULT_ARGS)
}

/// What a new view of `kind` is read with: a diff's or a revision's, the remembered
/// arguments.
pub(crate) fn default_args(ed: &Ed, kind: &ViewKind, repo: &Path) -> Option<Vec<String>> {
    match kind.get::<GitView>() {
        Some(GitView::Diff { .. } | GitView::Revision { .. }) => Some(remembered(ed, repo)),
        _ => None,
    }
}

/// The repository of `buffer`: its view's, else the one its directory is in.
pub(crate) fn repo_for(ed: &Ed, buffer: BufferId) -> Result<PathBuf, WireError> {
    if let Some(repo) = ed.vc_repository(buffer) {
        return Ok(repo.to_owned());
    }
    ed.vc_root(buffer, ".git").ok_or_else(|| {
        vc_error(format!(
            "Not inside a git repository: {}",
            ed.shown_file_name(&ed.default_directory(buffer))
        ))
    })
}

// ----- the region of a log ------------------------------------------------------------------------

/// The commits of the lines the region covers in `buffer`, in the buffer's order (the
/// newest first in a log).
fn region_commits(ed: &Ed, buffer: BufferId) -> Vec<String> {
    diffview::region_things(ed, buffer)
        .into_iter()
        .filter_map(|t| match t {
            Thing::Commit { hash } => Some(hash),
            _ => None,
        })
        .collect()
}

/// The range the region of `buffer` selects, `OLDEST..NEWEST`, when it covers two commits
/// or more: from the menu's opening (which leaves visual state) or the region now.
fn region_range(ed: &mut Ed, buffer: BufferId) -> Option<GitDiffWhat> {
    let commits = match magit_mut(ed).diff.take_region(buffer) {
        Some(commits) => commits,
        None => region_commits(ed, buffer),
    };
    match commits.as_slice() {
        [newest, .., oldest] => Some(GitDiffWhat::Range {
            from: oldest.clone(),
            to: newest.clone(),
            symmetric: false,
        }),
        _ => None,
    }
}

// ----- the commands ---------------------------------------------------------------------------------

/// Open `what`'s diff of `repo` with `args`.
fn show(ed: &mut Ed, repo: &Path, what: GitDiffWhat, args: Vec<String>) -> Result<(), WireError> {
    ed.vc_open_with(GitView::Diff { what }, repo, Some(args))
        .map(|_| ())
}

/// `d`: the diff menu, with the arguments of the diff shown (in a diff or revision buffer)
/// or those remembered for the repository; the commits the region covers are kept for `r`
/// and `d`.
fn open_menu(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let repo = repo_for(ed, buffer)?;
    let values = match ed.vc_ref().views.get(&buffer) {
        Some(view)
            if matches!(
                view.kind.get::<GitView>(),
                Some(GitView::Diff { .. } | GitView::Revision { .. })
            ) =>
        {
            view.args.clone()
        }
        _ => remembered(ed, &repo),
    };
    let commits = region_commits(ed, buffer);
    magit_mut(ed).diff.keep_region(buffer, commits);
    leave_visual(ed);
    ed.transient_open(DIFF_MENU, buffer, Some(values))
}

/// `D`: the refresh menu over the diff shown, with its arguments.
fn open_refresh_menu(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let view = ed.vc_view(buffer)?;
    if !diffview::reads_diffs(&view.kind) || view.kind.get::<GitView>().is_none() {
        return Err(vc_error("Not a buffer of diffs"));
    }
    let values = view.args.clone();
    ed.transient_open(REFRESH_MENU, buffer, Some(values))
}

/// magit-diff-dwim: what is at point (R45).
fn dwim(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let repo = repo_for(ed, buffer)?;
    let args = args_for(ed, &repo);
    let region = region_range(ed, buffer);
    leave_visual(ed);
    if let Some(range) = region {
        return show(ed, &repo, range, args);
    }
    let things = ed.vc_things_at_point(buffer).unwrap_or_default();
    for thing in &things {
        let what = match thing {
            Thing::Group(Area::Staged)
            | Thing::File {
                area: Area::Staged, ..
            }
            | Thing::Hunk {
                area: Area::Staged, ..
            } => GitDiffWhat::Staged { rev: None },
            Thing::Group(Area::Unstaged | Area::Untracked)
            | Thing::File {
                area: Area::Unstaged | Area::Untracked,
                ..
            }
            | Thing::Hunk {
                area: Area::Unstaged,
                ..
            } => GitDiffWhat::Unstaged,
            Thing::Stash { name } => {
                return ed
                    .vc_open_with(GitView::Revision { hash: name.clone() }, &repo, Some(args))
                    .map(|_| ());
            }
            Thing::Commit { hash } | Thing::Blame { hash, .. } => GitDiffWhat::Range {
                from: format!("{hash}^"),
                to: hash.clone(),
                symmetric: false,
            },
            _ => continue,
        };
        return show(ed, &repo, what, args);
    }
    // A diff buffer shows its diff again with the menu's arguments.
    if let Some(GitView::Diff { what }) = ed.vc_kind_of::<GitView>(buffer).cloned() {
        return show(ed, &repo, what, args);
    }
    read_range(ed, buffer, repo, args)
}

/// magit-diff-range: the region's range, else one read (R42).
fn range(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let repo = repo_for(ed, buffer)?;
    let args = args_for(ed, &repo);
    let region = region_range(ed, buffer);
    leave_visual(ed);
    if let Some(range) = region {
        return show(ed, &repo, range, args);
    }
    read_range(ed, buffer, repo, args)
}

/// Read a range, completing branches, tags and the recent commits, which a job reads
/// first; asked only while the owner is still in `buffer`.
fn read_range(
    ed: &mut Ed,
    buffer: BufferId,
    repo: PathBuf,
    args: Vec<String>,
) -> Result<(), WireError> {
    let initial = crate::magit::commit_at_point(ed, buffer);
    let steps = vec![
        git::may_fail(git::step(
            ed,
            &repo,
            [
                "for-each-ref",
                "--format=%(refname:short)",
                "refs/heads",
                "refs/remotes",
                "refs/tags",
            ],
        )),
        git::may_fail(git::step(
            ed,
            &repo,
            ["log", "-n", "64", "--format=%h%x1f%s", "--"],
        )),
    ];
    ed.vc_job(&repo.clone(), steps, None, move |ed, result| {
        if ed.current_buffer() != buffer || ed.minibuffer().is_some() {
            ed.set_message("Range diff: you have moved on (d r asks again)");
            return;
        }
        let outputs = result.unwrap_or_default();
        let text = |i: usize| -> String {
            outputs
                .get(i)
                .filter(|o| o.ok())
                .map(|o| o.stdout.clone())
                .unwrap_or_default()
        };
        let mut candidates: Vec<Candidate> = text(0)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('-'))
            .map(Candidate::new)
            .collect();
        candidates.extend(text(1).lines().filter_map(|line| {
            let (hash, subject) = line.split_once('\x1f')?;
            (!hash.is_empty()).then(|| Candidate::annotated(hash, subject))
        }));
        let repo = repo.clone();
        let args = args.clone();
        let mut prompt = Prompt::call("Range to compare: ", move |ed, answer| {
            let what = parse_range(answer)?;
            show(ed, &repo, what, args.clone())?;
            Ok(AfterPrompt::Done)
        })
        .candidates(candidates)
        .keep_order();
        if let Some(initial) = initial.clone() {
            prompt = prompt.initial_input(initial);
        }
        if let Err(error) = ed.prompt(prompt) {
            ed.set_message(error.message);
        }
    });
    Ok(())
}

/// A revision read after a prefix argument, else `HEAD`.
fn with_rev(
    ed: &mut Ed,
    buffer: BufferId,
    prefix: Option<i64>,
    question: &str,
    then: impl Fn(&mut Ed, String) -> Result<(), WireError> + Send + Sync + 'static,
) -> Result<(), WireError> {
    if prefix.is_none() {
        return then(ed, "HEAD".to_owned());
    }
    let info = crate::magit::info_of(ed, buffer);
    let candidates = crate::magit::refs(&info);
    let initial = crate::magit::commit_at_point(ed, buffer);
    crate::magit::ask(ed, question, candidates, false, initial, then)
}

/// magit-diff-paths: two files read.
fn paths(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let repo = repo_for(ed, buffer)?;
    let args = args_for(ed, &repo);
    let start = format!("{}/", repo.display());
    let repo_dir = repo.clone();
    let first = Prompt::call("First file: ", move |ed, a| {
        let a = file_answer(&repo, a)?;
        let start = format!("{}/", repo.display());
        let repo = repo.clone();
        let args = args.clone();
        let dir = repo.clone();
        let second = Prompt::call("Second file: ", move |ed, b| {
            let b = file_answer(&repo, b)?;
            show(
                ed,
                &repo,
                GitDiffWhat::Paths { a: a.clone(), b },
                args.clone(),
            )?;
            Ok(AfterPrompt::Done)
        })
        .keep_order()
        .completion(PathCompletion { dir })
        .initial_input(start);
        ed.prompt(second)?;
        Ok(AfterPrompt::Done)
    })
    // File names, as read-file-name reads them: they complete and are annotated.
    .keep_order()
    .completion(PathCompletion { dir: repo_dir })
    .initial_input(start);
    ed.prompt(first)
}

/// A file answered: relative to the repository unless absolute; never empty.
fn file_answer(repo: &Path, answer: &str) -> Result<PathBuf, WireError> {
    let answer = answer.trim();
    if answer.is_empty() || answer.ends_with('/') {
        return Err(WireError::new(BAD_INPUT, "No file given"));
    }
    let path = PathBuf::from(answer);
    Ok(if path.is_absolute() {
        path
    } else {
        repo.join(path)
    })
}

/// magit-diff-buffer-file: the visited file's changes from `HEAD` to the working tree.
fn buffer_file(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let file = ed
        .buffer_file(buffer)
        .map(Path::to_owned)
        .ok_or_else(|| vc_error("The buffer visits no file"))?;
    let repo = repo_for(ed, buffer)?;
    let relative = file
        .strip_prefix(&repo)
        .map_err(|_| vc_error("The file is not in the repository"))?
        .to_string_lossy()
        .into_owned();
    let mut args: Vec<String> = args_for(ed, &repo)
        .into_iter()
        .filter(|a| !a.starts_with(PATHS_FLAG))
        .collect();
    args.push(format!("{PATHS_FLAG}{relative}"));
    show(
        ed,
        &repo,
        GitDiffWhat::WorkTree {
            rev: "HEAD".to_owned(),
        },
        args,
    )
}

/// The whole patch of the file at point (its header and every hunk) and where it is
/// listed, for applying or reversing a file of a diff.
pub(crate) fn file_patch(ed: &Ed, buffer: BufferId) -> Option<(String, Area, String)> {
    let view = ed.vc_ref().views.get(&buffer)?;
    let mut node = ed.vc_node_at_point(buffer).ok()??;
    let key = loop {
        let found = view.rendered.nodes.get(node)?;
        if matches!(found.thing, Thing::File { .. }) {
            break found.key.clone();
        }
        node = found.parent?;
    };
    fn find<'a>(sections: &'a [Section], key: &str) -> Option<&'a Section> {
        sections.iter().find_map(|s| {
            (s.key == key)
                .then_some(s)
                .or_else(|| find(&s.children, key))
        })
    }
    let section = find(&view.sections, &key)?;
    let Thing::File {
        path, area, header, ..
    } = &section.thing
    else {
        return None;
    };
    // A diffstat's line stands for the file's diff below it.
    let section = match key.strip_prefix("stat/") {
        Some(rest) => find(&view.sections, &format!("diff/{rest}"))?,
        None => section,
    };
    let mut patch = header.clone();
    let mut hunks = 0;
    for child in &section.children {
        if let Thing::Hunk { patch: hunk, .. } = &child.thing {
            patch.push_str(hunk.strip_prefix(header.as_str()).unwrap_or(hunk));
            hunks += 1;
        }
    }
    (hunks > 0).then(|| (path.clone(), *area, patch))
}

/// magit-reverse (`-`, `v`): reverse the hunk or file at point in the working tree after a
/// yes; on a commit, revert its changes without committing (R46).
fn reverse(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let things = ed.vc_things_at_point(buffer)?;
    let args = ed.vc_view(buffer)?.args.clone();
    let mut words: Vec<String> = ["apply", "--whitespace=nowarn", "--reverse"]
        .map(str::to_owned)
        .to_vec();
    words.extend(apply_flags(&args));
    match things.first() {
        Some(Thing::Hunk {
            area: Area::Unstaged,
            ..
        })
        | Some(Thing::File {
            area: Area::Unstaged,
            ..
        }) => Err(vc_error(
            "Unstaged changes cannot be reversed (x discards them)",
        )),
        Some(Thing::Hunk { patch, path, .. }) => git::apply_asking(
            ed,
            buffer,
            &format!("Reverse hunk of {path}?"),
            patch.clone(),
            words,
            "Reversed",
        ),
        Some(Thing::File { .. }) => {
            let (path, _, patch) =
                file_patch(ed, buffer).ok_or_else(|| vc_error("Nothing to reverse here"))?;
            git::apply_asking(
                ed,
                buffer,
                &format!("Reverse changes to {path}?"),
                patch,
                words,
                "Reversed",
            )
        }
        _ if crate::magit::commit_at_point(ed, buffer).is_some() => {
            crate::magit::revert_no_commit(ed, buffer)
        }
        _ => Err(vc_error("Nothing to reverse here")),
    }
}

/// Every command of magit's diff buffers here, with magit's names.
pub(crate) fn install(ed: &mut Ed) {
    use crate::{MAGIT_EMACS_LAYER as E, MAGIT_NORMAL_LAYER as N, MAGIT_VISUAL_LAYER as V};
    use Effect::{External, Local};

    ed.register_transient(
        Menu::new(DIFF_MENU)
            .args(diff_args_menu())
            .group(Group::new(
                "Compare",
                &[
                    ("d", "what point is on", "magit-diff-dwim"),
                    ("r", "a range of commits", "magit-diff-range"),
                    ("p", "two files", "magit-diff-paths"),
                ],
            ))
            .group(Group::new(
                "Uncommitted changes",
                &[
                    ("u", "not yet staged", "magit-diff-unstaged"),
                    ("s", "staged", "magit-diff-staged"),
                    ("w", "the files against a commit", "magit-diff-working-tree"),
                ],
            ))
            .group(Group::new(
                "Just one",
                &[
                    ("c", "a commit", "magit-show-commit"),
                    ("t", "a stash", "magit-stash-show"),
                ],
            )),
    );
    ed.register_transient(
        Menu::new(REFRESH_MENU)
            .args(diff_args_menu())
            .group(Group::new(
                "This diff",
                &[
                    ("g", "redo with these arguments", "magit-diff-do-refresh"),
                    (
                        "s",
                        "make them the repository's defaults",
                        "magit-diff-set-default-arguments",
                    ),
                ],
            ))
            .group(Group::new(
                "Detail",
                &[
                    (
                        "t",
                        "word-level highlighting on or off",
                        "magit-diff-toggle-refine-hunk",
                    ),
                    ("+", "more context", "magit-diff-more-context"),
                    // `-` starts the arguments' keys here: less context is evil's `=`.
                    ("=", "less context", "magit-diff-less-context"),
                    ("0", "the usual context", "magit-diff-default-context"),
                ],
            )),
    );

    macro_rules! cmd {
        ($name:expr, $effect:expr, $doc:expr, $keys:expr, $run:expr) => {
            ed.define_command(
                Command::new($name, $effect, $doc, here!())
                    .keys($keys)
                    .run($run),
            )
        };
    }

    cmd!(
        DIFF_MENU,
        Local,
        "The diff menu (magit-diff): its arguments (-- files, -b, -w, -U context, -W, -A \
         algorithm, -M, -C, -i, -s stat), remembered for the repository, and d dwim, r a \
         range, p two files, u unstaged, s staged, w the working tree against a commit, c a \
         commit, t a stash. The commits the region covers in a log are the range of r and d.",
        &[(N, "d"), (E, "d"), (V, "d")],
        |ed, inv| open_menu(ed, inv.buffer)
    );
    cmd!(
        REFRESH_MENU,
        Local,
        "The menu of the diff shown (magit-diff-refresh): change its arguments and g reads it \
         again with them, s also makes them the repository's; t toggles refinement; +, = and \
         0 change the context.",
        &[(N, "D"), (E, "D")],
        |ed, inv| open_refresh_menu(ed, inv.buffer)
    );
    cmd!(
        "magit-diff-dwim",
        External,
        "Show the diff of what is at point: the staged or the unstaged changes, a commit's \
         changes, a stash; the range the region covers in a log; in a diff buffer, that diff \
         again; else a range read.",
        &[],
        |ed, inv| dwim(ed, inv.buffer)
    );
    cmd!(
        "magit-diff-range",
        External,
        "Show the diff of a range read (A..B, A...B from their merge base, or one revision \
         against the working tree), completing branches, tags and recent commits; in a log \
         with the region on two commits or more, from the oldest to the newest.",
        &[],
        |ed, inv| range(ed, inv.buffer)
    );
    cmd!(
        "magit-diff-paths",
        External,
        "Show the differences between two files read (git diff --no-index).",
        &[],
        |ed, inv| paths(ed, inv.buffer)
    );
    cmd!(
        "magit-diff-working-tree",
        External,
        "Show the changes from HEAD (with a prefix argument, a revision read) to the working \
         tree.",
        &[],
        |ed, inv| {
            let repo = repo_for(ed, inv.buffer)?;
            let args = args_for(ed, &repo);
            with_rev(
                ed,
                inv.buffer,
                inv.prefix_arg,
                "Compare the files with commit: ",
                move |ed, rev| show(ed, &repo, GitDiffWhat::WorkTree { rev }, args.clone()),
            )
        }
    );
    cmd!(
        "magit-diff-staged",
        External,
        "Show the staged changes (git diff --cached): against HEAD, or with a prefix argument \
         a revision read.",
        &[],
        |ed, inv| {
            let repo = repo_for(ed, inv.buffer)?;
            let args = args_for(ed, &repo);
            if inv.prefix_arg.is_none() {
                return show(ed, &repo, GitDiffWhat::Staged { rev: None }, args);
            }
            with_rev(
                ed,
                inv.buffer,
                inv.prefix_arg,
                "Compare the index with commit: ",
                move |ed, rev| {
                    show(
                        ed,
                        &repo,
                        GitDiffWhat::Staged { rev: Some(rev) },
                        args.clone(),
                    )
                },
            )
        }
    );
    cmd!(
        "magit-diff-unstaged",
        External,
        "Show the changes in the working tree that are not staged (git diff).",
        &[],
        |ed, inv| {
            let repo = repo_for(ed, inv.buffer)?;
            let args = args_for(ed, &repo);
            show(ed, &repo, GitDiffWhat::Unstaged, args)
        }
    );
    cmd!(
        "magit-diff-buffer-file",
        External,
        "Show the changes from HEAD to the working tree of the file the buffer visits.",
        &[],
        |ed, inv| buffer_file(ed, inv.buffer)
    );
    cmd!(
        "magit-diff-do-refresh",
        External,
        "Read the diff shown again with the refresh menu's arguments.",
        &[],
        |ed, inv| {
            let args = ed.transient_suffix_args(REFRESH_MENU).unwrap_or_else(|| {
                ed.vc_view(inv.buffer)
                    .map(|v| v.args.clone())
                    .unwrap_or_default()
            });
            ed.vc_diff_set_args(inv.buffer, args)
        }
    );
    cmd!(
        "magit-diff-set-default-arguments",
        External,
        "Read the diff shown again with the refresh menu's arguments, and make them those \
         the repository's diffs start with for the rest of the session.",
        &[],
        |ed, inv| {
            let args = ed.transient_suffix_args(REFRESH_MENU).unwrap_or_else(|| {
                ed.vc_view(inv.buffer)
                    .map(|v| v.args.clone())
                    .unwrap_or_default()
            });
            let repo = ed.vc_view(inv.buffer)?.repo.clone();
            magit_mut(ed).diff.remember(&repo, args.clone());
            ed.vc_diff_set_args(inv.buffer, args)
        }
    );
    cmd!(
        "magit-diff-toggle-refine-hunk",
        Local,
        "Show the words that changed within lines: off when on; on for the hunk at point when \
         off; with a prefix argument, for every hunk. In this buffer; magit-diff-refine-hunk \
         says how diffs start.",
        &[],
        |ed, inv| ed.vc_diff_toggle_refine(inv.buffer, inv.prefix_arg.is_some())
    );
    cmd!(
        "magit-diff-more-context",
        External,
        "Show more lines of context around each change (a prefix argument says how many \
         more), and read the diff again.",
        &[(N, "+"), (E, "+")],
        |ed, inv| ed.vc_diff_context(inv.buffer, ContextChange::More(count(inv.prefix_arg)))
    );
    cmd!(
        "magit-diff-less-context",
        External,
        "Show fewer lines of context around each change, and read the diff again.",
        // evil-collection's `=`: its `-` is magit-reverse (magit's `v`).
        &[(N, "="), (E, "-")],
        |ed, inv| ed.vc_diff_context(inv.buffer, ContextChange::Less(count(inv.prefix_arg)))
    );
    cmd!(
        "magit-diff-default-context",
        External,
        "Show git's default lines of context again.",
        &[(N, "0"), (E, "0")],
        |ed, inv| ed.vc_diff_context(inv.buffer, ContextChange::Default)
    );
    cmd!(
        "magit-jump-to-diffstat-or-diff",
        Local,
        "On a file of the diffstat, go to its diff; elsewhere, go to the diffstat.",
        // evil-collection's `g d`: `j` is a line down in normal state.
        &[(N, "g d"), (E, "j")],
        |ed, inv| ed.vc_diff_jump(inv.buffer)
    );
    cmd!(
        "magit-diff-visit-file",
        External,
        "Visit the file at point at the line of the hunk at point, in the side of the diff \
         the line is on: a removed line in the old side, any other in the new; the working \
         tree's file, or the file as the index or a revision has it in a buffer of its own.",
        &[],
        |ed, inv| ed.vc_diff_visit(inv.buffer, VisitHow::Dwim, false)
    );
    cmd!(
        "magit-diff-visit-worktree-file",
        External,
        "Visit the working tree's file at point, at the line of the hunk at point, whatever \
         the diff compares.",
        &[(N, "C-RET"), (E, "C-RET")],
        |ed, inv| ed.vc_diff_visit(inv.buffer, VisitHow::WorkTree, false)
    );
    cmd!(
        "magit-diff-visit-file-other-window",
        External,
        "magit-diff-visit-file, in another window.",
        &[(N, "C-x 4 RET"), (E, "C-x 4 RET")],
        |ed, inv| ed.vc_diff_visit(inv.buffer, VisitHow::Dwim, true)
    );
    cmd!(
        "magit-reverse",
        External,
        "Reverse the hunk or file at point in the working tree after a yes (git apply \
         --reverse); on a commit, revert its changes without committing.",
        // evil-collection's `-` for magit's `v`.
        &[(N, "-"), (E, "v")],
        |ed, inv| reverse(ed, inv.buffer)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    // spec: packages/magit#R42, packages/magit#R44
    #[test]
    fn ranges_are_read_as_magit_reads_them() {
        assert_eq!(
            parse_range("main..feature").unwrap(),
            GitDiffWhat::Range {
                from: "main".into(),
                to: "feature".into(),
                symmetric: false
            }
        );
        assert_eq!(
            parse_range(" main...feature ").unwrap(),
            GitDiffWhat::Range {
                from: "main".into(),
                to: "feature".into(),
                symmetric: true
            }
        );
        assert_eq!(
            parse_range("..feature").unwrap(),
            GitDiffWhat::Range {
                from: String::new(),
                to: "feature".into(),
                symmetric: false
            }
        );
        assert_eq!(
            parse_range("v1.0").unwrap(),
            GitDiffWhat::WorkTree { rev: "v1.0".into() }
        );
        for bad in ["..", "a..b..c", "a b", "a\u{7}"] {
            assert!(parse_range(bad).is_err(), "{bad}");
        }
        assert_eq!(
            parse_range("--output=x").unwrap_err().message,
            "Not a name: --output=x"
        );
        assert_eq!(
            parse_range("main..--output=x").unwrap_err().message,
            "Not a name: --output=x"
        );
        let long = "a".repeat(RANGE_LIMIT + 1);
        assert!(parse_range(&long).unwrap_err().message.contains("at most"));
        assert_eq!(parse_range("  ").unwrap_err().kind, BAD_INPUT);
    }

    // spec: packages/magit#R41
    #[test]
    fn only_known_arguments_reach_git_and_paths_go_after_the_separator() {
        let (options, paths) = git_options(&strings(&[
            "--stat",
            "-U5",
            "-Ux",
            "-U99999",
            "--ignore-all-space",
            "--diff-algorithm=histogram",
            "--diff-algorithm=--output=x",
            "--ignore-submodules=all",
            "--output=/tmp/x",
            "-- a.txt, dir/b c.txt,,-x",
        ]));
        assert_eq!(
            options,
            [
                "-U5",
                "--ignore-all-space",
                "--diff-algorithm=histogram",
                "--ignore-submodules=all"
            ]
        );
        assert_eq!(paths, ["a.txt", "dir/b c.txt", "-x"]);
        assert_eq!(
            apply_flags(&strings(&["-U0", "--ignore-space-change"])),
            ["--ignore-whitespace", "--unidiff-zero"]
        );
    }

    // spec: packages/magit#R43
    #[test]
    fn titles_say_what_is_compared() {
        assert_eq!(title(&GitDiffWhat::Unstaged, &[]), "Unstaged changes");
        assert_eq!(
            title(
                &GitDiffWhat::Range {
                    from: String::new(),
                    to: "f".into(),
                    symmetric: false
                },
                &strings(&["a.txt"])
            ),
            "Changes from HEAD to f in a.txt"
        );
        assert_eq!(
            title(&GitDiffWhat::WorkTree { rev: "v1".into() }, &[]),
            "Changes from v1 to the working tree"
        );
        assert_eq!(
            sides(
                &GitDiffWhat::Range {
                    from: "a".into(),
                    to: "b".into(),
                    symmetric: true
                },
                Some("base")
            ),
            (Side::Rev("base".into()), Side::Rev("b".into()))
        );
    }
}
