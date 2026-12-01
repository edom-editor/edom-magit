//! magit's transient menus (docs/design/decisions/vc.md, VC-0007 to VC-0012), and what their
//! keys do to real repositories: scripted git checks that a switch toggled in a menu
//! reaches the command line; the real git, on temporary repositories, checks each
//! command's effect. A test that needs a program it cannot find says so and passes.

use crate::common::*;
use edom_example_config as example_config;

use std::path::Path;
use std::sync::Arc;

use edom_core::{FakeRun, KeyOutcome, MemFs, MemProcesses};
use edom_test_support::{keys, type_str};

// spec: packages/magit#R16
// spec: packages/magit#R8
#[test]
fn a_menu_toggles_switches_and_passes_them_to_its_command() {
    let fs = Arc::new(MemFs::new());
    fs.set_home_dir("/home/me");
    fs.add_dir("/home/me/proj/.git");
    fs.add_file("/home/me/proj/a.txt", "a\n");
    let processes = Arc::new(MemProcesses::new());
    processes.program("git", |command| {
        match git_sub(command).first().map(String::as_str) {
            Some("status") => FakeRun::prints("# branch.oid abc\0# branch.head main\0"),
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
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    let status = ed.current_buffer();
    let windows = ed.window_count();

    // c opens the commit menu below the status buffer, which has the keyboard.
    assert_eq!(
        keys(&mut ed, "c"),
        KeyOutcome::Ran {
            command: "magit-commit".into()
        }
    );
    assert_eq!(ed.transient_menu(), Some("magit-commit"));
    assert_eq!(ed.window_count(), windows + 1);
    let menu = ed.text();
    assert!(
        menu.starts_with("Arguments\n -a  Include every tracked change (--all)"),
        "{menu}"
    );
    assert!(
        menu.contains("New\n c   commit the staged changes\n"),
        "{menu}"
    );
    assert!(menu.contains(" w   edit only the message"), "{menu}");
    // What the menu's keys do, as describe-key tells.
    let found = ed.describe_key(&"- a".parse().unwrap()).unwrap();
    assert_eq!(found.command, "transient-argument");
    assert_eq!(found.layer, "transient");
    assert_eq!(
        ed.describe_key(&"c".parse().unwrap()).unwrap().command,
        "magit-commit-create"
    );
    // Keys the menu does not have do nothing there.
    assert!(matches!(keys(&mut ed, "j"), KeyOutcome::Unbound(_)));
    assert_eq!(ed.transient_menu(), Some("magit-commit"));

    // Toggle -a on, -e on and off again; an option reads its value.
    keys(&mut ed, "- a");
    keys(&mut ed, "- e");
    keys(&mut ed, "- e");
    assert_eq!(ed.transient_values(), ["--all"]);
    keys(&mut ed, "= A");
    assert_eq!(prompt(&ed), "Author to record: ");
    answer(&mut ed, "Ann <a@x>");
    assert_eq!(ed.transient_values(), ["--all", "--author=Ann <a@x>"]);
    assert!(ed.text().contains("(--author=Ann <a@x>)"), "{}", ed.text());

    // q leaves the menu and its window.
    keys(&mut ed, "q");
    assert_eq!(ed.transient_menu(), None);
    assert_eq!(ed.window_count(), windows);
    assert_eq!(ed.current_buffer(), status);

    // The switches are what the commit runs with; nothing staged is fine with --all.
    keys(&mut ed, "c - a c");
    assert_eq!(ed.transient_menu(), None);
    assert_eq!(name(&ed), "COMMIT_EDITMSG");
    type_str(&mut ed, "All of it");
    keys(&mut ed, "C-c C-c");
    settle(&mut ed);
    let commits: Vec<Vec<String>> = processes
        .spawned()
        .iter()
        .map(git_sub)
        .filter(|a| a.first().is_some_and(|s| s == "commit"))
        .collect();
    assert_eq!(
        commits,
        [["commit", "--cleanup=whitespace", "--all", "-m", "All of it"]]
    );
    assert_eq!(ed.current_buffer(), status);
    assert_eq!(ed.window_count(), windows, "the diff beside went with it");

    // The next time the menu opens, its switches are off again.
    keys(&mut ed, "c");
    assert!(ed.transient_values().is_empty());
    keys(&mut ed, "ESC");
    assert_eq!(ed.transient_menu(), None);

    // ? lists every menu; a menu's key there opens that menu.
    keys(&mut ed, "?");
    assert_eq!(ed.transient_menu(), Some("magit-dispatch"));
    assert!(ed.text().contains(" z   stashes"), "{}", ed.text());
    // As magit's, the blame menu is not here (B is bisect's): it is in the file dispatch.
    assert!(!ed.text().contains("Blame"), "{}", ed.text());
    keys(&mut ed, "z");
    assert_eq!(ed.transient_menu(), Some("magit-stash"));
    keys(&mut ed, "C-g");
    assert_eq!(ed.transient_menu(), None);
    assert_eq!(ed.window_count(), windows);
}

// spec: packages/magit#R7, packages/magit#R9, packages/magit#R29
#[test]
fn branches_commits_stashes_and_tags_on_a_real_repository() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("git-a");
    let git = Git::new(&dir);
    git.commit("a.txt", "one\ntwo\nthree\n", "Zero");
    git.commit("b.txt", "b\n", "First");
    let mut ed = real_editor(&git.env, &git.repo.join("a.txt"));
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    let status = ed.current_buffer();

    // b c: a new branch at the current one, checked out.
    keys(&mut ed, "b c");
    assert_eq!(prompt(&ed), "Create branch starting at: ");
    accept(&mut ed);
    answer(&mut ed, "feature");
    settle(&mut ed);
    assert_eq!(git.branch(), "feature");
    assert!(ed.text().starts_with("Head:     feature "), "{}", ed.text());
    // b m renames it, b l checks out main, b x deletes it after a yes.
    keys(&mut ed, "b m");
    accept(&mut ed);
    answer(&mut ed, "topic");
    settle(&mut ed);
    assert_eq!(git.branch(), "topic");
    keys(&mut ed, "b l");
    answer(&mut ed, "main");
    settle(&mut ed);
    assert_eq!(git.branch(), "main");
    keys(&mut ed, "b x");
    answer(&mut ed, "topic");
    assert_eq!(prompt(&ed), "Delete branch topic? (yes or no) ");
    answer(&mut ed, "yes");
    settle(&mut ed);
    assert_eq!(git.run(&["branch", "--list", "topic"]), "");

    // c - a c: commit every change, nothing staged.
    git.write("a.txt", "one\nTWO\nthree\n");
    keys(&mut ed, "g r");
    settle(&mut ed);
    keys(&mut ed, "c - a c");
    assert_eq!(name(&ed), "COMMIT_EDITMSG");
    assert_eq!(ed.window_count(), 2, "the diff is beside the message");
    type_str(&mut ed, "Second");
    keys(&mut ed, "C-c C-c");
    settle(&mut ed);
    assert_eq!(ed.current_buffer(), status);
    assert_eq!(git.subject("HEAD"), "Second");
    assert_eq!(git.run(&["status", "--porcelain"]), "");

    // c e: what is staged goes into the last commit, its message stays.
    git.write("c.txt", "c\n");
    keys(&mut ed, "g r");
    settle(&mut ed);
    goto(&mut ed, "c.txt");
    keys(&mut ed, "s");
    settle(&mut ed);
    keys(&mut ed, "c e");
    settle(&mut ed);
    assert_eq!(git.subject("HEAD"), "Second");
    assert_eq!(
        git.run(&["show", "--name-only", "--format=", "HEAD"]),
        "a.txt\nc.txt\n"
    );

    // c w: the message only; what is staged stays staged.
    git.write("d.txt", "d\n");
    git.run(&["add", "d.txt"]);
    keys(&mut ed, "g r");
    settle(&mut ed);
    keys(&mut ed, "c w");
    settle(&mut ed);
    assert_eq!(name(&ed), "COMMIT_EDITMSG");
    assert!(ed.text().starts_with("Second\n"), "{}", ed.text());
    type_str(&mut ed, " commit");
    keys(&mut ed, "C-c C-c");
    settle(&mut ed);
    assert_eq!(git.subject("HEAD"), "Second commit");
    assert_eq!(git.run(&["diff", "--cached", "--name-only"]), "d.txt\n");

    // c F on a commit: an instant fixup folds what is staged into it.
    goto(&mut ed, "First");
    assert!(
        line_at_point(&ed).ends_with("First"),
        "{}",
        line_at_point(&ed)
    );
    keys(&mut ed, "c F");
    settle(&mut ed);
    assert_eq!(
        git.run(&["log", "--format=%s"]),
        "Second commit\nFirst\nZero\n",
        "no fixup! commit is left"
    );
    assert_eq!(
        git.run(&["show", "--name-only", "--format=", "HEAD~1"]),
        "b.txt\nd.txt\n"
    );

    // z z stashes with a message; the status buffer lists it; z p pops it at point.
    git.write("a.txt", "changed\n");
    keys(&mut ed, "g r");
    settle(&mut ed);
    keys(&mut ed, "z z");
    assert_eq!(prompt(&ed), "Stash message: ");
    answer(&mut ed, "wip");
    settle(&mut ed);
    assert_eq!(git.run(&["status", "--porcelain"]), "");
    assert!(
        ed.text().contains("Stashes (1)\nstash@{0} On main: wip"),
        "{}",
        ed.text()
    );
    keys(&mut ed, "z l");
    settle(&mut ed);
    assert_eq!(name(&ed), "magit-stashes: repo");
    assert!(
        ed.text().starts_with("stash@{0} On main: wip"),
        "{}",
        ed.text()
    );
    keys(&mut ed, "q");
    assert_eq!(ed.current_buffer(), status);
    goto(&mut ed, "stash@{0}");
    keys(&mut ed, "z p");
    settle(&mut ed);
    assert_eq!(git.run(&["stash", "list"]), "");
    assert_eq!(
        std::fs::read_to_string(git.repo.join("a.txt")).unwrap(),
        "changed\n"
    );
    // x on a stash drops it, after a yes.
    keys(&mut ed, "z z");
    answer(&mut ed, "again");
    settle(&mut ed);
    goto(&mut ed, "stash@{0}");
    keys(&mut ed, "x");
    assert_eq!(prompt(&ed), "Drop stash@{0}? (yes or no) ");
    answer(&mut ed, "yes");
    settle(&mut ed);
    assert_eq!(git.run(&["stash", "list"]), "");

    // t t tags the current branch; t - a t writes an annotated tag's message.
    goto(&mut ed, "Head:");
    keys(&mut ed, "t t");
    answer(&mut ed, "v1");
    assert_eq!(prompt(&ed), "Place v1 on: ");
    accept(&mut ed);
    settle(&mut ed);
    assert_eq!(git.run(&["tag"]), "v1\n");
    keys(&mut ed, "t - a t");
    answer(&mut ed, "v2");
    accept(&mut ed);
    assert_eq!(name(&ed), "TAG_EDITMSG");
    type_str(&mut ed, "Release two");
    keys(&mut ed, "C-c C-c");
    settle(&mut ed);
    assert_eq!(git.run(&["cat-file", "-t", "v2"]), "tag\n");
    assert_eq!(
        git.run(&["tag", "-l", "--format=%(contents:subject)", "v2"]),
        "Release two\n"
    );
    keys(&mut ed, "t x");
    answer(&mut ed, "v1");
    answer(&mut ed, "yes");
    settle(&mut ed);
    assert_eq!(git.run(&["tag"]), "v2\n");

    // The process buffer lists what ran, with how it ended.
    keys(&mut ed, "`");
    settle(&mut ed);
    assert_eq!(name(&ed), "vc-process: repo");
    let log = ed.text();
    assert!(log.contains("  0 git tag -d v1"), "{log}");
    assert!(log.contains("  0 git stash push -m wip"), "{log}");
}

// spec: packages/magit#R9, packages/magit#R10, packages/magit#R18, packages/magit#R19
#[test]
fn merge_cherry_pick_revert_and_reset_on_a_real_repository() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("git-b");
    let git = Git::new(&dir);
    git.commit("a.txt", "a\n", "Base");
    git.run(&["checkout", "-q", "-b", "side"]);
    git.commit("side.txt", "s\n", "On the side");
    git.run(&["checkout", "-q", "-b", "other", "main"]);
    git.commit("other.txt", "o\n", "Other work");
    git.run(&["checkout", "-q", "main"]);
    git.commit("main.txt", "m\n", "Main work");
    let mut ed = real_editor(&git.env, &git.repo.join("a.txt"));
    keys(&mut ed, "SPC g g");
    settle(&mut ed);

    // m m merges a branch read.
    keys(&mut ed, "m m");
    assert_eq!(prompt(&ed), "Merge: ");
    answer(&mut ed, "side");
    settle(&mut ed);
    assert!(git.repo.join("side.txt").exists());
    assert!(
        git.subject("HEAD").starts_with("Merge branch 'side'"),
        "{}",
        git.subject("HEAD")
    );

    // In the log of every branch: A A cherry-picks the commit at point.
    keys(&mut ed, "l a");
    settle(&mut ed);
    assert_eq!(name(&ed), "magit-log: repo");
    goto(&mut ed, "Other work");
    keys(&mut ed, "A A");
    settle(&mut ed);
    assert_eq!(git.subject("HEAD"), "Other work");
    assert!(git.repo.join("other.txt").exists());

    // _ _ reverts the commit at point with a commit.
    keys(&mut ed, "g r");
    settle(&mut ed);
    goto(&mut ed, "Main work");
    keys(&mut ed, "_ _");
    settle(&mut ed);
    assert_eq!(git.subject("HEAD"), "Revert \"Main work\"");
    assert!(!git.repo.join("main.txt").exists());

    // O s resets softly to the commit at point; O h hard after a yes.
    let before = git.run(&["rev-parse", "HEAD~1"]).trim().to_owned();
    keys(&mut ed, "g r");
    settle(&mut ed);
    goto(&mut ed, "Other work");
    keys(&mut ed, "O s");
    assert_eq!(prompt(&ed), "Soft reset main to: ");
    accept(&mut ed);
    settle(&mut ed);
    assert_eq!(git.run(&["rev-parse", "HEAD"]).trim(), before);
    assert_eq!(git.run(&["diff", "--cached", "--name-only"]), "main.txt\n");
    keys(&mut ed, "O h");
    answer(&mut ed, "HEAD");
    assert!(
        prompt(&ed).starts_with("Reset hard to HEAD?"),
        "{}",
        prompt(&ed)
    );
    answer(&mut ed, "yes");
    settle(&mut ed);
    assert_eq!(git.run(&["status", "--porcelain"]), "");
}

// spec: packages/magit#R11, packages/magit#R12
#[test]
fn interactive_rebase_round_trip_on_a_real_repository() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("git-c");
    let git = Git::new(&dir);
    git.commit("base.txt", "base\n", "Base");
    git.commit("a.txt", "a\n", "Add a");
    git.commit("b.txt", "b\n", "Add b");
    git.commit("c.txt", "c\n", "Add c");
    let mut ed = real_editor(&git.env, &git.repo.join("base.txt"));
    keys(&mut ed, "SPC g g");
    settle(&mut ed);

    // r i on the oldest of the three: the list of commits in a buffer.
    goto(&mut ed, "Add a");
    keys(&mut ed, "r i");
    settle(&mut ed);
    assert_eq!(name(&ed), "git-rebase-todo: repo");
    let text = ed.text();
    let lines: Vec<&str> = text.lines().take(3).collect();
    assert!(
        lines[0].starts_with("pick ") && lines[0].ends_with(" Add a"),
        "{text}"
    );
    assert!(lines[2].ends_with(" Add c"), "{text}");
    assert!(text.contains("# Rebase onto "), "{text}");
    // Move c above b, make it a fixup of a, drop b; u undoes an action like any edit.
    goto(&mut ed, "Add c");
    keys(&mut ed, "M-k");
    assert!(line_at_point(&ed).ends_with("Add c"));
    assert!(
        ed.text().lines().nth(1).unwrap().ends_with("Add c"),
        "{}",
        ed.text()
    );
    keys(&mut ed, "f");
    assert!(line_at_point(&ed).ends_with("Add b"), "on to the next line");
    keys(&mut ed, "d");
    keys(&mut ed, "u");
    goto(&mut ed, "Add b");
    assert!(line_at_point(&ed).starts_with("pick"), "{}", ed.text());
    keys(&mut ed, "d");
    let text = ed.text();
    assert!(text.lines().nth(1).unwrap().starts_with("fixup "), "{text}");
    assert!(text.lines().nth(2).unwrap().starts_with("drop "), "{text}");
    keys(&mut ed, "C-c C-c");
    settle(&mut ed);
    assert_eq!(git.run(&["log", "--format=%s"]), "Add a\nBase\n");
    assert!(git.repo.join("c.txt").exists() && !git.repo.join("b.txt").exists());

    // r m stops at a commit for amending: the status buffer says so, r r goes on.
    git.commit("d.txt", "d\n", "Add d");
    git.commit("e.txt", "e\n", "Add e");
    keys(&mut ed, "g r");
    settle(&mut ed);
    goto(&mut ed, "Add d");
    keys(&mut ed, "r m");
    settle(&mut ed);
    assert!(ed.text().starts_with("edit "), "{}", ed.text());
    keys(&mut ed, "Z Z");
    settle(&mut ed);
    assert!(
        ed.text().contains("Rebasing (r r continue"),
        "{}",
        ed.text()
    );
    // While rebasing, the menu has the rebase's actions.
    keys(&mut ed, "r");
    assert!(ed.text().contains(" r   go on"), "{}", ed.text());
    assert!(!ed.text().contains("with a plan to edit"), "{}", ed.text());
    keys(&mut ed, "r");
    settle(&mut ed);
    assert!(!ed.text().contains("Rebasing"), "{}", ed.text());
    assert_eq!(
        git.run(&["log", "--format=%s"]),
        "Add e\nAdd d\nAdd a\nBase\n"
    );
}

// spec: packages/magit#R5, packages/magit#R14
#[test]
fn blame_and_staging_lines_on_a_real_repository() {
    if !have("git") {
        return;
    }
    let dir = TempDir::new("git-d");
    let git = Git::new(&dir);
    git.commit("a.txt", "one\ntwo\nthree\n", "Three lines");
    git.commit("a.txt", "one\ntwo\nthree\nfour\n", "Four lines");
    let mut ed = real_editor(&git.env, &git.repo.join("a.txt"));

    // SPC g b on line 4 of the file: its chunks, point on the same line.
    let file = ed.current_buffer();
    let at = ed.buffer(file).unwrap().line_start(3);
    ed.set_point(file, at).unwrap();
    keys(&mut ed, "SPC g b");
    settle(&mut ed);
    assert_eq!(name(&ed), "magit-blame: repo");
    let text = ed.text();
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines[0].ends_with(" Test ") || lines[0].contains(" Test "),
        "{text}"
    );
    assert!(lines[0].ends_with("Three lines"), "{text}");
    assert_eq!(&lines[1..4], ["one", "two", "three"]);
    assert!(lines[4].ends_with("Four lines"), "{text}");
    assert_eq!(line_at_point(&ed), "four");
    // C-k goes to the chunk's heading, RET shows its commit.
    keys(&mut ed, "C-k");
    assert!(line_at_point(&ed).ends_with("Four lines"));
    keys(&mut ed, "RET");
    settle(&mut ed);
    assert!(ed.text().contains("    Four lines"), "{}", ed.text());
    assert!(ed.text().contains("+four"), "{}", ed.text());

    // Visual lines of a hunk: s stages them only.
    git.write("a.txt", "ONE\ntwo\nthree\nFOUR\n");
    keys(&mut ed, "SPC g g");
    settle(&mut ed);
    goto(&mut ed, "modified");
    keys(&mut ed, "TAB");
    goto(&mut ed, "-one");
    keys(&mut ed, "V j");
    assert_eq!(
        ed.evil_state(),
        Some(edom_core::EvilState::Visual { linewise: true })
    );
    keys(&mut ed, "s");
    settle(&mut ed);
    assert_eq!(ed.evil_state(), Some(edom_core::EvilState::Normal));
    assert_eq!(
        git.run(&["diff", "--cached", "-U0", "--no-color"])
            .lines()
            .filter(|l| l.starts_with(['+', '-']) && !l.starts_with("+++") && !l.starts_with("---"))
            .collect::<Vec<_>>(),
        ["-one", "+ONE"]
    );
    assert!(git.run(&["diff"]).contains("+FOUR"));
    // ... and u unstages selected lines of the staged hunk.
    goto(&mut ed, "Staged changes");
    let staged_at = point_line(&ed);
    goto_from(&mut ed, "modified", staged_at);
    keys(&mut ed, "TAB");
    let staged_at = point_line(&ed);
    goto_from(&mut ed, "+ONE", staged_at);
    keys(&mut ed, "V");
    keys(&mut ed, "u");
    settle(&mut ed);
    let cached = git.run(&["diff", "--cached", "-U0", "--no-color"]);
    assert!(
        !cached.contains("+ONE") && cached.contains("-one"),
        "{cached}"
    );
}
