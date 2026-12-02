//! Generic hwmon chips not handled by a dedicated collector
//! (embedded controllers, ACPI thermal zones, Super I/O chips, etc.).

use super::util::*;
use crate::model::{GroupReading, Unit};
use std::path::PathBuf;

/// Chips handled elsewhere (CPU, drives, battery, GPUs).
const SKIP: &[&str] = &["coretemp", "k10temp", "zenpower", "nvme", "drivetemp", "amdgpu", "i915", "xe", "nouveau"];

struct Input {
    id: String,
    label: String,
    unit: Unit,
    path: PathBuf,
    scale: f64,
}

struct Chip {
    id: String,
    name: String,
    inputs: Vec<Input>,
}

pub struct Hwmon {
    chips: Vec<Chip>,
}

fn chip_title(name: &str) -> String {
    match name {
        "acpitz" => "ACPI Thermal Zone".into(),
        "asus" | "asus_wmi_sensors" | "asus-ec-sensors" => "ASUS EC".into(),
        "thinkpad" => "Lenovo ThinkPad EC".into(),
        "dell_smm" => "Dell SMM".into(),
        "pch_cannonlake" | "pch_cometlake" | "pch_skylake" => "Intel PCH".into(),
        "iwlwifi_1" | "iwlwifi" => "Intel Wi-Fi".into(),
        n if n.starts_with("nct") || n.starts_with("it87") || n.starts_with("it86") => n.to_uppercase(),
        n => n.into(),
    }
}

impl Hwmon {
    pub fn new() -> Self {
        let mut chips = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for hw in list_dir("/sys/class/hwmon") {
            let Some(name) = read_str(hw.join("name")) else { continue };
            if SKIP.contains(&name.as_str()) || name.starts_with("BAT") || name.starts_with("AC") || name.starts_with("ADP") {
                continue;
            }
            let n = seen.iter().filter(|s| **s == name).count();
            seen.push(name.clone());
            let id = format!("hwmon-{name}-{n}");
            let mut inputs = Vec::new();
            for f in list_dir(&hw) {
                let fname = file_name(&f);
                let Some(base) = fname.strip_suffix("_input") else { continue };
                let kind: String = base.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
                let idx = &base[kind.len()..];
                let (unit, scale, default) = match kind.as_str() {
                    "temp" => (Unit::Celsius, 1000.0, format!("Temperature {idx}")),
                    "fan" => (Unit::Rpm, 1.0, format!("Fan {idx}")),
                    "in" => (Unit::Volt, 1000.0, format!("Voltage {idx}")),
                    "curr" => (Unit::Amp, 1000.0, format!("Current {idx}")),
                    "power" => (Unit::Watt, 1e6, format!("Power {idx}")),
                    _ => continue,
                };
                let label = read_str(hw.join(format!("{base}_label"))).map(|l| pretty_label(&l)).unwrap_or(default);
                inputs.push(Input { id: base.to_string(), label, unit, path: f, scale });
            }
            // Temperatures first, then fans, voltages, currents, power (HWiNFO ordering).
            inputs.sort_by_key(|i| match i.unit {
                Unit::Celsius => 0,
                Unit::Rpm => 1,
                Unit::Volt => 2,
                Unit::Amp => 3,
                _ => 4,
            });
            if !inputs.is_empty() {
                chips.push(Chip { id, name: chip_title(&name), inputs });
            }
        }
        Self { chips }
    }

    pub fn poll(&mut self, out: &mut Vec<GroupReading>) {
        for c in &self.chips {
            let mut g = GroupReading::new(c.id.clone(), c.name.clone());
            for i in &c.inputs {
                g.push(i.id.clone(), i.label.clone(), i.unit, read_f64(&i.path).map(|v| v / i.scale));
            }
            out.push(g);
        }
    }
}
