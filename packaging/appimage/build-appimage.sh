#!/bin/sh
# Builds HWLens-<version>-x86_64.AppImage from a compiled binary.
#   packaging/appimage/build-appimage.sh BINARY VERSION [OUTDIR]
# Needs appimagetool on PATH (or APPIMAGETOOL=/path/to/appimagetool).
# Wayland, X11, OpenGL/Vulkan and fontconfig are loaded from the host at runtime,
# so the AppImage only carries the binary and its data files.
set -eu
bin=$1 version=$2 out=${3:-.}
tool=${APPIMAGETOOL:-appimagetool}
appdir=$(mktemp -d)/HWLens.AppDir
trap 'rm -rf "$(dirname "$appdir")"' EXIT

packaging/install-files.sh "$bin" "$appdir"
# Not useful inside an AppImage: the root helper uses pkexec's generic prompt and the
# Plasma widget must be installed with kpackagetool6.
rm -rf "$appdir/usr/share/polkit-1" "$appdir/usr/share/plasma"
cp packaging/appimage/AppRun "$appdir/AppRun"
chmod +x "$appdir/AppRun"
cp "$appdir/usr/share/applications/hwlens.desktop" "$appdir/hwlens.desktop"
cp assets/hwlens-256.png "$appdir/hwlens.png"
ln -s hwlens.png "$appdir/.DirIcon"

mkdir -p "$out"
# $tool is unquoted on purpose: it may carry flags (e.g. --appimage-extract-and-run)
ARCH=x86_64 VERSION=$version $tool --no-appstream "$appdir" "$out/HWLens-$version-x86_64.AppImage"
