//! Physical network adapters: totals and current rates.

use super::util::*;
use crate::model::{GroupReading, Unit};
use std::time::Instant;

struct Nic {
    iface: String,
    name: String,
    first: Option<(u64, u64)>,
    prev: Option<((u64, u64), Instant)>,
}

pub struct Network {
    nics: Vec<Nic>,
}

fn read_netdev() -> Vec<(String, u64, u64)> {
    parse_netdev(&std::fs::read_to_string("/proc/net/dev").unwrap_or_default())
}

/// (interface, received bytes, transmitted bytes)
fn parse_netdev(text: &str) -> Vec<(String, u64, u64)> {
    text.lines()
        .skip(2)
        .filter_map(|l| {
            let (iface, rest) = l.split_once(':')?;
            let v: Vec<u64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            Some((iface.trim().to_string(), *v.first()?, *v.get(8)?))
        })
        .collect()
}

/// (link quality 0–70, signal level dBm) from /proc/net/wireless.
fn read_wireless(iface: &str) -> Option<(f64, f64)> {
    parse_wireless(&std::fs::read_to_string("/proc/net/wireless").ok()?, iface)
}

fn parse_wireless(text: &str, iface: &str) -> Option<(f64, f64)> {
    let line = text.lines().find(|l| l.trim_start().starts_with(&format!("{iface}:")))?;
    let f: Vec<f64> = line.split_once(':')?.1.split_whitespace().skip(1).take(2).filter_map(|v| v.trim_end_matches('.').parse().ok()).collect();
    Some((*f.first()?, *f.get(1)?))
}

impl Network {
    pub fn new() -> Self {
        let nics = list_dir("/sys/class/net")
            .into_iter()
            .filter(|p| p.join("device").exists()) // physical only
            .map(|p| {
                let iface = file_name(&p);
                let name = pci_name(&p.join("device")).unwrap_or_else(|| iface.clone());
                Nic { iface, name, first: None, prev: None }
            })
            .collect();
        Self { nics }
    }

    pub fn poll(&mut self, out: &mut Vec<GroupReading>) {
        let stats = read_netdev();
        let now = Instant::now();
        for n in &mut self.nics {
            let Some(&(_, rx, tx)) = stats.iter().find(|s| s.0 == n.iface) else { continue };
            let first = *n.first.get_or_insert((rx, tx));
            let (dl, ul) = match n.prev {
                Some(((prx, ptx), pt)) if now > pt => {
                    let dt = now.duration_since(pt).as_secs_f64();
                    (Some(rx.saturating_sub(prx) as f64 / 1024.0 / dt), Some(tx.saturating_sub(ptx) as f64 / 1024.0 / dt))
                }
                _ => (None, None),
            };
            n.prev = Some(((rx, tx), now));
            let mut g = GroupReading::new(format!("net-{}", n.iface), format!("Network: {} ({})", n.name, n.iface));
            g.push("dltotal", "Total DL", Unit::MB, Some(rx.saturating_sub(first.0) as f64 / 1048576.0));
            g.push("ultotal", "Total UP", Unit::MB, Some(tx.saturating_sub(first.1) as f64 / 1048576.0));
            g.push("dlrate", "Current DL rate", Unit::KBps, dl);
            g.push("ulrate", "Current UP rate", Unit::KBps, ul);
            if let Some((quality, level)) = read_wireless(&n.iface) {
                g.push("signal", "Signal Strength", Unit::Dbm, Some(level));
                g.push("quality", "Link Quality", Unit::Percent, Some((quality / 70.0 * 100.0).min(100.0)));
            }
            out.push(g);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netdev() {
        let text = "Inter-|   Receive                                                |  Transmit\n \
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n\
    lo:    1000      10    0    0    0     0          0         0     1000      10    0    0    0     0       0          0\n\
wlan0: 123456789  98765    0    0    0     0          0         0  4567890    3210    0    0    0     0       0          0\n";
        assert_eq!(parse_netdev(text), vec![("lo".into(), 1000, 1000), ("wlan0".into(), 123_456_789, 4_567_890)]);
    }

    #[test]
    fn wireless() {
        let text = "Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE\n \
 face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22\n \
 wlan0: 0000   58.  -52.  -256        0      0      0      0     12        0\n";
        assert_eq!(parse_wireless(text, "wlan0"), Some((58.0, -52.0)));
        assert_eq!(parse_wireless(text, "wlan1"), None);
    }
}
