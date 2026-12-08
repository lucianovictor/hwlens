use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub fn read_str(p: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

pub fn read_f64(p: impl AsRef<Path>) -> Option<f64> {
    read_str(p)?.parse().ok()
}

pub fn read_u64(p: impl AsRef<Path>) -> Option<u64> {
    read_str(p)?.parse().ok()
}

/// Lists directory entries sorted naturally (hwmon2 < hwmon10).
pub fn list_dir(p: impl AsRef<Path>) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(p)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    v.sort_by_key(|a| natural_key(a));
    v
}

fn natural_key(p: &Path) -> (String, u64) {
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let digits: String = name.chars().rev().take_while(|c| c.is_ascii_digit()).collect();
    let prefix = &name[..name.len() - digits.len()];
    let num = digits.chars().rev().collect::<String>().parse().unwrap_or(0);
    (prefix.to_string(), num)
}

pub fn file_name(p: &Path) -> String {
    p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string()
}

/// Parses CPU list strings like "0-7,10,12-13".
pub fn parse_cpu_list(s: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for part in s.trim().split(',').filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                if let (Ok(a), Ok(b)) = (a.parse::<usize>(), b.parse::<usize>()) {
                    out.extend(a..=b);
                }
            }
            None => out.extend(part.parse::<usize>().ok()),
        }
    }
    out
}

/// "cpu_fan" -> "CPU Fan"
pub fn pretty_label(s: &str) -> String {
    s.split(['_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| match w.to_ascii_lowercase().as_str() {
            "cpu" | "gpu" | "soc" | "vrm" | "pch" | "acpi" | "ec" | "ssd" => w.to_ascii_uppercase(),
            _ => {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

struct PciIds {
    vendors: HashMap<u16, String>,
    devices: HashMap<(u16, u16), String>,
}

fn pci_ids() -> &'static PciIds {
    static IDS: OnceLock<PciIds> = OnceLock::new();
    IDS.get_or_init(|| {
        let text = [
            "/usr/share/hwdata/pci.ids",
            "/usr/share/misc/pci.ids",
            // Host OS files, visible inside Flatpak with --filesystem=host-os
            "/run/host/usr/share/hwdata/pci.ids",
            "/run/host/usr/share/misc/pci.ids",
        ]
            .iter()
            .find_map(|p| fs::read_to_string(p).ok())
            .unwrap_or_default();
        parse_pci_ids(&text)
    })
}

fn parse_pci_ids(text: &str) -> PciIds {
    let mut ids = PciIds { vendors: HashMap::new(), devices: HashMap::new() };
    {
        let mut vendor: Option<u16> = None;
        for line in text.lines() {
            if line.starts_with('#') || line.is_empty() {
                continue;
            }
            if line.starts_with("C ") {
                break; // device classes section
            }
            if let Some(rest) = line.strip_prefix('\t') {
                if rest.starts_with('\t') {
                    continue; // subsystem
                }
                if let (Some(v), Some((id, name))) = (vendor, rest.split_once("  "))
                    && let Ok(d) = u16::from_str_radix(id, 16)
                {
                    ids.devices.insert((v, d), name.to_string());
                }
            } else if let Some((id, name)) = line.split_once("  ") {
                vendor = u16::from_str_radix(id, 16).ok();
                if let Some(v) = vendor {
                    ids.vendors.insert(v, name.to_string());
                }
            }
        }
    }
    ids
}

/// Human name of a PCI device from its sysfs directory (vendor/device files).
pub fn pci_name(dev: &Path) -> Option<String> {
    let parse = |f: &str| read_str(dev.join(f)).and_then(|s| u16::from_str_radix(s.trim_start_matches("0x"), 16).ok());
    let (v, d) = (parse("vendor")?, parse("device")?);
    let ids = pci_ids();
    let vendor = ids.vendors.get(&v).map(|s| short_vendor(s));
    let device = ids.devices.get(&(v, d)).cloned();
    match (vendor, device) {
        (Some(v), Some(d)) => Some(format!("{v} {d}")),
        (Some(v), None) => Some(format!("{v} [{d:04x}]")),
        _ => Some(format!("[{v:04x}:{d:04x}]")),
    }
}

pub fn short_vendor(s: &str) -> String {
    let s = s
        .replace(" Corporation", "")
        .replace(" Corp.", "")
        .replace(", Inc.", "")
        .replace(" Inc.", "")
        .replace(" Co., Ltd.", "")
        .replace(" Semiconductor", "");
    if s.starts_with("Advanced Micro Devices") {
        return "AMD".into();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_list() {
        assert_eq!(parse_cpu_list("0-3,8,10-11\n"), vec![0, 1, 2, 3, 8, 10, 11]);
    }

    #[test]
    fn cpu_list_edge_cases() {
        assert_eq!(parse_cpu_list(""), Vec::<usize>::new());
        assert_eq!(parse_cpu_list("5"), vec![5]);
        assert_eq!(parse_cpu_list("x,2-a,3"), vec![3]);
    }

    #[test]
    fn labels() {
        assert_eq!(pretty_label("cpu_fan"), "CPU Fan");
        assert_eq!(pretty_label("Package id 0"), "Package Id 0");
        assert_eq!(pretty_label("vrm__temp"), "VRM Temp");
    }

    #[test]
    fn natural_order() {
        let mut v: Vec<PathBuf> = ["hwmon10", "hwmon2", "hwmon1", "card0", "nvme0n1"].iter().map(PathBuf::from).collect();
        v.sort_by_key(|a| natural_key(a));
        let names: Vec<_> = v.iter().map(|p| file_name(p)).collect();
        assert_eq!(names, ["card0", "hwmon1", "hwmon2", "hwmon10", "nvme0n1"]);
    }

    #[test]
    fn vendors() {
        assert_eq!(short_vendor("Intel Corporation"), "Intel");
        assert_eq!(short_vendor("Advanced Micro Devices, Inc. [AMD/ATI]"), "AMD");
        assert_eq!(short_vendor("Realtek Semiconductor Co., Ltd."), "Realtek");
        assert_eq!(short_vendor("NVIDIA Corporation"), "NVIDIA");
    }

    #[test]
    fn pci_ids_file() {
        let text = "# comment\n\
8086  Intel Corporation\n\
\t46a6  Alder Lake-P GT2 [Iris Xe Graphics]\n\
\t\t1043 1e12  some subsystem\n\
10de  NVIDIA Corporation\n\
\t25a2  GA107M [GeForce RTX 3050 Mobile]\n\
C 00  Unclassified device\n\
\t00  Non-VGA unclassified device\n";
        let ids = parse_pci_ids(text);
        assert_eq!(ids.vendors.len(), 2);
        assert_eq!(ids.devices[&(0x8086, 0x46a6)], "Alder Lake-P GT2 [Iris Xe Graphics]");
        assert_eq!(ids.devices[&(0x10de, 0x25a2)], "GA107M [GeForce RTX 3050 Mobile]");
        assert_eq!(ids.devices.len(), 2, "subsystems and classes are skipped");
    }
}
