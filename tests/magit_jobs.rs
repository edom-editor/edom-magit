//! vc's jobs as magit runs them: a job in the mode line and cancelled with `C-g`, and
//! remotes with the credentials kept out of what is shown. Moved from vc's tests (VC-0013).

use crate::common::*;
use edom_example_config as example_config;

use edom_api::host::Host;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use edom_core::{FakeRun, MemFs, MemProcesses};
use edom_test_support::{keys, type_str};
use edom_vc::VcProcessLog;

/// A version control job shows in the mode line, and `C-g` right after the command that
/// started it stops it (decision 0102): git is killed and the command says why.
// spec: packages/vc#R12, packages/vc#R37, packages/vc#R40, packages/vc#R41
#[test]
fn a_job_shows_in_the_mode_line_and_c_g_after_its_command_cancels_it() {
    let fs = Arc::new(MemFs::new());
    fs.set_home_dir("/home/me");
    fs.add_dir("/home/me/proj/.git");
    fs.add_file("/home/me/proj/a.txt", "a\n");
    let processes = Arc::new(MemProcesses::new());
    processes.program("git", |command| {
        match git_sub(command).first().map(String::as_str) {
            Some("status") => FakeRun::prints("# branch.oid abc\0# branch.head main\0"),
            Some("rev-parse") => FakeRun::prints("/home/me/proj/.git\n"),
            // The commit hangs until it is stopped.
            Some("commit") => FakeRun::prints("").held(),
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
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    // A refresh shows nothing.
    assert!(ed.progress_reporters().is_empty());
    keys(&mut ed, "c - a c");
    type_str(&mut ed, "Never");
    keys(&mut ed, "C-c C-c");
    let started = Instant::now();
    while processes.running() == 0 {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "git commit started"
        );
        ed.poll_background();
        std::thread::sleep(Duration::from_millis(2));
    }
    let job = ed.buffer_job(ed.current_buffer()).expect("shown");
    assert_eq!(job.text, "git commit");
    keys(&mut ed, "C-g");
    settle(&mut ed);
    assert!(processes.kills() >= 1, "git was stopped");
    let said = ed.message().unwrap_or_default().to_owned();
    assert!(said.contains("cancelled"), "{said}");
    assert!(ed.progress_reporters().is_empty());
}

// spec: packages/vc#R15, packages/vc#R46
#[test]
fn push_fetch_and_pull_with_a_remote_and_credentials_kept_out() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("git-e");
    let git = Git::new(&dir);
    git.commit("a.txt", "a\n", "First");
    let remote = dir.path("remote.git");
    run(
        &git.env,
        &dir.0,
        "git",
        &["init", "-q", "--bare", "remote.git"],
    );
    git.run(&["remote", "add", "origin", remote.to_str().unwrap()]);
    git.run(&[
        "remote",
        "add",
        "creds",
        "https://someone:s3cret@127.0.0.1:9/x.git",
    ]);
    let mut ed = real_editor(&git.env, &git.repo.join("a.txt"));
    keys(&mut ed, "SPC g g");
    settle(&mut ed);

    // P u without an upstream: where to is read, and becomes the upstream.
    keys(&mut ed, "P u");
    assert_eq!(prompt(&ed), "Push main to: ");
    answer(&mut ed, "origin/main");
    settle(&mut ed);
    assert_eq!(
        run(
            &git.env,
            &remote,
            "git",
            &["log", "-1", "--format=%s", "main"]
        ),
        "First\n"
    );
    assert_eq!(
        git.run(&["rev-parse", "--abbrev-ref", "main@{upstream}"]),
        "origin/main\n"
    );
    assert!(ed.text().contains("Merge:    origin/main"), "{}", ed.text());

    // f u fetches the upstream's remote; F u pulls.
    git.commit("b.txt", "b\n", "Second");
    keys(&mut ed, "P p");
    settle(&mut ed);
    git.run(&["reset", "-q", "--hard", "HEAD~1"]);
    keys(&mut ed, "f u");
    settle(&mut ed);
    keys(&mut ed, "F u");
    settle(&mut ed);
    assert_eq!(git.subject("HEAD"), "Second");

    // A remote whose URL has a password: what fails says so without it.
    keys(&mut ed, "f e");
    answer(&mut ed, "creds");
    settle(&mut ed);
    let message = ed.message().unwrap_or("").to_owned();
    assert!(!message.contains("s3cret"), "{message}");
    for (line, _, output) in ed.api().vc_process_log(&git.repo) {
        assert!(
            !line.contains("s3cret") && !output.contains("s3cret"),
            "{line} {output}"
        );
    }
    let messages = ed
        .buffers()
        .into_iter()
        .find(|b| ed.buffer_name(*b) == Some("*Messages*"))
        .map(|b| ed.buffer(b).unwrap().text())
        .unwrap_or_default();
    assert!(!messages.contains("s3cret"), "{messages}");
    keys(&mut ed, "`");
    assert!(!ed.text().contains("s3cret"), "{}", ed.text());
    assert!(
        ed.text()
            .contains("git push -v origin main:refs/heads/main"),
        "{}",
        ed.text()
    );
}
