//! How HWLens was installed: a native package/binary, an AppImage or a Flatpak.
//! Each needs a different command line for autostart and for the root helper.

use std::path::PathBuf;

/// Flatpak application ID (also the Wayland app_id and desktop file name inside Flatpak).
pub const FLATPAK_ID: &str = "io.github.lucianovictor.HWLens";

#[derive(Clone, Debug, PartialEq)]
pub enum Packaging {
    Native,
    /// Path of the `.AppImage` file (the running binary lives in a temporary FUSE mount).
    AppImage(PathBuf),
    Flatpak,
}

pub fn packaging() -> Packaging {
    if std::path::Path::new("/.flatpak-info").exists() {
        return Packaging::Flatpak;
    }
    match std::env::var_os("APPIMAGE") {
        Some(p) if !p.is_empty() => Packaging::AppImage(PathBuf::from(p)),
        _ => Packaging::Native,
    }
}

/// Program that relaunches HWLens from outside this process (autostart, desktop entry,
/// pkexec). `None` inside Flatpak, where the host must go through `flatpak run`.
pub fn launcher() -> Option<PathBuf> {
    match packaging() {
        Packaging::AppImage(p) => Some(p),
        Packaging::Flatpak => None,
        Packaging::Native => std::env::current_exe().ok(),
    }
}

/// `Exec=` value (without arguments) for desktop entries that start HWLens.
pub fn exec_line() -> Option<String> {
    match packaging() {
        Packaging::Flatpak => Some(format!("flatpak run {FLATPAK_ID}")),
        _ => launcher().map(|p| format!("\"{}\"", p.display())),
    }
}

/// Wayland app_id; must match the desktop file name for the taskbar icon.
pub fn app_id() -> &'static str {
    if packaging() == Packaging::Flatpak { FLATPAK_ID } else { "hwlens" }
}
