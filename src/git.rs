//! The git porcelain: magit's status buffer kept small (docs/design/decisions/vc.md, VC-0005):
//! untracked, unstaged and staged changes with their hunks, staging and unstaging files and
//! hunks, committing, pushing, pulling, fetching, the log and diffs.
//!
//! git is read through its plumbing output: `status --porcelain=v2 -z` for the files and
//! the branch, `diff` for hunks, `log --format` with field separators for commits.

use std::path::{Path, PathBuf};

use edom_protocol::{BufferId, Effect, WireError};

use crate::kind::{git_info, GitInfo, GitView};
use edom_api::here;
use edom_api::Command;
use edom_api::Ed;
use edom_vc::diff::{self, file_sections};
use edom_vc::section::{face, Area, Line, Section, Thing};
use edom_vc::Vc;
use edom_vc::{vc_error, Output, Step};

const US: char = '\x1f';

/// One commit per line: full hash, short hash, refs, subject.
const COMMIT_FORMAT: &str = "--format=%H%x1f%h%x1f%D%x1f%s";

/// What `git status --porcelain=v2 --branch -z` says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Status {
    pub head: Option<String>,
    /// `(initial)` when there is no commit yet.
    pub oid: Option<String>,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub untracked: Vec<String>,
    /// Files with conflicts.
    pub unmerged: Vec<String>,
}

pub(crate) fn parse_status(text: &str) -> Status {
    let mut status = Status::default();
    let mut records = text.split('\0');
    while let Some(record) = records.next() {
        if let Some(header) = record.strip_prefix("# ") {
            let (name, value) = header.split_once(' ').unwrap_or((header, ""));
            match name {
                "branch.oid" => status.oid = Some(value.to_owned()),
                "branch.head" => status.head = Some(value.to_owned()),
                "branch.upstream" => status.upstream = Some(value.to_owned()),
                "branch.ab" => {
                    for part in value.split_whitespace() {
                        if let Some(n) = part.strip_prefix('+') {
                            status.ahead = n.parse().unwrap_or(0);
                        } else if let Some(n) = part.strip_prefix('-') {
                            status.behind = n.parse().unwrap_or(0);
                        }
                    }
                }
                _ => {}
            }
        } else if let Some(path) = record.strip_prefix("? ") {
            status.untracked.push(path.to_owned());
        } else if record.starts_with("2 ") {
            // A rename's record is followed by the path it was renamed from.
            records.next();
        } else if record.starts_with("u ") {
            if let Some(path) = record.splitn(11, ' ').nth(10) {
                status.unmerged.push(path.to_owned());
            }
        }
    }
    status
}

/// The most a file magit reads on the editor's thread may hold: a rebase list,
/// `MERGE_MSG` or a commit template (vc R34).
pub(crate) const FILE_LIMIT: u64 = 1 << 20;

/// The text of `path`, read through the broker within [`FILE_LIMIT`], CRLF as LF. Past
/// the limit it fails with `vc-error` `NAME is larger than 1 MiB` (vc R34).
pub(crate) fn read_small(ed: &Ed, path: &Path) -> Result<String, WireError> {
    match ed.files().read(path, FILE_LIMIT) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).replace("\r\n", "\n")),
        Err(e) if e.kind == edom_api::fs::FsErrorKind::TooLarge => {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            Err(vc_error(format!("{name} is larger than 1 MiB")))
        }
        Err(e) => Err(WireError::new(edom_api::FILE_ERROR, e.message)),
    }
}

/// `git ARGS` in `repo`, without pager, colours or quoted paths.
pub(crate) fn step<S: Into<String>>(
    ed: &Ed,
    repo: &Path,
    args: impl IntoIterator<Item = S>,
) -> Step {
    edom_vc::git_step(ed, repo, args)
}

pub(crate) fn may_fail(mut step: Step) -> Step {
    step.may_fail = true;
    step
}

/// No external diff and no textconv: the repository's configuration names those programs
/// (security audit A-02; the repository is trusted to get here, SEC-0004). The prefixes are
/// given and paths are not made relative, so that neither `diff.noprefix`,
/// `diff.mnemonicPrefix` nor `diff.relative` changes the paths read or the patches staged
/// (spec/packages/magit.md#R21). A submodule's change is one line, whatever
/// `diff.submodule` says: its commits or files are never hunks of the superproject's (R51).
pub(crate) const DIFF_OPTIONS: [&str; 7] = [
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "--no-relative",
    "--submodule=short",
];

/// `git diff` with [`DIFF_OPTIONS`] and the options of the status's diff arguments
/// (`D`, R41), of the index with `staged`.
fn diff_args(staged: bool, view_args: &[String]) -> Vec<String> {
    let mut args = vec!["diff".to_owned()];
    args.extend(DIFF_OPTIONS.map(str::to_owned));
    args.extend(crate::diff::git_options(view_args).0);
    if staged {
        args.push("--cached".to_owned());
    }
    args
}

/// The most commits the log and the list of commits not pushed read (R4, R22).
pub(crate) const LOG_LIMIT: &str = "-n256";

pub(crate) fn refresh_steps(
    ed: &Ed,
    kind: &GitView,
    repo: &Path,
    view_args: &[String],
) -> Vec<Step> {
    match kind {
        GitView::Log { args } => {
            let mut all: Vec<String> = [
                "log",
                "--graph",
                LOG_LIMIT,
                "--format=%x1f%H%x1f%h%x1f%D%x1f%s%x1f%an%x1f%ar",
            ]
            .map(str::to_owned)
            .to_vec();
            all.extend(args.iter().cloned());
            vec![step(ed, repo, all)]
        }
        GitView::Stashes => vec![step(
            ed,
            repo,
            ["stash", "list", "--format=%gd%x1f%gs%x1f%cr"],
        )],
        GitView::Blame { path } => crate::blame::refresh_steps(ed, repo, path, view_args),
        GitView::Diff { what } => {
            // The git directory last, for the patches of its hunks (R49).
            let mut steps = crate::diff::steps(ed, what, repo, view_args);
            steps.push(git_dir_step(ed, repo));
            steps
        }
        GitView::Revision { hash } => {
            let (options, paths) = crate::diff::git_options(view_args);
            let mut show: Vec<String> = vec!["show".to_owned(), "--format=".to_owned()];
            show.extend(DIFF_OPTIONS.map(str::to_owned));
            show.extend(options);
            show.extend(["--diff-merges=first-parent".to_owned(), hash.clone()]);
            if !paths.is_empty() {
                show.push("--".to_owned());
                show.extend(paths);
            }
            vec![
                step(
                    ed,
                    repo,
                    [
                        "log",
                        "-1",
                        "--format=%H%x1f%an%x1f%ae%x1f%ad%x1f%D%x1f%B",
                        hash.as_str(),
                    ],
                ),
                step(ed, repo, show),
                git_dir_step(ed, repo),
            ]
        }
        _ => vec![
            step(
                ed,
                repo,
                [
                    "status",
                    "--porcelain=v2",
                    "--branch",
                    "-z",
                    "--untracked-files=normal",
                ],
            ),
            step(ed, repo, diff_args(false, view_args)),
            step(ed, repo, diff_args(true, view_args)),
            may_fail(step(ed, repo, ["log", "-n", "10", COMMIT_FORMAT])),
            may_fail(step(
                ed,
                repo,
                ["log", LOG_LIMIT, COMMIT_FORMAT, "@{upstream}..HEAD"],
            )),
            may_fail(step(ed, repo, ["rev-parse", "--absolute-git-dir"])),
            may_fail(step(
                ed,
                repo,
                [
                    "for-each-ref",
                    "--format=%(refname)%1f%(upstream:short)%1f%(push:short)%1f%(HEAD)",
                    "refs/heads",
                    "refs/remotes",
                    "refs/tags",
                ],
            )),
            may_fail(step(
                ed,
                repo,
                ["stash", "list", "--format=%gd%x1f%gs%x1f%cr"],
            )),
            may_fail(step(ed, repo, ["remote"])),
        ],
    }
}

/// `git rev-parse --absolute-git-dir`, which may fail: where `git apply`'s patches go
/// (R49). In a linked worktree or a submodule it is not `REPO/.git`.
fn git_dir_step(ed: &Ed, repo: &Path) -> Step {
    may_fail(step(ed, repo, ["rev-parse", "--absolute-git-dir"]))
}

/// The git directory that [`git_dir_step`] printed, as edom names it: a host's on a host
/// (spec/platform/remote-files.md#R92).
fn git_dir_from(repo: &Path, output: Option<&Output>) -> Option<PathBuf> {
    let output = output.filter(|o| o.ok())?;
    edom_api::printed_path(repo, output.stdout.trim())
}

/// A commit's line: its short hash, its refs and its subject.
fn commit_section(record: &str, graph: &str, key: &str) -> Option<Section> {
    let f: Vec<&str> = record.split(US).collect();
    let field = |i: usize| f.get(i).copied().unwrap_or("");
    if field(0).is_empty() {
        return None;
    }
    let mut line = Line::new();
    line.push(graph, None);
    line.push(field(1), Some(face::HASH));
    if !field(2).is_empty() {
        line.push(" (", Some(face::DIM));
        line.push(field(2), Some(face::BOOKMARK));
        line.push(")", Some(face::DIM));
    }
    line.push(format!(" {}", field(3)), None);
    if !field(4).is_empty() {
        line.push(format!("  {} {}", field(4), field(5)), Some(face::DIM));
    }
    let mut section = Section::new(
        format!("{key}:{}", field(0)),
        Thing::Commit {
            hash: field(0).to_owned(),
        },
        line,
    );
    section.column = graph.chars().count();
    Some(section)
}

fn group(key: &str, title: &str, count: usize, area: Area) -> Section {
    let mut heading = Line::of(title, Some(face::HEADING));
    heading.push(format!(" ({count})"), Some(face::DIM));
    Section::new(key, Thing::Group(area), heading)
}

pub(crate) fn build(
    kind: &GitView,
    repo: &Path,
    args: &[String],
    outputs: &[Output],
) -> Result<(Vec<Section>, GitInfo), String> {
    let out = |i: usize| outputs.get(i).map_or("", |o| o.stdout.as_str());
    let ok = |i: usize| outputs.get(i).is_some_and(Output::ok);
    let mut info = GitInfo::default();
    let sections = match kind {
        GitView::Log { .. } => out(0)
            .lines()
            .enumerate()
            .filter_map(|(n, line)| match line.split_once(US) {
                Some((graph, record)) => commit_section(record, graph, "log"),
                None => {
                    let mut section = Section::new(
                        format!("graph:{n}"),
                        Thing::None,
                        Line::of(line.trim_end(), None),
                    );
                    section.skip = true;
                    Some(section)
                }
            })
            .collect(),
        GitView::Diff { what } => {
            let (sections, mut info) = crate::diff::build(what, args, outputs)?;
            info.git_dir = git_dir_from(repo, outputs.last());
            return Ok((sections, info));
        }
        GitView::Revision { hash } => {
            let (stat, sides) = crate::diff::revision_extras(hash, args, out(1));
            info.diff_sides = Some(sides);
            info.git_dir = git_dir_from(repo, outputs.get(2));
            let mut sections = revision_sections(hash, out(0), out(1));
            if let Some(stat) = stat {
                sections.insert(1, stat);
            }
            sections
        }
        GitView::Stashes => {
            let list = crate::magit::stash_sections(out(0), "stashes");
            if list.is_empty() {
                vec![Section::new(
                    "none",
                    Thing::None,
                    Line::of("(no stashes)", Some(face::DIM)),
                )]
            } else {
                list
            }
        }
        GitView::Blame { path } => crate::blame::sections(path, out(0)),
        _ => {
            let status = parse_status(out(0));
            info.branch = status.head.clone().filter(|h| h != "(detached)");
            info.no_head = status.oid.as_deref() == Some("(initial)");
            if ok(5) {
                // A path git printed is the machine's it ran on: on a host, that host's
                // (spec/platform/remote-files.md#R92); here, never a host's name.
                info.git_dir = Some(
                    edom_api::printed_path(repo, out(5).trim())
                        .unwrap_or_else(|| repo.join(".git")),
                );
            } else {
                info.git_dir = Some(repo.join(".git"));
            }
            read_refs(out(6), &mut info);
            info.remotes = out(8)
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect();
            let mut sections = status_sections(
                &status,
                out(1),
                out(2),
                ok(3).then(|| out(3)),
                ok(4).then(|| out(4)),
            );
            let stashes = crate::magit::stash_sections(out(7), "stash");
            if !stashes.is_empty() {
                let mut section = group("stashes", "Stashes", stashes.len(), Area::Revision);
                section.thing = Thing::None;
                section.children = stashes;
                // Before the commits, as magit lists them.
                let at = sections
                    .iter()
                    .position(|s| s.key == "unpushed" || s.key == "recent")
                    .unwrap_or(sections.len());
                sections.insert(at, section);
            }
            sections
        }
    };
    Ok((sections, info))
}

/// Branches, remote branches, tags, and the upstream and push target of the branch checked
/// out, from `git for-each-ref`.
fn read_refs(text: &str, info: &mut GitInfo) {
    for line in text.lines() {
        let f: Vec<&str> = line.split(US).collect();
        let field = |i: usize| f.get(i).copied().unwrap_or("");
        let name = field(0);
        if let Some(branch) = name.strip_prefix("refs/heads/") {
            info.branches.push(branch.to_owned());
            if field(3) == "*" {
                info.upstream = Some(field(1).to_owned()).filter(|u| !u.is_empty());
                info.push = Some(field(2).to_owned()).filter(|p| !p.is_empty());
            }
        } else if let Some(remote) = name.strip_prefix("refs/remotes/") {
            if !remote.ends_with("/HEAD") {
                info.remote_branches.push(remote.to_owned());
            }
        } else if let Some(tag) = name.strip_prefix("refs/tags/") {
            info.tags.push(tag.to_owned());
        }
    }
}

/// What an unmerged file's section key has after the list's: `unstaged/unmerged:PATH`.
const UNMERGED_KEY: &str = "unmerged:";

/// `text`, a diff in git's format, without the combined diffs (`diff --cc`, `diff
/// --combined`) of unmerged files and without the `* Unmerged path` lines `--cached`
/// writes: those are not patches `git apply` takes, and read as lines of the file before
/// them they would be staged with it (R20; spec/packages/vc.md#R49).
pub(crate) fn without_combined(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut skipping = false;
    for line in text.split_inclusive('\n') {
        if line.starts_with("diff --cc ") || line.starts_with("diff --combined ") {
            skipping = true;
            continue;
        }
        if line.starts_with("diff --git ") {
            skipping = false;
        }
        if skipping || line.starts_with("* Unmerged path ") {
            continue;
        }
        kept.push_str(line);
    }
    kept
}

/// Whether `path` is listed as unmerged in the status view `buffer` (R20).
pub(crate) fn is_unmerged(ed: &Ed, buffer: BufferId, path: &str) -> bool {
    let key = format!("unstaged/{UNMERGED_KEY}{path}");
    ed.vc_view(buffer).is_ok_and(|view| {
        view.sections
            .iter()
            .filter(|s| s.thing == Thing::Group(Area::Unstaged))
            .flat_map(|s| &s.children)
            .any(|s| s.key == key)
    })
}

fn status_sections(
    status: &Status,
    unstaged: &str,
    staged: &str,
    recent: Option<&str>,
    unpushed: Option<&str>,
) -> Vec<Section> {
    let mut sections = Vec::new();
    let subject = recent
        .and_then(|r| r.lines().next())
        .and_then(|l| l.split(US).nth(3))
        .unwrap_or("");
    let mut head = Line::of("Head:     ", Some(face::DIM));
    head.push(
        status.head.clone().unwrap_or_default(),
        Some(face::BOOKMARK),
    );
    if !subject.is_empty() {
        head.push(format!(" {subject}"), None);
    } else if status.oid.as_deref() == Some("(initial)") {
        head.push(" (no commits yet)", Some(face::DIM));
    }
    let mut section = Section::new("head", Thing::None, head);
    if let Some(upstream) = &status.upstream {
        let mut merge = Line::of("Merge:    ", Some(face::DIM));
        merge.push(upstream.clone(), Some(face::BOOKMARK));
        if status.ahead + status.behind > 0 {
            merge.push(
                format!(" (ahead {}, behind {})", status.ahead, status.behind),
                Some(face::DIM),
            );
        }
        section.body.push(merge);
    }
    sections.push(section);

    if !status.untracked.is_empty() {
        let mut untracked = group(
            "untracked",
            "Untracked files",
            status.untracked.len(),
            Area::Untracked,
        );
        for path in &status.untracked {
            untracked.children.push(Section::new(
                format!("untracked/file:{path}"),
                Thing::File {
                    path: path.clone(),
                    area: Area::Untracked,
                    from: None,
                    header: String::new(),
                },
                Line::of(path.clone(), Some(face::FILE)),
            ));
        }
        sections.push(untracked);
    }
    for (key, title, text, area) in [
        ("unstaged", "Unstaged changes", unstaged, Area::Unstaged),
        ("staged", "Staged changes", staged, Area::Staged),
    ] {
        let files = diff::parse(&without_combined(text));
        // Unmerged files are listed with the unstaged changes, with no hunk (R20).
        let unmerged: &[String] = if area == Area::Unstaged {
            &status.unmerged
        } else {
            &[]
        };
        if files.is_empty() && unmerged.is_empty() {
            continue;
        }
        let mut section = group(key, title, unmerged.len() + files.len(), area);
        for path in unmerged {
            let mut heading = Line::new();
            heading.push(format!("{:<11}", "unmerged"), Some(face::FILE));
            heading.push(path.clone(), Some(face::FILE));
            let mut file = Section::new(
                format!("{key}/{UNMERGED_KEY}{path}"),
                Thing::File {
                    path: path.clone(),
                    area,
                    from: None,
                    header: String::new(),
                },
                heading,
            );
            file.column = 11;
            section.children.push(file);
        }
        section
            .children
            .extend(file_sections(&files, area, key, true));
        sections.push(section);
    }
    let commits = |text: &str, key: &str| -> Vec<Section> {
        text.lines()
            .filter_map(|line| commit_section(line, "", key))
            .collect()
    };
    match (unpushed.map(|u| commits(u, "unpushed")), &status.upstream) {
        (Some(list), Some(upstream)) if !list.is_empty() => {
            let mut section = group(
                "unpushed",
                &format!("Unpushed to {upstream}"),
                list.len(),
                Area::Revision,
            );
            section.thing = Thing::None;
            section.children = list;
            sections.push(section);
        }
        _ => {
            if let Some(list) = recent
                .map(|r| commits(r, "recent"))
                .filter(|l| !l.is_empty())
            {
                let mut section = Section::new(
                    "recent",
                    Thing::None,
                    Line::of("Recent commits", Some(face::HEADING)),
                );
                section.children = list;
                sections.push(section);
            }
        }
    }
    sections
}

fn revision_sections(hash: &str, detail: &str, diff_text: &str) -> Vec<Section> {
    let f: Vec<&str> = detail.splitn(6, US).collect();
    let field = |i: usize| f.get(i).copied().unwrap_or("");
    let mut heading = Line::of("Commit   ", Some(face::DIM));
    heading.push(
        if field(0).is_empty() { hash } else { field(0) },
        Some(face::HASH),
    );
    let mut head = Section::new(
        "head",
        Thing::Commit {
            hash: hash.to_owned(),
        },
        heading,
    );
    head.column = 9;
    if !field(4).is_empty() {
        let mut refs = Line::of("Refs     ", Some(face::DIM));
        refs.push(field(4), Some(face::BOOKMARK));
        head.body.push(refs);
    }
    let mut author = Line::of("Author   ", Some(face::DIM));
    author.push(format!("{} <{}>", field(1), field(2)), None);
    head.body.push(author);
    let mut date = Line::of("Date     ", Some(face::DIM));
    date.push(field(3), None);
    head.body.push(date);
    head.body.push(Line::new());
    for line in field(5).trim_end().lines() {
        head.body.push(Line::of(format!("    {line}"), None));
    }
    head.body.push(Line::new());
    let mut sections = vec![head];
    sections.extend(file_sections(
        &diff::parse(diff_text),
        Area::Revision,
        "rev",
        false,
    ));
    sections
}

// ----- commands ------------------------------------------------------------------------------

fn repo_of(ed: &Ed, buffer: BufferId) -> Result<PathBuf, WireError> {
    Ok(ed.vc_view(buffer)?.repo.clone())
}

pub(crate) fn act<S: Into<String>>(
    ed: &mut Ed,
    buffer: BufferId,
    args: impl IntoIterator<Item = S>,
    done: &str,
) -> Result<(), WireError> {
    let repo = repo_of(ed, buffer)?;
    let step = step(ed, &repo, args);
    ed.vc_act(&repo, vec![step], done);
    Ok(())
}

/// How many names [`write_patch`] tries before it gives up.
const PATCH_TRIES: usize = 64;

/// Write `patch` where `git apply` reads it: a file of its own in the git directory,
/// created new (never another command's file, never through a link), so that a queued
/// `git apply` reads the patch it was given for (R23).
pub(crate) fn write_patch(
    ed: &mut Ed,
    buffer: BufferId,
    patch: &str,
) -> Result<PathBuf, WireError> {
    use crate::magit_mut;
    use edom_api::fs::FsErrorKind;
    edom_vc::diff::check_utf8_patch(patch)?;
    let dir = git_dir_of(ed, buffer)?;
    for _ in 0..PATCH_TRIES {
        let n = {
            let state = magit_mut(ed);
            state.next_patch += 1;
            state.next_patch
        };
        let path = dir.join(format!("EDOM_HUNK-{}-{n}.patch", std::process::id()));
        match ed.files().create_new(&path, patch.as_bytes()) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind == FsErrorKind::AlreadyExists => continue,
            Err(e) => return Err(WireError::new(edom_api::FILE_ERROR, e.message)),
        }
    }
    Err(WireError::new(
        edom_api::FILE_ERROR,
        format!("No name for a patch is free in {}", dir.display()),
    ))
}

/// Run `git apply ARGS PATCH` (the patch's file last) in `repo`, removing the patch's file
/// when the job answers, whatever it says (R23).
pub(crate) fn apply_patch_file(
    ed: &mut Ed,
    repo: &Path,
    file: PathBuf,
    args: Vec<String>,
    done: &str,
) {
    let mut all = args;
    all.push(file.to_string_lossy().into_owned());
    let step = step(ed, repo, all);
    ed.vc_act_then(repo, vec![step], done, move |ed, _| {
        let _ = ed.files().remove_file(&file);
    });
}

/// The git directory of the view in `buffer`, as its repository names it: a path here, or
/// a remote name's text for a repository on a host.
fn git_dir_of(ed: &Ed, buffer: BufferId) -> Result<PathBuf, WireError> {
    let view = ed.vc_view(buffer)?;
    Ok(git_info(&view.info)
        .git_dir
        .clone()
        .unwrap_or_else(|| view.repo.join(".git")))
}

/// Write `patch` to a file of its own and `git apply ARGS FILE` it in the repository of
/// `buffer`, the file removed when the job answers (R23). Here the file is written now; in
/// a repository on a host it is written there, in its git directory, through the files
/// service, and the job is queued once it is (remote-files R202): what fails before
/// leaves nothing behind and runs nothing.
pub(crate) fn write_and_apply(
    ed: &mut Ed,
    buffer: BufferId,
    patch: &str,
    args: Vec<String>,
    done: &str,
) -> Result<(), WireError> {
    // A patch that is not UTF-8 is refused here or on a host alike (vc R76).
    edom_vc::diff::check_utf8_patch(patch)?;
    let repo = repo_of(ed, buffer)?;
    let git_dir = git_dir_of(ed, buffer)?;
    let Some(dir) = edom_vc::remote_name_of(ed, &git_dir)? else {
        let file = write_patch(ed, buffer, patch)?;
        apply_patch_file(ed, &repo, file, args, done);
        return Ok(());
    };
    let done = done.to_owned();
    let pid = std::process::id();
    ed.remote_write_new_file(
        &dir,
        &format!("EDOM_HUNK-{pid}"),
        ".patch",
        patch.as_bytes().to_vec(),
        move |ed, written| {
            let file = match written {
                Ok(file) => file,
                Err(error) => {
                    ed.set_message(edom_vc::redact(&error.message));
                    return;
                }
            };
            // git on the host reads it by its path there.
            let Some(local) = file.absolute().map(|p| p.to_string_lossy().into_owned()) else {
                ed.remote_remove_file(&file, |_, _| {});
                return;
            };
            let mut all = args;
            all.push(local);
            let step = step(ed, &repo, all);
            ed.vc_act_then(&repo, vec![step], &done, move |ed, _| {
                ed.remote_remove_file(&file, |ed, removed| {
                    if let Err(error) = removed {
                        ed.set_message(edom_vc::redact(&error.message));
                    }
                });
            });
        },
    );
    Ok(())
}

/// After a yes to `question`: write `patch` to a file of its own and `git apply ARGS` it
/// (R6, R23). Nothing is written when the answer is no.
pub(crate) fn apply_asking(
    ed: &mut Ed,
    buffer: BufferId,
    question: &str,
    patch: String,
    args: Vec<String>,
    done: &str,
) -> Result<(), WireError> {
    // Refused before the question, not after it (vc R76).
    edom_vc::diff::check_utf8_patch(&patch)?;
    let done = done.to_owned();
    let mut args = args;
    args.extend(crate::diff::apply_flags(&ed.vc_view(buffer)?.args));
    ed.confirm(question, move |ed| {
        write_and_apply(ed, buffer, &patch, args.clone(), &done)?;
        Ok(edom_api::AfterPrompt::Done)
    })
}

/// `git apply FLAGS PATCH` for a hunk.
pub(crate) fn apply(
    ed: &mut Ed,
    buffer: BufferId,
    patch: &str,
    flags: &[&str],
    done: &str,
) -> Result<(), WireError> {
    let mut args: Vec<String> = vec!["apply".into(), "--whitespace=nowarn".into()];
    args.extend(flags.iter().map(|f| (*f).to_owned()));
    args.extend(crate::diff::apply_flags(&ed.vc_view(buffer)?.args));
    write_and_apply(ed, buffer, patch, args, done)
}

/// The paths of the files listed in group `area` of a status buffer.
pub(crate) fn group_paths(ed: &Ed, buffer: BufferId, area: Area) -> Result<Vec<String>, WireError> {
    ed.vc_view(buffer)?
        .sections
        .iter()
        .filter(|s| s.thing == Thing::Group(area))
        .flat_map(|s| &s.children)
        .filter_map(|s| match &s.thing {
            Thing::File { path, .. } => Some(path.clone()),
            _ => None,
        })
        .map(|path| edom_vc::checked_path(&path).map(|_| path.clone()))
        .collect::<Result<Vec<_>, _>>()
}

fn stage(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    if let Some(done) = crate::magit::lines_first(ed, buffer, crate::magit::LinesAction::Stage) {
        return done;
    }
    let things = ed.vc_things_at_point(buffer)?;
    match things.first() {
        Some(Thing::Hunk {
            area: Area::Unstaged,
            patch,
            ..
        }) => apply(ed, buffer, &patch.clone(), &["--cached"], "Staged hunk"),
        Some(Thing::File {
            path,
            area: Area::Unstaged | Area::Untracked,
            ..
        }) => act(
            ed,
            buffer,
            ["add", "--", edom_vc::checked_path(path)?],
            "Staged",
        ),
        Some(Thing::Group(Area::Unstaged)) => act(ed, buffer, ["add", "-u"], "Staged all changes"),
        Some(Thing::Group(Area::Untracked)) => {
            let mut args = vec!["add".to_owned(), "--".to_owned()];
            args.extend(group_paths(ed, buffer, Area::Untracked)?);
            act(ed, buffer, args, "Staged untracked files")
        }
        Some(
            Thing::Hunk {
                area: Area::Staged, ..
            }
            | Thing::File {
                area: Area::Staged, ..
            },
        )
        | Some(Thing::Group(Area::Staged)) => Err(vc_error("Already staged")),
        Some(
            Thing::Hunk {
                area: Area::Revision,
                ..
            }
            | Thing::File {
                area: Area::Revision,
                ..
            },
        ) => Err(vc_error("Cannot stage committed changes")),
        _ => Err(vc_error("Nothing to stage here")),
    }
}

fn unstage(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    if let Some(done) = crate::magit::lines_first(ed, buffer, crate::magit::LinesAction::Unstage) {
        return done;
    }
    let no_head = git_info(&ed.vc_view(buffer)?.info).no_head;
    let things = ed.vc_things_at_point(buffer)?;
    match things.first() {
        Some(Thing::Hunk {
            area: Area::Staged,
            patch,
            ..
        }) => apply(
            ed,
            buffer,
            &patch.clone(),
            &["--cached", "--reverse"],
            "Unstaged hunk",
        ),
        Some(Thing::File {
            path,
            area: Area::Staged,
            ..
        }) => {
            if no_head {
                act(
                    ed,
                    buffer,
                    ["rm", "--cached", "-q", "--", edom_vc::checked_path(path)?],
                    "Unstaged",
                )
            } else {
                act(
                    ed,
                    buffer,
                    ["reset", "-q", "--", edom_vc::checked_path(path)?],
                    "Unstaged",
                )
            }
        }
        Some(Thing::Group(Area::Staged)) => unstage_all(ed, buffer),
        // A committed change is reversed in the index, as magit-unstage-committed (R46).
        Some(Thing::Hunk {
            area: Area::Revision,
            patch,
            ..
        }) => apply(
            ed,
            buffer,
            &patch.clone(),
            &["--cached", "--reverse"],
            "Reversed in the index",
        ),
        Some(Thing::File {
            area: Area::Revision,
            ..
        }) => {
            let (_, _, patch) = crate::diff::file_patch(ed, buffer)
                .ok_or_else(|| vc_error("Nothing staged here"))?;
            apply(
                ed,
                buffer,
                &patch,
                &["--cached", "--reverse"],
                "Reversed in the index",
            )
        }
        _ => Err(vc_error("Nothing staged here")),
    }
}

fn unstage_all(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    if git_info(&ed.vc_view(buffer)?.info).no_head {
        act(
            ed,
            buffer,
            ["rm", "--cached", "-r", "-q", "."],
            "Unstaged all",
        )
    } else {
        act(ed, buffer, ["reset", "-q"], "Unstaged all")
    }
}

fn discard(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    if let Some(done) = crate::magit::lines_first(ed, buffer, crate::magit::LinesAction::Discard) {
        return done;
    }
    let repo = repo_of(ed, buffer)?;
    let things = ed.vc_things_at_point(buffer)?;
    match things.first() {
        Some(Thing::Stash { name }) => {
            let step = step(ed, &repo, ["stash", "drop", name.as_str()]);
            ed.vc_act_asking(&format!("Drop {name}?"), &repo, vec![step], "Dropped")
        }
        Some(Thing::Hunk {
            area, patch, path, ..
        }) if matches!(area, Area::Unstaged | Area::Staged) => {
            let mut args: Vec<String> = ["apply", "--whitespace=nowarn", "--reverse"]
                .map(str::to_owned)
                .to_vec();
            if *area == Area::Staged {
                args.push("--index".to_owned());
            }
            apply_asking(
                ed,
                buffer,
                &format!("Discard hunk of {path}?"),
                patch.clone(),
                args,
                "Discarded",
            )
        }
        Some(Thing::File {
            path,
            area: Area::Unstaged,
            ..
        }) if is_unmerged(ed, buffer, path) => Err(vc_error("Resolve the conflict first")),
        Some(Thing::File {
            path,
            area: Area::Unstaged,
            ..
        }) => {
            let step = step(ed, &repo, ["checkout", "--", edom_vc::checked_path(path)?]);
            ed.vc_act_asking(
                &format!("Discard unstaged changes in {path}?"),
                &repo,
                vec![step],
                "Discarded",
            )
        }
        Some(Thing::File {
            path,
            area: Area::Untracked,
            ..
        }) => {
            let path = path.clone();
            let full = edom_vc::repo_path(&repo, &path)?;
            ed.confirm(&format!("Delete {path}?"), move |ed| {
                ed.files()
                    .remove_tree(&full)
                    .map_err(|e| WireError::new(edom_api::FILE_ERROR, e.message))?;
                ed.set_message(format!("Deleted {path}"));
                ed.vc_refresh_repo(&repo);
                Ok(edom_api::AfterPrompt::Done)
            })
        }
        Some(Thing::File {
            area: Area::Staged, ..
        }) => Err(vc_error("Unstage the file first (u), then discard it")),
        Some(
            Thing::Hunk {
                area: Area::Revision,
                ..
            }
            | Thing::File {
                area: Area::Revision,
                ..
            },
        ) => Err(vc_error(
            "Cannot discard committed changes (- reverses them)",
        )),
        _ => Err(vc_error("Nothing to discard here")),
    }
}

/// Open the status buffer of the repository of `buffer`.
fn open_status(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let shown = ed.shown_file_name(&ed.default_directory(buffer));
    // A repository on a host is found by its agent, and git runs there (remote-files R94).
    ed.vc_root_then(buffer, ".git", move |ed, root| {
        let Some(root) = root else {
            return Err(vc_error(format!("Not inside a git repository: {shown}")));
        };
        ed.vc_open(GitView::Status, &root)?;
        Ok(())
    })
}

pub(crate) fn install(ed: &mut Ed) {
    use crate::{MAGIT_EMACS_LAYER as E, MAGIT_NORMAL_LAYER as N, MAGIT_VISUAL_LAYER as V};
    use Effect::External;

    ed.define_command(
        Command::new(
            "magit-status",
            External,
            "Show the git status of the repository the buffer is in, as magit does: the branch, \
             untracked files, unstaged and staged changes with their hunks folded, and the \
             commits not pushed (or the recent ones). Runs git.",
            here!(),
        )
        .keys(
            // magit's `C-x g` is edom's browse-url (the core's, browse.rs); the key is the
            // leader's `SPC g g` (lib.rs).
            &[],
        )
        .run(|ed, inv| open_status(ed, inv.buffer)),
    );
    ed.define_command(
        Command::new(
            "magit-stage",
            External,
            "Stage the hunk or file at point; on Unstaged changes every tracked file, on \
             Untracked files every one of them (git add, git apply --cached).",
            here!(),
        )
        .keys(&[(N, "s"), (E, "s"), (V, "s")])
        .run(|ed, inv| stage(ed, inv.buffer)),
    );
    ed.define_command(
        Command::new(
            "magit-unstage",
            External,
            "Unstage the hunk or file at point; on Staged changes everything (git reset, git \
             apply --cached --reverse).",
            here!(),
        )
        .keys(&[(N, "u"), (E, "u"), (V, "u")])
        .run(|ed, inv| unstage(ed, inv.buffer)),
    );
    ed.define_command(
        Command::new(
            "magit-stage-modified",
            External,
            "Stage every change to a tracked file (git add -u).",
            here!(),
        )
        .keys(&[(N, "S"), (E, "S")])
        .run(|ed, inv| act(ed, inv.buffer, ["add", "-u"], "Staged all changes")),
    );
    ed.define_command(
        Command::new(
            "magit-unstage-all",
            External,
            "Unstage everything (git reset).",
            here!(),
        )
        .keys(&[(N, "U"), (E, "U")])
        .run(|ed, inv| unstage_all(ed, inv.buffer)),
    );
    ed.define_command(
        Command::new(
            "magit-discard",
            External,
            "Throw away the hunk or file at point after a yes: an unstaged change goes back to \
             what is staged, a staged hunk goes from the index and the file, an untracked file \
             is deleted. This cannot be undone.",
            here!(),
        )
        .keys(&[(N, "x"), (E, "k"), (V, "x")])
        .run(|ed, inv| discard(ed, inv.buffer)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: packages/magit#R2
    #[test]
    fn porcelain_v2_status_is_read() {
        let text = "# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0\
                    # branch.ab +2 -1\0\
                    1 .M N... 100644 100644 100644 a a a.txt\0\
                    2 R. N... 100644 100644 100644 a a R100 new name.rs\0old.rs\0\
                    u UU N... 100644 100644 100644 100644 a b c both.txt\0\
                    ? notes with space.txt\0";
        let status = parse_status(text);
        assert_eq!(status.head.as_deref(), Some("main"));
        assert_eq!(status.upstream.as_deref(), Some("origin/main"));
        assert_eq!((status.ahead, status.behind), (2, 1));
        assert_eq!(status.untracked, ["notes with space.txt"]);
        assert_eq!(status.unmerged, ["both.txt"]);
    }

    // spec: packages/magit#R3, packages/magit#R18
    #[test]
    fn the_status_buffer_has_magits_sections() {
        let status = Status {
            head: Some("main".into()),
            oid: Some("abc".into()),
            untracked: vec!["new.txt".into()],
            ..Status::default()
        };
        let unstaged =
            "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-a\n+b\n";
        let recent = "abcdef0\u{1f}abcdef0\u{1f}HEAD -> main\u{1f}First\n";
        let sections = status_sections(&status, unstaged, "", Some(recent), None);
        let rendered = edom_api::section::render(&sections, &Default::default());
        assert_eq!(
            rendered.text,
            "Head:     main First\nUntracked files (1)\nnew.txt\nUnstaged changes (1)\n\
             modified   a.txt  +1 -1…\nRecent commits\nabcdef0 (HEAD -> main) First"
        );
    }

    // spec: packages/magit#R20
    #[test]
    fn unmerged_files_are_listed_and_their_combined_diff_is_no_ones_hunk() {
        let status = Status {
            head: Some("main".into()),
            oid: Some("abc".into()),
            unmerged: vec!["both.txt".into()],
            ..Status::default()
        };
        // git diff lists the unmerged file's combined diff after the file before it.
        let unstaged =
            "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-a\n+b\n\
                        diff --cc both.txt\nindex 1,2..3\n--- a/both.txt\n+++ b/both.txt\n\
                        @@@ -1,1 -1,1 +1,5 @@@\n++<<<<<<< HEAD\n +one\n++=======\n+ two\n\
                        ++>>>>>>> other\n";
        let staged = "* Unmerged path both.txt\n";
        let sections = status_sections(&status, unstaged, staged, None, None);
        let rendered = edom_api::section::render(&sections, &Default::default());
        assert_eq!(
            rendered.text,
            "Head:     main\nUnstaged changes (2)\nunmerged   both.txt\n\
             modified   a.txt  +1 -1…"
        );
        let unstaged = sections
            .iter()
            .find(|s| s.key == "unstaged")
            .expect("the unstaged list");
        assert_eq!(unstaged.children[0].key, "unstaged/unmerged:both.txt");
        assert!(unstaged.children[0].children.is_empty(), "no hunk to stage");
        // The hunk of a.txt is a.txt's alone.
        let Thing::Hunk { patch, .. } = &unstaged.children[1].children[0].thing else {
            panic!("a.txt's hunk");
        };
        assert_eq!(
            patch,
            "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-a\n+b\n"
        );
    }

    // spec: packages/magit#R20
    #[test]
    fn combined_diffs_are_left_out() {
        let text = "diff --cc x\n@@@ -1 -1 +1 @@@\n++y\ndiff --git a/b b/b\n@@ -1 +1 @@\n-p\n+q\n";
        assert_eq!(
            without_combined(text),
            "diff --git a/b b/b\n@@ -1 +1 @@\n-p\n+q\n"
        );
    }
}
