//! magit's diff views (decision 0171, VC-0023; spec/packages/vc.md R66 to R73, magit.md
//! R39 to R48): the diff menus and their arguments, ranges, refinement, context, the
//! diffstat, visiting a line in its side, staging and reversing from a diff buffer, a
//! log's region. Scripted git checks what reaches git; the real git, on temporary
//! repositories, checks what it does. A test that needs a program it cannot find says
//! so and passes. Moved from vc's tests (VC-0013).

use edom_api::host::Host;
use edom_core::{
    Editor, FakeRun, KeyOutcome, MemFs, MemProcesses, Op, ProcessCommand, TxnSource, Value,
};
use edom_example_config as example_config;
use edom_test_support::{keys, type_str};
use edom_vc::Vc;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Answer the open prompt with `answer`, in place of what its input starts with; what the
/// last key did.
fn answer(ed: &mut Editor, answer: &str) -> KeyOutcome {
    let mb = ed.minibuffer_buffer().expect("a prompt is open");
    let len = ed.buffer(mb).unwrap().len_chars() as u64;
    ed.apply_ops(
        mb,
        &[Op::Delete { start: 0, end: len }],
        TxnSource::User,
        None,
    )
    .unwrap();
    type_str(ed, answer);
    keys(ed, "RET")
}

/// What a key's failure said, or else the message.
fn said(ed: &Editor, outcome: &KeyOutcome) -> String {
    match outcome {
        KeyOutcome::Failed { error, .. } => error.message.clone(),
        _ => ed.message().unwrap_or_default().to_owned(),
    }
}

fn prompt(ed: &Editor) -> String {
    ed.minibuffer()
        .map(|m| m.prompt().to_owned())
        .unwrap_or_else(|| format!("(no prompt; message {:?})", ed.message()))
}

/// Poll until no job runs and `done` holds (a refinement arrives on a thread of its own).
fn settle_until(ed: &mut Editor, done: impl Fn(&mut Editor) -> bool) {
    let started = Instant::now();
    loop {
        ed.poll_background();
        if !ed.api().vc_busy() {
            ed.poll_background();
            if !ed.api().vc_busy() && done(ed) {
                return;
            }
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "timed out waiting for git or jj"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn settle(ed: &mut Editor) {
    settle_until(ed, |_| true);
}

fn line_at_point(ed: &Editor) -> String {
    let b = ed.buffer(ed.current_buffer()).unwrap();
    let line = b.line_of(b.point());
    b.substring(b.line_start(line), b.line_end(line)).unwrap()
}

/// The line point is on, counted from 1.
fn line_number(ed: &Editor) -> usize {
    let b = ed.buffer(ed.current_buffer()).unwrap();
    b.line_of(b.point()) + 1
}

/// Put point at the start of the first line containing `needle`.
fn goto(ed: &mut Editor, needle: &str) {
    let id = ed.current_buffer();
    let b = ed.buffer(id).unwrap();
    let line = b
        .text()
        .lines()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no line with {needle:?} in\n{}", b.text()));
    let pos = b.line_start(line);
    ed.set_point(id, pos).unwrap();
}

fn name(ed: &Editor) -> String {
    ed.buffer_name(ed.current_buffer()).unwrap_or("").to_owned()
}

/// The face at the first occurrence of `needle` in the current buffer.
fn face_at(ed: &Editor, needle: &str) -> Option<String> {
    let b = ed.buffer(ed.current_buffer()).unwrap();
    let text = b.text();
    let byte = text.find(needle)?;
    let pos = text[..byte].chars().count();
    match b.prop_at(pos, "face") {
        Some(Value::Str(face)) => Some(face.clone()),
        _ => None,
    }
}

/// The current view's arguments.
fn view_args(ed: &mut Editor) -> Vec<String> {
    let buffer = ed.current_buffer();
    ed.api()
        .vc_view(buffer)
        .map(|v| v.args.clone())
        .unwrap_or_default()
}

// ----- scripted git ---------------------------------------------------------------------------------

const TWO_HUNKS: &str = "diff --git a/a.txt b/a.txt\nindex 1..2 100644\n--- a/a.txt\n+++ b/a.txt\n\
                         @@ -1 +1 @@\n-one\n+ONE\n@@ -10 +10 @@\n-ten\n+TEN\n";

/// git's arguments after its options every run has (`edom_vc::GIT_OPTIONS`).
fn git_sub(command: &ProcessCommand) -> Vec<String> {
    command
        .args
        .iter()
        .skip(edom_vc::GIT_OPTIONS.len())
        .cloned()
        .collect()
}

fn spawned_git(processes: &MemProcesses, sub: &str) -> Vec<Vec<String>> {
    processes
        .spawned()
        .iter()
        .map(git_sub)
        .filter(|a| a.first().is_some_and(|s| s == sub))
        .collect()
}

fn scripted() -> (Editor, Arc<MemProcesses>) {
    scripted_with(TWO_HUNKS)
}

/// [`scripted`] with `git diff` printing `diff`.
fn scripted_with(diff: &'static str) -> (Editor, Arc<MemProcesses>) {
    let fs = Arc::new(MemFs::new());
    fs.set_home_dir("/home/me");
    fs.add_dir("/home/me/proj/.git");
    fs.add_file("/home/me/proj/a.txt", "ONE\n");
    let processes = Arc::new(MemProcesses::new());
    processes.program("git", move |command| {
        let sub = git_sub(command);
        match sub.first().map(String::as_str) {
            Some("status") => FakeRun::prints(
                "# branch.oid abc\0# branch.head main\0\
                 1 .M N... 100644 100644 100644 a a a.txt\0",
            ),
            Some("diff") if sub.iter().any(|a| a == "--cached") => FakeRun::prints(""),
            Some("diff") => FakeRun::prints(diff),
            Some("rev-parse") => FakeRun::prints("/home/me/proj/.git\n"),
            _ => FakeRun::prints(""),
        }
    });
    let mut ed = example_config::editor_with(crate::packages());
    ed.set_file_system(fs);
    ed.set_process_runner(processes.clone());
    ed.set_evil(true);
    ed.trust_directory(Path::new("/home/me/proj"), false)
        .unwrap();
    ed.open_file("/home/me/proj/a.txt").unwrap();
    (ed, processes)
}

/// The diff menu's arguments reach git as git's options; the files it is limited to come
/// after `--`, a name that looks like an option among them; an argument git would take as
/// another option never reaches it; with no git, the diff says so.
// spec: packages/magit#R39, packages/magit#R41, packages/magit#R43
#[test]
fn the_menus_arguments_reach_git_and_files_come_after_the_separator() {
    let (mut ed, processes) = scripted();
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    keys(&mut ed, "d");
    assert_eq!(ed.transient_menu(), Some("magit-diff"));
    keys(&mut ed, "- w");
    keys(&mut ed, "- -");
    answer(&mut ed, "a.txt,-x");
    keys(&mut ed, "- A");
    answer(&mut ed, "--output=/tmp/owned");
    keys(&mut ed, "u");
    settle(&mut ed);
    assert_eq!(name(&ed), "magit-diff: proj");
    let diffs = spawned_git(&processes, "diff");
    let last = diffs.last().expect("a git diff");
    assert!(last.iter().any(|a| a == "--ignore-all-space"), "{last:?}");
    assert!(!last.iter().any(|a| a.contains("--output")), "{last:?}");
    let separator = last.iter().position(|a| a == "--").expect("--");
    assert_eq!(&last[separator + 1..], ["a.txt", "-x"]);
    assert_eq!(
        ed.text().lines().next(),
        Some("Unstaged changes in a.txt, -x")
    );

    // No git: the diff says so.
    processes.remove_program("git");
    keys(&mut ed, "g r");
    settle(&mut ed);
    assert_eq!(ed.message(), Some("There is no git on PATH"));
}

// ----- real git -------------------------------------------------------------------------------------

fn have(program: &str) -> bool {
    let found = Command::new(program)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !found {
        edom_test_support::skip(program, &format!("there is no {program} on PATH"));
    }
    found
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("edom-vc-diffs-{}-{n}-{tag}", std::process::id()));
        std::fs::create_dir(&path).expect("a fresh temporary directory");
        TempDir(path.canonicalize().expect("the directory exists"))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn quiet_env(dir: &TempDir) -> Vec<(String, String)> {
    let config = dir.path("jj-config.toml");
    std::fs::write(
        &config,
        "[user]\nname = \"Test\"\nemail = \"test@example.com\"\n",
    )
    .unwrap();
    vec![
        ("JJ_CONFIG".into(), config.display().to_string()),
        ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ("GIT_AUTHOR_NAME".into(), "Test".into()),
        ("GIT_AUTHOR_EMAIL".into(), "test@example.com".into()),
        ("GIT_COMMITTER_NAME".into(), "Test".into()),
        ("GIT_COMMITTER_EMAIL".into(), "test@example.com".into()),
    ]
}

fn run(env: &[(String, String)], dir: &Path, program: &str, args: &[&str]) -> String {
    let out = Command::new(program)
        .args(args)
        .current_dir(dir)
        .envs(env.iter().map(|(a, b)| (a, b)))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn real_editor(env: &[(String, String)], file: &Path) -> Editor {
    let mut ed = example_config::editor_with(crate::packages());
    for (name, value) in env {
        ed.api().set_vc_env(name.clone(), value.clone());
    }
    ed.set_evil(true);
    ed.trust_directory(file.parent().unwrap(), false).unwrap();
    ed.open_file(file).unwrap();
    ed
}

struct Git {
    env: Vec<(String, String)>,
    repo: PathBuf,
}

impl Git {
    fn new(dir: &TempDir) -> Git {
        let env = quiet_env(dir);
        let repo = dir.path("repo");
        std::fs::create_dir(&repo).unwrap();
        let git = Git { env, repo };
        git.run(&["init", "-q", "-b", "main"]);
        git
    }

    fn run(&self, args: &[&str]) -> String {
        run(&self.env, &self.repo, "git", args)
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.repo.join(file), text).unwrap();
    }

    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.repo.join(file)).unwrap()
    }

    fn commit(&self, file: &str, text: &str, subject: &str) {
        self.write(file, text);
        self.run(&["add", file]);
        self.run(&["commit", "-q", "-m", subject]);
    }

    /// main with a.txt; feature with a.txt changed and b.txt; main checked out with a.txt
    /// changed in the working tree.
    fn two_branches(&self) {
        self.commit("a.txt", "one\ntwo\nthree\n", "First");
        self.run(&["checkout", "-q", "-b", "feature"]);
        self.commit("a.txt", "one\nTWO\nthree\n", "Second");
        self.commit("b.txt", "bee\n", "Third");
        self.run(&["checkout", "-q", "main"]);
        self.write("a.txt", "one\ntwo\nthree\nfour\n");
    }
}

/// `d r` reads `A..B`, `A...B` and one revision (the working tree against it); the menu's
/// arguments are the diff's and the repository's for the next `d`; a range that is not one
/// or names an option is refused before git runs; a revision git does not know is the
/// view's error.
// spec: packages/magit#R39, packages/magit#R40, packages/magit#R42, packages/magit#R43, packages/magit#R44, packages/vc#R68, packages/vc#R72
#[test]
fn ranges_are_read_in_magits_forms_and_the_arguments_are_kept_per_repository() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("ranges");
    let git = Git::new(&dir);
    git.two_branches();
    let mut ed = real_editor(&git.env, &git.repo.join("a.txt"));
    keys(&mut ed, "SPC g g");
    settle(&mut ed);

    keys(&mut ed, "d");
    keys(&mut ed, "- U");
    answer(&mut ed, "1");
    keys(&mut ed, "r");
    settle(&mut ed);
    assert_eq!(prompt(&ed), "Range to compare: ");
    let offered: Vec<String> = ed
        .minibuffer()
        .unwrap()
        .candidates()
        .iter()
        .map(|c| c.text.clone())
        .collect();
    assert!(offered.iter().any(|c| c == "feature"), "{offered:?}");
    answer(&mut ed, "main..feature");
    settle(&mut ed);
    assert_eq!(name(&ed), "magit-diff: repo");
    let text = ed.text();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "Changes from main to feature");
    assert_eq!(lines[1], "2 files changed, 2 insertions(+), 1 deletion(-)");
    assert!(text.contains("+TWO") && text.contains("+bee"), "{text}");
    assert!(view_args(&mut ed).iter().any(|a| a == "-U1"));

    // The diff buffer's `d` starts with its arguments; A...B is from the merge base.
    keys(&mut ed, "d");
    assert!(ed.transient_values().iter().any(|a| a == "-U1"));
    keys(&mut ed, "r");
    settle(&mut ed);
    answer(&mut ed, "main...feature");
    settle(&mut ed);
    assert_eq!(
        ed.text().lines().next(),
        Some("Changes on feature since it forked from main")
    );

    // One revision: the working tree against it.
    keys(&mut ed, "d r");
    settle(&mut ed);
    answer(&mut ed, "HEAD");
    settle(&mut ed);
    assert_eq!(
        ed.text().lines().next(),
        Some("Changes from HEAD to the working tree")
    );
    assert!(ed.text().contains("+four"), "{}", ed.text());

    // The status's `d` starts with the repository's arguments too.
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    keys(&mut ed, "d");
    assert!(ed.transient_values().iter().any(|a| a == "-U1"));
    keys(&mut ed, "q");

    // Not ranges, and names that would be options: refused, and no diff is read.
    for (bad, why) in [
        ("a..b..c", "Not a range: a..b..c"),
        ("--output=/tmp/x", "Not a name: --output=/tmp/x"),
        ("main..-p", "Not a name: -p"),
    ] {
        keys(&mut ed, "d r");
        settle(&mut ed);
        let outcome = answer(&mut ed, bad);
        assert_eq!(said(&ed, &outcome), why);
        if ed.minibuffer().is_some() {
            keys(&mut ed, "C-g");
        }
    }

    // A revision git does not know: the view says what git said.
    keys(&mut ed, "d r");
    settle(&mut ed);
    answer(&mut ed, "nosuch..main");
    settle(&mut ed);
    assert_eq!(name(&ed), "magit-diff: repo");
    assert!(ed.text().contains("nosuch"), "{}", ed.text());
}

/// The words that changed are refined on the hunk at point, as magit-diff-refine-hunk's t;
/// `D t` turns it off; `all` refines every hunk; `+`, `=` and `0` change the context.
// spec: packages/vc#R69, packages/vc#R70, packages/vc#R71, packages/magit#R39, packages/magit#R48
#[test]
fn refinement_follows_point_and_context_changes_on_a_real_repository() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("refine");
    let git = Git::new(&dir);
    let lines: Vec<String> = (1..=12).map(|n| format!("line {n}")).collect();
    let mut before = lines.clone();
    before[5] = "let x = old_name(1);".to_owned();
    git.commit("a.txt", &(before.join("\n") + "\n"), "First");
    let mut after = before.clone();
    after[5] = "let x = new_name(1);".to_owned();
    git.write("a.txt", &(after.join("\n") + "\n"));
    let mut ed = real_editor(&git.env, &git.repo.join("a.txt"));
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    keys(&mut ed, "d u");
    let diff = ed.current_buffer();
    settle_until(&mut ed, |ed| {
        !ed.api().vc_view(diff).unwrap().refinements.is_empty()
    });
    // Away from the hunk, nothing is refined; on it, the changed words are.
    goto(&mut ed, "Unstaged changes");
    keys(&mut ed, "j k");
    assert_eq!(face_at(&ed, "new_name").as_deref(), Some("diff-added"));
    goto(&mut ed, "+let x");
    keys(&mut ed, "j k");
    assert_eq!(
        face_at(&ed, "new_name").as_deref(),
        Some("diff-refine-added")
    );
    assert_eq!(
        face_at(&ed, "old_name").as_deref(),
        Some("diff-refine-removed")
    );
    assert_eq!(face_at(&ed, "let x = new").as_deref(), Some("diff-added"));

    // D t: off in this buffer.
    keys(&mut ed, "D t");
    assert_eq!(face_at(&ed, "new_name").as_deref(), Some("diff-added"));
    assert_eq!(ed.message(), Some("Hunk refinement off"));

    // Every hunk, by the setting, where the buffer has no toggle of its own: drawn wherever
    // point is.
    ed.api()
        .set_setting("edom-magit-diff-refine-hunk", Value::Str("all".into()))
        .unwrap();
    ed.api().vc_view_mut(diff).unwrap().refine = None;
    keys(&mut ed, "g r");
    settle_until(&mut ed, |ed| {
        !ed.api().vc_view(diff).unwrap().refinements.is_empty()
    });
    goto(&mut ed, "Unstaged changes");
    keys(&mut ed, "j k");
    assert_eq!(
        face_at(&ed, "new_name").as_deref(),
        Some("diff-refine-added")
    );

    // Context: 3 lines by default; + shows 4, = 3 again, 0 git's default.
    assert!(!ed.text().contains("\n line 2\n"), "{}", ed.text());
    keys(&mut ed, "+");
    settle(&mut ed);
    assert!(view_args(&mut ed).iter().any(|a| a == "-U4"));
    assert!(ed.text().contains("\n line 2\n"), "{}", ed.text());
    keys(&mut ed, "=");
    settle(&mut ed);
    assert!(view_args(&mut ed).iter().any(|a| a == "-U3"));
    assert!(!ed.text().contains("\n line 2\n"), "{}", ed.text());
    keys(&mut ed, "+ 0");
    settle(&mut ed);
    assert!(!view_args(&mut ed).iter().any(|a| a.starts_with("-U")));
}

/// `s`, `u` and `x` act on the hunks of the unstaged and staged diff buffers as in the
/// status; on a committed diff `s` and `x` are refused, `a` applies a hunk to the working
/// tree, `-` reverses one after a yes, and `u` reverses it in the index.
// spec: packages/magit#R46
#[test]
fn staging_applying_and_reversing_from_diff_buffers_on_a_real_repository() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("stage");
    let git = Git::new(&dir);
    git.two_branches();
    let mut ed = real_editor(&git.env, &git.repo.join("a.txt"));
    keys(&mut ed, "SPC g g");
    settle(&mut ed);

    keys(&mut ed, "d u");
    settle(&mut ed);
    goto(&mut ed, "+four");
    keys(&mut ed, "s");
    settle(&mut ed);
    assert!(git.run(&["diff", "--cached"]).contains("+four"));
    keys(&mut ed, "d s");
    settle(&mut ed);
    assert_eq!(ed.text().lines().next(), Some("Staged changes"));
    goto(&mut ed, "+four");
    keys(&mut ed, "u");
    settle(&mut ed);
    assert!(git.run(&["diff", "--cached"]).is_empty());
    keys(&mut ed, "d u");
    settle(&mut ed);
    goto(&mut ed, "+four");
    keys(&mut ed, "x");
    assert_eq!(prompt(&ed), "Discard hunk of a.txt? (yes or no) ");
    answer(&mut ed, "yes");
    settle(&mut ed);
    assert_eq!(git.read("a.txt"), "one\ntwo\nthree\n");

    // A committed diff.
    keys(&mut ed, "d r");
    settle(&mut ed);
    answer(&mut ed, "main..feature");
    settle(&mut ed);
    goto(&mut ed, "+TWO");
    let outcome = keys(&mut ed, "s");
    assert_eq!(said(&ed, &outcome), "Cannot stage committed changes");
    let outcome = keys(&mut ed, "x");
    assert!(said(&ed, &outcome).starts_with("Cannot discard committed changes"));
    keys(&mut ed, "a");
    settle(&mut ed);
    assert_eq!(git.read("a.txt"), "one\nTWO\nthree\n");
    goto(&mut ed, "+TWO");
    keys(&mut ed, "-");
    assert_eq!(prompt(&ed), "Reverse hunk of a.txt? (yes or no) ");
    answer(&mut ed, "yes");
    settle(&mut ed);
    assert_eq!(git.read("a.txt"), "one\ntwo\nthree\n");
    // u: the commit's change taken out of the index (magit-unstage-committed).
    goto(&mut ed, "+TWO");
    git.run(&["checkout", "-q", "feature"]);
    keys(&mut ed, "u");
    settle(&mut ed);
    assert!(git.run(&["diff", "--cached"]).contains("-TWO"));
}

/// `RET` on a line of a hunk visits it in its side: the working tree's file for an
/// unstaged diff; a revision's copy for a committed one, the old revision's for a removed
/// line; `C-RET` the working tree's; `g d` jumps between the diffstat and the diff.
// spec: packages/vc#R66, packages/vc#R67, packages/vc#R68
#[test]
fn visiting_a_line_goes_to_its_side_on_a_real_repository() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("visit");
    let git = Git::new(&dir);
    git.two_branches();
    let mut ed = real_editor(&git.env, &git.repo.join("a.txt"));
    keys(&mut ed, "SPC g g");
    settle(&mut ed);

    keys(&mut ed, "d u");
    settle(&mut ed);
    goto(&mut ed, "+four");
    keys(&mut ed, "RET");
    settle(&mut ed);
    assert_eq!(name(&ed), "a.txt");
    assert_eq!(line_number(&ed), 4);

    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    keys(&mut ed, "d r");
    settle(&mut ed);
    answer(&mut ed, "main..feature");
    settle(&mut ed);
    let diff = ed.current_buffer();
    goto(&mut ed, "-two");
    keys(&mut ed, "RET");
    settle(&mut ed);
    assert_eq!(name(&ed), "a.txt.~main~");
    assert_eq!(line_at_point(&ed), "two");
    assert!(ed.buffer(ed.current_buffer()).unwrap().is_read_only());

    ed.switch_to_buffer(diff).unwrap();
    goto(&mut ed, "+TWO");
    keys(&mut ed, "RET");
    settle(&mut ed);
    assert_eq!(name(&ed), "a.txt.~feature~");
    assert_eq!(line_at_point(&ed), "TWO");

    ed.switch_to_buffer(diff).unwrap();
    goto(&mut ed, "+TWO");
    keys(&mut ed, "C-RET");
    settle(&mut ed);
    assert_eq!(name(&ed), "a.txt");
    assert_eq!(line_number(&ed), 2);

    // The diffstat and the diff.
    ed.switch_to_buffer(diff).unwrap();
    goto(&mut ed, " b.txt ");
    keys(&mut ed, "g d");
    assert!(
        line_at_point(&ed).starts_with("new file   b.txt"),
        "{}",
        line_at_point(&ed)
    );
    keys(&mut ed, "g d");
    assert!(line_at_point(&ed).starts_with("2 files changed"));
}

/// In a log, the region over two commits is the range `d r` and `d d` show, oldest to
/// newest.
// spec: packages/magit#R47, packages/magit#R45
#[test]
fn a_logs_region_is_the_range_on_a_real_repository() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("region");
    let git = Git::new(&dir);
    git.commit("a.txt", "one\n", "First");
    git.commit("a.txt", "one\ntwo\n", "Second");
    git.commit("a.txt", "one\ntwo\nthree\n", "Third");
    let old = git.run(&["rev-parse", "HEAD~2"]).trim().to_owned();
    let new = git.run(&["rev-parse", "HEAD~1"]).trim().to_owned();
    let mut ed = real_editor(&git.env, &git.repo.join("a.txt"));
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    keys(&mut ed, "l l");
    settle(&mut ed);
    goto(&mut ed, "Second");
    keys(&mut ed, "V j");
    keys(&mut ed, "d");
    assert_eq!(ed.transient_menu(), Some("magit-diff"));
    keys(&mut ed, "r");
    settle(&mut ed);
    assert_eq!(
        ed.text().lines().next(),
        Some(format!("Changes from {old} to {new}").as_str())
    );
    assert!(ed.text().contains("+two") && !ed.text().contains("+three"));
}

/// A diff of more lines than the bound starts with its files folded.
// spec: packages/vc#R73
#[test]
fn a_huge_diff_starts_folded_on_a_real_repository() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("huge");
    let git = Git::new(&dir);
    let text: String = (0..6000).map(|n| format!("{n}\n")).collect();
    git.commit("big.txt", &text, "Big");
    git.write("big.txt", &text.replace('\n', "x\n"));
    let mut ed = real_editor(&git.env, &git.repo.join("big.txt"));
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    keys(&mut ed, "d u");
    settle(&mut ed);
    let shown = ed.text();
    assert!(shown.lines().count() < 10, "{shown}");
    assert!(shown.contains("big.txt  +6000 -6000…"), "{shown}");
    goto(&mut ed, "modified");
    keys(&mut ed, "TAB");
    assert!(ed.text().lines().count() > 6000);
}

/// A hunk of a file with CRLF line ends is staged with its carriage returns, and so with
/// whitespace ignored (`-w`), which never rewrites the file's line ends (R76).
// spec: packages/vc#R76
#[test]
fn a_crlf_files_hunk_is_staged_whole_on_a_real_repository() {
    use edom_vc::diffview::VcDiff;
    if !have("git") {
        return;
    }
    let dir = TempDir::new("crlf");
    let git = Git::new(&dir);
    git.commit("w.txt", "one\r\ntwo\r\nthree\r\n", "First");
    git.write("w.txt", "one\r\nTWO\r\nthree\r\n");
    let mut ed = real_editor(&git.env, &git.repo.join("w.txt"));
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    keys(&mut ed, "d u");
    settle(&mut ed);
    let diff = ed.current_buffer();
    goto(&mut ed, "+TWO");
    keys(&mut ed, "s");
    settle(&mut ed);
    assert_eq!(git.run(&["show", ":w.txt"]), "one\r\nTWO\r\nthree\r\n");

    // With whitespace ignored.
    git.run(&["reset", "-q"]);
    ed.switch_to_buffer(diff).unwrap();
    ed.api()
        .vc_diff_set_args(diff, vec!["--ignore-all-space".to_owned()])
        .unwrap();
    settle(&mut ed);
    goto(&mut ed, "+TWO");
    keys(&mut ed, "s");
    settle(&mut ed);
    assert_eq!(git.run(&["show", ":w.txt"]), "one\r\nTWO\r\nthree\r\n");
}

/// The copy of a revision that is not a full commit id is read again when asked for
/// again: `PATH.~HEAD~` after a commit shows the new `HEAD` (R78).
// spec: packages/vc#R78
#[test]
fn a_copy_of_head_is_read_again_after_a_commit_on_a_real_repository() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("stale");
    let git = Git::new(&dir);
    git.commit("a.txt", "one\ntwo\nthree\n", "First");
    git.write("a.txt", "one\nTWO\nthree\n");
    git.run(&["add", "a.txt"]);
    let mut ed = real_editor(&git.env, &git.repo.join("a.txt"));
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    keys(&mut ed, "d s");
    settle(&mut ed);
    let diff = ed.current_buffer();
    goto(&mut ed, "-two");
    keys(&mut ed, "RET");
    settle(&mut ed);
    assert_eq!(name(&ed), "a.txt.~HEAD~");
    assert_eq!(line_at_point(&ed), "two");
    let copy = ed.current_buffer();

    // HEAD moves on; the same copy, asked for again, is of the new HEAD.
    git.run(&["commit", "-q", "-m", "Second"]);
    git.write("a.txt", "one\nZWEI\nthree\n");
    git.run(&["add", "a.txt"]);
    ed.switch_to_buffer(diff).unwrap();
    keys(&mut ed, "g r");
    settle(&mut ed);
    goto(&mut ed, "-TWO");
    keys(&mut ed, "RET");
    settle(&mut ed);
    assert_eq!(name(&ed), "a.txt.~HEAD~");
    assert_eq!(ed.current_buffer(), copy, "the same buffer");
    assert_eq!(line_at_point(&ed), "TWO");
    assert!(!ed.text().contains("two"), "{}", ed.text());
}

/// A copy read after the owner left the buffer it was asked from is made but not shown,
/// and the echo area says it is ready (R79).
// spec: packages/vc#R79
#[test]
fn a_late_copy_does_not_take_the_window_on_a_real_repository() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("late");
    let git = Git::new(&dir);
    git.two_branches();
    let mut ed = real_editor(&git.env, &git.repo.join("a.txt"));
    let file = ed.current_buffer();
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    keys(&mut ed, "d r");
    settle(&mut ed);
    answer(&mut ed, "main..feature");
    settle(&mut ed);
    goto(&mut ed, "-two");
    keys(&mut ed, "RET");
    // The owner goes elsewhere before git answers.
    ed.switch_to_buffer(file).unwrap();
    settle(&mut ed);
    assert_eq!(ed.current_buffer(), file);
    assert_eq!(ed.message(), Some("a.txt.~main~ is ready"));
    assert!(ed
        .buffers()
        .into_iter()
        .any(|b| ed.buffer_name(b) == Some("a.txt.~main~")));
}

/// The failure paths of the diff views: a revision named like an option, a path outside
/// the repository, a context change outside a diff.
// spec: packages/vc#R47, packages/vc#R66, packages/vc#R67, packages/vc#R69
#[test]
fn the_diff_views_refuse_what_they_cannot_show() {
    use edom_vc::diffview::{ContextChange, VcDiff};
    let (mut ed, processes) = scripted();
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    keys(&mut ed, "d u");
    settle(&mut ed);
    let diff = ed.current_buffer();
    let spawned = processes.spawned().len();
    let refused = ed
        .api()
        .vc_visit_blob(diff, Some("-x".to_owned()), "a.txt".to_owned(), None)
        .unwrap_err();
    assert_eq!(refused.message, "Not a name: -x");
    let refused = ed
        .api()
        .vc_visit_blob(
            diff,
            Some("HEAD".to_owned()),
            "../etc/passwd".to_owned(),
            None,
        )
        .unwrap_err();
    assert!(
        refused.message.starts_with("Path outside the repository"),
        "{refused}"
    );
    assert_eq!(processes.spawned().len(), spawned, "no git ran");
    keys(&mut ed, "l l");
    settle(&mut ed);
    let log = ed.current_buffer();
    let refused = ed
        .api()
        .vc_diff_context(log, ContextChange::More(1))
        .unwrap_err();
    assert_eq!(refused.message, "Not a buffer of diffs");

    // A diff whose path leaves the repository: RET visits nothing.
    let (mut ed, _) = scripted_with(
        "diff --git a/../out.txt b/../out.txt\n--- a/../out.txt\n+++ b/../out.txt\n\
         @@ -1 +1 @@\n-x\n+y\n",
    );
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    keys(&mut ed, "d u");
    settle(&mut ed);
    goto(&mut ed, "+y");
    let outcome = keys(&mut ed, "RET");
    assert!(
        said(&ed, &outcome).starts_with("Path outside the repository"),
        "{}",
        said(&ed, &outcome)
    );
    assert!(name(&ed).starts_with("magit-diff"), "{}", name(&ed));
}
