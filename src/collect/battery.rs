//! Batteries via /sys/class/power_supply.

use super::util::*;
use crate::model::{GroupReading, Unit};
use std::path::PathBuf;

pub struct Battery {
    bats: Vec<PathBuf>,
}

impl Battery {
    pub fn new() -> Self {
        let bats = list_dir("/sys/class/power_supply")
            .into_iter()
            .filter(|p| read_str(p.join("type")).as_deref() == Some("Battery") && read_str(p.join("scope")).as_deref() != Some("Device"))
            .collect();
        Self { bats }
    }

    pub fn poll(&mut self, out: &mut Vec<GroupReading>) {
        for b in &self.bats {
            let id = file_name(b);
            let get = |f: &str| read_f64(b.join(f));
            let manuf = read_str(b.join("manufacturer")).unwrap_or_default();
            let model = read_str(b.join("model_name")).unwrap_or_else(|| id.clone());
            let name = format!("Battery: {} {}", manuf, model).replace("  ", " ");

            let volt = get("voltage_now").map(|v| v / 1e6);
            let vdesign = get("voltage_min_design").map(|v| v / 1e6).or(volt);
            // energy_* in µWh, or charge_* in µAh (convert with design voltage).
            let wh = |e: &str, c: &str| get(e).map(|v| v / 1e6).or_else(|| get(c).zip(vdesign).map(|(c, v)| c / 1e6 * v));
            let now = wh("energy_now", "charge_now");
            let full = wh("energy_full", "charge_full");
            let design = wh("energy_full_design", "charge_full_design");
            let mut power = get("power_now").map(|p| p / 1e6).or_else(|| get("current_now").zip(volt).map(|(c, v)| c / 1e6 * v));
            if read_str(b.join("status")).as_deref() == Some("Discharging") {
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
            out.push(g);
        }
    }
}
