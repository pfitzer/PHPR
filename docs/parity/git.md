# Git (#205, #332, #204, #176, #168, #169, #125, #161, #126, #127, #128, #167, #174, #166, #129, #190, #191, #195, #192, #193, #194, #175)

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
  group's box checks all. A click on the box toggles a file, a click on the row selects it; double
  click or `Ctrl+D` shows its diff, `F4` opens it.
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

Not there: message
history, commit checks, folders as groups, a resizable message field.

## Commit parts of a file (#168)

Reference: PhpStorm's partial commit, where the diff of a file opened from the Commit window has a
checkbox per change block
(<https://www.jetbrains.com/help/phpstorm/commit-and-push-changes.html>). Not compared with PhpStorm
side by side.

- The diff opened from the Commit window (`Ctrl+D`) shows a checkbox in front of every block of
  changes (side by side and unified). `Space` toggles the block last jumped to (`F7`). The toolbar
  says `2 of 3 changes in the commit`.
- `Commit` commits the checked files; a file with blocks left out is committed with the chosen
  blocks only. The work tree keeps all changes, so the blocks left out stay in the Commit window as
  changes of the file. The choice is used up by the commit.
- It is made in a temporary index, so hooks see exactly what is committed and what else the user
  staged stays staged. The index of the committed paths follows the commit; what the user had
  staged of a file committed in parts is not kept.
- Only for files of the last commit that are changed (not new, deleted or renamed) and shown
  against the file on disk. The choice is kept for the file as it was then: if it changes before
  the commit, the commit says so and the diff has to be opened again.
- `Amend` and a merge in progress refuse parts of a file.
- The checkbox of a file and those of its blocks belong together: checking the file includes all its
  blocks, unchecking it none, also in the open diff. A block included in an unchecked file checks
  the file in part; without its last block the file is unchecked. The diff of an unchecked file
  shows no block as included.
- The Commit window shows a file with blocks left out with a partially filled checkbox. The mark goes
  away when all blocks are included again, when the commit used up the choice and when the file is
  no longer changed. A click on it unchecks the file, which drops the choice. With `Amend` the mark
  stays, as the choice does.
- The checkbox of a group is partially filled if a file in it is, or if only some of its files are
  checked.
- Checked in PhpStorm: the checkbox of the file checks and unchecks the boxes in its diff. The
  documentation does not describe it; the other rules are not compared.

Not there: choosing single lines, and parts of new files.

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
  `Worktrees` is #176, see below).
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

## Diff (#166)

Reference: the maintainer's PhpStorm (the editor tab `Commit: <file>`, described in #128). From
the installed PhpStorm: the diff colors of the `Default` and `Darcula` schemes and the shortcuts
`F7`/`Shift+F7` (next/previous difference), `Alt+Shift+Right`/`Left` (next/previous file).

- The last commit on the left, the file as saved on the right (all files are saved first), with
  PHP highlighting. `Unified viewer` shows one column with the old lines before the new ones.
- Toolbar: previous and next difference, `Edit` (`F4`, opens the file at the difference),
  previous and next file with the position, the number of differences, the viewer.
- `Shift` + wheel scrolls sideways, both sides together. `Escape` or `x` closes.
- A renamed file is compared with its former path; new and unversioned files have an empty left
  side, deleted ones an empty right side.
- The diff takes the place of the editor; opening a file closes it. It is not an editor tab.

Not there: editing in the diff, highlighting of changed words, the lines connecting the sides,
taking over single changes, ignoring white space, updating while the file changes (open it
again), files that are not UTF-8.

## File history and annotate (#129)

Reference: PhpStorm's `Git | Show History` (`Vcs.ShowTabbedFileHistory`) and `Annotate with Git
Blame` (`Annotate`), as the actions are called in the installed PhpStorm.

- `Git | Show History` for the open file, or `Git | Show History` in the Project view's context
  menu. It opens a tab `History: <file>` in the Git tool window (more than one can be open, the
  console stays). Left the commits (message, author, date) newest first, following renames;
  right what the selected commit changed in the file, side by side with highlighting.
- `Git | Annotate with Git Blame` adds a column to the editor's gutter with author and date of
  each line; again hides it. It is made for the text in the editor: lines that are not
  committed (also typed ones) stay empty, and the other lines keep their author while you edit,
  without running git while you type.

Not there: opening the history of a folder or a selection, the commit details popup when
clicking an annotation, colors by age, ignoring white space, and the history of a file that was
deleted. The history lists at most 1,000 commits. Not compared with PhpStorm side by side.

## Branches (#190)

Reference: PhpStorm's `Git | Branches...` (`Git.Branches`) and the branch widget of the status
bar. Texts are those of the installed PhpStorm (`GitBundle.properties`).

- Clicking the branch in the header widget or the status bar, or `Git | Branches...`, opens a
  popup. Layout (#421, observed in PhpStorm): a search field ("Search for branches and actions")
  with a button that folds all groups; then the actions `Update Project...` (`Ctrl+T`),
  `Commit...` (`Ctrl+K`) and `Push...` (`Ctrl+Shift+K`), which run the window's own actions;
  `New Branch...`; then the groups `Recent` (the last five branches checked out, from the reflog,
  without the current one), `Local` and `Remote`. A click on a group's heading folds it.
- Branch rows: a star (click to mark a branch as favorite; favorites come first in their group and
  are saved per project), a tag icon on the checked out branch, the tracked branch muted on the
  right, how far it is from it (a down-left arrow and the number of commits behind, an up-right
  arrow and the number ahead; `99+` above 99) and an arrow for the menu of the branch. Typing
  filters actions and branches; a folded group is shown while something is typed.
- While a merge or rebase is stopped, `Continue Merge` and `Abort Merge` (or `Rebase`) come first.
- The header's branch widget stays pressed while the popup is open.
- Up/Down, Enter and Escape work as in a menu, Escape goes one step back. `Right` (with an empty
  search field) opens the menu of a branch.
- Enter on a branch shows its actions: `Checkout`, `New Branch from '<branch>'...`, `Rebase`,
  `Merge`, for local branches `Rename...` and `Delete`, and `Mark as Favorite` / `Remove from
  Favorites`. `Checkout` and `Delete` are disabled for the current branch.
- Checking out a remote branch creates a local one that tracks it.
- Names are checked with `git check-ref-format` before anything runs; the popup stays open and
  shows git's message when it fails (for example changes that would be overwritten).
- `Delete` refuses a branch with unmerged commits and asks whether to `Delete Anyway`.
- Commands run in the user's shell environment and appear in the console tab; afterwards the
  tree and the markers update.

Not there: `New Worktree...` and `Checkout Tag or Revision...` in the popup, smart checkout
(stash and reapply), `Checkout and Rebase onto Current`, the settings button next to the search
field (there is nothing to configure yet), a shortcut text on `New Branch...` (no action for it
exists in the keymap), a filled star (the icon set only has outlines; favorites are yellow), and
the other entries of a branch's menu (`Compare`, `Show Diff with Working Tree`, `Push...`).

## Fetch, pull and update (#191)

Reference: PhpStorm's `Git | Fetch` (`Git.Fetch`), `Git | Pull...` (`Git.Pull`) and `Update
Project...` (`Vcs.UpdateProject`, `Ctrl+T`).

- `Fetch` asks all remotes and prunes deleted branches; the result is a message in the status bar.
- `Pull...` opens a dialog `Pull <upstream> into <branch>` with `Merge` and `Rebase` (Up/Down or
  Space switch, Enter pulls, Escape closes). Git's message stays in the dialog when it fails.
- `Update Project...` (`Ctrl+T`) pulls with a merge without asking.
- The status bar shows `↑n` (commits not pushed) and `↓n` (commits not pulled) after the branch;
  `↓` is as current as the last fetch.
- A pull that ends in conflicts says so, with how many files; resolving them is #193.
- A rejected push adds a hint to pull first.
- Commands run in the user's shell environment and appear in the console tab; the Project view
  reloads afterwards. Credentials are never prompted for (same limits as push).

Not there: choosing another remote or branch to pull, `Update Project...` with its dialog and
the choice of `Update Method`, `Fetch` of one remote only, and automatic fetching in the
background.

## Commit message history (#195)

Reference: the clock button next to `Amend` in PhpStorm's Commit window.

- The button (right of `Amend`) opens a list of recent commit messages with a search field.
  Typing filters, Up/Down move, Enter or a click puts the message into the field, Escape or the
  button again closes the list; the focus goes back to the message field.
- Deviation: PhpStorm remembers the messages that were committed from the IDE. PHPR reads the
  latest 200 commits of the repository (each message once, at most 30 shown), so messages of
  others and of commits made in a terminal appear too, and nothing is stored in the settings.
  The first line is shown, the whole message is inserted.
- The icon is Lucide `rotate-ccw-clock`; the bundle has no `history` icon.

## Merge and rebase (#192)

Reference: the actions of a branch in PhpStorm's branch popup.

- A branch's actions now include `Rebase '<current>' onto '<branch>'` and `Merge '<branch>' into
  '<current>'` (disabled for the current branch), in this order after `New Branch from ...`.
- A merge or rebase that stops with conflicts leaves the repository in git's own state and the
  popup shows `Stopped with conflicts in n file(s)`. While it is not finished the popup lists
  `Continue Merge`/`Continue Rebase` and `Abort Merge`/`Abort Rebase` below `New Branch...`.
- `Continue` needs the conflicts resolved and staged (`git merge --continue`, `git rebase
  --continue` without opening an editor); `Abort` restores the state from before.
- Resolving the conflicts in the IDE is #193; until then they are edited in the files.

Not there: `Checkout and Rebase onto '<branch>'`, interactive rebase, `Pull into` from the
branch popup, and the squash and no-fast-forward options of a merge.

## Resolving conflicts (#193)

Reference: `Merge Conflicts` in PhpStorm's Commit window and its `Merge` dialog.

- Files in conflict are listed in a group `Merge Conflicts` above `Changes` (red names). The
  selected file shows `Accept Yours`, `Accept Theirs` and `Merge...`; a double click is `Merge...`.
  Conflicts cannot be checked for a commit.
- `Accept Yours`/`Accept Theirs` take that version of the whole file and mark it as resolved
  (`git checkout --ours/--theirs`, `git add`). During a rebase git turns the sides around; `Yours`
  is always the commit that is replayed (in a merge the checked out branch).
  The status is read again right after a file is resolved (`Accept Yours`/`Accept Theirs` or
  `Apply` in the merge dialog), so the file can be checked and committed at once.
- `Merge...` opens a dialog `Merge Revisions for <file>` over the window with three columns, as in
  PhpStorm: `Changes from <your branch>` on the left, `Result <file>` in the middle and `Changes
  from <their branch>` on the right (names from the conflict markers; `HEAD` is the checked out
  branch), with line numbers and the conflicts highlighted. `»` (left) and `«` (right) take that side
  into the result, taking both keeps both; `×` ignores that side, so the other one is the result;
  `×` in the result takes the choice back. `Accept Left` and `Accept Right` take one side for every
  conflict. `Apply Changes` is enabled when every conflict has a choice; it writes the file and marks
  it as resolved (`git add`). `Cancel` and `Escape` change nothing. The top right says how many
  conflicts are left.
- A merge is committed as a whole from the Commit window, whichever files are checked: git refuses
  to commit only some files of a merge. Finish a rebase with `Continue Rebase` (#192).

The result in the middle is an editor (#202): the same editor view as for files, with line numbers
and the syntax colors of the file type, `Ctrl+Z`/`Ctrl+Shift+Z` and the other editing shortcuts. It
starts with the base version of each conflict (the lines both sides started from, found by comparing
the stages of the index with `git cat-file :1:`, `:2:`, `:3:`; empty where the comparison does not
find the same conflict as git did). The conflicts are regions of that text with a tinted
background (red while open, gray once dealt with); the regions follow what is typed, so `»`, `«`
and `×` replace the text of a conflict where it is now, also after lines were added above it. Taking
the other side as well keeps both; an edit inside a conflict clears that, so the next arrow replaces
what was typed. A conflict counts as dealt with when a side was taken or its text differs from the
base; undoing back to the base opens it again. `×` in the result takes the conflict back to the
base version. `Apply Changes` writes the text of the result as it is.

The left and the right column are scrolled with the result: between two conflicts the lines are
stretched so that each conflict stays next to its place in the result, and a band connects them in
the strips between the columns. The mouse wheel works over any of the three. The toolbar has arrows
to the previous and the next conflict and the summary (`n conflicts`, `All conflicts resolved`) at
the right.

Deviation: no word differences, no `Show Details`, and no `Apply non-conflicting changes` (git has
merged those already, only conflicts are listed). The left and the right column are not editors
(PhpStorm makes them read-only too) and have no syntax colors. The arrows sit at the top of a
conflict in the side columns, not in the strip. Not there: binary files, conflicts of deleted or
renamed files (use the `Accept` buttons), and the `Resolve` banner in the editor. Folding and soft
wrap in the result are not supported (the columns would no longer line up).

## Context menu of the Changes tree (#410)

Reference: `ChangesViewPopupMenu` in `META-INF/VcsActions.xml` of the installed PhpStorm 2026.3
(`intellij.platform.vcs.impl.jar`). A right click on a file of the Commit window selects it and opens
the menu; it acts on that file only, not on the checked files.

PhpStorm's order and PHPR's entries:

| Entry | Action id | In PHPR |
|-------|-----------|---------|
| Rollback... (`Ctrl+Alt+Z`) | `ChangesView.Revert` | yes, asks about the clicked file only; greyed out for conflicts |
| Show Diff | `Diff.ShowDiff` | yes; greyed out for conflicts (they have `Merge...`) |
| Jump to Source (`F4`) | `ChangesView.EditSource` (`EditSource`) | yes; greyed out for deleted files |
| Copy Path/Reference... | `CopyReferencePopupGroup` | yes, as in the Project view |
| Delete... | `$Delete` | yes, the dialog of the Project view; greyed out for deleted files |
| Add to VCS | `ChangesView.AddUnversioned` | yes, `git add` of the file; only for unversioned files |
| Git > Show History | `Vcs.ShowTabbedFileHistory` | yes |

Not there: `Commit File...` (`CheckinFiles`), `Rollback` of whole folders (`ChangesView.RevertFiles`),
`Move to Another Changelist...`, `Show Diff in a New Window`, `Edit` (`ChangesView.Edit`), `Remove from
VCS` (`ChangesView.RemoveDeleted`), the changelist entries, `Create Patch`, `Shelve Changes`, `Refresh`
and `Ignore` (PHPR has no changelists, shelf or patches yet). The menu shows no keyboard shortcut for
`Show Diff` (`Ctrl+D`, which works in the list) and `Add to VCS` (`Ctrl+Alt+A`, not bound yet). Only
files are listed, so the menu has no folders, and it acts on one file at a time.

## Rollback (#194)

Reference: `Rollback...` (`ChangesView.Revert`, `Ctrl+Alt+Z`) in PhpStorm's Commit window and the
`Git` menu.

- Acts on the checked files of the Commit window, else the selected one (never on conflicts). It is
  available while a tool window has the focus, because `Ctrl+Alt+Z` in the editor is `Rollback
  Lines` (#127); the `Git` menu entry is greyed out while the editor has the focus.
- The dialog `Rollback Changes` lists the files, with `Delete local copies of added files`
  (`Alt+D`, off by default) where files are new to git, a note that unversioned files go to the
  recycle bin, and a warning for unsaved changes in open editors. Because rolling back cannot be
  undone, `Cancel` has the focus; Left/Right switch, `Enter` answers, `Escape` cancels.
- Changed and deleted files are restored from the last commit (`git restore --source=HEAD
  --staged --worktree`). Added files are removed from the index and stay on disk unless the box is
  checked. A rename is undone: the old name comes back and the new file is removed.
- Open editors reload the disk (an undo step, so unsaved text can be brought back); tabs of files
  that are gone are closed.

Deviation: the list has no checkboxes to leave single files out (check fewer files in the Commit
window instead), and there is no `Rollback` button in a toolbar of the Commit window yet. Not there:
rolling back single lines (that is the change marker's `Rollback`, #127) and rolling back a commit.

## Stash (#169)

Reference: texts and action ids from the installed PhpStorm (`GitBundle`, `intellij.vcs.git.backend.xml`).
Not compared with PhpStorm side by side.

- `Git | Stash Changes...` (`Git.Stash`): the dialog `Stash Changes` with `Message:`, `Keep index`
  (`Alt+I`) and `Include untracked` (`Alt+U`), `Create Stash` (`Enter`) and `Cancel` (`Escape`).
  Open files are saved first; the open editors then show the files as they are after stashing.
  Without local changes the dialog stays open and says `No local changes to save`.
- `Git | Show Git Stash` (`Git.Show.Stash`) and the tab `Stash` (next to `Log`) list the stashes,
  newest first: message, branch, date. The right side lists the files of the selected stash
  (colored by added, changed, deleted). `Up`/`Down` move the selection.
- The buttons `Pop` (`Git.Stash.Pop`), `Apply` (`Git.Stash.Apply`), `Drop` (`Git.Stash.Drop`,
  also `Delete`), `Clear` (`Git.Stash.Clear`) and `Refresh` (`Git.Stash.Refresh`). What git says
  about a failure (for example conflicts, then the stash is kept) is shown in the tab.
- Deviation: `Clear` asks by turning into `Clear all?`, which a second press confirms.

Not there: the `Unstash Changes...` dialog (`Git.Unstash`) with `As new branch` and `Reinstate
index` (the library supports both), `Stash Silently`, the diff preview of a stash file, and the
untracked files of a stash in its file list.

## Worktrees (#176)

Reference: the screenshot described in the ticket (a list of worktrees, each with its name and
below it the branch or `<detached>`, the current one bold with a check mark, a toolbar with add,
refresh, delete and prune), and the texts and action ids of the installed PhpStorm
(`Git.Show.WorkingTrees` `Worktrees...`, `Git.CreateNewWorkingTree` `New Worktree...`,
`Git.WorkingTrees.Open`, `.Remove`, `.Prune`, `.Refresh`). Not compared with PhpStorm side by side.

- `Git | Worktrees...` and the tab `Worktrees` (next to `Stash`) list the worktrees: name, the
  branch under it (`<detached>` without one), the current one bold with a check mark, and the notes
  `Main worktree`, `Locked` and `Prunable` on the right. `No linked worktrees` when there is only
  the main one. `Up`/`Down` move, `Enter` or a double click is `Open Worktree`, `Delete` is
  `Delete...`.
- `Add` and `Git | New Worktree...`: the dialog `New Worktree` with `Branch:` and `Path:` and
  `Create new branch` (`Alt+N`; off checks out an existing branch). The path follows the branch
  (`<folder of the repository>-<branch>` next to it) until it is typed. `Enter` creates.
- `Start point:` (#318, shown while `Create new branch` is on; PhpStorm's `From branch:`) is the
  branch, tag or commit the new branch starts at; empty is the current head. `Branch:` (for an
  existing branch) and `Start point:` complete from the branches of the repository: a list of up
  to six matches appears below the field, `Down`/`Up` choose and `Enter` takes the choice (and
  does not create). `Tab` moves between the fields.
- `Copy files listed in .worktreeinclude` (`Alt+C`, PhpStorm's group `Copy local project setup`)
  appears when the repository has a `.worktreeinclude` (patterns in `.gitignore` syntax, one per
  line) and is on by default. After the worktree is added the matching files, for example an
  ignored `.env`, are copied into it. Files that exist there are not overwritten. The message
  says how many files were copied, or which could not be.
- `Open Worktree` opens the folder as the project (the trust question comes first).
- `Delete...` asks `Delete worktree at `path`?`. If git refuses because the worktree has changes
  or files it does not know, the dialog shows what git said and the button becomes `Delete
  Anyway`; nothing is discarded before that second answer. The main worktree and the one that is
  open are never deleted.
- The context menu of a worktree (right click, `Git.WorkingTrees.ToolwindowGroup.Popup`) has `Open
  Worktree`, `Lock` or `Unlock` (`Git.WorkingTrees.ToggleLock`, #315) and `Delete...`, in the order
  of PhpStorm 2026.3.2, which offers the lock only there and not in the toolbar. As there, the main
  worktree and the open one can be neither locked nor deleted. `Lock` runs `git worktree lock`; the
  message is `Successfully locked worktree ...` (`unlocked`), or `Failed to lock worktree` with what
  git said. There is no field for a reason; one given on the command line is shown when a delete is
  refused.
- A locked worktree is not pruned. `Delete...` refuses it and says to unlock it first; `Delete
  Anyway` is not offered then. What PhpStorm does when a locked one is deleted was not compared.
- `Prune` asks `Remove Git records for missing worktrees: ...?`, or says `No worktrees to prune`.
- A repository in WSL shows the paths as `\\wsl.localhost\...`; git gets the Linux form.

Not there: `Open Review`, deleting several worktrees at once, the question to
close the project first (the open worktree is refused instead), `Create and Open Worktree`, the
`Project name:` field, `Add Idea Settings` and the editor for `.worktreeinclude`, the setup script,
and copying other settings of the IDE (the `GitWorktreeAdditionalConfigCopier` extension point).

## Log (#175)

Reference: the `Log` tab of PhpStorm's Git tool window (`Alt+9`).

- The tab `Log` (next to `Console`) lists the commits of all branches, newest first: the branch
  and tag labels (green local branches, blue remote ones, yellow tags; the checked out branch
  filled), the subject, the author and the date. Commits are read 300 at a time while you scroll;
  the whole history is never loaded.
- The field above the list searches the messages (ignoring case) and finds a commit by the start
  of its id (four characters or more). `Escape` clears it. Up/Down move the selection.
- The right side shows the selected commit, the files it changed (coloured by added, changed,
  deleted) and the diff of the selected file, side by side.
  The right side starts with half of the width (it was a fixed 520 px, which cut the lines of the
  diff, #332); the divider between the list and the details can be dragged, between a fifth and
  four fifths of the width beside the tree. Lines that are still longer
  than a column are cut: `Shift+Wheel` scrolls them sideways; there is no scrollbar for that.
- **Sizes (#338):** the divider between the tree and the list can be dragged, from 120 to 600 px and
  at most half of the tab, so that the list keeps room in a narrow window. The left arrow next to
  `Branch or tag` hides the tree (PhpStorm: `Hide Git Branches`, "Hide the Branches pane",
  <https://www.jetbrains.com/help/phpstorm/log-tab.html>, read 2026-12-29). A narrow strip with a
  right arrow stays and shows it again; the arrow is highlighted while the list is limited to a
  branch or tag. The width, the share of the details and whether the tree is shown are saved for all
  projects when the mouse button is released or the arrow is clicked, and restored after a restart.
  Not compared with PhpStorm: how the pane is shown again (the page does not say), the limits and
  the default width, and whether PhpStorm keeps the sizes per project. The buttons have no tooltips.
- The log is read again when `HEAD` moves (commit, pull, checkout).
- **Graph (#204):** the first column of the list is the commit graph. Every commit is a dot in a
  lane, lines join it to its parents; a merge opens a lane for each further parent, and lines that
  lead to the same commit meet before it. The commit that is checked out is a ring. Commits that
  are not an ancestor of `HEAD` (other branches, other people's work) are drawn and written faint.
  A lane keeps its color from where it starts to where it ends; the lanes are numbered from the
  left and at most ten are drawn (the rest in the last one). The rows are made once from the
  parents of the commits in the order of the log, so loading the next page does not move rows
  already shown; 100,000 commits take about half a second. A search shows commits that are not
  connected, so there is no graph then. The colors of the lanes (blue, orange, green, purple, red,
  teal, olive, grey-blue) are not PhpStorm's; its palette was not read. Not compared with PhpStorm
  side by side.
- `Annotate with Git Blame` (#129): a click on an annotation selects that commit in the log, reading
  pages until it is found, and shows its changes.

- **Branches and filters (#205):** the tree at the left of the list has a search field `Branch or tag`,
  `HEAD (Current Branch)` and the groups `Local`, `Remote` and `Tags` (a click on the heading folds
  it). The branches show how many commits they are behind (`↓`) and ahead (`↑`) of their upstream,
  the checked out one is bold, `main` and `master` have a star. A click on a name shows only the
  commits reachable from it; a second click takes it back. The search only narrows the tree.
  Above the list: `Text or hash` with `.*` (regular expression, `Alt+X`) and `Cc` (the case counts,
  `Alt+C`), then `User`, the days `From` and `To` (`2026-01-31`, or what git understands, such as
  `2 weeks ago`) and `Paths` (files or folders, separated by commas). Clicking under `User` offers
  the authors that match what is typed. All filters apply together, as typed; `Tab` and
  `Shift+Tab` go from field to field, `Escape` empties the field and, if it was empty, all of
  them. A regular expression that git does not accept is said under the fields and the list
  stays. The text and the user are matched literally unless `.*` is on, without regard to case
  unless `Cc` is on. The graph is drawn when only a branch or tag is chosen; with any other filter
  the commits found are not connected, so there is none.
  Not compared with PhpStorm side by side; the layout follows the description in the ticket (tree
  at the left, `Text or hash` with `.*` and `Cc`, the filters `Branch`, `User`, `Date`, `Paths`
  above the list). Known difference: there the four filters are drop-downs above the list; here the
  branch is chosen in the tree and `User`, `Date` and `Paths` are text fields. The width of the
  tree is fixed (230 px).

Not there yet: cherry-pick, the context menu of a commit, choosing several branches, drop-downs
for the filters, and the details of merge commits against the second parent.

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
