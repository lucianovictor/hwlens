//! GPUs via DRM sysfs: Intel (i915/xe) and AMD (amdgpu).

use super::drm_clients::{self, DrmClients};
use super::util::*;
use crate::model::{GroupReading, Unit};
use std::path::PathBuf;
use std::time::Instant;

enum Kind {
    Intel { gt: PathBuf, rc6_prev: Option<(u64, Instant)> },
    Amd,
    Other,
}

pub struct GpuDev {
    pub index: usize,
    pub name: String,
    pub card: PathBuf,
    pub dev: PathBuf,
    /// PCI address ("0000:00:02.0"), matches `drm-pdev` in fdinfo.
    pdev: String,
    hwmon: Option<PathBuf>,
    kind: Kind,
}

pub struct Gpu {
    pub devs: Vec<GpuDev>,
    clients: DrmClients,
}

pub fn list_gpus() -> Vec<GpuDev> {
    let mut devs = Vec::new();
    for card in list_dir("/sys/class/drm") {
        let n = file_name(&card);
        if !n.starts_with("card") || n.contains('-') {
            continue;
        }
        let dev = card.join("device");
        let driver = std::fs::read_link(dev.join("driver")).ok().map(|p| file_name(&p)).unwrap_or_default();
        let name = pci_name(&dev).unwrap_or_else(|| n.clone());
        let hwmon = list_dir(dev.join("hwmon")).into_iter().next();
        let kind = match driver.as_str() {
            "i915" => Kind::Intel { gt: card.join("gt/gt0"), rc6_prev: None },
            "xe" => Kind::Intel { gt: dev.join("tile0/gt0"), rc6_prev: None },
            "amdgpu" => Kind::Amd,
            _ => Kind::Other,
        };
        let pdev = std::fs::canonicalize(&dev).map(|p| file_name(&p)).unwrap_or_default();
        devs.push(GpuDev { index: devs.len(), name, card, dev, pdev, hwmon, kind });
    }
    devs
}

impl Gpu {
    pub fn new() -> Self {
        let mut clients = DrmClients::default();
        // Take the baseline now so the first poll already has per-engine values (and the
        // engine sensors keep their place in the list).
        clients.poll();
        Self { devs: list_gpus(), clients }
    }

    pub fn poll(&mut self, out: &mut Vec<GroupReading>) {
        let mut usage = if self.devs.is_empty() { None } else { self.clients.poll() };
        for d in &mut self.devs {
            // Per-engine busy % of this GPU, in a stable order.
            let mut engines = usage.as_mut().and_then(|u| u.remove(&d.pdev)).unwrap_or_default();
            engines.sort_by_key(|(e, _)| engine_order(e));
            let mut g = GroupReading::new(format!("gpu{}", d.index), format!("GPU [#{}]: {}", d.index, d.name));
            match &mut d.kind {
                Kind::Intel { gt, rc6_prev } => {
                    // i915 exposes gt_* at card level; xe exposes freq0/ under the GT.
                    let clk = read_f64(d.card.join("gt_act_freq_mhz")).or_else(|| read_f64(gt.join("freq0/act_freq")));
                    let req = read_f64(d.card.join("gt_cur_freq_mhz")).or_else(|| read_f64(gt.join("freq0/cur_freq")));
                    g.push("clk", "GPU Clock", Unit::MHz, clk);
                    g.push("reqclk", "GPU Requested Clock", Unit::MHz, req);
                    // RC6 = GPU power-gated (idle). Time outside RC6 is not the same as engine
                    // load (the GPU stays awake while scanning out, waiting on memory…).
                    let rc6 = read_u64(gt.join("rc6_residency_ms")).or_else(|| read_u64(gt.join("gtidle/idle_residency_ms")));
                    let now = Instant::now();
                    let rc6_pct = match (rc6, *rc6_prev) {
                        (Some(r), Some((pr, pt))) => {
                            let wall = now.duration_since(pt).as_secs_f64() * 1000.0;
                            (wall > 0.0).then(|| (r.saturating_sub(pr) as f64 / wall * 100.0).clamp(0.0, 100.0))
                        }
                        _ => None,
                    };
                    *rc6_prev = rc6.map(|r| (r, now));
                    // Usage = busiest engine (as Windows Task Manager does). Without visible DRM
                    // clients (e.g. an X server running as root), fall back to non-RC6 time.
                    let busy = if engines.is_empty() { rc6_pct.map(|r| 100.0 - r) } else { engines.iter().map(|e| e.1).reduce(f64::max) };
                    g.push("busy", "GPU Usage", Unit::Percent, busy);
                    for (e, v) in &engines {
                        g.push(format!("eng-{e}"), format!("GPU {} Usage", drm_clients::engine_label(e)), Unit::Percent, Some(*v));
                    }
                    g.push("rc6", "GPU RC6 Residency", Unit::Percent, rc6_pct);
                }
                Kind::Amd => {
                    g.push("busy", "GPU Core Load", Unit::Percent, read_f64(d.dev.join("gpu_busy_percent")));
                    g.push("membusy", "GPU Memory Controller Load", Unit::Percent, read_f64(d.dev.join("mem_busy_percent")));
                    for (e, v) in &engines {
                        g.push(format!("eng-{e}"), format!("GPU {} Usage", drm_clients::engine_label(e)), Unit::Percent, Some(*v));
                    }
                    let mb = |f: &str| read_f64(d.dev.join(f)).map(|b| b / 1048576.0);
                    g.push("vram", "GPU Memory Allocated", Unit::MB, mb("mem_info_vram_used"));
                    g.push("gtt", "GPU D3D Memory Dynamic", Unit::MB, mb("mem_info_gtt_used"));
                }
                Kind::Other => {}
            }
            if let Some(hw) = &d.hwmon {
                for f in list_dir(hw) {
                    let fname = file_name(&f);
                    let Some(base) = fname.strip_suffix("_input").or_else(|| fname.strip_suffix("_average")) else { continue };
                    let label = read_str(hw.join(format!("{base}_label")));
                    let pretty = |default: &str| label.clone().map(|l| format!("GPU {}", pretty_label(&l))).unwrap_or(default.into());
                    let (unit, scale, l) = match base.chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().as_str() {
                        "temp" => (Unit::Celsius, 1000.0, pretty("GPU Temperature")),
                        "fan" => (Unit::Rpm, 1.0, "GPU Fan".into()),
                        "in" => (Unit::Volt, 1000.0, pretty("GPU Core Voltage")),
                        "power" => (Unit::Watt, 1e6, pretty("GPU Power")),
                        "freq" => (Unit::MHz, 1e6, pretty("GPU Clock")),
                        "energy" => continue,
                        _ => continue,
                    };
                    g.push(format!("hw-{fname}"), l, unit, read_f64(&f).map(|v| v / scale));
                }
            }
            if !g.readings.is_empty() {
                out.push(g);
            }
        }
    }
}

/// Render first, then video, copy and the rest (alphabetically).
fn engine_order(e: &str) -> (u8, String) {
    let rank = match e {
        "render" | "rcs" | "gfx" => 0,
        "compute" | "ccs" | "comp" => 1,
        "video" | "vcs" | "dec" => 2,
        "enc" => 3,
        "video-enhance" | "vecs" => 4,
        "copy" | "bcs" => 5,
        _ => 6,
    };
    (rank, e.to_string())
}
