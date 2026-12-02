//! Static system information for the "System Summary" window.

use crate::collect::util::*;
use crate::collect::{cpu, gpu, storage, system};
use std::collections::BTreeMap;

pub struct CacheInfo {
    pub level: u32,
    pub kind: String,
    pub size: String,
    pub count: usize,
}

pub struct Summary {
    pub cpu_name: String,
    pub cpu_raw: String,
    pub vendor: String,
    pub family_model: String,
    pub microcode: String,
    pub cores: String,
    pub threads: usize,
    pub base_mhz: Option<f64>,
    pub max_mhz: Option<f64>,
    pub min_mhz: Option<f64>,
    pub caches: Vec<CacheInfo>,
    pub features: Vec<(&'static str, bool)>,
    pub system: String,
    pub board: String,
    pub bios: String,
    pub bios_date: String,
    pub chipset: String,
    pub mem_total_gb: f64,
    pub gpus: Vec<(String, String, String)>, // name, driver, details
    pub drives: Vec<(String, String)>,       // model, details
    pub os: String,
    pub kernel: String,
    pub desktop: String,
}

const FEATURES: &[(&str, &[&str])] = &[
    ("MMX", &["mmx"]),
    ("SSE", &["sse"]),
    ("SSE2", &["sse2"]),
    ("SSE3", &["pni"]),
    ("SSSE3", &["ssse3"]),
    ("SSE4.1", &["sse4_1"]),
    ("SSE4.2", &["sse4_2"]),
    ("SSE4A", &["sse4a"]),
    ("AVX", &["avx"]),
    ("AVX2", &["avx2"]),
    ("AVX-512", &["avx512f"]),
    ("AVX-VNNI", &["avx_vnni"]),
    ("FMA3", &["fma"]),
    ("AES-NI", &["aes"]),
    ("SHA", &["sha_ni"]),
    ("x86-64", &["lm"]),
    ("HTT", &["ht"]),
    ("VMX", &["vmx"]),
    ("SVM", &["svm"]),
    ("TSX", &["rtm"]),
    ("SGX", &["sgx"]),
    ("EIST", &["est"]),
    ("TM2", &["tm2"]),
    ("HWP", &["hwp"]),
];

fn cpuinfo_field(info: &str, key: &str) -> String {
    info.lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            (k.trim() == key).then(|| v.trim().to_string())
        })
        .unwrap_or_default()
}

fn human_size(bytes: f64) -> String {
    if bytes >= 1e12 {
        format!("{:.1} TB", bytes / 1e12)
    } else {
        format!("{:.0} GB", bytes / 1e9)
    }
}

impl Summary {
    pub fn gather() -> Self {
        let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        let flags: Vec<&str> = info
            .lines()
            .find_map(|l| l.strip_prefix("flags").and_then(|r| r.split_once(':')).map(|(_, v)| v))
            .unwrap_or("")
            .split_whitespace()
            .collect();
        let features = FEATURES.iter().map(|(n, keys)| (*n, keys.iter().any(|k| flags.contains(k)))).collect();

        let online = read_str("/sys/devices/system/cpu/online").map(|s| parse_cpu_list(&s)).unwrap_or_default();
        let mut core_ids = std::collections::BTreeSet::new();
        for c in &online {
            let t = format!("/sys/devices/system/cpu/cpu{c}/topology");
            core_ids.insert((read_u64(format!("{t}/physical_package_id")), read_u64(format!("{t}/core_id"))));
        }
        let e = read_str("/sys/devices/cpu_atom/cpus").map(|s| parse_cpu_list(&s)).unwrap_or_default();
        let cores = if e.is_empty() {
            core_ids.len().to_string()
        } else {
            let ecores = e.len(); // E-cores have no SMT
            format!("{} ({}P + {}E)", core_ids.len(), core_ids.len() - ecores, ecores)
        };

        // Caches: count distinct shared_cpu_list instances per (level, type, size).
        let mut cache_map: BTreeMap<(u32, String, String), std::collections::BTreeSet<String>> = BTreeMap::new();
        for c in &online {
            for idx in list_dir(format!("/sys/devices/system/cpu/cpu{c}/cache")) {
                if !file_name(&idx).starts_with("index") {
                    continue;
                }
                let level = read_u64(idx.join("level")).unwrap_or(0) as u32;
                let kind = read_str(idx.join("type")).unwrap_or_default();
                let size = read_str(idx.join("size")).unwrap_or_default();
                let shared = read_str(idx.join("shared_cpu_list")).unwrap_or_default();
                cache_map.entry((level, kind, size)).or_default().insert(shared);
            }
        }
        let caches = cache_map
            .into_iter()
            .map(|((level, kind, size), inst)| CacheInfo {
                level,
                kind: match kind.as_str() {
                    "Data" => "D".into(),
                    "Instruction" => "I".into(),
                    _ => String::new(),
                },
                size: size.replace('K', " KB").replace('M', " MB"),
                count: inst.len(),
            })
            .collect();

        let f = |p: &str| read_f64(format!("/sys/devices/system/cpu/cpu0/cpufreq/{p}")).map(|k| k / 1000.0);

        let dmi = |k: &str| read_str(format!("/sys/class/dmi/id/{k}")).unwrap_or_default();
        let chipset = list_dir("/sys/bus/pci/devices")
            .into_iter()
            .find(|d| read_str(d.join("class")).is_some_and(|c| c.starts_with("0x0601")))
            .and_then(|d| pci_name(&d))
            .unwrap_or_default();

        let mem_kb = std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|m| m.lines().next().and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<f64>().ok()))
            .unwrap_or(0.0);

        let gpus = gpu::list_gpus()
            .into_iter()
            .map(|g| {
                let (card, d) = (g.card, g.dev);
                let driver = std::fs::read_link(d.join("driver")).ok().map(|p| file_name(&p)).unwrap_or_default();
                let addr = std::fs::read_link(&d).ok().map(|p| file_name(&p)).unwrap_or_default();
                let mut details = format!("PCI {addr}");
                if let Some(v) = read_f64(d.join("mem_info_vram_total")) {
                    details += &format!(" · VRAM {:.0} MB", v / 1048576.0);
                }
                if let Some(m) = read_f64(card.join("gt_RP0_freq_mhz")) {
                    details += &format!(" · Max {m:.0} MHz");
                }
                (g.name, driver, details)
            })
            .collect();

        let drives = storage::list_drives()
            .into_iter()
            .map(|d| {
                let b = std::path::Path::new("/sys/block").join(&d.dev);
                let size = read_f64(b.join("size")).map(|s| human_size(s * 512.0)).unwrap_or_default();
                let iface = if d.dev.starts_with("nvme") { "NVMe" } else if d.dev.starts_with("mmc") { "eMMC/SD" } else { "SATA/USB" };
                let fw = read_str(b.join("device/firmware_rev")).or_else(|| read_str(b.join("device/rev"))).unwrap_or_default();
                let rot = if read_u64(b.join("queue/rotational")) == Some(1) { "HDD" } else { "SSD" };
                (d.model, format!("{size} · {iface} {rot} · FW {fw} · /dev/{}", d.dev))
            })
            .collect();

        let os = std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|s| s.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string())))
            .unwrap_or_else(|| "Linux".into());
        let desktop = format!(
            "{} ({})",
            std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
            std::env::var("XDG_SESSION_TYPE").unwrap_or_default()
        );

        Self {
            cpu_name: cpu::cpu_model_name(),
            cpu_raw: cpuinfo_field(&info, "model name"),
            vendor: cpuinfo_field(&info, "vendor_id"),
            family_model: format!(
                "Family {} · Model {} · Stepping {}",
                cpuinfo_field(&info, "cpu family"),
                cpuinfo_field(&info, "model"),
                cpuinfo_field(&info, "stepping")
            ),
            microcode: cpuinfo_field(&info, "microcode"),
            cores,
            threads: online.len(),
            base_mhz: f("base_frequency"),
            max_mhz: f("cpuinfo_max_freq"),
            min_mhz: f("cpuinfo_min_freq"),
            caches,
            features,
            system: system::system_name(),
            board: format!("{} {}", dmi("board_vendor"), dmi("board_name")).trim().to_string(),
            bios: format!("{} {}", dmi("bios_vendor"), dmi("bios_version")).trim().to_string(),
            bios_date: dmi("bios_date"),
            chipset,
            mem_total_gb: mem_kb / 1048576.0,
            gpus,
            drives,
            os,
            kernel: read_str("/proc/sys/kernel/osrelease").unwrap_or_default(),
            desktop,
        }
    }
}
