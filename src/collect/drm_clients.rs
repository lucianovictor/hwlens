//! Per-engine GPU utilization from DRM client stats in `/proc/<pid>/fdinfo/<fd>`
//! (the same source `nvtop`/`gputop` use). Works for i915 and amdgpu (`drm-engine-<name>: <ns> ns`)
//! and xe (`drm-cycles-<class>` / `drm-total-cycles-<class>`).
//!
//! Only processes of the current user are visible, which covers the desktop session
//! (compositor, browser, games). The list of DRM file descriptors is rescanned every few
//! seconds; in between only the known fdinfo files are read.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const RESCAN: Duration = Duration::from_secs(5);

/// Counters of one DRM client (one open device file, shared by dup'ed fds).
#[derive(Default, Clone)]
struct Client {
    /// engine → busy nanoseconds (i915/amdgpu)
    ns: HashMap<String, u64>,
    /// engine → (busy cycles, total cycles) (xe)
    cycles: HashMap<String, (u64, u64)>,
}

#[derive(Default)]
pub struct DrmClients {
    fdinfos: Vec<PathBuf>,
    scanned: Option<Instant>,
    /// (pci device, client id) → counters at `prev_t`
    prev: HashMap<(String, u64), Client>,
    prev_t: Option<Instant>,
}

/// Utilization per engine (0–100 %) for each PCI device ("0000:00:02.0").
pub type Usage = HashMap<String, Vec<(String, f64)>>;

impl DrmClients {
    /// Finds the fdinfo of every DRM client, one file per client (dup'ed or inherited
    /// fds share a client id; reading fdinfo walks the client's buffers, so skip copies).
    fn rescan(&mut self) {
        self.fdinfos.clear();
        self.scanned = Some(Instant::now());
        let mut seen = std::collections::HashSet::new();
        let Ok(procs) = std::fs::read_dir("/proc") else { return };
        for p in procs.flatten() {
            let name = p.file_name();
            if !name.as_encoded_bytes().iter().all(u8::is_ascii_digit) {
                continue;
            }
            let Ok(fds) = std::fs::read_dir(p.path().join("fd")) else { continue };
            for fd in fds.flatten() {
                if !std::fs::read_link(fd.path()).is_ok_and(|t| t.starts_with("/dev/dri/")) {
                    continue;
                }
                let info = p.path().join("fdinfo").join(fd.file_name());
                let key = std::fs::read_to_string(&info).ok().and_then(|t| parse(&t)).map(|(k, _)| k);
                if key.is_some_and(|k| seen.insert(k)) {
                    self.fdinfos.push(info);
                }
            }
        }
    }

    /// Reads every known client and returns utilization since the previous call
    /// (`None` on the first call or when no DRM client is visible).
    pub fn poll(&mut self) -> Option<Usage> {
        if self.scanned.is_none_or(|t| t.elapsed() >= RESCAN) {
            self.rescan();
        }
        let now = Instant::now();
        let mut cur: HashMap<(String, u64), Client> = HashMap::new();
        for f in &self.fdinfos {
            let Ok(text) = std::fs::read_to_string(f) else { continue };
            if let Some((key, c)) = parse(&text) {
                cur.insert(key, c);
            }
        }
        let wall_ns = self.prev_t.map(|t| now.duration_since(t).as_nanos() as f64);
        let mut busy_ns: HashMap<&str, HashMap<&str, u64>> = HashMap::new();
        let mut busy_cycles: HashMap<&str, HashMap<&str, (u64, u64)>> = HashMap::new();
        for (key, c) in &cur {
            // Clients that appeared since the last poll have no baseline yet.
            let Some(p) = self.prev.get(key) else { continue };
            for (e, v) in &c.ns {
                let d = v.saturating_sub(p.ns.get(e).copied().unwrap_or(*v));
                *busy_ns.entry(&key.0).or_default().entry(e).or_default() += d;
            }
            for (e, (b, t)) in &c.cycles {
                let (pb, pt) = p.cycles.get(e).copied().unwrap_or((*b, *t));
                let acc = busy_cycles.entry(&key.0).or_default().entry(e).or_default();
                acc.0 += b.saturating_sub(pb);
                // Total cycles are a GPU-wide clock: take it once, not summed over clients.
                acc.1 = acc.1.max(t.saturating_sub(pt));
            }
        }
        let mut usage: Usage = HashMap::new();
        if let Some(wall) = wall_ns.filter(|w| *w > 0.0) {
            for (dev, engines) in &busy_ns {
                let v = usage.entry(dev.to_string()).or_default();
                v.extend(engines.iter().map(|(e, ns)| (e.to_string(), (*ns as f64 / wall * 100.0).min(100.0))));
            }
        }
        for (dev, engines) in &busy_cycles {
            let v = usage.entry(dev.to_string()).or_default();
            v.extend(engines.iter().filter(|(_, (_, t))| *t > 0).map(|(e, (b, t))| (e.to_string(), (*b as f64 / *t as f64 * 100.0).min(100.0))));
        }
        let first = self.prev_t.is_none();
        self.prev = cur;
        self.prev_t = Some(now);
        (!first && !self.prev.is_empty()).then_some(usage)
    }
}

fn parse(text: &str) -> Option<((String, u64), Client)> {
    let mut pdev = None;
    let mut id = None;
    let mut c = Client::default();
    let mut totals: HashMap<&str, u64> = HashMap::new();
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.trim();
        let num = || v.split_whitespace().next().and_then(|n| n.parse::<u64>().ok());
        if k == "drm-pdev" {
            pdev = Some(v.to_string());
        } else if k == "drm-client-id" {
            id = num();
        } else if let Some(e) = k.strip_prefix("drm-engine-") {
            // "drm-engine-capacity-<e>" is a count, not a time.
            if !e.starts_with("capacity-") && v.ends_with("ns") {
                c.ns.insert(e.to_string(), num()?);
            }
        } else if let Some(e) = k.strip_prefix("drm-total-cycles-") {
            totals.insert(e, num()?);
        } else if let Some(e) = k.strip_prefix("drm-cycles-") {
            c.cycles.insert(e.to_string(), (num()?, 0));
        }
    }
    for (e, (_, t)) in c.cycles.iter_mut() {
        *t = totals.get(e.as_str()).copied().unwrap_or(0);
    }
    Some(((pdev?, id?), c))
}

/// Human name for an engine as reported by i915/xe/amdgpu.
pub fn engine_label(e: &str) -> String {
    match e {
        "render" | "rcs" | "gfx" => "Render/3D".into(),
        "copy" | "bcs" => "Copy".into(),
        "video" | "vcs" | "dec" => "Video Decode".into(),
        "video-enhance" | "vecs" => "Video Enhance".into(),
        "compute" | "ccs" | "comp" => "Compute".into(),
        "enc" => "Video Encode".into(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_i915_fdinfo() {
        let t = "pos:\t0\ndrm-driver:\ti915\ndrm-client-id:\t34\ndrm-pdev:\t0000:00:02.0\n\
                 drm-total-system0:\t156584 KiB\ndrm-engine-render:\t492531312 ns\ndrm-engine-copy:\t0 ns\n\
                 drm-engine-capacity-video:\t2\n";
        let ((dev, id), c) = parse(t).unwrap();
        assert_eq!((dev.as_str(), id), ("0000:00:02.0", 34));
        assert_eq!(c.ns.get("render"), Some(&492531312));
        assert_eq!(c.ns.len(), 2);
    }

    #[test]
    fn parses_xe_cycles() {
        let t = "drm-client-id:\t7\ndrm-pdev:\t0000:00:02.0\ndrm-cycles-rcs:\t100\ndrm-total-cycles-rcs:\t400\n";
        let (_, c) = parse(t).unwrap();
        assert_eq!(c.cycles.get("rcs"), Some(&(100, 400)));
    }

    #[test]
    fn ignores_non_drm_fds() {
        assert!(parse("pos:\t0\nflags:\t02\n").is_none());
    }
}
