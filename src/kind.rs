//! What magit gives the `vc` package: the kinds of its views, what a read of a view found
//! besides its sections, the messages its buffers are written for, and its modes
//! (VC-0013).

use std::path::{Path, PathBuf};

use edom_api::{Ed, WireError};
use edom_vc::{vc_error, Info, Kind, Message, ModeSpec, Side, Step, SECTION_MODE};

/// What a git view shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitView {
    /// Magit's status buffer.
    Status,
    /// `git log --graph` with these arguments (revisions and options).
    Log { args: Vec<String> },
    /// A diff of two trees: the working tree, the index, revisions, a range (magit's diff
    /// buffer).
    Diff { what: GitDiffWhat },
    /// One commit.
    Revision { hash: String },
    /// `git stash list`.
    Stashes,
    /// `git blame` of a file: its lines in chunks, each headed by its commit.
    Blame { path: String },
}

impl Kind for GitView {
    fn package(&self) -> &'static str {
        crate::PACKAGE
    }

    /// magit's names (decision 0097).
    fn mode(&self) -> &'static str {
        match self {
            GitView::Status => "magit-status-mode",
            GitView::Log { .. } => "magit-log-mode",
            GitView::Diff { .. } => "magit-diff-mode",
            GitView::Revision { .. } => "magit-revision-mode",
            GitView::Stashes => "magit-stashes-mode",
            GitView::Blame { .. } => "magit-blame-mode",
        }
    }

    fn slot(&self) -> &'static str {
        match self {
            GitView::Status => "magit",
            GitView::Log { .. } => "magit-log",
            GitView::Diff { .. } => "magit-diff",
            GitView::Revision { .. } => "magit-revision",
            GitView::Stashes => "magit-stashes",
            GitView::Blame { .. } => "magit-blame",
        }
    }

    fn reads_diffs(&self) -> bool {
        matches!(
            self,
            GitView::Status | GitView::Diff { .. } | GitView::Revision { .. }
        )
    }
}

/// What a git diff buffer compares: magit's diff commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitDiffWhat {
    /// `git diff`: the working tree against the index (magit-diff-unstaged).
    Unstaged,
    /// `git diff --cached [REV]`: the index against `HEAD` or `rev` (magit-diff-staged).
    Staged { rev: Option<String> },
    /// `git diff REV`: the working tree against `rev` (magit-diff-working-tree, and a
    /// range of one revision).
    WorkTree { rev: String },
    /// `git diff FROM..TO`, or `FROM...TO` (`symmetric`: from their merge base); an empty
    /// side is `HEAD` (magit-diff-range).
    Range {
        from: String,
        to: String,
        symmetric: bool,
    },
    /// `git diff --no-index -- A B`: two files (magit-diff-paths).
    Paths { a: PathBuf, b: PathBuf },
}

/// What git is in the middle of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sequence {
    Rebase,
    Merge,
    CherryPick,
    Revert,
}

impl Sequence {
    pub fn title(self) -> &'static str {
        match self {
            Sequence::Rebase => "Rebasing",
            Sequence::Merge => "Merging",
            Sequence::CherryPick => "Cherry-picking",
            Sequence::Revert => "Reverting",
        }
    }
}

/// What a read of a git view found besides its sections.
#[derive(Debug, Clone, Default)]
pub struct GitInfo {
    /// The repository's git directory, where patches are written for `git apply`.
    pub git_dir: Option<PathBuf>,
    /// The branch checked out.
    pub branch: Option<String>,
    /// There is no commit yet.
    pub no_head: bool,
    /// The upstream of the branch checked out (`origin/main`).
    pub upstream: Option<String>,
    /// Where the branch checked out is pushed (`origin/main`), if git says.
    pub push: Option<String>,
    /// Local branches.
    pub branches: Vec<String>,
    /// Remote-tracking branches (`origin/main`).
    pub remote_branches: Vec<String>,
    pub tags: Vec<String>,
    /// The remotes.
    pub remotes: Vec<String>,
    /// What is in progress (a rebase, a merge, a cherry-pick, a revert).
    pub sequence: Option<Sequence>,
    /// What the old and the new side of the view's diffs are: vc's [`Info::diff_sides`].
    pub diff_sides: Option<(Side, Side)>,
}

impl GitInfo {
    /// As vc keeps it with the view.
    pub fn into_info(self) -> Info {
        Info {
            diff_sides: self.diff_sides.clone(),
            extra: edom_vc::Payload::new(self),
        }
    }
}

static NO_INFO: GitInfo = GitInfo {
    git_dir: None,
    branch: None,
    no_head: false,
    upstream: None,
    push: None,
    branches: Vec::new(),
    remote_branches: Vec::new(),
    tags: Vec::new(),
    remotes: Vec::new(),
    sequence: None,
    diff_sides: None,
};

/// What a view's read found of git's; nothing for a view magit did not read.
pub fn git_info(info: &Info) -> &GitInfo {
    info.extra.get::<GitInfo>().unwrap_or(&NO_INFO)
}

/// What a git message buffer is written for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitMessage {
    /// `git commit -m`, with `--amend` and the commit menu's arguments.
    Commit { amend: bool, args: Vec<String> },
    /// `git tag -a NAME TARGET -m`, with the tag menu's arguments.
    Tag {
        name: String,
        target: String,
        args: Vec<String>,
    },
}

impl Message for GitMessage {
    fn comment(&self) -> &'static str {
        "#"
    }

    fn draft(&self) -> String {
        match self {
            GitMessage::Commit { amend: true, .. } => "amend".to_owned(),
            GitMessage::Commit { amend: false, .. } => "commit".to_owned(),
            GitMessage::Tag { name, .. } => format!("tag {name}"),
        }
    }

    fn finish(
        &self,
        ed: &Ed,
        repo: &Path,
        message: &str,
    ) -> Result<(Vec<Step>, &'static str), WireError> {
        match self {
            GitMessage::Commit { amend, args: extra } => {
                if message.is_empty() {
                    return Err(vc_error("Aborting commit due to empty commit message"));
                }
                let mut args: Vec<String> = vec!["commit".into(), "--cleanup=whitespace".into()];
                if *amend {
                    args.push("--amend".into());
                }
                args.extend(extra.iter().cloned());
                args.push("-m".into());
                args.push(message.to_owned());
                Ok((vec![edom_vc::git_step(ed, repo, args)], "Committed"))
            }
            GitMessage::Tag {
                name,
                target,
                args: extra,
            } => {
                if message.is_empty() {
                    return Err(vc_error("No tag message"));
                }
                let mut args: Vec<String> = vec!["tag".into(), "-a".into()];
                args.extend(extra.iter().cloned());
                args.extend([
                    name.clone(),
                    target.clone(),
                    "-m".into(),
                    message.to_owned(),
                ]);
                Ok((vec![edom_vc::git_step(ed, repo, args)], "Tagged"))
            }
        }
    }
}

/// The parent of magit's modes.
pub const MAGIT_MODE: &str = "magit-mode";
/// The process view's mode while magit is enabled (vc's [`edom_vc::ProcessView`]).
pub const PROCESS_MODE: &str = "magit-process-mode";

/// The major modes of the git views (decision 0097), under magit's names: each derives from
/// `magit-mode`, which derives from vc's `magit-section-mode`, so hooks such as
/// `magit-status-mode-hook` run.
pub const MODES: [ModeSpec; 8] = [
    (MAGIT_MODE, SECTION_MODE, "Magit", "The parent of the modes of git's views (magit's)."),
    ("magit-status-mode", MAGIT_MODE, "Magit", "The mode of a repository's status: what changed, what is staged, the stashes, the recent commits (magit-status)."),
    ("magit-log-mode", MAGIT_MODE, "Magit Log", "The mode of git's log, with its graph."),
    ("magit-diff-mode", MAGIT_MODE, "Magit Diff", "The mode of a diff of the working tree or of the index."),
    ("magit-revision-mode", "magit-diff-mode", "Magit Rev", "The mode of one commit: its message and its diff."),
    ("magit-stashes-mode", MAGIT_MODE, "Magit Stashes", "The mode of the list of stashes."),
    ("magit-blame-mode", MAGIT_MODE, "Magit Blame", "The mode of a file's blame: its lines in chunks, each headed by its commit (a buffer of its own, where magit's blame is a minor mode of the file's buffer)."),
    (PROCESS_MODE, MAGIT_MODE, "Magit Process", "The mode of what the porcelains ran that changed something, and what it printed."),
];

#[cfg(test)]
mod tests {
    use super::*;
    use edom_vc::ViewKind;

    #[test]
    fn only_views_of_diffs_take_diff_arguments() {
        assert!(ViewKind::new(GitView::Status).reads_diffs());
        assert!(!ViewKind::new(GitView::Log { args: Vec::new() }).reads_diffs());
    }
}
