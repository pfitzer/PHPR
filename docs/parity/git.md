# Git (#125, #161)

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

## Behavior in PHPR (`phpr-vcs`, ADR 0004)

Nothing of Git itself is visible yet: colors and the branch come with #126.

- Git is always the one of the system on which the code lies: Windows for local folders, the
  distribution named in the path for WSL. There is no fallback.
- Git runs only in trusted folders (settings `trusted_projects`, subfolders included). A project
  in a subfolder of a repository uses that repository, also if its root is not itself trusted.
- The executable is `git` from the `PATH`, or `git.path` / `git.wsl_paths` from the settings.
- At least git 2.15; missing or older git is reported with the system it was looked for on.
- Status: `git status --porcelain=v2 --branch --untracked-files=all -z`, without taking optional
  locks. Ignored files are not listed. Names that are not UTF-8 are shown with replacement
  characters.
