# Git (#125, #161, #126, #127, #128, #167, #174)

## Reference

PhpStorm runs a Git executable (`Settings | Version Control | Git | Path to Git executable`) and
asks `Trust and Open Project?` for unknown projects.

## Trusting a project (#161)

Texts from the installed PhpStorm: `Trust and Open Project 'name'?`, `Trust Project`,
`Preview in Safe Mode`, `Don't Open`, `Trust all projects in 'folder' folder`.

- Asked before a folder is opened as a project (also when the last project is reopened at start)
  unless it or a parent folder is trusted. Opening a single file asks nothing.
- `Trust Project` remembers the folder (or its parent with the checkbox) in `trusted_projects`.
- `Preview in Safe Mode` opens without Git. **Only Git is switched off** (maintainer decision);
  the language server and the terminal work. It is not remembered: the next opening asks again.
- `Don't Open` (or `Escape`) leaves things as they are.
- Keyboard: `Tab` and arrows choose, `Enter` or `Space` presses. The focus starts on safe mode.

Not compared with PhpStorm: layout, the initially focused button, whether safe mode is
remembered, and how a project in safe mode can be trusted later (here: open it again).

## Status colors and branch (#126)

The colors are the `FILESTATUS_*` colors of PhpStorm's `Default` (IntelliJ Light) and `Darcula`
color schemes: modified, added, untracked ("unknown"), renamed, deleted, merge conflict.

- File names in the Project view and in editor tabs take the color of their status. A selected
  row in a focused tree keeps the selection's text color.
- The status bar shows the branch, with a detached head the first 8 characters of the commit.
- The status is read every 2 seconds off the UI thread, so changes made anywhere show up; a slow
  repository is read less often (pause of at least ten times the read), a folder without a
  repository every 10 seconds.
- Missing or too old Git is reported once in the status bar.

Not there: colored folders, a color for files Git ignores (the tree greys PHPR's own ignored
entries as before), ahead and behind counts, and the branch popup. Deleted files are not in the
tree. Not compared with PhpStorm side by side.

## Change markers (#127)

From the installed PhpStorm: the marker colors and the shortcuts `Ctrl+Alt+Z` (`Vcs.RollbackChangedLines`) and
`Ctrl+Alt+Shift+Down`/`Up` (`VcsShowNextChangeMarker`/`Prev`).

- The colors are those of the **newer** schemes (`Islands Dark`, `Light` of the new UI), not of
  classic Darcula: the classic ones were hard to see (maintainer feedback).
- Lines where only white space changed (indentation, trailing blanks) have a brown mark.
- Marks between the line numbers and the fold marks: added and modified lines, and a short mark
  where lines were deleted. They compare the text in the editor, saved or not, with the file in
  the **last commit**, so staged changes stay marked.
- A click opens a popup: previous and next change, `Rollback`, `Copy`, and the replaced lines
  (at most 20 are shown). `Escape` or a click elsewhere closes it.
- `Rollback` is one step of undo. `Ctrl+Alt+Z` rolls back the change at the caret.
- No markers for files the last commit does not have (new files), files that are not UTF-8 there,
  renamed files, and files above the highlighting size limit.
- The committed text is read when the file is open and the commit changes (within a few seconds).

Not there: `Show Diff` and the highlighting of changed words in the popup, rollback of several
selected changes, marks on the stripe at the right. Not compared with PhpStorm side by side.

## Commit window (#128)

Reference: the maintainer's PhpStorm (layout in ticket #128). `Alt+0` shows the tool window,
`Ctrl+K` (`CheckinProject`) saves all files and puts the cursor into the message.

- `Changes` and `Unversioned Files`, each file with a checkbox, nothing checked at first; the
  group's box checks all. A click on a row toggles it, a double click opens the file.
- `Commit` or `Ctrl+Enter` commits **exactly the checked files**, with their content on disk.
  Other staged changes stay staged. A renamed file is committed with its former name.
- Hooks, signing and the user's configuration are those of git on the code's system. If git or a
  hook refuses, its message is shown and nothing is committed.
- In WSL, committing (#171) runs in the user's **interactive login shell** (`bash` if their shell
  is not an `sh` kind), and with `direnv` in the environment it gives the folder, so that hooks see
  the tools of the Terminal. An `.envrc` that is not allowed stops the commit with `direnv`'s
  message. The `git` found there may be another one than the plain `PATH` has (for example from
  nix); status and file contents are read without the shell, to stay fast.
- Merge conflicts cannot be checked; during a merge git refuses to commit only some files.

Not there: diff (#166), parts of a file (#168), stash (#169), message
history, commit checks, folders as groups, a resizable message field.

## Amend and push (#167)

Reference: the maintainer's PhpStorm (`Commit and Push...`, the window `Push Commits to <project>`).

- `Amend` replaces the typed message with the last one (unchecking brings it back). With checked
  files they are added to the last commit; without, only the message changes. Other staged
  changes stay out.
- `Commit and Push...` commits and then opens the push window; `Ctrl+Shift+K` (`Vcs.Push`) opens
  it directly. **Nothing is pushed before `Push` there.**
- The window lists the branch with its target, the outgoing commits (at most 200) and the files of
  the selected one. A branch without upstream goes to `origin` (else the first remote) under its
  own name and tracks it afterwards.
- `Push tags` (all tags), `Run Git hooks` (on), `Push`, and `Force Push` in its menu. Force push
  is `--force-with-lease` and asks once more, with `Cancel` marked.
- `Enter` pushes (a held key does not), `Escape` or `Cancel` closes; a running push cannot be
  closed.
- In WSL, push runs in the user's shell environment like committing.
- **No password prompts:** credentials must come from a credential helper or an `ssh` agent. On
  Windows `ssh` runs in batch mode unless `GIT_SSH_COMMAND` or `core.sshCommand` is set, so that
  it fails instead of waiting.

Not there: choosing another remote or branch, the file tree and its toolbar, protected branches,
the option to skip the preview, `Push tags: Current Branch`, updating (pull, fetch) after a
rejected push.

## Console (#174)

Reference: the maintainer's PhpStorm (Git tool window, tab `Console`; errors in red).

- `Alt+9` shows the Git tool window; its only tab so far is `Console` (`Log` is #175,
  `Worktrees` #176).
- Commands that change something or talk to a remote (add, commit, reset, push) are listed as
  `HH:MM:SS.mmm: [directory] git arguments`, followed by their output, as it appears. In WSL the
  line names the git found in the shell's environment. Status and content reads are not listed.
- **Red:** lines git marks as errors, and, if a command failed, what it printed to the error
  stream plus the exit code. Git's normal messages on that stream stay in the text color.
- Toolbar: soft wrap, scroll to the end, clear. A click selects a line, `Shift+Click` a range,
  `Ctrl+A` all; `Ctrl+C` copies the selection, or everything without one.
- User and password in URLs are replaced by `***`; environment variables are not recorded.
  Anything else a hook prints is shown as it is.
- The last 2,000 lines are kept, until PHPR ends.

Not there: selecting parts of a line, PhpStorm's `-c core.quotepath=false` style options in the
line, opening the window by itself on a failure.

## Behavior in PHPR (`phpr-vcs`, ADR 0004)

- Git is always the one of the system on which the code lies: Windows for local folders, the
  distribution named in the path for WSL. There is no fallback.
- Git runs only in trusted folders (settings `trusted_projects`, subfolders included). A project
  in a subfolder of a repository uses that repository, also if its root is not itself trusted.
- The executable is `git` from the `PATH`, or `git.path` / `git.wsl_paths` from the settings.
- At least git 2.26; missing or older git is reported with the system it was looked for on.
- Status: `git status --porcelain=v2 --branch --untracked-files=all -z`, without taking optional
  locks. Ignored files are not listed. Names that are not UTF-8 are shown with replacement
  characters.
