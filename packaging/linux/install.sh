#!/usr/bin/env bash
# Installs PHPR for the current user from the folder this script is in (ticket #149):
#   <prefix>/PHPR/               the program and the language servers (default prefix: ~/.local/opt)
#   ~/.local/bin/phpr            a link to the program
#   <data>/applications/         the desktop entry, and <data>/icons/.../apps/ the icon
#                                (<data> is $XDG_DATA_HOME or ~/.local/share)
#
# Usage: ./install.sh [--prefix <dir>] [--uninstall]
#   --prefix     where the folder PHPR goes (default ~/.local/opt)
#   --uninstall  removes what an earlier run installed
#
# Nothing here needs administrator rights. Installing again replaces the files of an older version.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
app_id=io.github.pfitzer.PHPR
prefix="${HOME:?HOME is not set}/.local/opt"
bin_dir="$HOME/.local/bin"
data_home="${XDG_DATA_HOME:-}"
case "$data_home" in /*) ;; *) data_home="$HOME/.local/share" ;; esac
uninstall=0
while [ $# -gt 0 ]; do
    case "$1" in
        --prefix) prefix="${2:?--prefix needs a directory}"; shift 2 ;;
        --uninstall) uninstall=1; shift ;;
        *) echo "usage: $0 [--prefix <dir>] [--uninstall]" >&2; exit 2 ;;
    esac
done
target="$prefix/PHPR"
entry="$data_home/applications/$app_id.desktop"
icon="$data_home/icons/hicolor/scalable/apps/$app_id.svg"
link="$bin_dir/phpr"

if [ "$uninstall" = 1 ]; then
    # Only a link that points into this installation is removed.
    if [ -L "$link" ] && [ "$(readlink "$link")" = "$target/phpr" ]; then rm -f "$link"; fi
    rm -f "$entry" "$icon"
    rm -rf "$target"
    echo "PHPR was removed from $target"
    exit 0
fi

case "$target" in
    *[!A-Za-z0-9/._+-]*) echo "the prefix must only contain letters, digits and / . _ + -" >&2; exit 1 ;;
esac
for file in phpr phpantom_lsp typescript "$app_id.desktop" "$app_id.svg"; do
    [ -e "$here/$file" ] || { echo "$here/$file is missing: run this script from the unpacked archive" >&2; exit 1; }
done
# The folder of an older version goes first, so that no file of it is left behind.
if [ "$here" = "$target" ]; then
    echo "run this script from the unpacked archive, not from the installed folder" >&2
    exit 1
fi
rm -rf "$target"
mkdir -p "$target" "$bin_dir" "$(dirname "$entry")" "$(dirname "$icon")"
cp -R "$here"/. "$target"/
rm -f "$target/install.sh"
cp "$here/$app_id.svg" "$icon"
# The entry starts the installed program by its full path; the Exec key has its own rules for
# quoting, so a path that needs it is not accepted (`Tools | Create Desktop Entry` in PHPR
# handles every path).
exec_path="$target/phpr"
case "$exec_path" in
    *[!A-Za-z0-9/._+-]*) echo "the prefix must only contain letters, digits and / . _ + -" >&2; exit 1 ;;
esac
sed "s|^Exec=phpr %f|Exec=$exec_path %f|" "$here/$app_id.desktop" > "$entry"
ln -sf "$target/phpr" "$link"
echo "PHPR was installed in $target"
echo "  start it with 'phpr' (make sure $bin_dir is in your PATH) or from the application menu"
