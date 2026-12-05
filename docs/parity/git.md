# Git (#125)

## Reference

PhpStorm runs a Git executable (`Settings | Version Control | Git | Path to Git executable`) and
asks `Trust and Open Project?` for unknown projects.

## Behavior in PHPR (`phpr-vcs`, ADR 0004)

Nothing is visible yet: colors and the branch come with #126, the trust question with #161.

- Git is always the one of the system on which the code lies: Windows for local folders, the
  distribution named in the path for WSL. There is no fallback.
- Git runs only in trusted folders (settings `trusted_projects`, subfolders included). A project
  in a subfolder of a repository uses that repository, also if its root is not itself trusted.
- The executable is `git` from the `PATH`, or `git.path` / `git.wsl_paths` from the settings.
- At least git 2.15; missing or older git is reported with the system it was looked for on.
- Status: `git status --porcelain=v2 --branch --untracked-files=all -z`, without taking optional
  locks. Ignored files are not listed. Names that are not UTF-8 are shown with replacement
  characters.
