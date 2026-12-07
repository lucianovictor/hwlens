//! User settings persisted to ~/.config/hwlens/config.json.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct Config {
    pub interval_ms: u64,
    pub dark: bool,
    pub show_hidden: bool,
    pub hidden: BTreeSet<String>,
    pub renamed: BTreeMap<String, String>,
    pub collapsed: BTreeSet<String>,
    pub log_dir: PathBuf,
    pub font_size: f32,
    pub alerts: BTreeMap<String, Alert>,
    /// Sensors shown as their own tray icons, in order.
    pub tray: Vec<String>,
    pub tray_main: bool,
    /// Sensors exported to the Plasma widget, in order.
    pub widget: Vec<String>,
    pub helper_autostart: bool,
    /// Closing the window minimizes it instead (needs the tray icon).
    pub close_to_tray: bool,
    /// Start HWLens (minimized) when logging in.
    pub autostart: bool,
    /// Config format version (2 = dark theme became the default).
    #[serde(default)]
    pub version: u32,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Alert {
    pub enabled: bool,
    pub above: Option<f64>,
    pub below: Option<f64>,
    pub notify: bool,
}

impl Default for Alert {
    fn default() -> Self {
        Self { enabled: true, above: None, below: None, notify: true }
    }
}

impl Default for Config {
    fn default() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        Self {
            interval_ms: 2000,
            dark: true,
            show_hidden: false,
            hidden: BTreeSet::new(),
            renamed: BTreeMap::new(),
            collapsed: BTreeSet::new(),
            log_dir: home.join("HWLens Logs"),
            font_size: 13.0,
            alerts: BTreeMap::new(),
            tray: Vec::new(),
            tray_main: true,
            widget: Vec::new(),
            helper_autostart: false,
            close_to_tray: false,
            autostart: false,
            version: 2,
        }
    }
}

fn path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_default();
    base.join("hwlens/config.json")
}

impl Config {
    pub fn load() -> Self {
        let mut c: Self = std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        // Configs written before the redesign stored dark=false by default.
        if c.version < 2 {
            c.dark = true;
            c.version = 2;
        }
        c
    }

    pub fn save(&self) {
        let p = path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, s);
        }
    }

    pub fn label<'a>(&'a self, id: &str, default: &'a str) -> &'a str {
        self.renamed.get(id).map(String::as_str).unwrap_or(default)
    }
}

/// Creates or removes ~/.config/autostart/hwlens.desktop.
pub fn set_autostart(enabled: bool) -> std::io::Result<()> {
    // Inside Flatpak XDG_CONFIG_HOME points into ~/.var/app; autostart lives in the host's ~/.config.
    let flatpak = crate::platform::packaging() == crate::platform::Packaging::Flatpak;
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|_| !flatpak)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_default()
        .join("autostart");
    let file = dir.join("hwlens.desktop");
    if !enabled {
        return match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let exec = crate::platform::exec_line().ok_or_else(|| std::io::Error::other("cannot locate the HWLens executable"))?;
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        file,
        format!(
            "[Desktop Entry]\nType=Application\nName=HWLens\nComment=Hardware sensor monitor\nExec={exec} --minimized\nIcon={icon}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            icon = crate::platform::app_id(),
        ),
    )
}

/// Marker line in the per-user desktop entry written by [`desktop_integration`].
const GENERATED_MARK: &str = "X-HWLens-Generated=true";

/// On Wayland the taskbar icon comes from the desktop entry whose name matches the
/// window's app_id ("hwlens"), not from the window itself. When HWLens is not installed
/// system-wide (e.g. run from `target/release`), install a per-user entry and icons so
/// KDE/GNOME show the HWLens icon. With the package installed, remove that copy so it
/// doesn't shadow the system entry.
pub fn desktop_integration() {
    // Flatpak exports its own desktop entry and icons.
    if crate::platform::packaging() == crate::platform::Packaging::Flatpak {
        return;
    }
    let Some(data) = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
    else {
        return;
    };
    let entry = data.join("applications/hwlens.desktop");
    let ours = || std::fs::read_to_string(&entry).is_ok_and(|s| s.contains(GENERATED_MARK));
    let system = ["/usr/share/applications/hwlens.desktop", "/usr/local/share/applications/hwlens.desktop"]
        .iter()
        .any(|p| std::path::Path::new(p).exists());
    if system {
        if ours() && std::fs::remove_file(&entry).is_ok() {
            refresh_menu_cache();
        }
        return;
    }
    let Some(exec) = crate::platform::exec_line() else { return };
    // Never overwrite an entry the user wrote by hand.
    if entry.exists() && !ours() {
        return;
    }
    let desktop = include_str!("../assets/hwlens.desktop")
        .replace("Exec=hwlens", &format!("Exec={exec}"))
        .replacen("[Desktop Entry]\n", &format!("[Desktop Entry]\n{GENERATED_MARK}\n"), 1);
    let icons = data.join("icons/hicolor");
    let files: [(PathBuf, &[u8]); 4] = [
        (icons.join("scalable/apps/hwlens.svg"), include_bytes!("../assets/hwlens.svg")),
        (icons.join("256x256/apps/hwlens.png"), include_bytes!("../assets/hwlens-256.png")),
        (icons.join("64x64/apps/hwlens.png"), include_bytes!("../assets/hwlens-64.png")),
        (entry, desktop.as_bytes()),
    ];
    let mut changed = false;
    for (path, bytes) in files {
        if std::fs::read(&path).is_ok_and(|old| old == bytes) {
            continue;
        }
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        changed |= std::fs::write(&path, bytes).is_ok();
    }
    if changed {
        refresh_menu_cache();
    }
}

/// Makes KDE pick up desktop entry changes now (it would otherwise notice them later).
fn refresh_menu_cache() {
    let _ = std::process::Command::new("kbuildsycoca6")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}
