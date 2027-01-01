# Project view and project model

Reference: PhpStorm 2026.3 Project tool window (`Alt+1`), `File | Open...`. Implementation:
`crates/phpr-project` (model, no UI) and `crates/phpr-ui/src/project_view.rs` (ticket #8).

## Behavior

| Aspect | PhpStorm | PHPR |
|---|---|---|
| Open a project | `File | Open...` takes a folder (or a file) | `File | Open...` (`OpenFile`) asks for a folder or file; `phpr <dir>` opens a folder; `phpr <file>` opens a file without a project |
| Start without arguments | Reopens the last project | Reopens the most recent project that still exists |
| Recent projects | Welcome screen and `File | Open Recent` | Recorded in `settings.json` (newest first, 50 max); the list is not shown yet (see gaps) |
| Tree | Root row with project name and path, folders first, then files, case-insensitive | same |
| Loading | Children are read when a folder is expanded | same (lazy); a folder that cannot be read shows no children |
| Ignored files | `.gitignore`d entries are shown dimmed | same: root `.gitignore`, `.git/info/exclude` and nested `.gitignore` files; negations work; everything below an ignored folder is dimmed |
| Hidden entries | `.git` and `.idea` are not shown | same (#471); search still finds files in `.idea` |
| Root row | `<name>  <full path>`, path in the form of the OS, home folder as `~` | same (#471) |
| Mouse | Click selects, double click opens a file or toggles a folder, chevron toggles | same |
| Keyboard | Up/Down, Home/End, Page Up/Down, Left (collapse or parent), Right (expand or first child), Enter (open/toggle) | same |
| Opening a file | A tab; opening an open file activates its tab | same; the file is revealed in the tree |
| Tabs | Close with the x, middle click or `Ctrl+F4` | same (`CloseContent`) |
| Window title | `project – file` | same |
| Changes on disk | The tree follows | A watcher observes the expanded folders (not recursively) and the tree refreshes within 0.5 s |

## Model (`phpr-project`)

- `Vfs` trait (`read_dir`, `is_dir`, `read_to_string`) with the operating system implementation
  `OsFs`; the tree works on any implementation.
- `Project` holds the lazily loaded tree: `expand`, `collapse`, `toggle`, `refresh`, `reveal`,
  `rows`, `expanded_directories`.
- `IgnoreRules` layers the `.gitignore` files from the root down to a directory (`ignore` crate,
  MIT/Unlicense).
- `ProjectWatcher` wraps `notify` (CC0-1.0), watches directories non-recursively and reports the
  watched directories that changed.

## Known gaps

- File type icons are a Lucide selection tinted per type, not the JetBrains icons (`docs/parity/icons.md`).
- No Open Recent menu, no Welcome screen (the menu entry `File | Open Recent` is generated at
  runtime in PhpStorm and still empty here).
- Expanded folders and the selection are not remembered between starts.
- No "Select Opened File" action (only the option `Always Select Opened File`), no search by typing
  in the tree.
- Excluded folders, `.idea` project files and other ignore sources (global git ignore, `.ignore`)
  are not read.
- Folders are listed on the UI thread; a very large folder blocks briefly.
- Opening a file reads it on the UI thread (the start path reads before the window opens).

## Context menu (#152)

Reference: the maintainer's PhpStorm (entries listed in ticket #152).

- Right click on a file or folder, the context menu key or `Shift+F10` on the selected row.
  Arrow keys, `Enter`, `Escape` and mnemonics work as in the menu bar.
- Entries, in PhpStorm's order: `New`, `Cut`, `Copy`, `Copy Path/Reference...`, `Paste`,
  `Find in Files...` and `Replace in Files...` (the file mask is set to the folder or file),
  `Git`, `Rename...`, `Delete...`, `Bookmarks | Show Bookmarks...`, `Open In | Explorer`,
  `Terminal`, `Reload from Disk`.
- Only what PHPR can do is listed; refactoring, run, debug, Local History and the rest come with
  their features.

Deviations: no icons; `Bookmarks` cannot bookmark a file (PHPR bookmarks lines only); the search
is limited by a file mask, not by PhpStorm's `Directory` scope.

## New files and folders (#153)

Reference: the maintainer's PhpStorm (list in ticket #153).

- `Alt+Insert` in the Project view, the `+` in its header, or `New` in the context menu. `+` and
  `Alt+Insert` open a list with `Search file type`; arrows and `Enter` choose.
- `PHP File`, `PHP Class`, `File`, `Directory`, `JavaScript File`, `TypeScript File`,
  `HTML File`, `Stylesheet`, `composer.json File`, `EditorConfig File`, `Markdown File`. The last
  two with a fixed name are created at once.
- Created in the selected folder, or that of the selected file. A name like `Model/User` (or
  `Model\User`) creates the folders. The extension is added if missing.
- `PHP Class` takes the namespace from the PSR-4 entries of `composer.json` (the most specific
  one); without a match there is none.
- Nothing that exists is overwritten; the popup stays and says so. Names that would leave the
  folder or that Windows forbids are refused.
- The new file opens in the editor and is selected in the tree. Line endings are `LF`.

Deviations: the templates are PHPR's own and cannot be edited; no interface, trait or enum
choice for PHP classes; no scratch files, tests, containers, databases or ignore files; files are
not added to Git by themselves.

## Delete (#154)

- `Delete` on the selected file or folder, or `Delete...` in the context menu. A question names
  it, shows the path and says what happens.
- On Windows it goes to the **recycle bin**. In WSL and on network shares there is none: it is
  deleted **permanently** (maintainer decision), the question says so and the focus starts on
  `Cancel`. In WSL the distribution's `rm` removes it.
- Links and junctions are removed themselves, never what they point to. Only what lies inside the
  project can be deleted, not the project folder.
- Tabs of deleted files close without saving, so they do not reappear. Before something goes to
  the recycle bin its unsaved changes are written, so the bin holds what the editor showed;
  permanent deletion warns that they are lost.

Deviations and limits: one item at a time (the tree has no multiple selection), no `Safe delete`
with a usage search, no undo. A mapped network drive is not recognised as a share and Windows
decides there whether it can use a recycle bin. The dialog has not been compared with PhpStorm's.

## Rename and move (#155)

Reference: `Refactor | Rename...` (`Shift+F6`, action `RenameElement`), `Refactor | Move...` (`F6`,
`Move`) and `Rename File...` (`RenameFile`) of the editor tab menu; texts from `RefactoringBundle`
and `ActionsBundle` of the installed PhpStorm 2026.3. The dialogs themselves have not been compared
on screen.

- `Shift+F6` on the selected row, or `Rename...` in the context menu (before `Delete...`) or
  `Rename File...` in the menu of an editor tab: a dialog `Rename` asks `Rename file 'a.php' to:`
  (`directory` for a folder). **The name without its extension is selected**, so typing replaces
  just that; a folder is selected whole. `Enter` or `Refactor` does it, `Escape` or `Cancel` leaves.
- `F6` or dropping a row on a folder (or on a file, which means its folder) opens `Move File` /
  `Move Directory`: `Move file 'a.php' to directory:` with the folder filled in (the dropped-on one,
  else the current one, selected whole). Type an absolute path or one relative to the project.
  Dropping on the folder it is in, or into itself, does nothing. The drop asks first, it does not
  move at once.
- An existing target is **never overwritten**: the dialog stays open and says `A file named 'x'
  already exists`. A name with `/` or `\`, an empty name, `.`/`..` (and on Windows the characters
  `< > : " | ? *` or a trailing dot or space) are refused before anything happens. A change of
  letter case alone (`a.php` to `A.php`) is allowed. A folder cannot go into itself or outside the
  project, and the project folder cannot be renamed or moved here.
- Open tabs follow: their path, the grammar for the new extension, the language server (closed
  and opened under the new path), bookmarks and breakpoints. Unsaved changes are written first, so
  the new file has what the editor showed. Tabs of a renamed or moved folder follow too. The tree
  reloads both folders and selects the new path.

Deviations and limits: no search for references, no update of namespaces, `use` statements or other
files (out of scope of the ticket), no `Preview`, no `Search in comments and strings` option, no
undo. One item at a time (the tree has no multiple selection), no `Copy...`. Folded regions, the
back/forward history and the file status of the old path are not carried over to the new path.
`Move...` has no folder chooser and does not offer to create a missing folder (it says `'x' is not
a folder`). The move is done by the file system's rename, so across drives or between a WSL
distribution and Windows it can fail; the error is shown.

## Cut, copy, paste and copy path (#156)

Reference: `$Cut` (`Ctrl+X`), `$Copy` (`Ctrl+C`), `$Paste` (`Ctrl+V`), `CopyPaths`
(`Ctrl+Shift+C`) and the group `CopyReferencePopupGroup` (`Copy Path/Reference...`), with the texts
of `ActionsBundle` of the installed PhpStorm 2026.3. Not compared on screen.

- `Ctrl+X`, `Ctrl+C` and `Ctrl+V` on the selected row, or `Cut`, `Copy` and `Paste` in the context
  menu. `Paste` goes into the selected folder, or the folder of the selected file, and is greyed
  out in the menu when the clipboard holds no files. A cut is used up by the paste.
- **Explorer**: on Windows the clipboard gets the files as a file list with the drop effect, so
  Explorer pastes them as a copy or a move; PHPR's own text of the paths is on it as well. Files
  copied in Explorer are pasted into the project **as copies** (a cut in Explorer is not told
  apart: the drop effect is not read). On other systems the clipboard holds the paths as text and
  files of the file manager are pasted only if the UI library reads them.
- **A name conflict asks for a new name**: a dialog `Copy File` / `Copy Directory` (`Move File`
  for a cut) says `A file named 'a.php' is in the folder already. New name:` with a free name
  filled in (`a copy.php`, `a copy 2.php`; a suggestion of PHPR, not checked against PhpStorm) and
  the name without its extension selected. A taken name keeps the dialog open, `Escape` ends the
  paste. Nothing is ever overwritten.
- Folders are copied with everything in them, off the UI thread; a failure removes what was
  copied so far. A link to a folder is not copied. A cut moves the file and open tabs, bookmarks
  and breakpoints follow, as with `Rename...`. A cut pasted into its own folder does nothing.
- `Ctrl+Shift+C` puts the absolute path on the clipboard. `Copy Path/Reference...` (here a submenu,
  not PhpStorm's chooser) offers `Absolute Path`, `File Name`, `Path from Content Root` (with `/`,
  the project folder is the content root) and, for a file in a WSL distribution, `Path in WSL`
  (the Linux path; an entry of PHPR, `PHPR.CopyWslPath`). The editor tab menu has the same submenu.

Deviations and limits: one item at a time (no multiple selection); no `Paste` of text as a new
file, no `Paste` into the editor of a copied file, no greying of cut files in the tree, no
`Source Root`/`Path with Line Number` entries, no `Copy...` as a refactoring with a target folder
field. Pasting between a WSL distribution and Windows is the file system's copy and can be slow.

## Behavior options and the preview tab (#159)

Reference: `⋮ | Behavior` of the Project view with `Enable Preview Tab`
(`ProjectView.OpenInPreviewTab`), `Open Files with Single Click`, `Open Directories with Single
Click` (`ProjectView.OpenDirectoriesWithSingleClick`) and `Always Select Opened File`
(`ProjectView.AutoscrollFromSource`); texts from `ActionsBundle` of the installed PhpStorm 2026.3.

- The options are in the `⋮` menu (see below) and in the settings file (`project_view.*`, see
  `docs/settings.md`).
- **Defaults**: all four options are **off**, as in the IntelliJ IDEs (confirmed by the maintainer
  from PyCharm's menu, where none of them is checked). The maintainer's own PhpStorm has the
  checked ones set by hand: its options file (`projectView.xml`) holds `autoscrollToSource` (`Open
  Files with Single Click`) and `autoscrollFromSource` (`Always Select Opened File`) as `true`, and
  an IDE stores only what differs from the default. The preview tab only matters together with
  `Open Files with Single Click`, so with the defaults nothing opens as a preview.
- **Open Files with Single Click**: one click on a file opens it. With `Enable Preview Tab` it
  opens as the preview tab, else as a regular tab. A double click (or `Enter`) opens for good.
  Without the option one click only selects and a double click opens, as before.
- **Open Directories with Single Click**: one click expands or collapses a folder; the second click
  of a double click does not toggle it back. Without it a double click (or `Enter`) does.
- **Always Select Opened File**: when a tab becomes the active one (opened, or switched to), the
  tree expands to its file and selects it. Without the option the tree is left alone; before
  #159 PHPR always revealed a file when it opened it.

## Header buttons and the `⋮` menu (#158)

Reference: the maintainer's PyCharm (screenshot of the `⋮` menu) and `intellij.platform.projectView`
of the installed PhpStorm 2026.3 (groups `ProjectView.ToolWindow.Behavior.Actions`,
`...Appearance.Actions`, `...Sort.Actions`; texts of `ActionsBundle` for the place `ToolwindowPopup`).

- **Header**: `+` (opens `New` for the selected folder, #153), `Expand Selected` (the selected
  folder with everything in it, or the project folder; folders that `.gitignore` ignores stay
  closed, and at most 400 folders are listed), `Collapse All` (the project folder stays open and
  is selected) and `⋮`, then the button that hides the tool window.
- **`⋮` menu**, as in PhpStorm: `Behavior` (the four options of #159, checked as set), `Appearance`,
  `Sort By`, a separator and `Speed Search` (shown with `Ctrl+F or any symbol`).
- **Appearance | File Details**: size and date of the last change after the name, muted (`2.3 kB,
  2026-12-13 09:30`; a folder shows the date). The size is in units of 1000 as PhpStorm writes it;
  the date format is PHPR's (not the system locale), the whole format is not compared.
- **Sort By**: `Name` (default), `Type` (the extension, then the name), `Modification Time (Newest
  First)` and `(Oldest First)`; the chosen one is checked. `Folders Always on Top` (default on)
  keeps folders before files, else they are ordered with the files. Applies at once to all
  folders that are listed.
- **Speed Search**: typing in the focused tree opens a small box and selects the first entry at
  or after the selection whose name **contains** the text (ignoring case). `Up` and `Down` go to
  the next or previous match, wrapping around; `Backspace` deletes; `Enter` opens the selection and
  closes the search; `Escape`, a click or any other key closes it. Text without a match turns red.
  The menu entry opens the box empty and moves the focus to the tree. Only entries that are visible
  (their folders open) are searched.
- Every option is saved in the settings file when it is chosen.

Deviations: `Appearance` has only `File Details`; `Show Modules`, `Members`, `Excluded Files`,
`Visibility Icons`, `Libraries`, `Scratches`, `Compact Directories`, `File Nesting` and so on need
features PHPR does not have. `Sort By` lacks `Manual Order`. Left out as the ticket says: `Edit
Scopes...`, `Group Tabs`, `View Mode`, `Move to`, `Resize`, `Remove from Sidebar` and `Help`. The
header has no `Select Opened File` button (the option `Always Select Opened File` does that). The
speed search matches a substring, not PhpStorm's fuzzy or camel-hump matching, and does not
highlight the match. Not compared on screen with a running PhpStorm.
