//! Drives: temperatures (S.M.A.R.T. group) and I/O activity (Drive group).

use super::util::*;
use crate::helper::HelperData;
use crate::model::{GroupReading, Unit};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Stats {
    rd_sectors: u64,
    rd_ms: u64,
    wr_sectors: u64,
    wr_ms: u64,
    io_ms: u64,
}

pub struct Drive {
    pub dev: String,
    /// NVMe controller name ("nvme0") for SMART via the root helper.
    pub ctrl: Option<String>,
    pub model: String,
    temps: Vec<(String, PathBuf)>,
    /// Last temperature readings and when they were taken (see `TEMP_REFRESH`).
    temp_cache: Option<(Vec<Option<f64>>, Instant)>,
    first: Option<Stats>,
    prev: Option<(Stats, Instant)>,
}

/// Drive temperatures are re-read at most this often. On NVMe every read is an admin
/// command (~5 ms each, and it wakes the SSD from its low-power state), while the
/// temperature itself changes slowly.
const TEMP_REFRESH: Duration = Duration::from_secs(5);

pub struct Storage {
    drives: Vec<Drive>,
}

pub fn list_drives() -> Vec<Drive> {
    let mut drives = Vec::new();
    for b in list_dir("/sys/block") {
        let dev = file_name(&b);
        if ["loop", "ram", "zram", "dm-", "md", "sr", "fd"].iter().any(|p| dev.starts_with(p)) {
            continue;
        }
        if !b.join("device").exists() {
            continue;
        }
        let model = read_str(b.join("device/model")).unwrap_or_else(|| dev.clone());
        // nvme: hwmon lives on the controller (device/); SATA: device/hwmon via drivetemp.
        let mut temps = Vec::new();
        for hw in list_dir(b.join("device")).into_iter().filter(|p| file_name(p).starts_with("hwmon")) {
            let hw = if hw.join("name").exists() { hw } else { list_dir(&hw).into_iter().next().unwrap_or(hw) };
            let mut n = 0;
            for f in list_dir(&hw) {
                let fname = file_name(&f);
                if !(fname.starts_with("temp") && fname.ends_with("_input")) {
                    continue;
                }
                n += 1;
                let label = if n == 1 { "Drive Temperature".to_string() } else { format!("Drive Temperature {n}") };
                temps.push((label, f));
            }
        }
        let ctrl = dev
            .starts_with("nvme")
            .then(|| std::fs::canonicalize(b.join("device")).ok().map(|p| file_name(&p)))
            .flatten();
        drives.push(Drive { dev, ctrl, model, temps, temp_cache: None, first: None, prev: None });
    }
    drives
}

fn read_diskstats() -> Vec<(String, Stats)> {
    parse_diskstats(&std::fs::read_to_string("/proc/diskstats").unwrap_or_default())
}

fn parse_diskstats(text: &str) -> Vec<(String, Stats)> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let n = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
            (f.len() >= 14).then(|| {
                (f[2].to_string(), Stats { rd_sectors: n(5), rd_ms: n(6), wr_sectors: n(9), wr_ms: n(10), io_ms: n(12) })
            })
        })
        .collect()
}

impl Storage {
    pub fn new() -> Self {
        Self { drives: list_drives() }
    }

    pub fn poll(&mut self, out: &mut Vec<GroupReading>, helper: Option<&HelperData>) {
        let stats = read_diskstats();
        let now = Instant::now();
        for d in &mut self.drives {
            let smart = helper.and_then(|h| h.nvme.iter().find(|n| Some(&n.ctrl) == d.ctrl.as_ref()));
            if !d.temps.is_empty() || smart.is_some() {
                let mut g = GroupReading::new(format!("smart-{}", d.dev), format!("S.M.A.R.T.: {} ({})", d.model, d.dev));
                if d.temp_cache.as_ref().is_none_or(|(_, t)| now.duration_since(*t) >= TEMP_REFRESH) {
                    let vals = d.temps.iter().map(|(_, p)| read_f64(p).map(|v| v / 1000.0)).collect();
                    d.temp_cache = Some((vals, now));
                }
                let vals = d.temp_cache.as_ref().map(|(v, _)| v.as_slice()).unwrap_or_default();
                for ((label, _), v) in d.temps.iter().zip(vals) {
                    g.push(label.replace(' ', ""), label.clone(), Unit::Celsius, *v);
                }
                if let Some(sm) = smart {
                    let yes = |b: bool| Some(if b { 1.0 } else { 0.0 });
                    // NVMe data units are 1000 × 512 bytes.
                    let gb = |u: u64| Some(u as f64 * 512_000.0 / 1e9);
                    g.push("life", "Drive Remaining Life", Unit::Percent, Some(100.0 - f64::from(sm.percentage_used.min(100))));
                    g.push("spare", "Available Spare", Unit::Percent, Some(f64::from(sm.available_spare)));
                    // Bits 2 (reliability degraded) and 3 (read-only) mean the drive is failing.
                    g.push("failure", "Drive Failure", Unit::YesNo, yes(sm.critical_warning & 0b1100 != 0));
                    g.push("warning", "Drive Warning", Unit::YesNo, yes(sm.critical_warning != 0));
                    g.push("hostreads", "Total Host Reads", Unit::GB, gb(sm.data_units_read));
                    g.push("hostwrites", "Total Host Writes", Unit::GB, gb(sm.data_units_written));
                    g.push("poh", "Power-On Hours", Unit::Hours, Some(sm.power_on_hours as f64));
                    g.push("cycles", "Power Cycles", Unit::Count, Some(sm.power_cycles as f64));
                    g.push("unsafe", "Unsafe Shutdowns", Unit::Count, Some(sm.unsafe_shutdowns as f64));
                    g.push("mediaerr", "Media Errors", Unit::Count, Some(sm.media_errors as f64));
                }
                out.push(g);
            }

            let Some(s) = stats.iter().find(|(n, _)| *n == d.dev).map(|(_, s)| *s) else { continue };
            let first = *d.first.get_or_insert(s);
            let mut g = GroupReading::new(format!("drive-{}", d.dev), format!("Drive: {} ({})", d.model, d.dev));
            let (ra, wa, ta, rr, wr) = match d.prev {
                Some((p, pt)) if now > pt => {
                    let dt = now.duration_since(pt).as_secs_f64();
                    let pct = |a: u64, b: u64| Some(((a.saturating_sub(b)) as f64 / (dt * 1000.0) * 100.0).min(100.0));
                    let rate = |a: u64, b: u64| Some(a.saturating_sub(b) as f64 * 512.0 / 1048576.0 / dt);
                    (pct(s.rd_ms, p.rd_ms), pct(s.wr_ms, p.wr_ms), pct(s.io_ms, p.io_ms), rate(s.rd_sectors, p.rd_sectors), rate(s.wr_sectors, p.wr_sectors))
                }
                _ => (None, None, None, None, None),
            };
            d.prev = Some((s, now));
            g.push("readact", "Read Activity", Unit::Percent, ra);
            g.push("writeact", "Write Activity", Unit::Percent, wa);
            g.push("totalact", "Total Activity", Unit::Percent, ta);
            g.push("readrate", "Read Rate", Unit::MBps, rr);
            g.push("writerate", "Write Rate", Unit::MBps, wr);
            let mb = |a: u64, b: u64| Some(a.saturating_sub(b) as f64 * 512.0 / 1048576.0);
            g.push("readtotal", "Read Total", Unit::MB, mb(s.rd_sectors, first.rd_sectors));
            g.push("writetotal", "Write Total", Unit::MB, mb(s.wr_sectors, first.wr_sectors));
            out.push(g);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diskstats() {
        let text = " 259       0 nvme0n1 1000 20 80000 500 2000 30 160000 900 0 1200 1400 0 0 0 0 0 0\n\
                      7       0 loop0 5 0 10\n";
        let s = parse_diskstats(text);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].0, "nvme0n1");
        assert_eq!(s[0].1, Stats { rd_sectors: 80000, rd_ms: 500, wr_sectors: 160000, wr_ms: 900, io_ms: 1200 });
    }
}
