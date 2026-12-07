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

/// `pkexec <hwlens>`, ready for `--helper`. Inside Flatpak the helper runs on the host:
/// `flatpak-spawn --host pkexec <app-path>/bin/hwlens`, using the path the host sees for
/// this Flatpak's files (needs the org.freedesktop.Flatpak talk permission).
pub fn helper_command() -> Result<std::process::Command, String> {
    if packaging() != Packaging::Flatpak {
        let exe = launcher().ok_or("cannot locate the HWLens executable")?;
        let mut c = std::process::Command::new("pkexec");
        c.arg(exe);
        return Ok(c);
    }
    let info = std::fs::read_to_string("/.flatpak-info").map_err(|e| format!("/.flatpak-info: {e}"))?;
    let app_path = flatpak_info_value(&info, "Instance", "app-path").ok_or("app-path missing from /.flatpak-info")?;
    let mut c = std::process::Command::new("flatpak-spawn");
    c.args(["--host", "pkexec"]).arg(format!("{app_path}/bin/hwlens"));
    Ok(c)
}

/// Reads `key` from `[section]` of a keyfile such as /.flatpak-info.
fn flatpak_info_value(text: &str, section: &str, key: &str) -> Option<String> {
    let mut in_section = false;
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            in_section = name == section;
        } else if in_section
            && let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            return Some(v.trim().to_string());
        }
    }
    None
}

/// Wayland app_id; must match the desktop file name for the taskbar icon.
pub fn app_id() -> &'static str {
    if packaging() == Packaging::Flatpak { FLATPAK_ID } else { "hwlens" }
}

#[cfg(test)]
mod tests {
    #[test]
    fn flatpak_info() {
        let info = "[Application]\nname=x\n\n[Instance]\ninstance-id=1\napp-path=/var/lib/flatpak/app/x/files\n";
        assert_eq!(super::flatpak_info_value(info, "Instance", "app-path").as_deref(), Some("/var/lib/flatpak/app/x/files"));
        assert_eq!(super::flatpak_info_value(info, "Application", "app-path"), None);
    }
}
