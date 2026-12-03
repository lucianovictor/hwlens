//! Batteries via /sys/class/power_supply.

use super::util::*;
use crate::model::{GroupReading, Unit};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Battery values are re-read at most this often: every read is an ACPI query to the
/// embedded controller (~1 ms), and charge level/rate change slowly.
const REFRESH: Duration = Duration::from_secs(2);

pub struct Battery {
    bats: Vec<PathBuf>,
    cache: Option<(Vec<GroupReading>, Instant)>,
}

impl Battery {
    pub fn new() -> Self {
        let bats = list_dir("/sys/class/power_supply")
            .into_iter()
            .filter(|p| read_str(p.join("type")).as_deref() == Some("Battery") && read_str(p.join("scope")).as_deref() != Some("Device"))
            .collect();
        Self { bats, cache: None }
    }

    pub fn poll(&mut self, out: &mut Vec<GroupReading>) {
        if let Some((groups, t)) = &self.cache
            && t.elapsed() < REFRESH
        {
            out.extend(groups.iter().cloned());
            return;
        }
        let mut fresh = Vec::new();
        self.read(&mut fresh);
        out.extend(fresh.iter().cloned());
        self.cache = Some((fresh, Instant::now()));
    }

    fn read(&self, out: &mut Vec<GroupReading>) {
        for b in &self.bats {
            let id = file_name(b);
            // One read of `uevent` returns every property; each separate attribute read
            // would query the ACPI battery again.
            let props = parse_uevent(&std::fs::read_to_string(b.join("uevent")).unwrap_or_default());
            let prop = |f: &str| props.iter().find(|(k, _)| k == f).map(|(_, v)| v.clone()).or_else(|| read_str(b.join(f)));
            let get = |f: &str| prop(f).and_then(|v| v.trim().parse::<f64>().ok());
            let manuf = prop("manufacturer").unwrap_or_default();
            let model = prop("model_name").unwrap_or_else(|| id.clone());
            let name = format!("Battery: {} {}", manuf, model).replace("  ", " ");

            let volt = get("voltage_now").map(|v| v / 1e6);
            let vdesign = get("voltage_min_design").map(|v| v / 1e6).or(volt);
            // energy_* in µWh, or charge_* in µAh (convert with design voltage).
            let wh = |e: &str, c: &str| get(e).map(|v| v / 1e6).or_else(|| get(c).zip(vdesign).map(|(c, v)| c / 1e6 * v));
            let now = wh("energy_now", "charge_now");
            let full = wh("energy_full", "charge_full");
            let design = wh("energy_full_design", "charge_full_design");
            let mut power = get("power_now").map(|p| p / 1e6).or_else(|| get("current_now").zip(volt).map(|(c, v)| c / 1e6 * v));
            if prop("status").as_deref() == Some("Discharging") {
                power = power.map(|p| -p.abs());
            }

            let mut g = GroupReading::new(format!("bat-{id}"), name);
            g.push("volt", "Battery Voltage", Unit::Volt, volt);
            g.push("remaining", "Remaining Capacity", Unit::Wh, now);
            g.push("full", "Full Charged Capacity", Unit::Wh, full);
            g.push("design", "Designed Capacity", Unit::Wh, design);
            g.push("level", "Charge Level", Unit::Percent, get("capacity"));
            g.push("wear", "Wear Level", Unit::Percent, full.zip(design).map(|(f, d)| (100.0 - f / d * 100.0).max(0.0)));
            g.push("rate", "Charge Rate", Unit::Watt, power);
            if let Some(c) = get("cycle_count").filter(|c| *c > 0.0) {
                g.push("cycles", "Charge Cycles", Unit::Count, Some(c));
            }
            out.push(g);
        }
    }
}

/// `POWER_SUPPLY_VOLTAGE_NOW=123` → ("voltage_now", "123").
fn parse_uevent(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| l.strip_prefix("POWER_SUPPLY_")?.split_once('='))
        .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uevent_keys_are_attribute_names() {
        let p = parse_uevent("DEVTYPE=power_supply\nPOWER_SUPPLY_VOLTAGE_NOW=12627000\nPOWER_SUPPLY_MODEL_NAME=ASUS Battery\n");
        assert_eq!(p, vec![("voltage_now".into(), "12627000".into()), ("model_name".into(), "ASUS Battery".into())]);
    }
}
