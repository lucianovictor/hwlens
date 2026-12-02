//! NVIDIA GPUs via NVML (libnvidia-ml.so, loaded at runtime).
//! On systems without the NVIDIA driver this collector is simply empty.

use crate::model::{GroupReading, Unit};
use nvml_wrapper::Nvml;
use nvml_wrapper::bitmasks::device::ThrottleReasons;
use nvml_wrapper::enum_wrappers::device::{Clock, PcieUtilCounter, TemperatureSensor};

pub struct Nvidia {
    nvml: Option<Nvml>,
    count: u32,
}

impl Nvidia {
    pub fn new() -> Self {
        let nvml = Nvml::init().ok();
        let count = nvml.as_ref().and_then(|n| n.device_count().ok()).unwrap_or(0);
        Self { nvml, count }
    }

    /// GPU names for the summary / system info windows.
    pub fn names(&self) -> Vec<String> {
        let Some(nvml) = &self.nvml else { return Vec::new() };
        (0..self.count).filter_map(|i| nvml.device_by_index(i).ok()?.name().ok()).collect()
    }

    /// `first_index`: GPU numbering continues after the DRM (Intel/AMD) GPUs.
    pub fn poll(&mut self, out: &mut Vec<GroupReading>, first_index: usize) {
        let Some(nvml) = &self.nvml else { return };
        for i in 0..self.count {
            let Ok(d) = nvml.device_by_index(i) else { continue };
            let idx = first_index + i as usize;
            let name = d.name().unwrap_or_else(|_| "NVIDIA GPU".into());
            let mut g = GroupReading::new(format!("nvgpu{i}"), format!("GPU [#{idx}]: NVIDIA {}", name.trim_start_matches("NVIDIA ")));
            let f = |v: Result<u32, _>| v.ok().map(f64::from);

            g.push("temp", "GPU Temperature", Unit::Celsius, f(d.temperature(TemperatureSensor::Gpu)));
            g.push("power", "GPU Power", Unit::Watt, d.power_usage().ok().map(|mw| f64::from(mw) / 1000.0));
            if let (Ok(p), Ok(l)) = (d.power_usage(), d.enforced_power_limit()) {
                g.push("powerpct", "GPU Power (% of limit)", Unit::Percent, Some(f64::from(p) / f64::from(l) * 100.0));
            }
            g.push("clk", "GPU Clock", Unit::MHz, f(d.clock_info(Clock::Graphics)));
            g.push("memclk", "GPU Memory Clock", Unit::MHz, f(d.clock_info(Clock::Memory)));
            g.push("vidclk", "GPU Video Clock", Unit::MHz, f(d.clock_info(Clock::Video)));
            let util = d.utilization_rates().ok();
            g.push("load", "GPU Core Load", Unit::Percent, util.as_ref().map(|u| f64::from(u.gpu)));
            g.push("memload", "GPU Memory Controller Load", Unit::Percent, util.as_ref().map(|u| f64::from(u.memory)));
            g.push("encload", "GPU Video Encode Load", Unit::Percent, d.encoder_utilization().ok().map(|u| f64::from(u.utilization)));
            g.push("decload", "GPU Video Decode Load", Unit::Percent, d.decoder_utilization().ok().map(|u| f64::from(u.utilization)));
            if let Ok(m) = d.memory_info() {
                g.push("memused", "GPU Memory Allocated", Unit::MB, Some(m.used as f64 / 1048576.0));
                g.push("memavail", "GPU Memory Available", Unit::MB, Some(m.free as f64 / 1048576.0));
                g.push("memusage", "GPU Memory Usage", Unit::Percent, Some(m.used as f64 / m.total.max(1) as f64 * 100.0));
            }
            if let Ok(fan) = d.fan_speed(0) {
                g.push("fan", "GPU Fan", Unit::Percent, Some(f64::from(fan)));
            }
            g.push("pcierx", "PCIe Link Rx", Unit::KBps, f(d.pcie_throughput(PcieUtilCounter::Receive)));
            g.push("pcietx", "PCIe Link Tx", Unit::KBps, f(d.pcie_throughput(PcieUtilCounter::Send)));
            if let Ok(r) = d.current_throttle_reasons() {
                let yes = |b: bool| Some(if b { 1.0 } else { 0.0 });
                g.push("lpower", "Performance Limit - Power", Unit::YesNo, yes(r.contains(ThrottleReasons::SW_POWER_CAP)));
                g.push(
                    "lthermal",
                    "Performance Limit - Thermal",
                    Unit::YesNo,
                    yes(r.intersects(ThrottleReasons::SW_THERMAL_SLOWDOWN | ThrottleReasons::HW_THERMAL_SLOWDOWN)),
                );
                g.push("lrel", "Performance Limit - Reliability Voltage", Unit::YesNo, yes(r.contains(ThrottleReasons::HW_SLOWDOWN)));
                g.push("lutil", "Performance Limit - Utilization", Unit::YesNo, yes(r.contains(ThrottleReasons::GPU_IDLE)));
            }
            out.push(g);
        }
    }
}
