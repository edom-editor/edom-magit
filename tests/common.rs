//! What magit's tests share: answering prompts, waiting for vc's jobs, moving point,
//! and real git and jj repositories in temporary directories. Each porcelain's tests
//! have their own copy (they were vc's, which the porcelains included by path), so
//! that each crate's tests stand alone.

// The tests use only some of these.
#![allow(dead_code)]

use edom_api::host::Host;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use edom_core::{Editor, Op, ProcessCommand, TxnSource};
use edom_test_support::{keys, type_str};
use edom_vc::Vc;

use edom_example_config as example_config;

/// Answer the open prompt with `answer`, in place of what its input starts with.
pub fn answer(ed: &mut Editor, answer: &str) {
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
    keys(ed, "RET");
}

/// Accept the open prompt as it starts.
pub fn accept(ed: &mut Editor) {
    assert!(ed.minibuffer().is_some(), "a prompt is open");
    keys(ed, "RET");
}

pub fn prompt(ed: &Editor) -> String {
    ed.minibuffer()
        .map(|m| m.prompt().to_owned())
        .unwrap_or_else(|| format!("(no prompt; message {:?})", ed.message()))
}

pub fn settle(ed: &mut Editor) {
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

pub fn line_at_point(ed: &Editor) -> String {
    let b = ed.buffer(ed.current_buffer()).unwrap();
    let line = b.line_of(b.point());
    b.substring(b.line_start(line), b.line_end(line)).unwrap()
}

pub fn point_line(ed: &Editor) -> usize {
    let b = ed.buffer(ed.current_buffer()).unwrap();
    b.line_of(b.point())
}

/// Put point at the start of the first line containing `needle` (after line `from`).
pub fn goto_from(ed: &mut Editor, needle: &str, from: usize) {
    let id = ed.current_buffer();
    let b = ed.buffer(id).unwrap();
    let line = b
        .text()
        .lines()
        .enumerate()
        .position(|(n, l)| n >= from && l.contains(needle))
        .unwrap_or_else(|| panic!("no line with {needle:?} in\n{}", b.text()));
    let pos = b.line_start(line);
    ed.set_point(id, pos).unwrap();
}

pub fn goto(ed: &mut Editor, needle: &str) {
    goto_from(ed, needle, 0);
}

pub fn name(ed: &Editor) -> String {
    ed.buffer_name(ed.current_buffer()).unwrap_or("").to_owned()
}

pub fn git_sub(command: &ProcessCommand) -> Vec<String> {
    command
        .args
        .iter()
        .skip(edom_vc::GIT_OPTIONS.len())
        .cloned()
        .collect()
}

pub fn have(program: &str) -> bool {
    let found = Command::new(program)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !found {
        edom_test_support::skip(program, &format!("there is no {program} on PATH"));
    }
    found
}

pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> TempDir {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("edom-vc-menus-{}-{n}-{tag}", std::process::id()));
        std::fs::create_dir(&path).expect("a fresh temporary directory");
        TempDir(path.canonicalize().expect("the directory exists"))
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn quiet_env(dir: &TempDir) -> Vec<(String, String)> {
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

pub fn run(env: &[(String, String)], dir: &Path, program: &str, args: &[&str]) -> String {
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

pub fn real_editor(env: &[(String, String)], file: &Path) -> Editor {
    let mut ed = example_config::editor_with(crate::packages());
    for (name, value) in env {
        ed.api().set_vc_env(name.clone(), value.clone());
    }
    ed.set_evil(true);
    ed.trust_directory(file.parent().unwrap(), false).unwrap();
    ed.open_file(file).unwrap();
    ed
}

pub struct Git {
    pub env: Vec<(String, String)>,
    pub repo: PathBuf,
}

impl Git {
    pub fn new(dir: &TempDir) -> Git {
        let env = quiet_env(dir);
        let repo = dir.path("repo");
        std::fs::create_dir(&repo).unwrap();
        let git = Git { env, repo };
        git.run(&["init", "-q", "-b", "main"]);
        git
    }

    pub fn run(&self, args: &[&str]) -> String {
        run(&self.env, &self.repo, "git", args)
    }

    pub fn write(&self, file: &str, text: &str) {
        std::fs::write(self.repo.join(file), text).unwrap();
    }

    pub fn commit(&self, file: &str, text: &str, subject: &str) {
        self.write(file, text);
        self.run(&["add", file]);
        self.run(&["commit", "-q", "-m", subject]);
    }

    pub fn subject(&self, rev: &str) -> String {
        self.run(&["log", "-1", "--format=%s", rev])
            .trim()
            .to_owned()
    }

    pub fn branch(&self) -> String {
        self.run(&["branch", "--show-current"]).trim().to_owned()
    }
}

pub struct Jj {
    pub env: Vec<(String, String)>,
    pub repo: PathBuf,
}

impl Jj {
    pub fn new(dir: &TempDir) -> Jj {
        let env = quiet_env(dir);
        let repo = dir.path("repo");
        std::fs::create_dir(&repo).unwrap();
        let jj = Jj { env, repo };
        jj.run(&["git", "init"]);
        jj
    }

    pub fn run(&self, args: &[&str]) -> String {
        run(&self.env, &self.repo, "jj", args)
    }

    pub fn write(&self, file: &str, text: &str) {
        std::fs::write(self.repo.join(file), text).unwrap();
    }

    pub fn template(&self, rev: &str, template: &str) -> String {
        self.run(&["log", "--no-graph", "-r", rev, "-T", template])
    }

    pub fn files(&self, rev: &str) -> String {
        self.run(&["diff", "--name-only", "-r", rev])
    }
}
