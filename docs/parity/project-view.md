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
| Hidden entries | `.git` is not shown, `.idea` is | same |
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

- Placeholder look: chevrons are letters (`v`/`>`) and there are no file type icons (icon set).
- No Open Recent menu, no Welcome screen (the menu entry `File | Open Recent` is generated at
  runtime in PhpStorm and still empty here).
- Expanded folders and the selection are not remembered between starts.
- No context menu, no create/rename/delete, no drag and drop, no "Select Opened File" action
  (the file is revealed on open), no search by typing in the tree.
- Excluded folders, `.idea` project files and other ignore sources (global git ignore, `.ignore`)
  are not read.
- Folders are listed on the UI thread; a very large folder blocks briefly.
- Opening a file reads it on the UI thread (the start path reads before the window opens).

## Context menu (#152)

Reference: the maintainer's PhpStorm (entries listed in ticket #152).

- Right click on a file or folder, the context menu key or `Shift+F10` on the selected row.
  Arrow keys, `Enter`, `Escape` and mnemonics work as in the menu bar.
- Entries, in PhpStorm's order: `Find in Files...` and `Replace in Files...` (the file mask is set
  to the folder or file), `Bookmarks | Show Bookmarks...`, `Open In | Explorer`, `Terminal`,
  `Reload from Disk`.
- Only what PHPR can do is listed. New, delete, rename, clipboard and copy path come with #153 to
  #156; refactoring, run, debug, Git, Local History and the rest with their features.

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
