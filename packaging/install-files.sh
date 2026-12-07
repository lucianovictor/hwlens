#!/bin/sh
# Installs HWLens and its data files into a filesystem tree.
#   packaging/install-files.sh BINARY DESTDIR [PREFIX]
# Used by the Arch/AUR PKGBUILDs, the release tarball and the AppImage.
# Run it from the source tree root (or from an extracted release tarball).
set -eu
bin=$1 dest=$2 prefix=${3:-/usr}
root=$dest$prefix
install -Dm755 "$bin"                          "$root/bin/hwlens"
install -Dm644 assets/hwlens.desktop           "$root/share/applications/hwlens.desktop"
install -Dm644 assets/hwlens.svg               "$root/share/icons/hicolor/scalable/apps/hwlens.svg"
install -Dm644 assets/hwlens-256.png           "$root/share/icons/hicolor/256x256/apps/hwlens.png"
install -Dm644 assets/hwlens-64.png            "$root/share/icons/hicolor/64x64/apps/hwlens.png"
install -Dm644 assets/org.hwlens.helper.policy "$root/share/polkit-1/actions/org.hwlens.helper.policy"
# polkit's exec.path must match where the binary really is
[ "$prefix" = /usr ] || sed -i "s|/usr/bin/hwlens|$prefix/bin/hwlens|" "$root/share/polkit-1/actions/org.hwlens.helper.policy"
w=$root/share/plasma/plasmoids/org.hwlens.sensors
install -Dm644 plasmoid/org.hwlens.sensors/metadata.json        "$w/metadata.json"
install -Dm644 plasmoid/org.hwlens.sensors/contents/ui/main.qml "$w/contents/ui/main.qml"
install -Dm644 README.md                       "$root/share/doc/hwlens/README.md"
install -Dm644 LICENSE                         "$root/share/licenses/hwlens/LICENSE"
