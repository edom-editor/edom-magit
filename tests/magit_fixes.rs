//! magit's rules added by the specification's hardening pass (spec/packages/magit.md, R20 to
//! R32): unmerged files, the diffs' prefixes, the limit of the commits not pushed, one patch
//! file per `git apply`, one rebase list per repository, the `--root` fallback, merges in an
//! interactive rebase, answers that start with `-`, and blame's arguments and line. Scripted
//! git (MemProcesses) checks what is run; the real git, on temporary repositories, checks
//! what it does. A test that needs a program it cannot find says so and passes.

use edom_example_config as example_config;

use edom_api::host::Host;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use edom_core::{Editor, FakeRun, KeyOutcome, MemFs, MemProcesses, Op, ProcessCommand, TxnSource};
use edom_test_support::{keys, type_str};
use edom_vc::Vc;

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

fn settle_releasing(ed: &mut Editor, processes: Option<&MemProcesses>) {
    let started = Instant::now();
    loop {
        if let Some(processes) = processes {
            processes.release();
        }
        ed.poll_background();
        if !ed.api().vc_busy() {
            ed.poll_background();
            if !ed.api().vc_busy() {
                return;
            }
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "timed out waiting for git"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn settle(ed: &mut Editor) {
    settle_releasing(ed, None);
}

fn line_at_point(ed: &Editor) -> String {
    let b = ed.buffer(ed.current_buffer()).unwrap();
    let line = b.line_of(b.point());
    b.substring(b.line_start(line), b.line_end(line)).unwrap()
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

// ----- scripted git -------------------------------------------------------------------------------

const TWO_HUNKS: &str = "diff --git a/a.txt b/a.txt\nindex 1..2 100644\n--- a/a.txt\n+++ b/a.txt\n\
                         @@ -1 +1 @@\n-one\n+ONE\n@@ -10 +10 @@\n-ten\n+TEN\n";

const RECENT: &str =
    "abcdef0123456789abcdef0123456789abcdef01\u{1f}abcdef0\u{1f}HEAD -> main\u{1f}First\n";

/// An editor on `/home/me/proj` (a.txt, its git directory) with `git` scripted by `script`,
/// which is asked first and answers `None` to leave a command to the defaults: a status
/// with a.txt modified and an upstream, its two hunks, one recent commit.
fn scripted(
    script: impl Fn(&[String]) -> Option<FakeRun> + Send + Sync + 'static,
) -> (Editor, Arc<MemFs>, Arc<MemProcesses>) {
    let fs = Arc::new(MemFs::new());
    fs.set_home_dir("/home/me");
    fs.add_dir("/home/me/proj/.git");
    fs.add_file("/home/me/proj/a.txt", "ONE\n");
    let processes = Arc::new(MemProcesses::new());
    processes.program("git", move |command| {
        let sub = git_sub(command);
        if let Some(run) = script(&sub) {
            return run;
        }
        match sub.first().map(String::as_str) {
            Some("status") => FakeRun::prints(
                "# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0\
                 # branch.ab +1 -0\0\
                 1 .M N... 100644 100644 100644 a a a.txt\0",
            ),
            Some("diff") if sub.iter().any(|a| a == "--cached") => FakeRun::prints(""),
            Some("diff") => FakeRun::prints(TWO_HUNKS),
            Some("log") => FakeRun::prints(RECENT),
            Some("rev-parse") => FakeRun::prints("/home/me/proj/.git\n"),
            _ => FakeRun::prints(""),
        }
    });
    let mut ed = example_config::editor_with(crate::packages());
    ed.set_file_system(fs.clone());
    ed.set_process_runner(processes.clone());
    ed.set_evil(true);
    ed.trust_directory(Path::new("/home/me/proj"), false)
        .unwrap();
    ed.open_file("/home/me/proj/a.txt").unwrap();
    (ed, fs, processes)
}

/// The diffs read into sections name their prefixes and are not relative; the commits not
/// pushed are read with the log's limit.
// spec: packages/magit#R21, packages/magit#R22
#[test]
fn diffs_are_read_with_their_prefixes_and_unpushed_commits_with_a_limit() {
    let (mut ed, _, processes) = scripted(|_| None);
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    let diffs = spawned_git(&processes, "diff");
    assert_eq!(diffs.len(), 2, "{diffs:?}");
    for diff in &diffs {
        for option in ["--src-prefix=a/", "--dst-prefix=b/", "--no-relative"] {
            assert!(diff.iter().any(|a| a == option), "{option} in {diff:?}");
        }
    }
    let unpushed: Vec<Vec<String>> = spawned_git(&processes, "log")
        .into_iter()
        .filter(|a| a.iter().any(|s| s == "@{upstream}..HEAD"))
        .collect();
    assert_eq!(unpushed.len(), 1, "{unpushed:?}");
    assert!(unpushed[0].iter().any(|a| a == "-n256"), "{unpushed:?}");

    // A revision's diff too.
    goto(&mut ed, "abcdef0 ");
    keys(&mut ed, "RET");
    settle(&mut ed);
    let shows = spawned_git(&processes, "show");
    assert_eq!(shows.len(), 1, "{shows:?}");
    for option in ["--src-prefix=a/", "--dst-prefix=b/", "--no-relative"] {
        assert!(
            shows[0].iter().any(|a| a == option),
            "{option} in {shows:?}"
        );
    }
}

/// Two hunks staged while a read holds the repository: each `git apply` reads the patch it
/// was given for, and the patches' files are gone when the jobs have answered.
// spec: packages/magit#R23
#[test]
fn each_apply_reads_a_patch_of_its_own_and_the_file_goes() {
    let hold = Arc::new(AtomicBool::new(false));
    let read: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let fs_cell: Arc<Mutex<Option<Arc<MemFs>>>> = Arc::new(Mutex::new(None));
    let (mut ed, fs, processes) = {
        let hold = hold.clone();
        let read = read.clone();
        let fs_cell = fs_cell.clone();
        scripted(move |sub| match sub.first().map(String::as_str) {
            Some("status") if hold.load(Ordering::SeqCst) => {
                Some(FakeRun::prints("# branch.oid abc\0# branch.head main\0").held())
            }
            Some("apply") => {
                let fs = fs_cell.lock().unwrap().clone().expect("the file system");
                let patch = sub
                    .last()
                    .and_then(|file| fs.file(file))
                    .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                    .unwrap_or_default();
                read.lock().unwrap().push(patch);
                Some(FakeRun::prints(""))
            }
            _ => None,
        })
    };
    *fs_cell.lock().unwrap() = Some(fs.clone());
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    goto(&mut ed, "modified");
    keys(&mut ed, "TAB");

    // A read that does not end holds the repository's queue.
    hold.store(true, Ordering::SeqCst);
    keys(&mut ed, "g r");
    goto(&mut ed, "@@ -1 ");
    keys(&mut ed, "s");
    goto(&mut ed, "@@ -10 ");
    keys(&mut ed, "s");
    hold.store(false, Ordering::SeqCst);
    settle_releasing(&mut ed, Some(&processes));

    let read = read.lock().unwrap().clone();
    assert_eq!(read.len(), 2, "{read:?}");
    assert!(
        read[0].contains("-one") && !read[0].contains("-ten"),
        "{read:?}"
    );
    assert!(
        read[1].contains("-ten") && !read[1].contains("-one"),
        "{read:?}"
    );
    let applies = spawned_git(&processes, "apply");
    assert_ne!(applies[0].last(), applies[1].last(), "{applies:?}");
    let left: Vec<PathBuf> = fs
        .files()
        .into_iter()
        .filter(|p| p.to_string_lossy().contains("EDOM_HUNK"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// An unmerged file is listed with the unstaged changes as `unmerged`; `s` marks it
/// resolved, `x` refuses; its combined diff is no one's hunk.
// spec: packages/magit#R20
#[test]
fn unmerged_files_are_shown_staged_whole_and_not_discarded() {
    let (mut ed, _, processes) = scripted(|sub| match sub.first().map(String::as_str) {
        Some("status") => Some(FakeRun::prints(
            "# branch.oid abc\0# branch.head main\0\
             1 .M N... 100644 100644 100644 a a a.txt\0\
             u UU N... 100644 100644 100644 100644 a b c both.txt\0",
        )),
        Some("diff") if !sub.iter().any(|a| a == "--cached") => Some(FakeRun::prints(format!(
            "{TWO_HUNKS}diff --cc both.txt\nindex 1,2..3\n--- a/both.txt\n+++ b/both.txt\n\
             @@@ -1,1 -1,1 +1,5 @@@\n++<<<<<<< HEAD\n +one\n++=======\n+ two\n\
             ++>>>>>>> other\n"
        ))),
        _ => None,
    });
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    let text = ed.text();
    assert!(text.contains("Unstaged changes (2)"), "{text}");
    assert!(text.contains("unmerged   both.txt"), "{text}");

    goto(&mut ed, "unmerged");
    let outcome = keys(&mut ed, "x");
    assert_eq!(said(&ed, &outcome), "Resolve the conflict first");
    assert!(ed.minibuffer().is_none(), "nothing is asked");
    keys(&mut ed, "s");
    settle(&mut ed);
    assert!(
        spawned_git(&processes, "add").contains(&vec![
            "add".to_owned(),
            "--".to_owned(),
            "both.txt".to_owned()
        ]),
        "{:?}",
        spawned_git(&processes, "add")
    );

    // a.txt's hunks are its own: the combined diff is in neither.
    goto(&mut ed, "modified");
    keys(&mut ed, "TAB");
    let text = ed.text();
    assert!(!text.contains("@@@"), "{text}");
    assert!(!text.contains("<<<<<<<"), "{text}");
}

/// No answer that starts with `-` reaches git.
// spec: packages/magit#R28
#[test]
fn answers_starting_with_a_dash_are_refused() {
    let (mut ed, _, processes) = scripted(|_| None);
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    goto(&mut ed, "Head:");
    keys(&mut ed, "m m");
    assert!(ed.minibuffer().is_some(), "Merge: is asked");
    let outcome = answer(&mut ed, "--upload-pack=x");
    settle(&mut ed);
    assert_eq!(said(&ed, &outcome), "Not a name: --upload-pack=x");
    assert!(spawned_git(&processes, "merge").is_empty());
}

/// `-r` (`--rebase-merges`) with an interactive rebase is refused before anything is read.
// spec: packages/magit#R27
#[test]
fn an_interactive_rebase_of_merges_is_refused() {
    let (mut ed, _, processes) = scripted(|_| None);
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    goto(&mut ed, "abcdef0 ");
    let logs = spawned_git(&processes, "log").len();
    keys(&mut ed, "r");
    keys(&mut ed, "- r");
    let outcome = keys(&mut ed, "i");
    settle(&mut ed);
    assert_eq!(
        said(&ed, &outcome),
        "An interactive rebase of merges is not supported (leave -r off)"
    );
    assert_ne!(name(&ed), "git-rebase-todo: proj");
    assert_eq!(spawned_git(&processes, "log").len(), logs, "nothing read");
}

/// Blame runs without textconv and with the menu's arguments as they were when it was
/// asked, at every later read.
// spec: packages/magit#R16, packages/magit#R31
#[test]
fn blame_keeps_the_arguments_it_was_asked_with() {
    let (mut ed, _, processes) = scripted(|_| None);
    keys(&mut ed, "SPC g b");
    settle(&mut ed);
    let blames = spawned_git(&processes, "blame");
    assert_eq!(
        blames.last().unwrap(),
        &["blame", "--porcelain", "--no-textconv", "-w", "--", "a.txt"]
    );
    // From the menu, B in the file dispatch as magit's: -w off, -M on.
    keys(&mut ed, "C-c M-g B");
    keys(&mut ed, "- w");
    keys(&mut ed, "- M");
    keys(&mut ed, "b");
    settle(&mut ed);
    assert_eq!(
        spawned_git(&processes, "blame").last().unwrap(),
        &["blame", "--porcelain", "--no-textconv", "-M", "--", "a.txt"]
    );
    // The menu opened and left again does not change what the view is read with.
    keys(&mut ed, "C-c M-g B");
    keys(&mut ed, "q");
    keys(&mut ed, "g r");
    settle(&mut ed);
    assert_eq!(
        spawned_git(&processes, "blame").last().unwrap(),
        &["blame", "--porcelain", "--no-textconv", "-M", "--", "a.txt"]
    );
}

// ----- real git ------------------------------------------------------------------------------------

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
        use std::sync::atomic::AtomicU32;
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("edom-magit-fixes-{}-{n}-{tag}", std::process::id()));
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

struct Git {
    env: Vec<(String, String)>,
    repo: PathBuf,
}

impl Git {
    fn new(dir: &TempDir) -> Git {
        let env = vec![
            ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            ("GIT_AUTHOR_NAME".into(), "Test".into()),
            ("GIT_AUTHOR_EMAIL".into(), "test@example.com".into()),
            ("GIT_COMMITTER_NAME".into(), "Test".into()),
            ("GIT_COMMITTER_EMAIL".into(), "test@example.com".into()),
        ];
        let repo = dir.path("repo");
        std::fs::create_dir(&repo).unwrap();
        let git = Git { env, repo };
        git.run(&["init", "-q", "-b", "main"]);
        git
    }

    fn run(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(&self.repo)
            .envs(self.env.iter().map(|(a, b)| (a, b)))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.repo.join(file), text).unwrap();
    }

    fn commit(&self, file: &str, text: &str, subject: &str) {
        self.write(file, text);
        self.run(&["add", file]);
        self.run(&["commit", "-q", "-m", subject]);
    }

    fn editor(&self, file: &str) -> Editor {
        let mut ed = example_config::editor_with(crate::packages());
        for (name, value) in &self.env {
            ed.api().set_vc_env(name.clone(), value.clone());
        }
        ed.set_evil(true);
        ed.trust_directory(&self.repo, false).unwrap();
        ed.open_file(self.repo.join(file)).unwrap();
        ed
    }

    /// The hunk patches left in the git directory.
    fn patches_left(&self) -> Vec<String> {
        std::fs::read_dir(self.repo.join(".git"))
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("EDOM_HUNK"))
            .collect()
    }
}

/// `diff.noprefix` and a first directory named `a` change nothing staged.
// spec: packages/magit#R21, packages/magit#R23
#[test]
fn a_hunk_stages_with_diff_noprefix_set_on_a_real_repository() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("noprefix");
    let git = Git::new(&dir);
    git.commit("base.txt", "base\n", "Base");
    std::fs::create_dir(git.repo.join("a")).unwrap();
    git.commit("a/x.txt", "one\n", "Add x");
    git.run(&["config", "diff.noprefix", "true"]);
    git.write("a/x.txt", "ONE\n");
    let mut ed = git.editor("base.txt");
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    assert!(ed.text().contains("modified   a/x.txt"), "{}", ed.text());
    goto(&mut ed, "modified");
    keys(&mut ed, "TAB");
    goto(&mut ed, "@@ ");
    keys(&mut ed, "s");
    settle(&mut ed);
    let cached = git.run(&[
        "diff",
        "--cached",
        "--no-color",
        "--src-prefix=a/",
        "--dst-prefix=b/",
    ]);
    assert!(cached.contains("+ONE"), "{cached}\n{:?}", ed.message());
    assert!(git.patches_left().is_empty(), "{:?}", git.patches_left());
}

/// `r i` lists from a parentless commit with `--root`; an unknown revision opens no list;
/// while a list is open, another is not opened.
// spec: packages/magit#R24, packages/magit#R25
#[test]
fn rebase_lists_fall_back_to_root_only_for_a_root_and_are_one_per_repository() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("rebase");
    let git = Git::new(&dir);
    git.commit("base.txt", "base\n", "Base");
    git.commit("a.txt", "a\n", "Add a");
    let root = git
        .run(&["rev-list", "--max-parents=0", "HEAD"])
        .trim()
        .to_owned();
    let mut ed = git.editor("base.txt");
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    let status = ed.current_buffer();

    // An unknown revision: git's message, no list.
    goto(&mut ed, "Head:");
    keys(&mut ed, "r i");
    assert!(ed.minibuffer().is_some(), "Rebase from commit: is asked");
    answer(&mut ed, "nosuch");
    settle(&mut ed);
    assert_ne!(name(&ed), "git-rebase-todo: repo");
    assert!(
        ed.message().unwrap_or_default().contains("nosuch"),
        "{:?}",
        ed.message()
    );

    // The root commit: every commit, onto --root.
    goto(&mut ed, "Head:");
    keys(&mut ed, "r i");
    answer(&mut ed, &root);
    settle(&mut ed);
    assert_eq!(name(&ed), "git-rebase-todo: repo");
    let list = ed.current_buffer();
    let text = ed.text();
    assert!(
        text.starts_with("pick ") && text.contains(" Base\n"),
        "{text}"
    );
    assert!(text.contains("# Rebase onto --root."), "{text}");

    // Another r i while it is open shows it and reads nothing.
    ed.switch_to_buffer(status).unwrap();
    goto(&mut ed, "Add a");
    let outcome = keys(&mut ed, "r i");
    settle(&mut ed);
    assert_eq!(said(&ed, &outcome), "A rebase list is open");
    assert_eq!(ed.current_buffer(), list);
}

/// Blaming the file again from another line puts point on that line.
// spec: packages/magit#R32
#[test]
fn blaming_again_goes_to_the_line_asked_for_on_a_real_repository() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("blame");
    let git = Git::new(&dir);
    git.commit("a.txt", "one\ntwo\nthree\nfour\n", "Four lines");
    let mut ed = git.editor("a.txt");
    let file = ed.current_buffer();
    let at = ed.buffer(file).unwrap().line_start(3);
    ed.set_point(file, at).unwrap();
    keys(&mut ed, "SPC g b");
    settle(&mut ed);
    assert_eq!(line_at_point(&ed), "four");

    ed.switch_to_buffer(file).unwrap();
    let at = ed.buffer(file).unwrap().line_start(1);
    ed.set_point(file, at).unwrap();
    keys(&mut ed, "SPC g b");
    settle(&mut ed);
    assert_eq!(name(&ed), "magit-blame: repo");
    assert_eq!(line_at_point(&ed), "two");
}

// ----- what vc asks of the porcelains (spec/packages/vc.md) ---------------------------------------

/// A rebase list over 1 MiB is refused with the limit's message; a merge message over it is
/// not used.
// spec: packages/vc#R34
#[test]
fn files_magit_reads_are_held_to_1_mib() {
    let (mut ed, fs, _) = scripted(|_| None);
    let big = "pick abcdef0 a line of a long list\n".repeat(40_000);
    fs.add_file("/home/me/proj/.git/rebase-merge/git-rebase-todo", &big);
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    let outcome = ed.run_command("magit-rebase-edit", None);
    assert_eq!(said(&ed, &outcome), "git-rebase-todo is larger than 1 MiB");
    assert!(!name(&ed).starts_with("git-rebase-todo"), "{}", name(&ed));

    let (mut ed, fs, _) = scripted(|_| None);
    fs.add_file("/home/me/proj/.git/MERGE_HEAD", "abc\n");
    fs.add_file("/home/me/proj/.git/MERGE_MSG", "Merge x\n".repeat(200_000));
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    ed.run_command("magit-merge-commit", None);
    settle(&mut ed);
    let message = ed
        .find_buffer("COMMIT_EDITMSG")
        .expect("the message buffer");
    assert!(!ed.buffer(message).unwrap().text().contains("Merge x"));
}

/// An amend's message buffer opens where it was asked only while the owner is still there;
/// otherwise it is made and said to be ready. A failed read is said redacted.
// spec: packages/vc#R44, packages/vc#R46
#[test]
fn an_amend_answered_elsewhere_waits_and_its_failure_is_redacted() {
    let hold = Arc::new(AtomicBool::new(false));
    let fail = Arc::new(AtomicBool::new(false));
    let (mut ed, _, processes) = {
        let (hold, fail) = (hold.clone(), fail.clone());
        scripted(move |sub| {
            let last_message =
                sub.first().is_some_and(|s| s == "log") && sub.iter().any(|a| a == "--format=%B");
            if !last_message {
                return None;
            }
            if fail.load(Ordering::SeqCst) {
                return Some(FakeRun::fails(
                    128,
                    "fatal: cannot reach https://me:s3cret@example.com/r.git",
                ));
            }
            let run = FakeRun::prints("The last message\n");
            Some(if hold.load(Ordering::SeqCst) {
                run.held()
            } else {
                run
            })
        })
    };
    let file = ed.current_buffer();
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    let status = ed.current_buffer();

    hold.store(true, Ordering::SeqCst);
    ed.run_command("magit-commit-amend", None);
    ed.switch_to_buffer(file).unwrap();
    hold.store(false, Ordering::SeqCst);
    settle_releasing(&mut ed, Some(&processes));
    assert_eq!(ed.current_buffer(), file, "the owner stays where he went");
    let message = ed
        .find_buffer("COMMIT_EDITMSG")
        .expect("the message is made");
    assert!(ed
        .buffer(message)
        .unwrap()
        .text()
        .contains("The last message"));
    assert!(
        ed.message()
            .unwrap_or_default()
            .contains("COMMIT_EDITMSG is ready"),
        "{:?}",
        ed.message()
    );
    ed.remove_buffer(message).unwrap();

    ed.switch_to_buffer(status).unwrap();
    fail.store(true, Ordering::SeqCst);
    ed.run_command("magit-commit-amend", None);
    settle(&mut ed);
    let said = ed.message().unwrap_or_default().to_owned();
    assert!(!said.contains("s3cret"), "{said}");
}

/// A diff buffer's and a revision buffer's patches are written in the git directory
/// `git rev-parse` names, as the status's are: in a linked worktree or a submodule
/// `REPO/.git` is a file (R49).
// spec: packages/magit#R49
#[test]
fn a_diff_buffers_patch_goes_to_the_git_directory_git_names() {
    let (mut ed, fs, processes) = scripted(|sub| {
        if sub.iter().any(|a| a == "--absolute-git-dir") {
            return Some(FakeRun::prints("/home/me/main/.git/worktrees/proj\n"));
        }
        match sub.first().map(String::as_str) {
            Some("show") => Some(FakeRun::prints(TWO_HUNKS)),
            _ => None,
        }
    });
    fs.add_dir("/home/me/main/.git/worktrees/proj");
    let in_git_dir = |applies: &[Vec<String>]| {
        let patch = applies
            .last()
            .and_then(|a| a.last())
            .cloned()
            .unwrap_or_default();
        assert!(
            patch.starts_with("/home/me/main/.git/worktrees/proj/EDOM_HUNK-"),
            "{applies:?}"
        );
    };
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    keys(&mut ed, "d u");
    settle(&mut ed);
    goto(&mut ed, "+ONE");
    keys(&mut ed, "s");
    settle(&mut ed);
    in_git_dir(&spawned_git(&processes, "apply"));

    // A revision's buffer: `a` applies a hunk of it.
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    goto(&mut ed, "abcdef0 ");
    keys(&mut ed, "RET");
    settle(&mut ed);
    goto(&mut ed, "+ONE");
    keys(&mut ed, "a");
    settle(&mut ed);
    let applies = spawned_git(&processes, "apply");
    assert_eq!(applies.len(), 2, "{applies:?}");
    in_git_dir(&applies);
}

/// Every diff a view reads names `--submodule=short`, so a submodule's commits or files
/// never come among the superproject's hunks (R51).
// spec: packages/magit#R51
#[test]
fn every_diff_and_show_is_read_with_short_submodules() {
    let (mut ed, _, processes) = scripted(|_| None);
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    keys(&mut ed, "d u");
    settle(&mut ed);
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    goto(&mut ed, "abcdef0 ");
    keys(&mut ed, "RET");
    settle(&mut ed);
    let diffs = spawned_git(&processes, "diff");
    assert!(diffs.len() >= 3, "{diffs:?}");
    let shows = spawned_git(&processes, "show");
    assert_eq!(shows.len(), 1, "{shows:?}");
    for read in diffs.iter().chain(&shows) {
        assert!(read.iter().any(|a| a == "--submodule=short"), "{read:?}");
    }
}

/// A diff git printed in bytes that are not UTF-8 is shown, but none of its hunks is
/// staged, discarded or applied: its patch would not be git's (vc R76).
// spec: packages/vc#R76
#[test]
fn a_diff_that_is_not_utf8_is_shown_but_not_acted_on() {
    let (mut ed, _, processes) = scripted(|sub| match sub.first().map(String::as_str) {
        Some("diff") if !sub.iter().any(|a| a == "--cached") => Some(FakeRun::prints(
            b"diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n\
              @@ -1 +1 @@\n-caf\xe9\n+ONE\n"
                .to_vec(),
        )),
        _ => None,
    });
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    goto(&mut ed, "modified");
    keys(&mut ed, "TAB");
    assert!(ed.text().contains("+ONE"), "{}", ed.text());
    goto(&mut ed, "@@ -1 ");
    let outcome = keys(&mut ed, "s");
    assert_eq!(
        said(&ed, &outcome),
        "Cannot act on a diff that is not UTF-8: a.txt"
    );
    let outcome = keys(&mut ed, "x");
    assert_eq!(
        said(&ed, &outcome),
        "Cannot act on a diff that is not UTF-8: a.txt"
    );
    assert!(ed.minibuffer().is_none(), "nothing is asked");
    settle(&mut ed);
    assert!(spawned_git(&processes, "apply").is_empty());
}

/// A running rebase's list left open while the rebase went on is not written back over the
/// list git has now: `C-c C-c` fails, writing nothing, and the list stays open
/// (spec/packages/magit.md D22). A list that is not UTF-8 is not opened to be written
/// back (spec/packages/vc.md D36).
// spec: packages/magit#R52, packages/vc#R81
#[test]
fn a_rebase_list_that_changed_since_r_e_is_not_written_back() {
    let todo = "/home/me/proj/.git/rebase-merge/git-rebase-todo";
    let (mut ed, fs, _) = scripted(|_| None);
    fs.add_file(todo, "pick aaaaaaa one\npick bbbbbbb two\n");
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    ed.run_command("magit-rebase-edit", None);
    assert_eq!(name(&ed), "git-rebase-todo: proj");
    // git went on meanwhile: `one` is done.
    fs.add_file(todo, "pick bbbbbbb two\n");
    let outcome = ed.run_command("git-rebase-finish", None);
    let message = said(&ed, &outcome);
    assert!(message.contains("changed since r e read it"), "{message}");
    assert_eq!(fs.file(todo).unwrap(), b"pick bbbbbbb two\n");
    assert_eq!(name(&ed), "git-rebase-todo: proj");
    // Unchanged, it is written.
    fs.add_file(todo, "pick aaaaaaa one\npick bbbbbbb two\n");
    ed.run_command("git-rebase-cancel", None);
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    ed.run_command("magit-rebase-edit", None);
    ed.run_command("git-rebase-finish", None);
    assert_eq!(
        fs.file(todo).unwrap(),
        b"pick aaaaaaa one\npick bbbbbbb two\n"
    );

    // Not UTF-8: refused before anything could be written.
    let (mut ed, fs, _) = scripted(|_| None);
    fs.add_file(todo, b"exec echo caf\xe9\n".as_slice());
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    let outcome = ed.run_command("magit-rebase-edit", None);
    assert!(
        said(&ed, &outcome).contains("is not UTF-8"),
        "{}",
        said(&ed, &outcome)
    );
    assert!(!name(&ed).starts_with("git-rebase-todo"), "{}", name(&ed));
}

/// Reading the status of a repository writes nothing in it: git's optional lock is not
/// taken, so the index is not rewritten when a file's stat changed, and a git the owner
/// runs meanwhile (in a terminal, or a test's) never finds `index.lock` held by edom's read.
// spec: packages/vc#R83
#[test]
fn reading_the_status_leaves_the_index_unwritten_and_unlocked() {
    use std::os::unix::fs::MetadataExt;
    if !have("git") {
        return;
    }
    let dir = TempDir::new("optional-locks");
    let git = Git::new(&dir);
    git.commit("a.txt", "a\n", "Base");
    // The same text, an hour older: git's cached stat no longer matches, and a git status
    // allowed its optional lock would refresh the entry and write the index.
    let file = std::fs::File::options()
        .write(true)
        .open(git.repo.join("a.txt"))
        .unwrap();
    file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600))
        .unwrap();
    drop(file);
    let index = git.repo.join(".git/index");
    let stamp = |path: &std::path::Path| {
        let m = std::fs::metadata(path).unwrap();
        (m.ino(), m.mtime(), m.mtime_nsec(), m.len())
    };
    let before = stamp(&index);
    let mut ed = git.editor("a.txt");
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    assert!(ed.text().contains("Head:"), "{}", ed.text());
    ed.run_command_with_args("vc-refresh", None, Vec::new());
    settle(&mut ed);
    assert_eq!(stamp(&index), before, "the index was rewritten by a read");
    assert!(!git.repo.join(".git/index.lock").exists());
}
