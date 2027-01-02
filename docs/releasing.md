# Releasing

How a release of PHPR is made (tickets #21 and #149, ADR 0008 and 0009).

## Versions

PHPR follows [Semantic Versioning](https://semver.org). The version is `workspace.package.version`
in `Cargo.toml`; a release is the tag `v<version>` (`v0.2.0`, or `v0.2.0-alpha.1` for a
pre-release). A version with a suffix is published as a GitHub pre-release.

While the major version is 0, a new minor version may change anything; a patch version only fixes
bugs. The Windows installer is an MSI, whose version is the numeric part only: **a build that is
published needs a new `major.minor.patch`** (the next alpha is `0.1.1-alpha.1`, not `0.1.0-alpha.2`),
or the installer does not replace the installed one.

Commits follow Conventional Commits (CLAUDE.md), so the changelog and the release notes are made
from them: `feat` is under Features, `fix` under Bug fixes, and so on. Commits that are not
conventional (merges) are left out.

## Making a release

1. Check what is going in: `scripts/notices.sh` (the notices are current; CI checks this too), and
   `git cliff --unreleased --tag v<version> --strip header` for the notes.
2. Set the version in `Cargo.toml` (`workspace.package`) and let Cargo update `Cargo.lock`
   (`cargo check`). Regenerate the changelog: `git cliff --tag v<version> -o CHANGELOG.md`.
3. Commit them as `chore(release): <version> (#<ticket>)` in a pull request and merge it.
4. Tag the merge commit and push the tag:
   ```
   git switch main && git pull --ff-only
   git tag -a v<version> -m "PHPR <version>"
   git push origin v<version>
   ```
5. The `Release` workflow builds the packages and publishes the release with the notes and the
   checksums. Check that the installer starts on a clean machine before announcing it.

The workflow fails if the tag is not `v` plus the version in `Cargo.toml`.

## What the workflow does

`.github/workflows/release.yml`:

- **Linux builds for WSL projects** on `ubuntu-latest`: `scripts/backend.sh linux` (the static
  language server and file watcher; needs Docker).
- **Linux package** on `ubuntu-22.04` (the oldest hosted runner, for the glibc): `cargo build
  --release`, `scripts/typescript.sh install`, the static language server from the job above, then
  `scripts/package-linux.sh`. It makes `PHPR-<version>-linux-x86_64.tar.gz` (the program, the
  language servers, the notices, the desktop entry and icon, and `install.sh`) and
  `PHPR-<version>-linux-x86_64.AppImage` (the same files below `usr/lib/phpr/`, started by
  `packaging/linux/AppRun`, which leaves the environment alone), checks that the libraries are
  found, that the backend starts, that the install script works and that the AppImage unpacks and
  starts its program, and passes both files and `SHA256SUMS-linux.txt` on. The AppImage is made by
  `appimagetool` 1.9.1 with the type2 runtime 20251108, both MIT licensed and downloaded with a
  pinned SHA-256 (the job stops if a file differs; to update them, change the URLs and checksums
  in the `Download appimagetool` step). It needs FUSE only to run, not to be built.
  The same files go into `PHPR-<version>-linux-x86_64.deb` (made by `dpkg-deb`) and `.rpm` (made by
  `rpmbuild`), in `/usr/lib/phpr` with a link in `/usr/bin`. What
  they depend on is listed in `packaging/linux/libraries.txt`; packaging stops if a program needs a
  library that is not listed. A pre-release gets the version `0.1.0~alpha.1`, which sorts before
  `0.1.0`.
- **Install on ...**: `scripts/smoke-test-linux-package.sh` installs the `.deb` on Debian and Ubuntu
  22.04 and the `.rpm` on Fedora and openSUSE in containers, starts the programs and removes the
  package. Nothing is published if that fails.
- **Windows packages** on `windows-latest`: `cargo build --release`, `scripts/backend.sh install`,
  `scripts/typescript.sh install` and `linux`, then `scripts/package-windows.sh`. It stages all of
  it with the notices and the license, and makes
  - `PHPR-<version>-windows-x64.msi`: the installer, per user and without administrator rights
    (`%LocalAppData%\Programs\PHPR`; Start menu entry, icon, "Open with" entry for `.php` files,
    upgrade of an older version),
  - `PHPR-<version>-windows-x64.zip`: the same files without installing,
  - `SHA256SUMS.txt`.
- **Publish**: `gh release create` with the Windows and Linux packages, the notes from `git cliff
  --latest` and one list of checksums.

The same workflow runs for a pull request that changes the pipeline and when started by hand
(*Actions → Release → Run workflow*); then it stops after the packages, which are artifacts of the
run, and publishes nothing.

## Try it locally

```
cargo build --release --locked -p phpr-app
scripts/backend.sh install
scripts/typescript.sh install && scripts/typescript.sh linux
scripts/backend.sh linux            # Docker, for the two Linux builds
dotnet tool install --global wix --version 5.0.2
scripts/package-windows.sh          # target/package/dist
scripts/test-package-windows.sh     # the scripts with stand-in files, as CI runs it
```

For the Linux package (on Linux, or in WSL):

```
cargo build --release --locked -p phpr-app
scripts/backend.sh linux            # Docker, for the static language server
scripts/typescript.sh install
scripts/package-linux.sh            # target/package-linux/dist (the .deb needs dpkg-deb, the .rpm rpmbuild)
scripts/test-package-linux.sh       # the scripts with stand-in files, as CI runs it
```

## Not there yet

- Code signing (#266): the installer is unsigned, so SmartScreen warns ("More info", then "Run
  anyway"). Say so in the notes of a pre-release (#231).
- Auto-update, other Linux formats (Snap, Flatpak: ADR 0009), an apt or yum repository, signed Linux packages and macOS builds.
- The application icon in `phpr.exe` itself; the shortcut and the installer have it.
