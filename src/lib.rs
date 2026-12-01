//! A porcelain for git in the manner of magit (docs/design/decisions/vc.md), the `magit` package
//! (VC-0013). It was `core/src/vc/git.rs`, `magit.rs`, `blame.rs`, `rebase.rs` and magit's
//! half of `menus.rs`.
//!
//! The views (status, log, diffs, a revision, the stashes, blame), their commands and
//! transients, and interactive rebases are this package's; the views themselves, the jobs
//! that run `git`, the message buffers, the process buffer and the section commands are
//! the `vc` package's, which reads a git view through this package's [`Porcelain`].

mod blame;
mod diff;
mod functions;
mod git;
pub mod kind;
mod magit;
mod menus;
mod rebase;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use edom_api::package::{event, service, Manifest, NativePackage, SettingKind, SettingSpec};
use edom_api::{BufferId, Ed, Value, WireError, NODE_PRECEDENCE};
use edom_vc::section::{Section, Thing};
use edom_vc::{DiffPorcelain, Info, Output, Porcelain, Vc, VcPorcelains, ViewKind};

pub use kind::{GitDiffWhat, GitInfo, GitMessage, GitView, Sequence};

/// The package's name: magit's, whose commands and modes it has.
pub const PACKAGE: &str = "edom-magit";
use edom_vc::{VcBuffer, VcBufferKind, VcBufferService};

/// The layers of the git views (status, log, diffs).
pub const MAGIT_LAYER: &str = "magit";
pub const MAGIT_NORMAL_LAYER: &str = "magit/normal";
pub const MAGIT_EMACS_LAYER: &str = "magit/emacs";
/// The git views' keys in evil's visual state: staging, unstaging and discarding the
/// selected lines of a hunk.
pub const MAGIT_VISUAL_LAYER: &str = "magit/visual";
/// The layers of a buffer an interactive rebase's list of commits is edited in.
pub const GIT_REBASE_LAYER: &str = "git-rebase";
pub const GIT_REBASE_NORMAL_LAYER: &str = "git-rebase/normal";

/// The package's state: interactive rebases being written, by the buffer they are written
/// in.
#[derive(Default)]
pub(crate) struct MagitState {
    pub(crate) todos: HashMap<BufferId, rebase::Todo>,
    /// The number of the last hunk patch written (`EDOM_HUNK-PID-N.patch`, R23).
    pub(crate) next_patch: u64,
    /// The diff arguments the owner last used in each repository this session (R40), and
    /// the commits the region covered in a buffer when the diff menu opened (R47).
    pub(crate) diff: edom_vc::diffview::DiffMemory,
    /// What git is in the middle of in a repository on a host, and the rest of its rebase
    /// list, by git directory, as last looked at through the files service (remote-files
    /// R202): the status reads it from here, as it cannot look at the host itself.
    pub(crate) remote_sequences: HashMap<PathBuf, (Option<crate::Sequence>, String)>,
    /// The git directories on hosts being looked at.
    pub(crate) remote_looking: std::collections::HashSet<PathBuf>,
    /// Rebase lists being written to a host: `C-c C-c` again waits for the first.
    pub(crate) writing: std::collections::HashSet<BufferId>,
}

/// The `magit` package.
pub fn package() -> NativePackage {
    NativePackage {
        manifest: || {
            let mut m = Manifest::new(
                PACKAGE,
                env!("CARGO_PKG_VERSION"),
                "A porcelain for git in the manner of magit: status, log, diffs, blame, rebase",
            );
            // The repositories it shows, and the files it writes there (messages, rebase plans).
            m = m.power(edom_api::package::Power::file(
                "/",
                edom_api::package::Access::Write,
            ));
            m = m.power(edom_api::package::Power::service("focus-layer"));
            // Named edom-magit since decision 0182; the old name works for one version.
            m.formerly = Some("magit");
            m.provides = vec![edom_api::package::Feature::new("magit")
                .settings(&[("magit-diff-refine-hunk", "edom-magit-diff-refine-hunk")])];
            m.depends = vec![edom_vc::PACKAGE];
            m.settings = vec![SettingSpec::new(
                "diff-refine-hunk",
                SettingKind::Or(REFINE_KINDS),
                Value::Bool(true),
                "How much of a diff shows the words that changed within its lines \
                 (magit-diff-refine-hunk): t the hunk at point, all every hunk, false none. \
                 magit's default is none; edom's is the hunk at point. D t toggles it in a \
                 buffer.",
            )];
            m
        },
        enable,
        disable: Some(|ed| ed.vc_remove_porcelain(PACKAGE)),
        on_set: None,
    }
}

/// How the `vc` package reads git's views.
const PORCELAIN: Porcelain = Porcelain {
    package: PACKAGE,
    refresh_steps,
    build,
    first_shown,
    after_read: Some(magit::after_read),
    finish_pending: None,
    default_args: diff::default_args,
    diff: Some(DiffPorcelain {
        refine_setting: diff::REFINE_SETTING,
        context_flag: "-U",
        blob_step: diff::blob_step,
    }),
    visit: Some(visit),
    process_mode: Some(kind::PROCESS_MODE),
};

/// `RET` on a commit, a blame chunk or a stash shows it.
fn visit(ed: &mut Ed, buffer: BufferId, thing: &Thing) -> Option<Result<(), WireError>> {
    let hash = match thing {
        Thing::Commit { hash } | Thing::Blame { hash, .. } => hash.clone(),
        Thing::Stash { name } => name.clone(),
        _ => return None,
    };
    let repo = match ed.vc_view(buffer) {
        Ok(view) => view.repo.clone(),
        Err(error) => return Some(Err(error)),
    };
    Some(ed.vc_open(GitView::Revision { hash }, &repo).map(|_| ()))
}

/// What `magit-diff-refine-hunk` takes: t or false, or `all`.
const REFINE_KINDS: &[SettingKind] = &[SettingKind::Bool, SettingKind::Choice(&["all"])];

fn refresh_steps(ed: &Ed, kind: &ViewKind, repo: &Path, args: &[String]) -> Vec<edom_vc::Step> {
    match kind.get::<GitView>() {
        Some(kind) => git::refresh_steps(ed, kind, repo, args),
        None => Vec::new(),
    }
}

fn build(
    ed: &Ed,
    kind: &ViewKind,
    repo: &Path,
    args: &[String],
    outputs: &[Output],
) -> Result<(Vec<Section>, Info), String> {
    let kind = kind
        .get::<GitView>()
        .ok_or_else(|| "Not a git view".to_owned())?;
    let (mut sections, mut info) = git::build(kind, repo, args, outputs)?;
    if *kind == GitView::Status {
        magit::after_status(ed, &mut sections, &mut info);
    }
    Ok((sections, info.into_info()))
}

/// Where point goes when a view is first shown: blame's line of the file.
fn first_shown(ed: &mut Ed, buffer: BufferId, goto: Option<usize>) {
    use blame::vc_blame_goto;
    if let Some(line) = goto {
        vc_blame_goto(ed, buffer, line);
    }
}

fn enable(ed: &mut Ed) -> Result<(), WireError> {
    ed.set_package_state(MagitState::default());
    edom_vc::define_modes(ed, &kind::MODES)?;

    // A click on the mode line's branch of a git repository shows its status.
    ed.provide::<edom_vc::VcStatusCommand>(|_, head| (!head.jj).then_some("magit-status"))?;
    for layer in [
        MAGIT_LAYER,
        MAGIT_NORMAL_LAYER,
        MAGIT_EMACS_LAYER,
        MAGIT_VISUAL_LAYER,
        GIT_REBASE_LAYER,
        GIT_REBASE_NORMAL_LAYER,
    ] {
        ed.define_layer(layer, NODE_PRECEDENCE);
    }
    // Emacs's names of the keymaps (decision 0125): magit's views share magit-mode-map's.
    ed.alias_layer("magit-mode-map", MAGIT_LAYER);
    ed.alias_layer("git-rebase-mode-map", GIT_REBASE_LAYER);
    git::install(ed);
    magit::install(ed);
    diff::install(ed);
    blame::install(ed);
    rebase::install(ed);
    menus::install(ed);
    ed.vc_add_porcelain(PORCELAIN);
    ed.provide::<service::FocusLayer>(|ed, base, buffer| match base {
        MAGIT_LAYER => Some(ed.vc_kind_of::<GitView>(buffer).is_some()),
        GIT_REBASE_LAYER => Some(magit_ref(ed).todos.contains_key(&buffer)),
        _ => None,
    })?;
    ed.add_hook::<event::KillBuffer>(|ed, buffer| {
        magit_mut(ed).todos.remove(&buffer);
    })?;
    ed.provide::<VcBufferService>(|ed, buffer| {
        magit_ref(ed).todos.get(&buffer).map(|todo| VcBuffer {
            repo: todo.repo.clone(),
            kind: VcBufferKind::Other,
        })
    })?;
    // edom's leader key for version control, `SPC g g` (the owner's init adds the rest of
    // `SPC g`, decision 0035).
    ed.keys(
        edom_api::evil::EVIL_LEADER_LAYER,
        &[("SPC g g", "magit-status")],
    )?;
    functions::define(ed)
}

pub(crate) fn magit_ref<'e>(ed: &'e Ed<'_>) -> &'e MagitState {
    static NONE: std::sync::OnceLock<MagitState> = std::sync::OnceLock::new();
    ed.package_state::<MagitState>()
        .unwrap_or_else(|| NONE.get_or_init(MagitState::default))
}

pub(crate) fn magit_mut<'e>(ed: &'e mut Ed<'_>) -> &'e mut MagitState {
    ed.package_state_or_default::<MagitState>()
}
