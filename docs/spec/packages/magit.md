# The magit package

The package `magit` (`packages/magit`) is a porcelain for git in the manner of magit, with
evil-collection's keys: the status, log, diff, revision, stash and blame views, their
commands, magit's transient menus, and interactive rebase (VC-0005, VC-0007 to VC-0011,
VC-0013). Views, jobs, message buffers, the process buffer and the section commands are the
[`vc`](vc.md) package's; this file says only what `magit` adds.

## 1. Scope

In scope: the git views this package reads (which `git` commands, how their output becomes
sections), its commands and their keys, its menus and their switches, the questions it
asks, interactive rebase lists, blame, and its services.

Not in scope: anything [`vc.md`](vc.md) specifies (opening, reading, folding and rendering
views; the job runner, trust and environment; `vc_act` and what follows; message buffers;
the process buffer; the mode-line segment); transient menus' behaviour (the core's).

## 2. Terms

As in [`vc.md`](vc.md#2-terms), and:

- **Git view**: a view of a git kind (`GitStatus`, `GitLog`, `GitDiff`, `GitRevision`,
  `GitStashes`, `GitBlame`).
- **Thing at point**: the innermost of a hunk, a file, a list (Untracked, Unstaged,
  Staged), a commit, a stash, a branch, at point.
- **Menu**: a transient defined with `define_transient`: switches and options (its
  *arguments*) and groups of suffixes (key, description, command), some groups shown only
  in a state (a merge, rebase, cherry-pick or revert in progress).
- **Todo list**: the buffer `git-rebase-todo: BASENAME`, one `ACTION HASH SUBJECT` line
  per commit, oldest first.

## 3. Interface

Manifest: `magit`, on by default, depends on `vc`; no programs of its own (it runs `git`
through `vc`), faces or segments. Setting: `magit-diff-refine-hunk` (true, false or
`all`; default true: the hunk at point is refined, R48), anyone may set it.

Layers (`NODE_PRECEDENCE`): `magit`, `magit/normal`, `magit/emacs`, `magit/visual` (git
views); `git-rebase`, `git-rebase/normal` (todo lists). Aliases: `magit-mode-map` →
`magit`, `git-rebase-mode-map` → `git-rebase`.

Every command is `external` unless marked `local`.

### Commands with keys in the views

| Command | `magit/normal` | `magit/emacs` | `magit/visual` |
|---|---|---|---|
| `magit-stage` | `s` | `s` | `s` |
| `magit-unstage` | `u` | `u` | `u` |
| `magit-stage-modified` | `S` | `S` | |
| `magit-unstage-all` | `U` | `U` | |
| `magit-discard` | `x` | `k` | `x` |
| `magit-apply` | `a` | `a` | |
| `magit-reverse` | `-` | `v` | |
| `magit-diff` (menu) | `d` | `d` | `d` |
| `magit-diff-refresh` (menu, `local`) | `D` | `D` | |
| `magit-diff-more-context` | `+` | `+` | |
| `magit-diff-less-context` | `=` | `-` | |
| `magit-diff-default-context` | `0` | `0` | |
| `magit-jump-to-diffstat-or-diff` (`local`) | `g d` | `j` | |
| `magit-diff-visit-worktree-file` | `C-RET` | `C-RET` | |
| `magit-diff-visit-file-other-window` | `C-x 4 RET` | `C-x 4 RET` | |

Global: `magit-status` on `SPC g g` (evil leader). The example configuration adds
`SPC g b` (`magit-blame-addition`) and `SPC g l` (`magit-log-buffer-file`).

### Menus (keys in `magit/normal` / `magit/emacs`) and their suffixes

| Menu | Keys | Arguments | Suffixes |
|---|---|---|---|
| `magit-commit` | `c` / `c` | `-a --all`, `-e --allow-empty`, `-n --no-verify`, `-R --reset-author`, `-s --signoff`, `=A --author=` | `c` create, `e` extend, `a` amend, `w` reword, `f` fixup, `s` squash, `F` instant-fixup, `S` instant-squash (`magit-commit-*`) |
| `magit-branch` | `b` / `b` | | `b` `magit-checkout`, `l` `magit-branch-checkout`, `c` `magit-branch-and-checkout`, `s` `-spinoff`, `n` `-create`, `m` `-rename`, `X` `-reset`, `x` `-delete` |
| `magit-push` | `P`, `p` / `P` | `-f --force-with-lease`, `-F --force`, `-h --no-verify`, `-n --dry-run`, `-u --set-upstream`, `-t --follow-tags` | `p` `magit-push-current-to-pushremote`, `u` `-to-upstream`, `e` `magit-push-current`, `o` `magit-push-other`, `T` `magit-push-tag`, `t` `magit-push-tags` |
| `magit-pull` | `F` / `F` | `-f --ff-only`, `-r --rebase`, `-A --autostash`, `-F --force` | `p` `magit-pull-from-pushremote`, `u` `-from-upstream`, `e` `magit-pull-branch` |
| `magit-fetch` | `f` / `f` | `-p --prune`, `-t --tags`, `-F --force` | `p` `-from-pushremote`, `u` `-from-upstream`, `e` `-other`, `a` `-all`, `o` `-branch` (`magit-fetch-*`) |
| `magit-merge` | `m` / `m` | `-f --ff-only`, `-n --no-ff`, `-s --strategy=`, `-X --strategy-option=`, `-b -Xignore-space-change`, `-w -Xignore-all-space` | not merging: `m` plain, `n` nocommit, `s` squash; merging: `m` commit, `a` abort (`magit-merge-*`) |
| `magit-rebase` | `r` / `r` | `-k --keep-empty`, `-r --rebase-merges`, `-u --update-refs`, `-d --committer-date-is-author-date`, `-t --ignore-date`, `-a --autosquash`, `-A --autostash`, `-i --interactive`, `-h --no-verify` | not rebasing: `p` onto-pushremote, `u` onto-upstream, `e` branch, `i` interactive, `m` edit-commit, `k` remove-commit, `f` autosquash; rebasing: `r` continue, `s` skip, `e` edit, `a` abort (`magit-rebase-*`) |
| `magit-stash` | `z` / `z` | `-u --include-untracked`, `-a --all` | `z` both, `i` index, `x` keep-index, `a` apply, `p` pop, `k` drop, `l` list, `v` show, `b` branch (`magit-stash-*`) |
| `magit-tag` | `t` / `t` | `-f --force`, `-a --annotate`, `-s --sign` | `t` `magit-tag-create`, `x` `magit-tag-delete` |
| `magit-cherry-pick` | `A` / `A` | `-F --ff`, `-x -x`, `-m --mainline=` | not picking: `A` `magit-cherry-copy`, `a` `magit-cherry-apply`; picking: `A` continue, `s` skip, `a` abort (`magit-cherry-pick-*`) |
| `magit-revert` | `_` / `V` | `-E --no-edit`, `-m --mainline=` | not reverting: `_` `magit-revert-and-commit`, `v` `magit-revert-no-commit`; reverting: `_` continue, `s` skip, `a` abort (`magit-revert-*`) |
| `magit-reset` | `O` / `X` | | `b` `magit-branch-reset`, `f` `magit-file-checkout`, `m` mixed, `s` soft, `h` hard, `k` keep, `i` index, `w` worktree (`magit-reset-*`) |
| `magit-log` | `l` / `l` | `-n -n`, `-A --author=`, `-F --grep=`, `-G -G`, `-S -S`, `-m --no-merges`, `-p --first-parent`, `-D --simplify-by-decoration` | `l` current, `h` head, `o` other, `L` branches, `b` all-branches, `a` all (`magit-log-*`) |
| `magit-diff` | `d` / `d` (and `d` in `magit/visual`) | `-- ` (files, `a,b`), `-b --ignore-space-change`, `-w --ignore-all-space`, `-U -U`, `-W --function-context`, `-A --diff-algorithm=`, `-M -M`, `-C -C`, `-i --ignore-submodules=`, `-s --stat` | `d` `magit-diff-dwim`, `r` `-range`, `p` `-paths`, `u` `-unstaged`, `s` `-staged`, `w` `-working-tree`, `c` `magit-show-commit`, `t` `magit-stash-show` |
| `magit-diff-refresh` | `D` / `D` | as `magit-diff` | `g` `magit-diff-do-refresh`, `s` `magit-diff-set-default-arguments`, `t` `magit-diff-toggle-refine-hunk`, `+` `-more-context`, `=` `-less-context`, `0` `-default-context` |
| `magit-blame` | none (`B` in `magit-file-dispatch`) | `-w -w`, `-r --root`, `-P --first-parent`, `-M -M`, `-C -C` | `b` `magit-blame-addition` |
| `magit-dispatch` | `?`, `h` / `?`, `h` | | every menu above by its key (not the blame menu; `D` `magit-diff-refresh`), and `a` apply, `v` `magit-reverse`, `x` discard, `s` stage, `u` unstage, `S` stage-modified, `U` unstage-all, `g` `edom-vc-refresh`, `` ` `` `edom-vc-process-buffer` |
| `magit-file-dispatch` | `C-c M-g` (global) | | `B` `magit-blame`, `b` `magit-blame-addition`, `L` `magit-log`, `l` `magit-log-buffer-file`, `d` `magit-diff-buffer-file`, `D` `magit-diff`, `c` `magit-commit`, `g` `magit-status` (R16) |

Commands with no key of their own besides the menus: `magit-status`, `magit-diff-dwim`,
`magit-diff-range`, `magit-diff-paths`, `magit-diff-working-tree`, `magit-diff-staged`,
`magit-diff-unstaged`, `magit-diff-buffer-file`, `magit-diff-do-refresh`,
`magit-diff-set-default-arguments`, `magit-diff-toggle-refine-hunk` (`local`),
`magit-diff-visit-file` (`edom-vc-visit`'s `RET` does the same on a hunk), `magit-revert-no-commit`
(`-` runs it on a commit, R46), `magit-log-buffer-file`, `magit-blame-addition`,
`magit-stash-list`, `magit-stash-show`, `magit-stash-branch`, `magit-file-checkout`,
`magit-show-commit`.

Keys that cannot be magit's own, and why: in `magit/normal` less context is `=` (`-` is
evil-collection's key for magit's `v`), the jump to the diffstat is `g d` (`j` is a line
down), and in the refresh menu less context is `=` (`-` starts the arguments' keys there);
`C-u` inside a menu is not passed to its suffix, so `magit-diff-toggle-refine-hunk`'s `all`
is had by a prefix argument to `M-x magit-diff-toggle-refine-hunk` or the setting.

### Todo-list commands (`local` unless said)

| Command | `git-rebase/normal` | `git-rebase` |
|---|---|---|
| `git-rebase-pick`, `-reword`, `-edit`, `-squash`, `-fixup`, `-drop` | `p`, `r`, `e`, `s`, `f`, `d` | |
| `git-rebase-move-line-up` | `M-k` | `M-p` |
| `git-rebase-move-line-down` | `M-j` | `M-n` |
| `git-rebase-finish` (`external`) | `Z Z` | `C-c C-c` |
| `git-rebase-cancel` | `Z Q` | `C-c C-k` |

Functions of the registry (edom decision 0184), by magit's names, which any language calls:
`magit-toplevel`, `magit-get-current-branch`, `magit-get-upstream-branch`,
`magit-get-push-branch`, `magit-list-local-branch-names`,
`magit-list-remote-branch-names`, `magit-list-remotes`, `magit-list-tags` (R54 to R57).

### magit's options and hooks

The audit of step 11 of edom's package model (2026-11-30): magit's user options and hooks
(magit, magit-section and git-commit, as their manual and docstrings describe them), and
what this package does about each. **Provided** names edom's equivalent; **hard-coded**
says what the package does instead, on purpose; **out** says why there is nothing. A row
covers a family of options when they share a status. The one upstream option mapped onto a
setting of the package is `magit-diff-refine-hunk` (the manifest's feature, design §8.7).
The package runs no hooks of its own, so no upstream hook is an alias; a major mode's
`MODE-hook` is run by the core for every mode.

| Option or hook | Status | What edom does, or why not |
|---|---|---|
| `magit-mode-hook`, `magit-status-mode-hook`, `magit-log-mode-hook`, `magit-diff-mode-hook`, `magit-revision-mode-hook`, `magit-stashes-mode-hook`, `magit-process-mode-hook`, `magit-section-mode-hook`, `git-rebase-mode-hook` | provided | the core runs each major mode's `MODE-hook` (`run-mode-hooks`); the modes are vc's and this package's (section 3) |
| `magit-blame-mode-hook` | provided | as above: `magit-blame-mode` is the blame view's major mode here, not a minor mode over the file |
| `magit-diff-refine-hunk` | provided | `edom-magit-diff-refine-hunk`, mapped by the manifest; edom's default is t, magit's nil (R48) |
| `magit-pre-refresh-hook`, `magit-post-refresh-hook`, `magit-refresh-buffer-hook`, `magit-setup-buffer-hook`, `magit-create-buffer-hook`, `magit-pre-display-buffer-hook`, `magit-post-display-buffer-hook` | out | a view is read by vc's jobs and drawn when they end ([`vc.md`](vc.md) R11); no hook runs around it yet. A hook here would be a new package hook (edom decision 0186) |
| `magit-status-sections-hook`, `magit-status-headers-hook`, `magit-revision-sections-hook`, `magit-diff-sections-hook`, `magit-refs-sections-hook`, `magit-stash-sections-hook` | hard-coded | the sections are fixed in order (R3, R4): Lisp cannot insert sections into a native view |
| `magit-post-commit-hook`, `magit-commit-post-finish-hook`, `git-commit-post-finish-hook`, `magit-post-stage-hook`, `magit-post-unstage-hook` | out | no hook runs after a commit or a stage; the views are read again ([`vc.md`](vc.md) R11) |
| `git-commit-setup-hook`, `git-commit-mode-hook`, `git-commit-major-mode` | hard-coded | a message buffer is vc's, in `text-mode` ([`vc.md`](vc.md) R17); `text-mode-hook` runs in it |
| `git-commit-finish-query-functions`, `git-commit-style-convention-checks`, `git-commit-summary-max-length` | out | a message is checked only for being empty ([`vc.md`](vc.md) R17) |
| `git-commit-known-pseudo-headers`, `git-commit-use-local-message-ring`, `git-commit-cd-to-toplevel` | out | no pseudo-header commands or message ring; git runs at the top of the work tree |
| `magit-section-movement-hook`, `magit-section-highlight-hook`, `magit-section-unhighlight-hook`, `magit-section-set-visibility-hook` | out | the section commands are vc's and run no hooks ([`vc.md`](vc.md) R4 to R6) |
| `magit-section-initial-visibility-alist`, `magit-section-cache-visibility` | hard-coded | files' hunks start folded, and a fold set by hand is kept when a view is read again ([`vc.md`](vc.md) R4) |
| `magit-section-show-child-count` | hard-coded | t: a list's heading shows its count (R3) |
| `magit-section-visibility-indicator` | hard-coded | a folded section's heading ends in `…` |
| `magit-section-disable-line-numbers`, `magit-section-keep-region-overlay` | out | line numbers and region drawing are the core's, not set per view |
| `magit-display-buffer-function`, `magit-display-buffer-noselect`, `magit-bury-buffer-function` | hard-coded | a view is shown in the selected window and made current ([`vc.md`](vc.md) R1); `q` quits its window |
| `magit-generate-buffer-name-function`, `magit-buffer-name-format`, `magit-uniquify-buffer-names` | hard-coded | `magit: REPO`, `magit-log: REPO`, ... ([`vc.md`](vc.md) R2) |
| `magit-refresh-status-buffer`, `magit-refresh-verbose` | hard-coded | the status is read again after every act ([`vc.md`](vc.md) R11); timings are not said |
| `magit-save-repository-buffers` | out | buffers visiting the work tree are not saved before git runs |
| `magit-auto-revert-mode`, `magit-auto-revert-immediately`, `magit-auto-revert-tracked-only` | hard-coded | after an act, unmodified buffers visiting a file of the work tree whose file changed are reverted (`vc_revert_files`) |
| `magit-prefix-use-buffer-arguments`, `magit-direct-use-buffer-arguments`, `magit-status-use-buffer-arguments` | hard-coded | a view keeps its own arguments, and a repository remembers the diff arguments last used (R40) |
| `magit-no-confirm`, `magit-slow-confirm` | hard-coded | every destructive act asks, yes or no (R6, R9): nothing lets it run unasked |
| `magit-no-message`, `magit-verbose-messages` | hard-coded | each act says its result once ([`vc.md`](vc.md) R11) |
| `magit-delete-by-moving-to-trash` | hard-coded | nil: an untracked file is deleted, after R6's question |
| `magit-ellipsis` | hard-coded | `…` |
| `magit-completing-read-function`, `magit-dwim-selection` | hard-coded | the core's completion; the thing at point is offered first |
| `magit-update-other-window-delay`, `magit-view-git-manual-method` | out | no view follows point in another window; no manual commands |
| `magit-git-executable`, `magit-git-global-arguments` | hard-coded | `git` from the project's environment, with vc's fixed arguments ([`vc.md`](vc.md) R10, R83); a program a package runs is named in its manifest |
| `magit-git-debug`, `magit-process-log-max`, `magit-process-timestamp-format` | hard-coded | the process buffer keeps each run's command, output and exit ([`vc.md`](vc.md) R33) |
| `magit-process-popup-time`, `magit-process-display-mode-line-error`, `magit-process-error-message-regexps`, `magit-process-finish-apply-ansi-colors`, `magit-process-ensure-unix-line-ending` | hard-coded | a failure is said in the echo area with git's message, and the process buffer is shown only on request ([`vc.md`](vc.md) R11, R33) |
| `magit-process-password-prompt-regexps`, `magit-process-username-prompt-regexps`, `magit-process-yes-or-no-prompt-regexp`, `magit-process-prompt-functions`, `magit-process-find-password-functions`, `magit-credential-cache-daemon-socket` | out | git runs with no terminal and `GIT_TERMINAL_PROMPT=0` ([`vc.md`](vc.md) R10): it never asks |
| `magit-prefer-remote-upstream`, `magit-list-refs-sortby`, `magit-tramp-pipe-stty-settings` | out | no upstream is chosen for the user; refs in git's order; no TRAMP |
| `magit-status-initial-section`, `magit-status-goto-file-position` | hard-coded | point starts at the top of a new status |
| `magit-status-show-hashes-in-headers`, `magit-status-margin` | hard-coded | the head line shows the branch and subject (R3); no margin |
| `magit-diff-expansion-threshold`, `magit-diff-highlight-hunk-body`, `magit-diff-highlight-hunk-region-functions`, `magit-diff-unmarked-lines-keep-foreground` | hard-coded | hunks start folded in the status and open in a diff; vc draws the hunk at point ([`vc.md`](vc.md) R4, R71) |
| `magit-diff-refine-ignore-whitespace` | hard-coded | refinement compares words as git printed them ([`vc.md`](vc.md) R70) |
| `magit-diff-adjust-tab-width`, `magit-diff-paint-whitespace`, `magit-diff-paint-whitespace-lines`, `magit-diff-highlight-trailing`, `magit-diff-highlight-indentation`, `magit-diff-hide-trailing-cr-characters` | out | whitespace is not painted in a diff |
| `magit-diff-extra-stat-arguments` | hard-coded | `--stat` is a diff argument like the others (R39, [`vc.md`](vc.md) R68) |
| `magit-diff-visit-previous-blob`, `magit-diff-visit-avoid-head-blob` | hard-coded | `RET` on a removed line visits the old side's copy, on an added line the file ([`vc.md`](vc.md) R66, R67) |
| `magit-diff-buffer-file-locked`, `magit-log-buffer-file-locked` | hard-coded | t: one diff or log view per repository and kind ([`vc.md`](vc.md) R2) |
| `magit-revision-show-gravatars`, `magit-revision-insert-related-refs`, `magit-revision-use-hash-sections`, `magit-revision-headers-format`, `magit-revision-fill-summary-line`, `magit-revision-filter-files-on-follow` | hard-coded | a revision shows git's header fields and its diff (R4); no avatars, related refs or filling |
| `magit-log-margin`, `magit-log-select-margin`, `magit-reflog-margin`, `magit-cherry-margin`, `magit-stashes-margin`, `magit-refs-margin`, `magit-refs-margin-for-tags` | hard-coded | the author and relative date follow the subject, dimmed (R4); there is no margin |
| `magit-log-section-commit-count`, `magit-log-auto-more` | hard-coded | the status lists 10 recent commits, a log 256 (R2, R4) |
| `magit-log-show-refname-after-summary`, `magit-log-highlight-keywords`, `magit-log-header-line-function`, `magit-log-trace-definition-function`, `magit-log-revision-headers-format`, `magit-log-remove-graph-args` | hard-coded | a commit line is graph, hash, `(REFS)`, subject (R4); `-L` tracing is not offered |
| `magit-log-select-show-usage` | out | no commit-selecting log: commands read a revision in the minibuffer |
| `magit-commit-ask-to-stage`, `magit-commit-show-diff`, `magit-commit-diff-inhibit-same-window` | hard-coded | with nothing staged a commit fails, naming `-a` (R29); the staged diff is shown beside the message (R7) |
| `magit-commit-extend-override-date`, `magit-commit-reword-override-date`, `magit-commit-squash-confirm` | hard-coded | git's own dates; extend and reword pass no date (R7) |
| `magit-branch-read-upstream-first`, `magit-branch-prefer-remote-upstream`, `magit-branch-adjust-remote-upstream-alist`, `magit-branch-rename-push-target`, `magit-branch-direct-configure`, `magit-published-branches` | hard-coded | git's defaults for upstreams and push targets; the branch menu reads the start point after the name |
| `magit-remote-add-set-remote.pushDefault`, `magit-remote-direct-configure`, `magit-prefer-push-default`, `magit-fetch-modules-jobs` | out | no remote menu or submodules |
| `magit-refs-show-commit-count`, `magit-refs-pad-commit-counts`, `magit-refs-show-remote-prefix`, `magit-refs-primary-column-width`, `magit-refs-focus-column-width`, `magit-refs-filter-alist`, `magit-visit-ref-behavior` | out | there is no refs view |
| `magit-blame-styles`, `magit-blame-echo-style`, `magit-blame-time-format`, `magit-blame-read-only`, `magit-blame-disable-modes`, `magit-blame-mode-lighter`, `magit-blame-goto-chunk-hook` | hard-coded | blame is a read-only view of chunks headed by their commits (R14), one style |
| `git-rebase-auto-advance`, `git-rebase-show-instructions`, `git-rebase-confirm-cancel` | hard-coded | an action key moves to the next line; no instructions are shown; `Z Q` leaves without asking (R11, R12) |
| `magit-clone-default-directory`, `magit-clone-set-remote.pushDefault`, `magit-clone-name-alist`, `magit-clone-url-format` | out | no clone command |
| `magit-repository-directories`, `magit-repolist-columns` | out | no repository list |
| `magit-wip-mode` and the `magit-wip-*` options, `magit-submodule-*`, `magit-ediff-*`, `magit-bisect-*`, `magit-worktree-*`, `magit-sparse-checkout-*` | out | those commands are not built |
| `magit-unstage-committed`, `magit-reverse-atomically` | hard-coded | committed changes cannot be unstaged (R46); a reversal is one `git apply -R` |
| `magit-bind-magit-project-status`, `magit-define-global-key-bindings` | hard-coded | `SPC g g` and `C-c M-g` are bound (section 3); there is no project menu |

Totals: 3 provided, 36 hard-coded, 17 out (rows; the functions of R54 to R57 besides).

Services provided: `vc-status-command` (`magit-status` for a git head), `FocusLayer`
(`magit` in git views, `git-rebase` in todo lists), `vc-buffer` (todo lists, kind
`Other`). Event used: `KillBuffer`.

## 4. Behaviour

### Views and the programs they run

- **R1.** `magit-status` MUST open the `GitStatus` view of the nearest directory with
  `.git` above the buffer's (or the view's repository); outside one, fail with `vc-error`
  `Not inside a git repository: DIR`.
- **R2.** Reading the status MUST run, in order: `git status --porcelain=v2 --branch -z
  --untracked-files=normal`; `git diff --no-ext-diff --no-textconv --no-color`; the same with
  `--cached`; and, each allowed to fail, `git log -n 10 FORMAT`, `git log FORMAT
  @{upstream}..HEAD`, `git rev-parse --absolute-git-dir`, `git for-each-ref` of
  `refs/heads`, `refs/remotes`, `refs/tags`, `git stash list`, `git remote` (each through
  `git_step`, [`vc.md#R10`](vc.md)).
- **R3.** The status MUST show, in order: `Head:     BRANCH SUBJECT`; `Untracked files (N)`
  with each file; `Unstaged changes (N)` and `Staged changes (N)` with each file as
  `STATUS   PATH  +A -D` and its hunks folded; the stashes; and the commits not pushed, or
  else `Recent commits`. Lists that are empty are left out.
- **R4.** Logs (`GitLog`) MUST run `git log --graph -n256` with a unit-separated format of
  hash, short hash, refs, subject, author and relative date, then the view's arguments;
  a commit line shows the graph, short hash, `(REFS)` and subject, author and date dimmed.
  A revision runs `git log -1` with its header fields, then `git show --format=
  --no-ext-diff --no-textconv --no-color --diff-merges=first-parent HASH`. Stashes run
  `git stash list` with name, subject and relative date.

### Staging and discarding

- **R5.** `magit-stage` MUST stage the hunk or file at point (`git apply --cached` of the
  hunk's patch, written to the git directory; `git add` of a file); on the Unstaged list
  every tracked file; on Untracked every untracked file. In visual state it stages the
  selected lines of a hunk only. `magit-unstage` is the inverse on staged things.
  `magit-stage-modified` stages every tracked change, `magit-unstage-all` unstages all.
- **R6.** `magit-discard` MUST ask before acting: `Discard hunk of PATH?`,
  `Discard unstaged changes in PATH?`, `Discard the selected lines?`, `Delete PATH?` (an
  untracked file), `Drop STASH?` (a stash), and act only on yes.

### Commits, branches and the rest

- **R7.** `magit-commit-create` and `-amend` MUST open a message buffer with git's message
  template and the staged diff beside it; `C-c C-c` commits with the commit menu's arguments
  ([`vc.md#R17`](vc.md)). `-extend` runs `git commit --amend --no-edit` with the menu's
  arguments (`--verbose` left out); `-reword` amends with `--only`.
- **R8.** A menu's switches and options MUST be toggled in the menu and passed to its
  suffix commands' `git` command lines.
- **R9.** These MUST ask first: deleting a branch (`Delete branch BRANCH?`), a remote branch
  (`Delete NAME on REMOTE?`), a tag (`Delete tag TAG?`), dropping a stash (`Drop NAME?`),
  a hard reset (`Reset hard to TARGET? Uncommitted changes are lost`), resetting the
  checked-out branch hard (`Reset BRANCH (checked out) hard to TARGET?`), a worktree reset,
  checking a file out of a revision (`Make FILE what REV has?`), and aborting a merge,
  rebase, cherry-pick or revert (`Abort the WHAT?`).
- **R10.** The merge, rebase, cherry-pick and revert menus MUST show their in-progress
  group iff git is in that state, and their start group otherwise. The state is read from
  the git directory each time a menu is drawn (R19).

### Interactive rebase

- **R11.** `magit-rebase-interactive` MUST open a todo list of the commits from the base
  (exclusive) to `HEAD`, oldest first, written to `GITDIR/EDOM_REBASE_TODO`; the action keys
  set the line's action and move to the next line; `M-k`/`M-j` move a line; other edits are
  ordinary text edits (undoable).
- **R12.** `git-rebase-finish` MUST write the list atomically and run
  `git rebase -i ARGS BASE` with `GIT_SEQUENCE_EDITOR` set to `cp -- 'FILE'` (FILE quoted for
  `sh`), as `vc_act` (`Rebased`). `git-rebase-cancel` leaves it.
- **R13.** While a rebase is in progress, `magit-rebase-edit` MUST edit the rest of its list
  (`GITDIR/rebase-merge/git-rebase-todo`) the same way and write it back there.

### Blame

- **R14.** `magit-blame-addition` MUST open a `GitBlame` view of the buffer's file
  (`git blame --porcelain` with the blame menu's arguments): its lines in chunks, each headed
  by its commit, with point on the line the file's point was on.

### Lifecycle

- **R15.** Disabling MUST remove the porcelain: git views then say
  `No package reads this buffer: enable magit (package-enable)` when read.

### Settled cases

- **R16.** As magit's, the blame menu `magit-blame` MUST have no key in `magit/normal` or
  `magit/emacs` and MUST NOT be among `magit-dispatch`'s suffixes (`B` there is magit's
  bisect, which edom does not have yet: it stays free). It MUST be `B` in
  `magit-file-dispatch`, a menu on `C-c M-g` (magit's global key) of what magit does for the
  buffer's file: `B` `magit-blame`, `b` `magit-blame-addition`, `L` `magit-log`, `l`
  `magit-log-buffer-file`, `D` `magit-diff`, `c` `magit-commit`, `g` `magit-status`.
- **R17.** `magit-status` MUST have no global key of its own: magit's `C-x g` is the core's
  `browse-url`, and `SPC g g` (the evil leader) is its key.

### The status, continued

- **R18.** Under `Head:` the status MUST show `Merge:    UPSTREAM` when the branch has an
  upstream, with ` (ahead A, behind B)` when either is not 0; and, while git is in a
  sequence (R19), a section right after the head titled `Rebasing`, `Merging`,
  `Cherry-picking` or `Reverting` with its keys (`r r continue, r s skip, r a abort`, ...),
  and for a rebase the lines of `rebase-merge/git-rebase-todo` that are neither blank nor
  comments.
- **R19.** What git is in the middle of MUST be read from the git directory: a rebase when
  `rebase-merge` or `rebase-apply` is there, else a merge (`MERGE_HEAD`), else a cherry-pick
  (`CHERRY_PICK_HEAD`), else a revert (`REVERT_HEAD`). The git directory is `git rev-parse
  --absolute-git-dir`'s answer, else `REPO/.git`.
- **R20.** Unmerged files (porcelain v2's `u` records) MUST be listed in `Unstaged changes`
  as `unmerged   PATH` with no hunk that can be staged or discarded
  ([`vc.md#R49`](vc.md)); `s` on one runs `git add -- PATH` (marking it resolved), `x` on
  one fails with `vc-error` `Resolve the conflict first`.
- **R21.** Every diff read into sections (R2, R4: `git diff`, `git diff --cached`, `git
  show`) MUST be asked for with `--src-prefix=a/ --dst-prefix=b/ --no-relative`, so neither
  the owner's nor the repository's `diff.noprefix`, `diff.mnemonicPrefix` or `diff.relative`
  changes the paths read or the hunk patches staged.
- **R22.** The commits not pushed (R2's `git log FORMAT @{upstream}..HEAD`) MUST be read
  with `-n 256`, as the log is (R4); the recent commits with `-n 10`.

### Acting, continued

- **R23.** Each `git apply` (staging, unstaging or discarding a hunk or lines) MUST read a
  patch file of its own (or standard input), written when the command is given; a queued
  `git apply` never reads another command's patch. The file is removed when its job
  answers. In a repository on a host the patch is written there, and the rebase list
  written and read there, as [remote-files R202](../platform/remote-files.md#R202) says.
- **R24.** There MUST be at most one todo list per repository: `r i`, `r m`, `r k` and `r e`
  while one is open show it, say `A rebase list is open`, and read nothing.
- **R25.** A list from `HASH^` MUST fall back to every commit of `HEAD` and `--root` only
  when `HASH` has no parent (`git rev-parse --verify --quiet HASH^` fails while `git
  rev-parse --verify --quiet HASH` succeeds). Any other failure ends with git's message and
  opens no list.
- **R26.** Writing a running rebase's list back (R13) MUST fail, creating nothing, when
  `rebase-merge` is gone (the rebase ended meanwhile); the list then stays in its buffer.
- **R27.** A rebase list holds no merge commits (`git log --no-merges`). With
  `--rebase-merges` among the menu's arguments, `r i`, `r m` and `r k` MUST fail with
  `vc-error` `An interactive rebase of merges is not supported (leave -r off)`: the list
  given to git would drop git's `label`, `reset` and `merge` lines.
- **R28.** An answer naming a revision, branch, tag, remote, stash or file that starts
  with `-` MUST be refused with `vc-error` `Not a name: ANSWER`; no answer is passed to git
  where it could be read as an option.
- **R29.** Also asked first: `NAME is not fully merged; delete it anyway?` (when `git branch
  -d` says `not fully merged`; a yes runs `git branch -D`), and `Make the working tree what
  TARGET has? Uncommitted changes are lost` (the worktree reset). `magit-commit-create`
  with a status buffer listing nothing staged, and neither `--all` nor `--allow-empty`,
  MUST fail with `vc-error` `Nothing staged (stage with s, or commit with -a)`.
- **R30.** `Delete PATH?` (R6, an untracked file or directory) MUST remove `REPO/PATH` and
  what is under it without following a link (a link is removed, not what it names), refuse
  a path [`vc.md#R47`](vc.md) refuses, and read the repository's views again.
- **R31.** `git blame` MUST be run with `--no-textconv` (the diffs run without textconv,
  A-02) and with the blame menu's arguments as they were when the blame was asked, not as
  they are at a later read.
- **R32.** Blaming the file a blame view already shows MUST read it again and put point on
  the line asked for, as the first blame does (R14).
- **R33.** A remote branch `REMOTE/BRANCH` (checking out, pushing, pulling, fetching,
  deleting) MUST be split by the longest remote name of `git remote` that is followed by
  `/` and a non-empty branch; where a remote is needed and none prefixes the name, it fails
  with `vc-error` `NAME is not on a remote`.

### Who writes the rebase list, and what it names

- **R34.** A todo list's lines are what git runs (an `exec` or `x` line is a shell command
  run as the owner), so a todo list MUST take edits only from the owner: an edit of a todo
  list's text by a guarded principal or the remote-control client (the commands that only
  edit, `spec/security/principals.md#R44`, or a Lisp batch) MUST be refused with
  `effect-denied`, and `git-rebase-finish` MUST refuse, with `vc-error` `The rebase list was
  changed by NAME; nothing was run`, a list a transaction of a principal other than the
  owner ever changed.
- **R35.** A stash taken from point (`x` and `z k` drop, `z a` apply, `z p` pop, `z b`
  branch on a stash's line) is `stash@{N}` as the last read listed it, and a job queued
  before it (a `z z`, a pull with `--autostash`) shifts every N. The command MUST act on the
  stash the owner saw: it runs only when
  `stash@{N}` still names the commit the read listed for it (checked in the same job,
  before the act), and otherwise fails with `vc-error` `The stashes have changed; g reads
  them again` and changes nothing.
- **R36.** Names magit passes to git that were not typed whole (the branch part of
  `REMOTE/BRANCH` in a remote delete, pull or fetch, R33; the upstream and push target a
  rebase, pull or push uses; a ref or commit at point) are never options
  ([`vc.md#R60`](vc.md)).

### Hardening, third pass (2026-11-22)

- **R37.** A rebase list being edited is unsaved work that no file holds until `Z Z`
  (`spec/core/files.md#R83`): once changed, `kill-buffer`, `workspace-close` and quitting
  MUST ask about it as about a commit message (vc R56), and it MUST survive a crash as vc
  R61 says for messages.
- **R38.** No decision MUST be taken from the words of git's messages, which follow the
  owner's locale (`LANG`, `LC_ALL`, `LC_MESSAGES`): where magit acts on what a failure
  says (a branch `not fully merged`, R9), that step MUST run with `LC_MESSAGES=C` (or the
  decision MUST come from an exit status or a plumbing command), so that the same
  question is asked in every language.

### Diffs (decision 0171, VC-0023)

What a diff buffer shows and does that is the `vc` package's (refinement, context, the
diffstat, visiting a line in its side, revisions' copies of files, large diffs folded) is
[`vc.md`](vc.md) R66 to R73; these rules say what magit adds.

- **R39.** `d` (`magit-diff`) MUST open the diff menu over the buffer (a view, or a file's
  buffer in a repository) with the arguments of the diff shown when the buffer is a diff or
  revision buffer, else those remembered for the repository (R40), and the suffixes listed
  in §3. Each suffix MUST read its git diff with the menu's arguments: `d` dwim (R45), `r`
  a range (R42), `p` two files read (`git diff --no-index -- A B`, whose status 1 means the
  files differ, not a failure), `u` `git diff`, `s` `git diff --cached` (with a prefix
  argument, against a revision read), `w` the working tree against `HEAD` (with a prefix
  argument, a revision read), `c` a commit (`magit-show-commit`), `t` a stash. Each is a
  `GitDiff` view (or `GitRevision` for `c` and `t`) in the repository's `magit-diff:` (or
  `magit-revision:`) buffer. `magit-diff-buffer-file` (`d` in `magit-file-dispatch`) is `w`
  limited to the visited file.
- **R40.** The diff arguments MUST be remembered per repository (by the view's repository
  path) for the session: a suffix run from the menu remembers the menu's values for that
  repository; a diff command run any other way (`M-x`, `RET` on a commit, `z v`) uses the
  remembered ones; a repository with none uses magit's default, `--stat`. Nothing is
  written to disk. `D` (`magit-diff-refresh`, in a status, diff or revision buffer) opens
  with the buffer's own arguments: `g` reads that buffer again with the menu's values, `s`
  does so and remembers them for the repository; another diff buffer keeps its own.
- **R41.** Of the menus' arguments, only these MUST reach git, and only with these values:
  `-UN` (N a whole number at most 10,000), `--ignore-space-change`, `--ignore-all-space`,
  `--function-context`, `-M`, `-C`, `--diff-algorithm=` one of `default`, `minimal`,
  `patience`, `histogram`, `myers`, `--ignore-submodules=` one of `untracked`, `dirty`,
  `all`. Any other value (an option's answer such as `--output=FILE`) is dropped. `--stat`
  is not git's: the diffstat is written from the diff read ([`vc.md#R68`](vc.md)). The
  files of `-- ` (`a,b`, split at commas, trimmed, empty ones and ones with NUL dropped) go
  after `--`. The status's two diffs take the status buffer's options (`D` there), not its
  files. `git apply` of a patch from a view read with `-w` or `-b` is given
  `--ignore-whitespace`, and from one with `-U0` `--unidiff-zero`, as magit does.
- **R42.** `magit-diff-range` MUST read a range (completing branches, remote branches and
  tags from `git for-each-ref` and the 64 most recent commits with their subjects from `git
  log`, read as a job before the question; the question is asked only while the owner is
  still in the buffer it was asked from and no other question is open, else the echo area
  says so). The answer is `A..B`, `A...B` (from the merge base of A and B to B), or one
  revision (the working tree against it, `git diff REV`); either side of `..` may be
  empty, meaning `HEAD`, but not both. In a log with a region over two commits or more,
  the range is `OLDEST..NEWEST` of them and nothing is asked (R47).
- **R43.** A diff buffer's first line MUST say what it compares (magit's header line):
  `Unstaged changes`, `Staged changes`, `Changes from REV to the index`, `Changes from REV
  to the working tree`, `Changes from A to B`, `Changes on B since it forked from A`,
  `Changes from FILE to FILE`, with ` in FILE, FILE` when the menu limits the files; the
  line is cleaned of control and format characters and cut at 400 characters. Every
  `git diff` of a diff buffer MUST end its options with `--` before the files (none, the
  menu's, or the two of `p`), so no file is read as an option or a revision.
- **R44.** A range or revision answer MUST be refused, before anything runs, with `vc-error`
  `Not a range: TEXT` when it holds white space or a control character, has a second `..`
  after the first, or is `..`/`...` alone; with `vc-error` `Not a name: SIDE` when the
  whole answer or either side starts with `-` (R28, [`vc.md#R60`](vc.md)); with `vc-error`
  `A range is at most 1024 characters` past 1,024 characters; and with `bad-input`
  `Nothing given` when empty. A revision git does not know is git's failure, shown as the
  view's error ([`vc.md#R36`](vc.md)).
- **R45.** `magit-diff-dwim` MUST show, by the first of these that applies: the region's
  range in a log (R47); the staged changes on the Staged list, a staged file or hunk; the
  unstaged changes on the Unstaged or Untracked list, an unstaged file or hunk; a stash's
  revision; a commit's changes as the range `HASH^..HASH` (on a log line, a revision's head
  or a blame chunk); in a diff buffer, its diff again with the menu's arguments; else it
  reads a range (R42).
- **R46.** In a diff buffer the hunk and file commands MUST act as their thing's list says
  ([`vc.md`](vc.md) R6 with `Area`): an unstaged diff's hunks and files are `Unstaged`, a
  staged diff's (against `HEAD`) `Staged`, every other diff's and a revision's committed.
  On a committed hunk or file: `s` fails with `vc-error` `Cannot stage committed changes`;
  `x` with `vc-error` `Cannot discard committed changes (- reverses them)`; `u` reverses it
  in the index (`git apply --cached --reverse`, as magit-unstage-committed); `a`
  (`magit-apply`) applies it to the working tree (`git apply`); `-` (`magit-reverse`, `v`
  with evil off) asks `Reverse hunk of PATH?` or `Reverse changes to PATH?` and on a yes
  reverses it in the working tree (`git apply --reverse`). `-` on an unstaged hunk or file
  fails with `vc-error` `Unstaged changes cannot be reversed (x discards them)`; on a commit it is
  `magit-revert-no-commit`. A file's patch is its header and every hunk; a file with no
  hunk (a rename, a binary file) is `Nothing to reverse here` / `Nothing to apply here`.
  Each `git apply` reads a patch file of its own (R23).
- **R47.** In a log (or any view of commits), the commits the region covers (a visual
  selection, `V`, or Emacs's region) MUST be read when the diff menu opens (which then
  leaves visual state) or when a diff command runs with the region still there; two or more
  are the range `OLDEST..NEWEST` by the buffer's order (the newest first) for `d r` and
  `d d`. The region kept by the menu is used once, by the next diff command from the same
  buffer.
- **R48.** `magit-diff-refine-hunk` MUST say how a diff buffer starts: true refines the
  hunk at point, `all` every hunk, false none (magit's default is false; edom's is true).
  `magit-diff-toggle-refine-hunk` (`D t`) MUST change only that buffer: off when on, the
  hunk at point when off, every hunk with a prefix argument; it says `Hunk refinement off`,
  `Refining the hunk at point` or `Refining every hunk`.

### Hardening, seventh pass (2026-11-24)

- **R49.** *A patch file where git keeps its own.* A hunk or file patch applied from a diff
  or revision buffer (R46), as from the status, MUST be written in the repository's git
  directory as `git rev-parse --git-dir` names it (vc R51, R23), never at `REPO/.git` by
  assumption: in a linked worktree (`git worktree add`) or a submodule `.git` is a file,
  and every `s`, `u`, `a`, `-` and region action of a diff buffer there fails with the
  file system's error.
- **R50.** *`p` on a host compares and visits the host's files.* In a repository on a host,
  `magit-diff-paths`' two answers MUST be files of that host: a relative answer is under
  the repository there and is given to git as the host's path, not as edom's remote name;
  an absolute one is the host's own; and `RET` on the diff MUST visit the host's file
  (its remote name), never a file of this machine with the same path. An answer naming
  another machine is refused with `vc-error` `Not a file of HOST: NAME`.
- **R51.** *A submodule's diff is one line.* Every `git diff` and `git show` of a view MUST
  be given `--submodule=short`, so that `diff.submodule=log` or `diff` in the owner's or
  the repository's configuration cannot put a submodule's commits or its own files' hunks
  among the superproject's, where a hunk of `sub/file` would be offered for staging in a
  repository whose index does not have it.

### Eighth pass (2026-11-24)

- **R52.** *A running rebase's list is written back over the list it was read from.*
  Writing a running rebase's list back (R13, here or on a host) MUST fail, writing
  nothing, when `rebase-merge/git-rebase-todo` is no longer what `r e` read (its
  modification time, length or bytes): `vc-error` `The rebase list changed since r e read
  it: r e again`, the list staying in its buffer. git rewrites that file at every step
  (`git rebase --continue` from a terminal, `r r` from another status) and a new rebase
  makes a new one; the list read before then names commits already picked, which the
  next step picks again.
- **R53.** *What `C-c C-c` writes is what the rebase runs.* While a list's write to a host
  is in flight (remote-files R202), its buffer MUST take no edits (read-only, the echo
  area saying `The rebase list is being written`), so that the text closed and run is the
  text the owner last saw. Leaving the list meanwhile (`C-c C-k`, killing it) MUST say
  that the write goes on: for a running rebase the written list is the one git uses
  (`The rebase list was written before it was left: r e to change it`), and for a new
  rebase nothing is started.

### Functions (audit, 2026-11-30)

What magit's users and other packages call to ask about a repository, by magit's names
and with its argument and value shapes (edom decision 0184, design §8.7). A function is
answered on the editor's thread, so none runs git: each answers from the work tree's
files or from the last read of the repository's status.

- **R54.** `magit-toplevel` MUST give the top of the git work tree the current buffer is in
  (as R1 finds it) with a trailing `/`, or nil outside one. `magit-get-current-branch` MUST
  give the branch the work tree's `HEAD` names ([`vc.md`](vc.md) R85), nil for a detached
  head and outside a work tree; in a work tree on a host (or one whose `HEAD` cannot be
  read) it gives what the status last found, or nil. Neither runs a program.
- **R55.** `magit-get-upstream-branch` and `magit-get-push-branch` MUST give the upstream and
  the push target of the branch checked out (`origin/main`) as the last read of the
  repository's status found them (R2's `for-each-ref`), nil when git named none; a BRANCH
  argument other than nil or that branch MUST be refused with `bad-input`, as the status
  knows no other branch's.
- **R56.** `magit-list-local-branch-names`, `magit-list-remote-branch-names` (without
  `REMOTE/HEAD`), `magit-list-remotes` and `magit-list-tags` MUST give those names, in
  git's order, as the last read of the status found them.
- **R57.** R55's and R56's functions, while no status of the repository has been read in
  this session, MUST fail with `vc-error` `FUNCTION: the status of REPO has not been read
  (magit-status reads it)`, and outside a work tree with `vc-error` `FUNCTION: not inside a
  git repository`. An argument of magit's that is not taken (`magit-toplevel`'s DIRECTORY,
  `magit-list-remote-branch-names`' REMOTE and RELATIVE), given non-nil, MUST be refused
  with `bad-input` rather than ignored. They change nothing (`pure`).

## 5. State and persistence

In memory: todo lists by buffer (repository, file, base, arguments); the diff arguments
per repository for the session (R40) and the region's commits kept for the next diff
command (R47). On disk: the todo file
it writes into the repository's git directory (`EDOM_REBASE_TODO`, or git's own
`rebase-merge/git-rebase-todo`), and a hunk patch for each `git apply`, written there new
as `EDOM_HUNK-PID-N.patch` (N counting up in the session) and removed when its job answers
(R23). Every other change is made by `git`.

## 6. Errors

| Kind | Message | When |
|---|---|---|
| `vc-error` | `Not inside a git repository: DIR` | R1 |
| `vc-error` | git's message ([`vc.md#R11`](vc.md)) | any job |
| `not-vc` | `Not a version control buffer` | a view command outside a view |
| `not-vc` | `Not a rebase list` | a todo-list command outside a list |
| `vc-error` | `Already staged`, `Nothing to stage here`, `Nothing staged here`, `Not staged`, `Nothing to discard here`, `No changed line selected`, `Unstage the file first (u), then discard it` | R5, R6 |
| `vc-error` | `Nothing staged (stage with s, or commit with -a)` | R29 |
| `vc-error` | `No branch is checked out`, `NAME is not on a remote`, `Nothing to apply here` | R33, `a` |
| `vc-error` | `The buffer visits no file`, `The file is not in the repository` | R14, `magit-log-buffer-file` |
| `vc-error` | `Not a commit line`, `No commits to rebase after BASE`, `No interactive rebase is in progress`, `Nothing to rebase onto` | R11, R13 |
| `vc-error` | `A rebase list is open`, `An interactive rebase of merges is not supported (leave -r off)`, `Not a name: ANSWER`, `Resolve the conflict first` | R20, R24, R27, R28 |
| `effect-denied`, `vc-error` | an edit of a todo list not the owner's; `The rebase list was changed by NAME; nothing was run` | R34 |
| `vc-error` | `The stashes have changed; g reads them again` | R35 |
| `vc-error` | `Not a name: NAME` | R36 |
| `vc-error` | `Not a range: TEXT`, `Not a name: SIDE`, `A range is at most 1024 characters`; `bad-input` `Nothing given`, `No file given` | R44, `p` |
| `vc-error` | `Cannot stage committed changes`, `Cannot discard committed changes (- reverses them)`, `Unstaged changes cannot be reversed (x discards them)`, `Nothing to reverse here` | R46 |
| `vc-error` | `Not a buffer of diffs` | `D` outside a status, diff or revision buffer |
| (echo area) | `Range diff: you have moved on (d r asks again)` | R42 |
| `vc-error` | `FUNCTION: the status of REPO has not been read (magit-status reads it)`, `FUNCTION: not inside a git repository` | R57 |
| `bad-input` | `FUNCTION: only the branch checked out is known here, not BRANCH`, `FUNCTION: argument N is not supported here` | R55, R57 |

## 7. Security

All of [`vc.md#7-security`](vc.md#7-security). The sequence editor is `cp` with a quoted
path: no shell of edom's; git runs it through `sh` as it runs any `sequence.editor`.
Destructive commands ask (R6, R9, R29).

A malicious repository, once trusted, runs what its configuration names; untrusted it runs
nothing ([`vc.md#R9`](vc.md)). What it can still do to edom is bounded: its paths cannot
leave the repository (R30, [`vc.md#R47`](vc.md)); its configuration cannot change the paths
staged (R21); its git directory cannot redirect the patch and list edom writes there
([`vc.md#R51`](vc.md)); its commit template, merge message and rebase list are read with a
size limit ([`vc.md#R34`](vc.md)); its ref and remote names are never taken as options
(R28, R36). A remote's output is bounded as all output is ([`vc.md#R31`](vc.md)), and the
branch names a fetch brings from it are never options (R36).

A guarded package or the remote-control client cannot run magit's commands
([`vc.md#R52`](vc.md)), but may edit any buffer's text with the commands that only edit; in
a todo list that would be a shell command the owner's `Z Z` runs, so the list takes the
owner's edits only (R34).
`commit.template` may name any file the owner can read, which is then shown in the message
buffer: that is the repository's configuration acting, which trust allows.

What the owner types into the diff commands is bounded and kept from being an option:
a range's sides and a revision (R44), the menu's option values (R41), and files after `--`
(R41, R43). The file names `p` reads may be outside the repository: that is the owner
asking git to compare two files.

## 8. Performance

None beyond [`vc.md#8-performance`](vc.md#8-performance) (refinement off the editor's
thread and the bounds of [`vc.md`](vc.md) R70 and R73).

## 9. Conformance

Tests are in the `magit` crate, `tests/magit_menus.rs` (M),
`tests/magit_fixes.rs` (F), `tests/magit_views.rs` (V) and
`tests/magit_jobs.rs` (VM), the last two moved from vc's tests; unit tests in
`src/` (U).

| Rule | Test |
|---|---|
| R1 | V `the_git_status_buffer_stages_and_commits` |
| R2 | V `the_git_status_buffer_stages_and_commits` (fake git); U `git.rs::tests::porcelain_v2_status_is_read` |
| R3 | U `git.rs::tests::the_status_buffer_has_magits_sections` |
| R4 | V `the_git_porcelain_works_on_a_real_repository`; U `magit.rs::tests::stashes_are_listed_with_their_names` |
| R5 | V `the_git_status_buffer_stages_and_commits`; M `blame_and_staging_lines_on_a_real_repository` (lines) |
| R6 | V `the_git_status_buffer_stages_and_commits`; not every question checked |
| R7 | V `the_git_status_buffer_stages_and_commits`; M `branches_commits_stashes_and_tags_on_a_real_repository` |
| R8 | M `a_menu_toggles_switches_and_passes_them_to_its_command` |
| R9 | M `branches_commits_stashes_and_tags_on_a_real_repository`, `merge_cherry_pick_revert_and_reset_on_a_real_repository`; not every question checked |
| R10 | M `merge_cherry_pick_revert_and_reset_on_a_real_repository` |
| R11 | M `interactive_rebase_round_trip_on_a_real_repository`; U `rebase.rs::tests::paths_are_quoted_for_sh` |
| R12 | M `interactive_rebase_round_trip_on_a_real_repository`; U `rebase.rs::tests::paths_are_quoted_for_sh` (the editor's quoting) |
| R13 | unchecked |
| R14 | M `blame_and_staging_lines_on_a_real_repository`; U `blame.rs::tests::porcelain_blame_is_read_in_chunks`, `::dates_are_civil` |
| R15 | edom-majutsu's the_vc_packages_can_be_disabled_and_the_mode_line_shows_no_branch (commands go); the message unchecked |

| R16 | V `the_git_status_buffer_stages_and_commits` (B free, C-c M-g), M `a_menu_toggles_switches_and_passes_them_to_its_command` (not in magit-dispatch), `tests/magit_fixes.rs::blame_keeps_the_arguments_it_was_asked_with` (B of the file dispatch) |
| R17 | `core/tests/guide_keys.rs::the_key_reference_lists_every_global_key` (`C-x g` is `browse-url`) |

Also: U `magit.rs::tests::remote_branches_are_split_by_the_remotes_there_are` (branch
lists for the menus); VM `push_fetch_and_pull_with_a_remote_and_credentials_kept_out`
(push, fetch, pull suffixes).

| R18 | U `git.rs::tests::the_status_buffer_has_magits_sections` (no upstream); the sequence section: M `merge_cherry_pick_revert_and_reset_on_a_real_repository` (in part) |
| R19 | M `merge_cherry_pick_revert_and_reset_on_a_real_repository` (merge, cherry-pick, revert) |
| R20 | U `git.rs::tests::unmerged_files_are_listed_and_their_combined_diff_is_no_ones_hunk`, `git.rs::tests::combined_diffs_are_left_out`; F `unmerged_files_are_shown_staged_whole_and_not_discarded` |
| R21 | F `diffs_are_read_with_their_prefixes_and_unpushed_commits_with_a_limit`, `a_hunk_stages_with_diff_noprefix_set_on_a_real_repository` |
| R22 | F `diffs_are_read_with_their_prefixes_and_unpushed_commits_with_a_limit` |
| R23 | F `each_apply_reads_a_patch_of_its_own_and_the_file_goes`, `a_hunk_stages_with_diff_noprefix_set_on_a_real_repository` |
| R24, R25 | F `rebase_lists_fall_back_to_root_only_for_a_root_and_are_one_per_repository` |
| R26 | unchecked |
| R27 | F `an_interactive_rebase_of_merges_is_refused` |
| R28 | F `answers_starting_with_a_dash_are_refused` (the merge prompt; every prompt goes through the one check) |
| R29 | M `branches_commits_stashes_and_tags_on_a_real_repository` (in part) |
| R30 | unchecked |
| R31 | F `blame_keeps_the_arguments_it_was_asked_with` |
| R32 | F `blaming_again_goes_to_the_line_asked_for_on_a_real_repository` |
| R33 | U `magit.rs::tests::remote_branches_are_split_by_the_remotes_there_are` |

| R34, R35 | untested (third pass) |
| R36 | U `magit.rs::tests::name_parts_git_would_take_for_options_are_refused` (the check; each command's use of it unchecked) |
| R39 | D `the_menus_arguments_reach_git_and_files_come_after_the_separator`, `ranges_are_read_in_magits_forms_and_the_arguments_are_kept_per_repository`, `refinement_follows_point_and_context_changes_on_a_real_repository` (`D`); `p`, `w` with a prefix and `magit-diff-buffer-file` unchecked |
| R40 | D `ranges_are_read_in_magits_forms_and_the_arguments_are_kept_per_repository` |
| R41 | U `diff.rs::tests::only_known_arguments_reach_git_and_paths_go_after_the_separator`; D `the_menus_arguments_reach_git_and_files_come_after_the_separator` |
| R42 | U `diff.rs::tests::ranges_are_read_as_magit_reads_them`; D `ranges_are_read_in_magits_forms_and_the_arguments_are_kept_per_repository` |
| R43 | U `diff.rs::tests::titles_say_what_is_compared`; D `the_menus_arguments_reach_git_and_files_come_after_the_separator`, `ranges_are_read_in_magits_forms_and_the_arguments_are_kept_per_repository` |
| R44 | U `diff.rs::tests::ranges_are_read_as_magit_reads_them`; D `ranges_are_read_in_magits_forms_and_the_arguments_are_kept_per_repository` |
| R45 | D `a_logs_region_is_the_range_on_a_real_repository` (in part: the region; the other cases unchecked) |
| R46 | D `staging_applying_and_reversing_from_diff_buffers_on_a_real_repository` |
| R47 | D `a_logs_region_is_the_range_on_a_real_repository` |
| R48 | D `refinement_follows_point_and_context_changes_on_a_real_repository` (as vc R70, R71) |
| R49 | F `a_diff_buffers_patch_goes_to_the_git_directory_git_names` |
| R50 | unchecked (seventh pass, 2026-11-24) |
| R51 | F `every_diff_and_show_is_read_with_short_submodules` |
| R52 | `tests/magit_fixes.rs::a_rebase_list_that_changed_since_r_e_is_not_written_back` (here; the host's path, which reads the list again before its write, is unchecked) |
| R53 | unchecked (eighth pass, 2026-11-24; D23) |
| R54 | V `magit_toplevel_and_current_branch_answer_without_git` |
| R55 | V `magit_ref_functions_answer_from_the_status_last_read` |
| R56 | V `magit_ref_functions_answer_from_the_status_last_read` |
| R57 | V `magit_toplevel_and_current_branch_answer_without_git`, V `magit_ref_functions_answer_from_the_status_last_read` |

D is `tests/magit_diffs.rs`.


F is `tests/magit_fixes.rs`.

Unchecked: R13, R15's message; several questions of R6 and R9 individually; R26, R30;
R34, R35, R36; in part R18, R29.

Third pass (2026-11-22): R37 and R38 untested. Diffs (2026-11-22): R45 untested case by
case.

### Tests to tag

None: every test listed here before is tagged.

## 10. Divergences

- **D3.** Rewording and squashing in an interactive rebase take git's messages as they are
  (`GIT_EDITOR=true`); magit asks for the message. The crate doc says so; the decision
  VC-0011 does too. Left: the owner's choice. The rest are recorded in VC-0018 to VC-0020.

Resolved on 2026-11-21; F is `tests/magit_fixes.rs`, U the crate's unit tests:

- **D4 (R20), resolved.** Unmerged files are listed as `unmerged   PATH` with the unstaged
  changes. Their combined diffs and `* Unmerged path` lines are dropped before the diff is
  read (`git.rs::without_combined`), so no hunk of the file before them carries them; `x`
  on one fails with `Resolve the conflict first`. U
  `unmerged_files_are_listed_and_their_combined_diff_is_no_ones_hunk`,
  `combined_diffs_are_left_out`; F `unmerged_files_are_shown_staged_whole_and_not_discarded`.
  The `vc` package's parser still files a `diff --cc` under the file before it
  ([`vc.md`](vc.md) D13); magit no longer gives it one.
- **D5 (R21), resolved.** `git diff`, `git diff --cached` and `git show` run with
  `--src-prefix=a/ --dst-prefix=b/ --no-relative` (`git.rs::DIFF_OPTIONS`). F
  `diffs_are_read_with_their_prefixes_and_unpushed_commits_with_a_limit`,
  `a_hunk_stages_with_diff_noprefix_set_on_a_real_repository`.
- **D6 (R22), resolved.** The commits not pushed are read with `-n256`. F
  `diffs_are_read_with_their_prefixes_and_unpushed_commits_with_a_limit`.
- **D7 (R23), resolved.** Each `git apply` reads a file of its own, created new (never
  through a link) as `EDOM_HUNK-PID-N.patch` when the command is given (a discard's at the
  yes), and removed when its job answers. F
  `each_apply_reads_a_patch_of_its_own_and_the_file_goes`,
  `a_hunk_stages_with_diff_noprefix_set_on_a_real_repository`.
- **D8 (R24), resolved.** `r i`, `r m`, `r k` and `r e` while a list is open (and a list
  whose commits arrive while another opened) show the open list and fail with `A rebase
  list is open`. F `rebase_lists_fall_back_to_root_only_for_a_root_and_are_one_per_repository`.
- **D9 (R25), resolved.** A list from `HASH^` also runs `git rev-parse --verify --quiet` of
  `HASH^` and of `HASH`; it falls back to `--root` only when the first fails and the second
  succeeds, and otherwise ends with git's message, redacted. The fallback's list is read
  with `--no-merges` too (R27). F
  `rebase_lists_fall_back_to_root_only_for_a_root_and_are_one_per_repository`.
- **D10 (R27), resolved.** `--rebase-merges` among the arguments fails before anything is
  read. F `an_interactive_rebase_of_merges_is_refused`.
- **D11 (R28), resolved.** `ask`, which every magit question naming a revision, branch,
  tag, remote, stash or file goes through, refuses an answer starting with `-`. F
  `answers_starting_with_a_dash_are_refused`.
- **D12 (R31), resolved.** `git blame` runs with `--no-textconv` (blame applies textconv
  unless told not to) and with the arguments its view keeps from when the blame was asked.
  F `blame_keeps_the_arguments_it_was_asked_with`.
- **D13 (R32), resolved.** Blaming a file whose view is shown already reads it again and
  goes to the line asked for when the read arrives. F
  `blaming_again_goes_to_the_line_asked_for_on_a_real_repository`.

Found in the third pass (2026-11-21); the rules stand, the code is to follow:

- **D14 (R34; vc R60's magit part).** Resolved (security round 3, SEC-0136): a rebase's list is made an owner-only-edits buffer (`set_buffer_owner_edits_only`): an edit by a guarded package or remote control, native or a batch, is `effect-denied`. Tested (the core's rule): `core/tests/principals.rs::a_buffer_of_the_owners_edits_takes_none_of_another_principals`. As first found: Nothing guards a todo list's text: a guarded package or
  the remote-control client may edit it with the commands that only edit
  (`spec/security/principals.md#R44`), and `git-rebase-finish` writes and runs whatever it
  holds (`src/rebase.rs:398-424`), `exec` lines included: a guarded
  principal's text becomes a shell command run as the owner at the owner's next `Z Z`. The
  core has no way to make a buffer take only the owner's edits (a seam with
  `spec/security/principals.md`).
- **D15 (R35).** A stash at point is acted on by the name the last read gave it
  (`src/git.rs:805`, `src/magit.rs:1326`, `:1332`, `:1352`);
  `x` on `stash@{0}` asked while a `z z` is queued drops the stash that `z z` makes, the
  working tree's changes just put aside.
- **D16: resolved on 2026-11-22 (branch `data-and-packages`).** `not_options` refuses
  every part starting with `-` (`Not a name: PART`) in the checkouts, a remote delete,
  pull, fetch, push and rebase, the configured upstream and push target included. git takes
  no `--` before a remote or refspec, so the refusal, not a separator, is the fix. The
  text as found:
- **D16 (R36).** Names not typed whole reach git unchecked: the branch part of a remote
  branch in `git push REMOTE --delete NAME` (`src/magit.rs:748`), `git pull
  ARGS REMOTE BRANCH` (`:939`), `git fetch -v ARGS REMOTE BRANCH` (`:1024`); the upstream or
  push target in `git rebase ARGS TARGET` (`:1098`) and the checkouts (`:575-577`, where `checkout -b BRANCH` takes the branch part as `-b`'s value but `checkout TARGET` does not). `ask`'s
  check (R28) sees only the whole answer, `REMOTE/BRANCH`, which does not start with `-`. A
  fetched branch named `--upload-pack=PROGRAM` or `--receive-pack=PROGRAM` would run
  PROGRAM for a local or ssh remote once the owner picks it and says yes.

Found in the third pass of 2026-11-22, by reading the code; the rules stand, the code is
to follow:

- **D17 (R37).** Resolved (fourth round): in part: the rebase list is declared unsaved work (`set_buffer_unsaved_work`, saved as made), so killing an edited list and quitting ask first. Left: a crash still loses it (it is not auto-saved). As found: The rebase list is a text node (`src/rebase.rs:275`) made
  owner-only-edits (`:278`) but never named unsaved work (no `set_buffer_unsaved_work` in
  `src/`): an edited list is killed and lost on quit without a question, and
  by any crash.
- **D18 (R38).** Resolved (fourth round): the branch delete's first step runs with `LC_ALL=C`, so git says `not fully merged` in English whatever the owner's locale, and the `-D` question is asked. As found: A branch delete asks again with `-D` only when git's error contains the
  English `not fully merged` (`src/magit.rs:779`); git's steps run with the
  owner's locale (`packages/vc/src/lib.rs:1916-1929` sets no `LC_*`), so in another
  language the second question is never asked and the delete simply fails. Fail-safe, not
  serious.

Found in the seventh pass of 2026-11-24, by reading the diff buffers' code (decision
0171); not serious: each fails or shows the wrong file, none writes the wrong text:

- **D19 (R49).** Resolved (round 7, 2026-11-24, VC-0024): diff and revision buffers run `git rev-parse
  --absolute-git-dir` as their last step (`git_dir_step`, `src/git.rs`)
  and keep it in their `Info`, so `write_patch` writes there. Test:
  F `a_diff_buffers_patch_goes_to_the_git_directory_git_names`. As found: `write_patch` takes the git directory from the view's own `info`
  (`src/git.rs:624-629`), which only the status's read fills
  (`:318-328`); a diff buffer's `build` returns `Info` with only its sides
  (`src/diff.rs:340-343`) and a revision's sets only its sides
  (`git.rs:293-295`), so their patches go to `REPO/.git/EDOM_HUNK-*.patch`.
- **D20 (R50).** `file_answer` joins a relative answer to the repository's name
  (`src/diff.rs:699-711`) and `steps` gives both to git as written
  (`:236-242`): on a host a relative answer reaches git as `/ssh:HOST:/...`, which the
  host has not, and an absolute one is read on the host but visited here
  (`Side::Path`, `packages/vc/src/diffview.rs:540`, `vc_visit_file` treating a path that
  does not look remote as this machine's, `packages/vc/src/lib.rs:1800-1810`).
- **D21 (R51).** Resolved (round 7, 2026-11-24, VC-0024): `--submodule=short` is one of `DIFF_OPTIONS`,
  given to every `git diff` and `git show` of a view. Test:
  F `every_diff_and_show_is_read_with_short_submodules`. As found: `DIFF_OPTIONS` (`src/git.rs:114-121`) has no
  `--submodule=short`; `parse` adds a `Submodule ...` line to the header of the file before
  it (`packages/vc/src/diff.rs:159-162`), and its patches then carry it.

### Eighth pass (2026-11-24)

Found by reading the rebase list's code on hosts (decision 0174); the first holds here as
well. Neither is silent about what git then does (the rebase's own messages show it), and
the reflog keeps every commit.

- **D22 (R52; medium, history rewritten wrongly).** Resolved (round 8, 2026-11-24):
  `r e` keeps the running list's text as it read it (`Todo::read`), and `C-c C-c` reads
  the file again, here or on its host, and writes nothing when it differs (`The rebase
  list changed since r e read it: r e again`), the list staying open. The window between
  that read and the write stays (one round trip on a host). As found: `r e` reads the running list
  (`src/rebase.rs:204-240`, on a host through `remote_read_small`) and
  keeps nothing of what it read; `C-c C-c` writes the buffer over the file with no
  precondition, here by `write_in_repo` (`:465`) and on a host by `remote_write_file`
  (`:443`, `Precondition::None` in `core/src/remote/ops.rs:241-243`). R26 covers only a
  `rebase-merge` that is gone. A list left open while the rebase goes on from a terminal,
  or from `r r` in another status, is written back with the lines git has done since, and
  the next `git rebase --continue` picks those commits again (conflicts or duplicate
  commits); after `r a` and a new `r i` in a terminal, the old list replaces the new
  rebase's.
- **D23 (R53; low, an edit dropped).** On a host `vc_todo_finish` takes the buffer's text
  when `C-c C-c` is pressed (`src/rebase.rs:432`), writes it off the
  editor's thread, and when the write answers closes the buffer and starts the rebase
  (`:443-460`); the buffer stays editable meanwhile, so an edit made after `C-c C-c`
  (seconds on a slow link) is dropped with the buffer and the rebase runs the earlier
  text. A list killed meanwhile (asked first, R37, as unsaved work) starts nothing
  (`:451`), but for a running rebase the list was already written: the edits the owner
  chose to discard are the ones git uses at `r r`.

### Ninth pass (2026-11-24)

D22 was checked against the code and stays resolved: `edit_running` keeps the text it
read (`Todo::read`, `src/rebase.rs:221-282`), and `vc_todo_finish` reads
the list again before writing it, here (`:491-495`, `read_running`) and on a host
(`:472-488`, a `remote_read_small` before `magit_write_remote_list`), comparing the
texts with CRLF taken as LF; a list that is gone, unreadable or not UTF-8 counts as
changed and nothing is written. The cited test
(`tests/magit_fixes.rs::a_rebase_list_that_changed_since_r_e_is_not_written_back`)
runs the real commands over the broker's files, so it crosses the boundary for the local
path; the host's path is untested, as the Conformance row says. D23 (R53) is still open:
the extra read before a host's write makes the window in which the buffer stays editable
one round trip longer.

- **D24 (R34; test does not cross the boundary).** R34 is enforced by the core's
  owner-only buffers (`set_buffer_owner_edits_only`, `rebase.rs:333`;
  `Editor::refuse_others_edit`, `core/src/editor.rs:1007-1025`), and its only test
  (`core/tests/principals.rs::a_buffer_of_the_owners_edits_takes_none_of_another_principals`)
  runs the edit through `run_command_for_invoke_by` and an `apply_batch` inside
  `with_principal`. A guarded package's edit arrives as the Lisp host's `ops` batch, whose
  principal the host works out from the invoke the frame names; `refuse_others_edit`
  lets every edit through when no principal is acting (`:1012-1024`, `_ => Ok(())`), so the
  rule is only as good as the host's attribution (the eighth pass's
  `spec/security/principals.md` D23). No test sends an edit of a rebase list through the
  host or the remote-control socket. Found by reading.
