//! "System" group: physical/virtual memory and page file, like HWiNFO.

use super::util::*;
use crate::model::{GroupReading, Unit};
use std::collections::HashMap;

pub struct System {
    name: String,
}

pub fn system_name() -> String {
    let vendor = read_str("/sys/class/dmi/id/sys_vendor").unwrap_or_default();
    let product = read_str("/sys/class/dmi/id/product_name").unwrap_or_default();
    let vendor = vendor.replace("ASUSTeK COMPUTER INC.", "ASUS");
    let product = product.replace('_', " ");
    let s = format!("{vendor} {product}").trim().to_string();
    if s.is_empty() { "Unknown".into() } else { s }
}

impl System {
    pub fn new() -> Self {
        Self { name: system_name() }
    }

    pub fn poll(&mut self, out: &mut Vec<GroupReading>) {
        let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let m: HashMap<&str, f64> = text
            .lines()
            .filter_map(|l| {
                let (k, v) = l.split_once(':')?;
                Some((k, v.split_whitespace().next()?.parse::<f64>().ok()? / 1024.0)) // kB -> MB
            })
            .collect();
        let get = |k: &str| m.get(k).copied();

        let mut g = GroupReading::new("system", format!("System: {}", self.name));
        let (total, avail) = (get("MemTotal"), get("MemAvailable"));
        let (st, sf) = (get("SwapTotal"), get("SwapFree"));
        // Windows-style virtual memory = RAM + page file (swap).
        let vtotal = total.zip(st).map(|(t, s)| t + s);
        let vused = total.zip(avail).zip(st.zip(sf)).map(|((t, a), (s, f))| (t - a) + (s - f));
        g.push("vmcommit", "Virtual Memory Committed", Unit::MB, vused);
        g.push("vmavail", "Virtual Memory Available", Unit::MB, vtotal.zip(vused).map(|(t, u)| t - u));
        g.push("vmload", "Virtual Memory Load", Unit::Percent, vtotal.zip(vused).map(|(t, u)| u / t * 100.0));

        g.push("pmused", "Physical Memory Used", Unit::MB, total.zip(avail).map(|(t, a)| t - a));
        g.push("pmavail", "Physical Memory Available", Unit::MB, avail);
        g.push("pmload", "Physical Memory Load", Unit::Percent, total.zip(avail).map(|(t, a)| (t - a) / t * 100.0));
        g.push("cached", "Physical Memory Cached", Unit::MB, get("Cached"));

        if st.is_some_and(|t| t > 0.0) {
            g.push("swapused", "Page File Used", Unit::MB, st.zip(sf).map(|(t, f)| t - f));
            g.push("swapload", "Page File Usage", Unit::Percent, st.zip(sf).map(|(t, f)| (t - f) / t * 100.0));
        }
        out.push(g);
    }
}
