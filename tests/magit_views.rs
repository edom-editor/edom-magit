//! git's status in the manner of magit, over vc (docs/design/decisions/vc.md), driven
//! through `Editor::handle_key` with evil on: scripted `git` (MemProcesses) checks what is
//! run and how it is shown; the real one, on a temporary repository, checks that the
//! parsing and the commands fit the program. A test that needs a real program it cannot
//! find says so and passes. Moved from vc's tests (VC-0013).

use edom_api::host::Host;
use edom_core::{Editor, FakeRun, KeyOutcome, MemFs, MemProcesses, ProcessCommand};
use edom_example_config as example_config;
use edom_magit::MAGIT_NORMAL_LAYER;
use edom_test_support::{keys, type_str};
use edom_vc::Vc;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn ran(command: &str) -> KeyOutcome {
    KeyOutcome::Ran {
        command: command.to_owned(),
    }
}

/// Answer the open prompt with `answer`.
fn answer(ed: &mut Editor, answer: &str) {
    assert!(ed.minibuffer().is_some(), "a prompt is open");
    type_str(ed, answer);
    keys(ed, "RET");
}

/// Wait until every `jj` and `git` the editor started has finished and been shown.
fn settle(ed: &mut Editor) {
    let started = Instant::now();
    loop {
        ed.poll_background();
        if !ed.api().vc_busy() {
            ed.poll_background();
            if !ed.api().vc_busy() {
                return;
            }
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "timed out waiting for jj or git"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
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

// ----- scripted git ----------------------------------------------------------------------------

const STATUS: &str = "# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0\
# branch.ab +1 -0\0? new.txt\0";

const UNSTAGED: &str = "diff --git a/a.txt b/a.txt\nindex 1..2 100644\n--- a/a.txt\n+++ b/a.txt\n\
@@ -1 +1,2 @@\n a\n+aa\n";

const STAGED: &str =
    "diff --git a/b.txt b/b.txt\nnew file mode 100644\nindex 0..3\n--- /dev/null\n\
+++ b/b.txt\n@@ -0,0 +1 @@\n+b\n";

fn git_sub(command: &ProcessCommand) -> Vec<&str> {
    command
        .args
        .iter()
        .skip(edom_vc::GIT_OPTIONS.len())
        .map(String::as_str)
        .collect()
}

// spec: packages/magit#R16
// spec: packages/magit#R1, packages/magit#R2, packages/magit#R5, packages/magit#R6
// spec: packages/magit#R7, packages/vc#R1, packages/vc#R6, packages/vc#R16, packages/vc#R17
#[test]
fn the_git_status_buffer_stages_and_commits() {
    let fs = Arc::new(MemFs::new());
    fs.set_home_dir("/home/me");
    fs.add_dir("/home/me/proj/.git");
    fs.add_file("/home/me/proj/a.txt", "a\naa\n");
    let processes = Arc::new(MemProcesses::new());
    // The patches `git apply` read, as it read them (their files go after, R23).
    let patches: Arc<std::sync::Mutex<Vec<Vec<u8>>>> = Arc::default();
    let (read_fs, read) = (fs.clone(), patches.clone());
    processes.program("git", move |command| {
        let args = git_sub(command);
        match args.as_slice() {
            ["status", ..] => FakeRun::prints(STATUS),
            ["diff", "--no-ext-diff", "--no-textconv", .., "--cached"] => FakeRun::prints(STAGED),
            ["diff", "--no-ext-diff", "--no-textconv", ..] => FakeRun::prints(UNSTAGED),
            ["log", "-n", ..] => FakeRun::prints("abc\u{1f}abc1234\u{1f}HEAD -> main\u{1f}First\n"),
            ["log", .., "@{upstream}..HEAD"] => {
                FakeRun::prints("abc\u{1f}abc1234\u{1f}HEAD -> main\u{1f}First\n")
            }
            ["rev-parse", ..] => FakeRun::prints("/home/me/proj/.git\n"),
            ["apply", .., file] => {
                if let Some(bytes) = read_fs.file(file) {
                    read.lock().unwrap().push(bytes);
                }
                FakeRun::prints("")
            }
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
    assert_eq!(keys(&mut ed, "SPC g g"), ran("magit-status"));
    settle(&mut ed);
    assert_eq!(ed.buffer_name(ed.current_buffer()), Some("magit: proj"));
    let status = ed.current_buffer();
    assert_eq!(ed.major_mode(status), Some("magit-status-mode"));
    assert!(ed.derived_mode_p(status, "magit-mode"));
    // revert-buffer reads the view again, as g does.
    let before = processes.spawned().len();
    ed.run_command("revert-buffer", None);
    settle(&mut ed);
    assert!(processes.spawned().len() > before, "git ran again");
    assert_eq!(
        ed.text(),
        "Head:     main First\n\
         Merge:    origin/main (ahead 1, behind 0)\n\
         Untracked files (1)\n\
         new.txt\n\
         Unstaged changes (1)\n\
         modified   a.txt  +1 -0…\n\
         Staged changes (1)\n\
         new file   b.txt  +1 -0…\n\
         Unpushed to origin/main (1)\n\
         abc1234 (HEAD -> main) First"
    );
    for (key, command) in [
        ("s", "magit-stage"),
        ("u", "magit-unstage"),
        ("x", "magit-discard"),
        ("c", "magit-commit"),
        ("P", "magit-push"),
        ("F", "magit-pull"),
        ("l", "magit-log"),
        ("d", "magit-diff"),
        ("z", "magit-stash"),
        ("O", "magit-reset"),
        ("?", "magit-dispatch"),
    ] {
        let found = ed.describe_key(&key.parse().unwrap()).expect(key);
        assert_eq!(
            (found.command.as_str(), found.layer.as_str()),
            (command, MAGIT_NORMAL_LAYER)
        );
    }
    // As magit's: B is left for bisect, and the blame menu is B of the file dispatch, on
    // magit's global C-c M-g (spec: packages/magit#R16).
    assert!(ed
        .describe_key(&"B".parse().unwrap())
        .is_none_or(|found| found.command != "magit-blame"));
    let dispatch = ed
        .describe_key(&"C-c M-g".parse().unwrap())
        .expect("C-c M-g");
    assert_eq!(dispatch.command, "magit-file-dispatch");

    let git_runs = |p: &MemProcesses| -> Vec<Vec<String>> {
        p.spawned()
            .iter()
            .map(|c| {
                git_sub(c)
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect::<Vec<_>>()
            })
            .filter(|a| {
                !matches!(
                    a[0].as_str(),
                    "status"
                        | "diff"
                        | "log"
                        | "rev-parse"
                        | "for-each-ref"
                        | "stash"
                        | "remote"
                        | "config"
                )
            })
            .collect()
    };
    // A file is staged with git add; a hunk with git apply --cached of its patch.
    goto(&mut ed, "new.txt");
    keys(&mut ed, "s");
    settle(&mut ed);
    goto(&mut ed, "modified");
    keys(&mut ed, "TAB");
    goto(&mut ed, "+aa");
    keys(&mut ed, "s");
    settle(&mut ed);
    goto(&mut ed, "new file");
    keys(&mut ed, "u");
    settle(&mut ed);
    let runs = git_runs(&processes);
    assert_eq!(runs[0], ["add", "--", "new.txt"]);
    assert_eq!(runs[1][..3], ["apply", "--whitespace=nowarn", "--cached"]);
    let patch_file = &runs[1][3];
    assert!(
        patch_file.starts_with("/home/me/proj/.git/EDOM_HUNK-") && patch_file.ends_with(".patch"),
        "{patch_file}"
    );
    assert_eq!(
        patches.lock().unwrap().as_slice(),
        [b"diff --git a/a.txt b/a.txt\nindex 1..2 100644\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1,2 @@\n a\n+aa\n".to_vec()]
    );
    assert_eq!(fs.file(patch_file), None, "the patch's file is removed");
    assert_eq!(runs[2], ["reset", "-q", "--", "b.txt"]);

    // c c writes the message in a buffer that lists what is staged.
    keys(&mut ed, "c c");
    assert_eq!(ed.buffer_name(ed.current_buffer()), Some("COMMIT_EDITMSG"));
    assert!(ed.text().contains("#\tb.txt\n"), "{}", ed.text());
    type_str(&mut ed, "Add things");
    keys(&mut ed, "C-c C-c");
    settle(&mut ed);
    assert_eq!(
        git_runs(&processes)[3],
        ["commit", "--cleanup=whitespace", "-m", "Add things"]
    );
}

// ----- the real jj and git ---------------------------------------------------------------------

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
            std::env::temp_dir().join(format!("edom-vc-test-{}-{n}-{tag}", std::process::id()));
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

/// An environment that keeps the user's own configuration out.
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

// spec: packages/magit#R4, packages/vc#R13
#[test]
fn the_git_porcelain_works_on_a_real_repository() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("git");
    let env = quiet_env(&dir);
    let repo = dir.path("repo");
    std::fs::create_dir(&repo).unwrap();
    run(&env, &repo, "git", &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "one\ntwo\nthree\n").unwrap();
    run(&env, &repo, "git", &["add", "a.txt"]);
    run(&env, &repo, "git", &["commit", "-q", "-m", "First"]);
    std::fs::write(repo.join("a.txt"), "one\n2\nthree\n").unwrap();
    std::fs::write(repo.join("new.txt"), "new\n").unwrap();
    let mut ed = real_editor(&env, &repo.join("a.txt"));

    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    let status = ed.current_buffer();
    let text = ed.text();
    assert!(text.starts_with("Head:     main First\n"), "{text}");
    assert!(text.contains("Untracked files (1)\nnew.txt\n"), "{text}");
    assert!(
        text.contains("Unstaged changes (1)\nmodified   a.txt  +1 -1…"),
        "{text}"
    );
    assert!(text.contains("Recent commits\n"), "{text}");

    // Stage the hunk, then unstage the file, then stage the file.
    goto(&mut ed, "modified");
    keys(&mut ed, "TAB");
    goto(&mut ed, "+2");
    keys(&mut ed, "s");
    settle(&mut ed);
    let cached = || run(&env, &repo, "git", &["diff", "--cached", "--name-only"]);
    assert_eq!(cached(), "a.txt\n");
    assert!(ed.text().contains("Staged changes (1)"), "{}", ed.text());
    assert!(!ed.text().contains("Unstaged changes"), "{}", ed.text());
    goto(&mut ed, "modified");
    keys(&mut ed, "u");
    settle(&mut ed);
    assert_eq!(cached(), "");
    goto(&mut ed, "new.txt");
    keys(&mut ed, "s");
    settle(&mut ed);
    assert_eq!(cached(), "new.txt\n");

    // Commit what is staged.
    keys(&mut ed, "c c");
    type_str(&mut ed, "Add new");
    keys(&mut ed, "C-c C-c");
    settle(&mut ed);
    assert_eq!(ed.current_buffer(), status);
    assert_eq!(
        run(&env, &repo, "git", &["log", "-1", "--format=%s"]),
        "Add new\n"
    );
    assert!(
        ed.text().starts_with("Head:     main Add new\n"),
        "{}",
        ed.text()
    );

    // Discard the unstaged change after a yes.
    goto(&mut ed, "modified");
    keys(&mut ed, "x");
    answer(&mut ed, "yes");
    settle(&mut ed);
    assert_eq!(
        std::fs::read_to_string(repo.join("a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
    let a = ed
        .buffers()
        .into_iter()
        .find(|b| ed.buffer_file(*b) == Some(repo.join("a.txt").as_path()))
        .unwrap();
    assert_eq!(
        ed.buffer(a).unwrap().text(),
        "one\ntwo\nthree\n",
        "reverted"
    );

    // The log, and a commit from it.
    keys(&mut ed, "l l");
    settle(&mut ed);
    assert!(ed.text().contains("Add new"), "{}", ed.text());
    goto(&mut ed, "First");
    keys(&mut ed, "RET");
    settle(&mut ed);
    assert!(ed.text().contains("    First"), "{}", ed.text());
    assert!(ed.text().contains("+one"), "{}", ed.text());
}

/// Call the registry's function `name` with `args` through `Ed::call`, as another package
/// would, and return what it answered.
fn call(
    ed: &mut Editor,
    name: &str,
    args: Vec<edom_core::Value>,
) -> Result<edom_core::Value, String> {
    let answer = Arc::new(std::sync::Mutex::new(None));
    let keep = answer.clone();
    ed.api().call(name, args, move |_, value| {
        *keep.lock().unwrap() = Some(value.map_err(|e| e.message));
    });
    let value = answer.lock().unwrap().take();
    value.expect("a native function answers at once")
}

fn strs(names: &[&str]) -> edom_core::Value {
    edom_core::Value::List(
        names
            .iter()
            .map(|n| edom_core::Value::Str((*n).to_owned()))
            .collect(),
    )
}

/// An editor visiting a file of a git work tree on branch `main` whose fake git answers
/// the status, its refs and its remotes; and its programs.
fn functions_editor() -> (Editor, Arc<MemFs>, Arc<MemProcesses>) {
    let fs = Arc::new(MemFs::new());
    fs.set_home_dir("/home/me");
    fs.add_dir("/home/me/proj/.git");
    fs.add_file("/home/me/proj/.git/HEAD", "ref: refs/heads/main\n");
    fs.add_file("/home/me/proj/src/a.txt", "a\n");
    let processes = Arc::new(MemProcesses::new());
    processes.program("git", move |command| {
        let args = git_sub(command);
        match args.as_slice() {
            ["status", ..] => FakeRun::prints(STATUS),
            ["rev-parse", ..] => FakeRun::prints("/home/me/proj/.git\n"),
            ["for-each-ref", ..] => FakeRun::prints(
                "refs/heads/main\u{1f}origin/main\u{1f}fork/main\u{1f}*\n\
                 refs/heads/side\u{1f}\u{1f}\u{1f} \n\
                 refs/remotes/origin/HEAD\u{1f}\u{1f}\u{1f} \n\
                 refs/remotes/origin/main\u{1f}\u{1f}\u{1f} \n\
                 refs/tags/v1.0\u{1f}\u{1f}\u{1f} \n",
            ),
            ["remote"] => FakeRun::prints("fork\norigin\n"),
            _ => FakeRun::prints(""),
        }
    });
    let mut ed = example_config::editor_with(crate::packages());
    ed.set_file_system(fs.clone());
    ed.set_process_runner(processes.clone());
    ed.set_evil(true);
    ed.trust_directory(Path::new("/home/me/proj"), false)
        .unwrap();
    ed.open_file("/home/me/proj/src/a.txt").unwrap();
    (ed, fs, processes)
}

/// The work tree and its branch, from any buffer in it, before any status is read and
/// without running git.
// spec: packages/magit#R54, packages/magit#R57
#[test]
fn magit_toplevel_and_current_branch_answer_without_git() {
    use edom_core::Value;
    let (mut ed, fs, processes) = functions_editor();
    assert_eq!(
        call(&mut ed, "magit-toplevel", vec![]),
        Ok(Value::Str("/home/me/proj/".into()))
    );
    assert_eq!(
        call(&mut ed, "magit-get-current-branch", vec![]),
        Ok(Value::Str("main".into()))
    );
    fs.add_file(
        "/home/me/proj/.git/HEAD",
        "0123456789abcdef0123456789abcdef01234567\n",
    );
    assert_eq!(
        call(&mut ed, "magit-get-current-branch", vec![]),
        Ok(Value::nil()),
        "a detached head is no branch"
    );
    assert!(processes.spawned().is_empty(), "{:?}", processes.spawned());
    // Outside a work tree: nil.
    fs.add_file("/home/me/loose.txt", "x\n");
    ed.open_file("/home/me/loose.txt").unwrap();
    assert_eq!(call(&mut ed, "magit-toplevel", vec![]), Ok(Value::nil()));
    assert_eq!(
        call(&mut ed, "magit-get-current-branch", vec![]),
        Ok(Value::nil())
    );
    // magit's DIRECTORY is refused, not ignored.
    assert_eq!(
        call(&mut ed, "magit-toplevel", vec![Value::Str("/tmp".into())]),
        Err("magit-toplevel: argument 1 is not supported here".to_owned())
    );
}

/// The upstream, push target, branches, remotes and tags, as the status last found them.
// spec: packages/magit#R55, packages/magit#R56, packages/magit#R57
#[test]
fn magit_ref_functions_answer_from_the_status_last_read() {
    use edom_core::Value;
    let (mut ed, _fs, _processes) = functions_editor();
    let file = ed.current_buffer();
    assert_eq!(
        call(&mut ed, "magit-get-upstream-branch", vec![]),
        Err(
            "magit-get-upstream-branch: the status of ~/proj has not been read \
             (magit-status reads it)"
                .to_owned()
        )
    );
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    // From the file's buffer as from the status buffer.
    ed.switch_to_buffer(file).unwrap();
    assert_eq!(
        call(&mut ed, "magit-get-upstream-branch", vec![]),
        Ok(Value::Str("origin/main".into()))
    );
    assert_eq!(
        call(
            &mut ed,
            "magit-get-upstream-branch",
            vec![Value::Str("main".into())]
        ),
        Ok(Value::Str("origin/main".into()))
    );
    assert_eq!(
        call(
            &mut ed,
            "magit-get-upstream-branch",
            vec![Value::Str("side".into())]
        ),
        Err(
            "magit-get-upstream-branch: only the branch checked out is known here, not side"
                .to_owned()
        )
    );
    assert_eq!(
        call(&mut ed, "magit-get-push-branch", vec![]),
        Ok(Value::Str("fork/main".into()))
    );
    assert_eq!(
        call(&mut ed, "magit-list-local-branch-names", vec![]),
        Ok(strs(&["main", "side"]))
    );
    assert_eq!(
        call(&mut ed, "magit-list-remote-branch-names", vec![]),
        Ok(strs(&["origin/main"]))
    );
    assert_eq!(
        call(&mut ed, "magit-list-remotes", vec![]),
        Ok(strs(&["fork", "origin"]))
    );
    assert_eq!(
        call(&mut ed, "magit-list-tags", vec![]),
        Ok(strs(&["v1.0"]))
    );
    let info = ed.function_info("magit-list-tags").unwrap();
    assert_eq!(
        info.owner,
        edom_core::FunctionOwner::Native("edom-magit".to_owned())
    );
}
