//! CPU: per-core clocks/ratios, per-thread usage, DTS temperatures,
//! thermal throttling and RAPL power.

use super::util::*;
use crate::helper::HelperData;
use crate::model::{GroupReading, Unit};
use std::path::{Path, PathBuf};
use std::time::Instant;

const SYS_CPU: &str = "/sys/devices/system/cpu";

struct Thread {
    cpu: usize,
    prev: Option<(u64, u64)>, // (busy, total) jiffies
    aperf_prev: Option<(u64, f64)>, // (APERF, helper time) for effective clock
}

struct Core {
    name: String, // "P-core 0"
    core_id: u64,
    package: u64,
    threads: Vec<Thread>,
    temp_path: Option<PathBuf>,
    throttle_prev: Option<u64>,
    /// cpuidle states of the core's first thread: (name, time file, previous µs)
    cstates: Vec<(String, PathBuf, Option<u64>)>,
    cstate_prev_t: Option<Instant>,
}

struct Rapl {
    label: &'static str,
    zone: String, // e.g. "intel-rapl:0"
    energy: PathBuf,
    readable: bool,
    max_range: Option<u64>,
    prev: Option<(u64, Instant)>,
}

pub struct Cpu {
    name: String,
    cores: Vec<Core>,
    total_prev: Option<(u64, u64)>,
    package_temp: Option<PathBuf>,
    tjmax: Option<f64>,
    pkg_throttle_prev: Option<u64>,
    rapl: Vec<Rapl>,
    pub rapl_denied: bool,
    power_limits: Vec<(&'static str, PathBuf)>,
}

pub fn cpu_model_name() -> String {
    let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let raw = info
        .lines()
        .find_map(|l| l.strip_prefix("model name").and_then(|r| r.split_once(':')).map(|(_, v)| v.trim().to_string()))
        .unwrap_or_else(|| "Unknown CPU".into());
    clean_cpu_name(&raw)
}

fn clean_cpu_name(raw: &str) -> String {
    let mut s = raw.replace("(R)", "").replace("(TM)", "").replace("(tm)", "");
    // "12th Gen Intel Core i5" -> "Intel Core i5"
    if let Some(pos) = s.find(" Gen ")
        && s[..pos].chars().next().is_some_and(|c| c.is_ascii_digit())
    {
        s = s[pos + 5..].to_string();
    }
    for suffix in [" CPU", " Processor"] {
        if let Some(p) = s.find(suffix) {
            s.truncate(p);
        }
    }
    let s = s.split(" @ ").next().unwrap_or(&s).to_string();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// (cpu index, busy jiffies, total jiffies)
type CpuTimes = (usize, u64, u64);

/// Reads /proc/stat: returns per-cpu (index, busy, total), plus the aggregate (busy, total).
fn read_proc_stat() -> (Vec<CpuTimes>, Option<(u64, u64)>) {
    parse_proc_stat(&std::fs::read_to_string("/proc/stat").unwrap_or_default())
}

fn parse_proc_stat(text: &str) -> (Vec<CpuTimes>, Option<(u64, u64)>) {
    let mut per = Vec::new();
    let mut total = None;
    for line in text.lines().filter(|l| l.starts_with("cpu")) {
        let mut it = line.split_whitespace();
        let name = it.next().unwrap_or("");
        let vals: Vec<u64> = it.filter_map(|v| v.parse().ok()).collect();
        if vals.len() < 4 {
            continue;
        }
        // user nice system idle iowait irq softirq steal (guest is already in user)
        let sum: u64 = vals.iter().take(8).sum();
        let idle = vals[3] + vals.get(4).copied().unwrap_or(0);
        let busy = sum - idle;
        match name.strip_prefix("cpu").and_then(|n| n.parse::<usize>().ok()) {
            Some(i) => per.push((i, busy, sum)),
            None => total = Some((busy, sum)),
        }
    }
    (per, total)
}

/// Energy consumed between two RAPL readings; the counter wraps back to 0 after
/// `max_range`. `None` when it went backwards and the range is unknown.
fn energy_delta(prev: u64, now: u64, max_range: Option<u64>) -> Option<u64> {
    if now >= prev { Some(now - prev) } else { max_range?.checked_sub(prev)?.checked_add(now) }
}

fn usage(prev: Option<(u64, u64)>, now: (u64, u64)) -> Option<f64> {
    let (pb, pt) = prev?;
    let dt = now.1.saturating_sub(pt);
    (dt > 0).then(|| (now.0.saturating_sub(pb) as f64 / dt as f64 * 100.0).clamp(0.0, 100.0))
}

fn find_coretemp() -> Option<PathBuf> {
    list_dir("/sys/class/hwmon")
        .into_iter()
        .find(|h| matches!(read_str(h.join("name")).as_deref(), Some("coretemp") | Some("k10temp") | Some("zenpower")))
}

impl Cpu {
    pub fn new() -> Self {
        let name = cpu_model_name();
        let p_cpus = read_str("/sys/devices/cpu_core/cpus").map(|s| parse_cpu_list(&s)).unwrap_or_default();
        let e_cpus = read_str("/sys/devices/cpu_atom/cpus").map(|s| parse_cpu_list(&s)).unwrap_or_default();
        let hybrid = !e_cpus.is_empty();

        let online = read_str(format!("{SYS_CPU}/online")).map(|s| parse_cpu_list(&s)).unwrap_or_default();

        // Group logical CPUs into physical cores.
        let mut cores: Vec<Core> = Vec::new();
        let mut kinds: Vec<bool> = Vec::new(); // is_ecore per core
        for cpu in online {
            let topo = Path::new(SYS_CPU).join(format!("cpu{cpu}/topology"));
            let core_id = read_u64(topo.join("core_id")).unwrap_or(cpu as u64);
            let package = read_u64(topo.join("physical_package_id")).unwrap_or(0);
            match cores.iter_mut().find(|c| c.core_id == core_id && c.package == package) {
                Some(c) => c.threads.push(Thread { cpu, prev: None, aperf_prev: None }),
                None => {
                    cores.push(Core {
                        name: String::new(),
                        core_id,
                        package,
                        threads: vec![Thread { cpu, prev: None, aperf_prev: None }],
                        temp_path: None,
                        throttle_prev: None,
                        cstates: list_dir(format!("{SYS_CPU}/cpu{cpu}/cpuidle"))
                            .into_iter()
                            .filter(|p| file_name(p).starts_with("state"))
                            .filter_map(|p| Some((read_str(p.join("name"))?, p.join("time"), None)))
                            .collect(),
                        cstate_prev_t: None,
                    });
                    kinds.push(hybrid && e_cpus.contains(&cpu) && !p_cpus.contains(&cpu));
                }
            }
        }
        for (i, (c, e)) in cores.iter_mut().zip(&kinds).enumerate() {
            c.name = if hybrid {
                format!("{}-core {i}", if *e { 'E' } else { 'P' })
            } else {
                format!("Core {i}")
            };
        }

        // Map DTS temperatures (coretemp "Core N" labels use core_id).
        let mut package_temp = None;
        let mut tjmax = None;
        if let Some(hw) = find_coretemp() {
            for f in list_dir(&hw) {
                let fname = file_name(&f);
                let Some(base) = fname.strip_suffix("_label") else { continue };
                let label = read_str(&f).unwrap_or_default();
                let input = hw.join(format!("{base}_input"));
                if tjmax.is_none() {
                    tjmax = read_f64(hw.join(format!("{base}_crit"))).map(|v| v / 1000.0);
                }
                if label.starts_with("Package id") || label == "Tctl" || label == "Tdie" {
                    package_temp.get_or_insert(input);
                } else if let Some(id) = label.strip_prefix("Core ").and_then(|n| n.parse::<u64>().ok())
                    && let Some(c) = cores.iter_mut().find(|c| c.core_id == id)
                {
                    c.temp_path = Some(input);
                }
            }
        }

        let mut rapl = Vec::new();
        let mut rapl_denied = false;
        for zone in list_dir("/sys/class/powercap").into_iter().filter(|p| file_name(p).starts_with("intel-rapl:")) {
            let label = match read_str(zone.join("name")).as_deref() {
                Some(n) if n.starts_with("package") => "CPU Package Power",
                Some("core") => "IA Cores Power",
                Some("uncore") => "GT Cores Power",
                Some("dram") => "DRAM Power",
                Some("psys") => "Total System Power",
                _ => continue,
            };
            let energy = zone.join("energy_uj");
            let readable = std::fs::read_to_string(&energy).is_ok();
            rapl_denied |= !readable;
            let max_range = read_u64(zone.join("max_energy_range_uj"));
            rapl.push(Rapl { label, zone: file_name(&zone), energy, readable, max_range, prev: None });
        }

        // Power limits: constraint_N_name is long_term (PL1), short_term (PL2) or peak_power (PL4).
        let pkg_zone = Path::new("/sys/class/powercap/intel-rapl:0");
        let power_limits = (0..4)
            .filter_map(|i| {
                let label = match read_str(pkg_zone.join(format!("constraint_{i}_name")))?.as_str() {
                    "long_term" => "PL1 Power Limit",
                    "short_term" => "PL2 Power Limit",
                    "peak_power" => "PL4 Power Limit",
                    _ => return None,
                };
                Some((label, pkg_zone.join(format!("constraint_{i}_power_limit_uw"))))
            })
            .collect();

        Self { name, cores, total_prev: None, package_temp, tjmax, pkg_throttle_prev: None, rapl, rapl_denied, power_limits }
    }

    pub fn poll(&mut self, out: &mut Vec<GroupReading>, helper: Option<&HelperData>) {
        // --- Main CPU group: clocks, ratios, usage ---
        let mut g = GroupReading::new("cpu0", format!("CPU [#0]: {}", self.name));
        let (per, total) = read_proc_stat();
        let freq = |cpu: usize| read_f64(format!("{SYS_CPU}/cpu{cpu}/cpufreq/scaling_cur_freq")).map(|k| k / 1000.0);

        let clocks: Vec<Option<f64>> = self
            .cores
            .iter()
            .map(|c| c.threads.iter().filter_map(|t| freq(t.cpu)).reduce(f64::max))
            .collect();
        for (c, mhz) in self.cores.iter().zip(&clocks) {
            g.push(format!("clk{}", c.core_id), format!("{} Clock", c.name), Unit::MHz, *mhz);
        }
        for (c, mhz) in self.cores.iter().zip(&clocks) {
            g.push(format!("ratio{}", c.core_id), format!("{} Ratio", c.name), Unit::Ratio, mhz.map(|m| m / 100.0));
        }

        // Effective clocks (APERF delta / time) and VID, from the root helper.
        if let Some(h) = helper {
            let mut sum = 0.0;
            let mut n = 0;
            let mut eff_rows = Vec::new();
            for c in &mut self.cores {
                for (ti, t) in c.threads.iter_mut().enumerate() {
                    let Some(m) = h.msr.iter().find(|m| m.cpu == t.cpu) else { continue };
                    let eff = t.aperf_prev.and_then(|(pa, pt)| {
                        let dt = h.t - pt;
                        (dt > 0.0).then(|| m.aperf.wrapping_sub(pa) as f64 / dt / 1e6)
                    });
                    t.aperf_prev = Some((m.aperf, h.t));
                    if let Some(e) = eff {
                        sum += e;
                        n += 1;
                    }
                    eff_rows.push((format!("eff{}", t.cpu), format!("{} T{ti} Effective Clock", c.name), eff));
                }
            }
            for (id, label, v) in eff_rows {
                g.push(id, label, Unit::MHz, v);
            }
            g.push("effavg", "Average Effective Clock", Unit::MHz, (n > 0).then(|| sum / n as f64));
            for c in &self.cores {
                let vid = h
                    .msr
                    .iter()
                    .find(|m| m.cpu == c.threads[0].cpu)
                    .and_then(|m| m.perf_status)
                    .map(|ps| ((ps >> 32) & 0xFFFF) as f64 / 8192.0)
                    .filter(|v| *v > 0.0);
                if vid.is_some() {
                    g.push(format!("vid{}", c.core_id), format!("{} VID", c.name), Unit::Volt, vid);
                }
            }
        }

        let mut max_thread: Option<f64> = None;
        for c in &mut self.cores {
            for (ti, t) in c.threads.iter_mut().enumerate() {
                let now = per.iter().find(|p| p.0 == t.cpu).map(|p| (p.1, p.2));
                let u = now.and_then(|n| usage(t.prev, n));
                t.prev = now;
                max_thread = match (max_thread, u) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
                g.push(format!("use{}", t.cpu), format!("{} T{ti} Usage", c.name), Unit::Percent, u);
            }
        }
        g.push("maxuse", "Max CPU/Thread Usage", Unit::Percent, max_thread);
        let tu = total.and_then(|n| usage(self.total_prev, n));
        self.total_prev = total;
        g.push("totaluse", "Total CPU Usage", Unit::Percent, tu);
        out.push(g);

        // --- DTS group: temperatures, distance to TjMAX, throttling ---
        let mut d = GroupReading::new("cpu0dts", format!("CPU [#0]: {}: DTS", self.name));
        let mut core_max: Option<f64> = None;
        let temps: Vec<Option<f64>> = self
            .cores
            .iter()
            .map(|c| c.temp_path.as_ref().and_then(read_f64).map(|v| v / 1000.0))
            .collect();
        for (c, t) in self.cores.iter().zip(&temps) {
            if c.temp_path.is_some() {
                d.push(format!("t{}", c.core_id), c.name.clone(), Unit::Celsius, *t);
                if let Some(t) = t {
                    core_max = Some(core_max.map_or(*t, |m| m.max(*t)));
                }
            }
        }
        if let Some(tj) = self.tjmax {
            for (c, t) in self.cores.iter().zip(&temps) {
                if c.temp_path.is_some() {
                    d.push(format!("dist{}", c.core_id), format!("{} Distance to TjMAX", c.name), Unit::Celsius, t.map(|t| tj - t));
                }
            }
        }
        let pkg = self.package_temp.as_ref().and_then(read_f64).map(|v| v / 1000.0);
        if self.package_temp.is_some() {
            d.push("pkg", "CPU Package", Unit::Celsius, pkg);
        }
        if core_max.is_some() {
            d.push("coremax", "Core Max", Unit::Celsius, core_max);
        }
        for c in &mut self.cores {
            let cpu = c.threads[0].cpu;
            let cnt = read_u64(format!("{SYS_CPU}/cpu{cpu}/thermal_throttle/core_throttle_count"));
            if let Some(cnt) = cnt {
                let th = c.throttle_prev.map(|p| if cnt > p { 1.0 } else { 0.0 }).or(Some(0.0));
                c.throttle_prev = Some(cnt);
                d.push(format!("thr{}", c.core_id), format!("{} Thermal Throttling", c.name), Unit::YesNo, th);
            }
        }
        if let Some(cnt) = read_u64(format!("{SYS_CPU}/cpu0/thermal_throttle/package_throttle_count")) {
            let th = self.pkg_throttle_prev.map(|p| if cnt > p { 1.0 } else { 0.0 }).or(Some(0.0));
            self.pkg_throttle_prev = Some(cnt);
            d.push("pkgthr", "Package/Ring Thermal Throttling", Unit::YesNo, th);
        }
        if !d.readings.is_empty() {
            out.push(d);
        }

        // --- C-state residency (cpuidle time per state, first thread of each core) ---
        let mut cs = GroupReading::new("cpu0cstate", format!("CPU [#0]: {}: C-State Residency", self.name));
        let now = Instant::now();
        for c in &mut self.cores {
            let dt_us = c.cstate_prev_t.map(|t| now.duration_since(t).as_secs_f64() * 1e6);
            c.cstate_prev_t = Some(now);
            let mut idle_total = 0.0;
            let mut rows = Vec::new();
            for (name, path, prev) in &mut c.cstates {
                let t = read_u64(&*path);
                let pct = match (t, *prev, dt_us) {
                    (Some(t), Some(p), Some(dt)) if dt > 0.0 => Some((t.saturating_sub(p) as f64 / dt * 100.0).clamp(0.0, 100.0)),
                    _ => None,
                };
                *prev = t;
                idle_total += pct.unwrap_or(0.0);
                if name != "POLL" {
                    rows.push((format!("{}{}", c.core_id, name), format!("{} {name} Residency", c.name), pct));
                }
            }
            if !c.cstates.is_empty() {
                let c0 = dt_us.map(|_| (100.0 - idle_total).clamp(0.0, 100.0));
                cs.push(format!("{}C0", c.core_id), format!("{} C0 Residency", c.name), Unit::Percent, c0);
                for (id, label, pct) in rows {
                    cs.push(id, label, Unit::Percent, pct);
                }
            }
        }
        if !cs.readings.is_empty() {
            out.push(cs);
        }

        // --- Enhanced group: RAPL power and power limits ---
        let have_rapl = self.rapl.iter().any(|r| r.readable) || helper.is_some_and(|h| !h.rapl.is_empty());
        if have_rapl || !self.power_limits.is_empty() {
            let mut e = GroupReading::new("cpu0enh", format!("CPU [#0]: {}: Enhanced", self.name));
            for r in self.rapl.iter_mut().filter(|_| have_rapl) {
                let energy = if r.readable {
                    read_u64(&r.energy)
                } else {
                    helper.and_then(|h| h.rapl.iter().find(|(z, _)| *z == r.zone).map(|(_, e)| *e))
                };
                let now = (energy, Instant::now());
                let w = match (r.prev, now.0) {
                    (Some((pe, pt)), Some(e)) => {
                        let dt = now.1.duration_since(pt).as_secs_f64();
                        energy_delta(pe, e, r.max_range).filter(|_| dt > 0.0).map(|de| de as f64 / 1e6 / dt)
                    }
                    _ => None,
                };
                if let Some(e) = now.0 {
                    r.prev = Some((e, now.1));
                }
                e.push(r.label.replace(' ', ""), r.label, Unit::Watt, w);
            }
            for (label, path) in &self.power_limits {
                e.push(label.replace(' ', ""), *label, Unit::Watt, read_f64(path).map(|uw| uw / 1e6));
            }
            out.push(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_stat() {
        let text = "cpu  100 0 50 800 50 0 0 0 0 0\n\
                    cpu0 60 0 30 400 10 0 0 0 0 0\n\
                    cpu1 40 0 20 400 40 0 0 0 0 0\n\
                    intr 12345\nctxt 999\n";
        let (per, total) = parse_proc_stat(text);
        assert_eq!(per, vec![(0, 90, 500), (1, 60, 500)]);
        assert_eq!(total, Some((150, 1000)));
    }

    #[test]
    fn usage_percent() {
        assert_eq!(usage(None, (10, 100)), None);
        assert_eq!(usage(Some((10, 100)), (10, 100)), None, "no time passed");
        assert_eq!(usage(Some((0, 0)), (25, 100)), Some(25.0));
        // Counters going backwards (CPU hotplug) must not underflow.
        assert_eq!(usage(Some((50, 100)), (40, 200)), Some(0.0));
    }

    #[test]
    fn rapl_wraparound() {
        assert_eq!(energy_delta(100, 250, Some(1000)), Some(150));
        assert_eq!(energy_delta(900, 50, Some(1000)), Some(150));
        assert_eq!(energy_delta(100, 250, None), Some(150));
        // Went backwards with an unknown range: no bogus spike, and no overflow.
        assert_eq!(energy_delta(10, 5, None), None);
        assert_eq!(energy_delta(u64::MAX, 5, Some(u64::MAX)), Some(5));
    }

    #[test]
    fn cpu_names() {
        assert_eq!(super::clean_cpu_name("12th Gen Intel(R) Core(TM) i5-12450H"), "Intel Core i5-12450H");
        assert_eq!(super::clean_cpu_name("AMD Ryzen 7 5800X 8-Core Processor"), "AMD Ryzen 7 5800X 8-Core");
        assert_eq!(super::clean_cpu_name("Intel(R) Core(TM) i7-4770 CPU @ 3.40GHz"), "Intel Core i7-4770");
    }
}
