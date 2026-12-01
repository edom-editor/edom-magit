//! Blame (VC-0009): `git blame --porcelain` of a file shown as magit-blame's "headings"
//! style, in a view of its own: each chunk of lines that one commit last changed is a
//! section, headed by the commit's short hash, author, date and summary, with the lines
//! below. The section motions go from chunk to chunk (`C-j`, `C-k`, `g j`, `g k`), `RET`
//! shows the commit, `q` goes back to the file.

use std::collections::HashMap;
use std::path::Path;

use edom_protocol::{BufferId, Effect, WireError};

use crate::git;
use crate::kind::GitView;
use edom_api::here;
use edom_api::Command;
use edom_api::Ed;
use edom_vc::section::{face, Line, Section, Thing};
use edom_vc::{vc_error, Step};
use edom_vc::{Vc, VcStateAccess};

/// One chunk: consecutive lines from one commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Chunk {
    pub hash: String,
    /// The line of the file it starts at, from 1.
    pub line: usize,
    pub lines: Vec<String>,
}

/// What porcelain output says about a commit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CommitInfo {
    pub author: String,
    pub time: i64,
    pub summary: String,
}

/// Read `git blame --porcelain`.
pub(crate) fn parse(text: &str) -> (Vec<Chunk>, HashMap<String, CommitInfo>) {
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut commits: HashMap<String, CommitInfo> = HashMap::new();
    let mut current: Option<(String, usize, bool)> = None;
    for line in text.lines() {
        if let Some(content) = line.strip_prefix('\t') {
            let Some((hash, final_line, starts)) = current.take() else {
                continue;
            };
            match chunks.last_mut() {
                Some(chunk) if !starts && chunk.hash == hash => {
                    chunk.lines.push(content.to_owned());
                }
                _ => chunks.push(Chunk {
                    hash: hash.clone(),
                    line: final_line,
                    lines: vec![content.to_owned()],
                }),
            }
            continue;
        }
        let words: Vec<&str> = line.split(' ').collect();
        let is_header = words.len() >= 3
            && words[0].len() >= 40
            && words[0].chars().all(|c| c.is_ascii_hexdigit());
        if is_header {
            // `<hash> <orig> <final> <count>` starts a group of lines; a header without the
            // count goes on with the group before.
            let final_line = words[2].parse().unwrap_or(1);
            current = Some((words[0].to_owned(), final_line, words.len() >= 4));
            commits.entry(words[0].to_owned()).or_default();
            continue;
        }
        let Some((hash, _, _)) = &current else {
            continue;
        };
        let info = commits.entry(hash.clone()).or_default();
        if let Some(author) = line.strip_prefix("author ") {
            info.author = author.to_owned();
        } else if let Some(time) = line.strip_prefix("author-time ") {
            info.time = time.parse().unwrap_or(0);
        } else if let Some(summary) = line.strip_prefix("summary ") {
            info.summary = summary.to_owned();
        }
    }
    (chunks, commits)
}

/// `YYYY-MM-DD` of a Unix time, in UTC.
use edom_api::time::utc_date as date;

/// `git blame --porcelain --no-textconv` (the diffs run without textconv, A-02) with the
/// blame menu's arguments as they were when the blame was asked, which the view keeps
/// (`view_args`, R31).
pub(crate) fn refresh_steps(ed: &Ed, repo: &Path, path: &str, view_args: &[String]) -> Vec<Step> {
    let args = view_args.to_vec();
    let mut all = vec![
        "blame".to_owned(),
        "--porcelain".to_owned(),
        "--no-textconv".to_owned(),
    ];
    all.extend(args);
    all.extend(["--".to_owned(), path.to_owned()]);
    vec![git::step(ed, repo, all)]
}

pub(crate) fn sections(path: &str, text: &str) -> Vec<Section> {
    let (chunks, commits) = parse(text);
    if chunks.is_empty() {
        return vec![Section::new(
            "none",
            Thing::None,
            Line::of(format!("(nothing to blame in {path})"), Some(face::DIM)),
        )];
    }
    chunks
        .into_iter()
        .map(|chunk| {
            let info = commits.get(&chunk.hash).cloned().unwrap_or_default();
            let uncommitted = chunk.hash.chars().all(|c| c == '0');
            let mut heading = Line::new();
            heading.push(
                chunk.hash[..7.min(chunk.hash.len())].to_owned(),
                Some(face::HASH),
            );
            if uncommitted {
                heading.push(" Not committed yet", Some(face::DIM));
            } else {
                heading.push(format!(" {}", info.author), Some(face::BOOKMARK));
                heading.push(format!(" {}", date(info.time)), Some(face::DIM));
                heading.push(format!(" {}", info.summary), None);
            }
            let mut section = Section::new(
                format!("chunk:{}", chunk.line),
                Thing::Blame {
                    hash: chunk.hash.clone(),
                    line: chunk.line,
                },
                heading,
            );
            section.body = chunk
                .lines
                .iter()
                .map(|l| Line::of(l.clone(), None))
                .collect();
            section
        })
        .collect()
}

/// magit-blame-addition: blame the file the buffer visits, at its line.
fn blame(ed: &mut Ed, buffer: BufferId) -> Result<(), WireError> {
    let (path, line) = match &ed.vc_kind_of::<GitView>(buffer).cloned() {
        Some(GitView::Blame { path }) => (path.clone(), None),
        _ => {
            let file = ed
                .buffer_file(buffer)
                .map(Path::to_owned)
                .ok_or_else(|| vc_error("The buffer visits no file"))?;
            let root = ed
                .vc_root(buffer, ".git")
                .ok_or_else(|| vc_error("Not inside a git repository"))?;
            let relative = file
                .strip_prefix(&root)
                .map_err(|_| vc_error("The file is not in the repository"))?
                .to_string_lossy()
                .into_owned();
            let leaf = ed.buf(buffer)?;
            (relative, Some(leaf.line_of(leaf.point()) + 1))
        }
    };
    let repo = ed
        .vc_repository(buffer)
        .map(Path::to_owned)
        .or_else(|| ed.vc_root(buffer, ".git"))
        .ok_or_else(|| vc_error("Not inside a git repository"))?;
    // The menu's arguments now, kept by the view for every later read (R31).
    let args = ed.transient_args("magit-blame");
    let id = ed.vc_open_with(GitView::Blame { path }, &repo, Some(args))?;
    if let Some(view) = ed.vc_mut().views.get_mut(&id) {
        if let Some(line) = line {
            view.goto = Some(line);
            // A view already shown goes to the line too when this read arrives, as a
            // first read does (R32).
            view.loaded = false;
        }
    }
    Ok(())
}

pub(crate) fn install(ed: &mut Ed) {
    ed.define_command(
        Command::new(
            "magit-blame-addition",
            Effect::External,
            "Show the file the buffer visits as chunks of lines, each headed by the commit that \
             last changed them (git blame), with point on the same line; RET shows the commit, \
             C-j and C-k go from chunk to chunk, q goes back.",
            here!(),
        )
        .run(|ed, inv| blame(ed, inv.buffer)),
    );
}

/// Put point in the blame view `buffer` on the line that stands for line `line` (from
/// 1) of the file.
pub(crate) fn vc_blame_goto(ed: &mut Ed, buffer: BufferId, line: usize) {
    let Some(view) = ed.vc_ref().views.get(&buffer) else {
        return;
    };
    let target = view
        .rendered
        .nodes
        .iter()
        .rev()
        .find_map(|n| match &n.thing {
            Thing::Blame { line: start, .. } if *start <= line => {
                Some(n.line + 1 + (line - start).min(n.end - n.line - 2))
            }
            _ => None,
        });
    if let Some(target) = target {
        ed.vc_goto_line(buffer, target, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PORCELAIN: &str = "\
1111111111111111111111111111111111111111 1 1 2
author Ann
author-time 1700000000
summary First
filename f
\tone
1111111111111111111111111111111111111111 2 2
\ttwo
2222222222222222222222222222222222222222 3 3 1
author Bob
author-time 0
summary Second
filename f
\tthree
";

    // spec: packages/magit#R14
    #[test]
    fn porcelain_blame_is_read_in_chunks() {
        let (chunks, commits) = parse(PORCELAIN);
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].lines, ["one", "two"]);
        assert_eq!((chunks[1].line, chunks[1].lines.len()), (3, 1));
        assert_eq!(commits[&chunks[1].hash].author, "Bob");
        let sections = sections("f", PORCELAIN);
        assert_eq!(sections[0].heading.text, "1111111 Ann 2023-11-14 First");
        assert_eq!(sections[1].heading.text, "2222222 Bob 1970-01-01 Second");
    }

    // spec: packages/magit#R14
    #[test]
    fn dates_are_civil() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(951_782_400), "2000-02-29");
    }
}
