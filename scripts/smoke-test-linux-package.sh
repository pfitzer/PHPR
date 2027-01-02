#!/usr/bin/env bash
# Installs the .deb or .rpm of a release, starts the programs in it and removes it again. It changes
# the system it runs on, so run it as root in a throwaway container:
#   docker run --rm -v "$PWD:/phpr:ro" debian:stable-slim \
#       /phpr/scripts/smoke-test-linux-package.sh /phpr/target/package-linux/dist/PHPR-<version>-linux-x86_64.deb <version>
set -euo pipefail
package="${1:?the package is missing}"
version="${2:?the version is missing}"
fail() { echo "FAIL: $*" >&2; exit 1; }
[ "$(id -u)" = 0 ] || fail "this installs a package: run it as root in a container"

case "$package" in
    *.deb)
        export DEBIAN_FRONTEND=noninteractive
        apt-get update -qq
        install_package() { apt-get install -y -qq --no-install-recommends "$package" >/dev/null; }
        remove_package() { apt-get purge -y -qq phpr >/dev/null; }
        ;;
    *.rpm)
        if command -v dnf >/dev/null; then
            install_package() { dnf install -y -q --nogpgcheck --setopt=install_weak_deps=False "$package"; }
            remove_package() { dnf remove -y -q phpr; }
        else
            install_package() { zypper --non-interactive --quiet --no-gpg-checks install --no-recommends --allow-unsigned-rpm "$package"; }
            remove_package() { zypper --non-interactive --quiet remove phpr; }
        fi
        ;;
    *) fail "neither a .deb nor an .rpm: $package" ;;
esac

install_package || fail "the package does not install"
[ "$(phpr --version)" = "phpr $version" ] || fail "phpr --version says: $(phpr --version 2>&1)"
/usr/lib/phpr/phpantom_lsp --version || fail "the PHP language server does not start"
/usr/lib/phpr/typescript/tsc --version || fail "the TypeScript server does not start"
for file in applications/io.github.pfitzer.PHPR.desktop \
    icons/hicolor/scalable/apps/io.github.pfitzer.PHPR.svg; do
    [ -f "/usr/share/$file" ] || fail "/usr/share/$file is missing"
done

remove_package || fail "the package cannot be removed"
for path in /usr/bin/phpr /usr/lib/phpr /usr/share/applications/io.github.pfitzer.PHPR.desktop \
    /usr/share/icons/hicolor/scalable/apps/io.github.pfitzer.PHPR.svg; do
    [ ! -e "$path" ] || fail "$path is left after removing the package"
done
echo "ok"
