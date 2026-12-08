//! Data model: sensor groups, sensors and their running statistics
//! (Current / Minimum / Maximum / Average), like HWiNFO's sensor window.

use std::collections::VecDeque;
use std::time::Instant;

/// Maximum number of samples kept per sensor for graphs.
pub const HISTORY_LEN: usize = 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Celsius,
    MHz,
    Percent,
    Rpm,
    Watt,
    Volt,
    Amp,
    MB,
    MBps,
    KBps,
    Wh,
    Ratio,
    YesNo,
    GB,
    Count,
    Hours,
    Dbm,
}

impl Unit {
    pub fn suffix(self) -> &'static str {
        match self {
            Unit::Celsius => "°C",
            Unit::MHz => "MHz",
            Unit::Percent => "%",
            Unit::Rpm => "RPM",
            Unit::Watt => "W",
            Unit::Volt => "V",
            Unit::Amp => "A",
            Unit::MB => "MB",
            Unit::MBps => "MB/s",
            Unit::KBps => "KB/s",
            Unit::Wh => "Wh",
            Unit::Ratio => "x",
            Unit::YesNo => "",
            Unit::GB => "GB",
            Unit::Count => "",
            Unit::Hours => "h",
            Unit::Dbm => "dBm",
        }
    }

    pub fn decimals(self) -> usize {
        match self {
            Unit::Celsius | Unit::Rpm | Unit::MB => 0,
            Unit::MHz | Unit::Percent | Unit::Ratio | Unit::KBps => 1,
            Unit::MBps => 3,
            Unit::Watt | Unit::Volt | Unit::Amp | Unit::Wh => 3,
            Unit::YesNo | Unit::Count | Unit::Hours | Unit::Dbm => 0,
            Unit::GB => 1,
        }
    }

    /// Like [`Unit::format`] but without trailing fractional zeros ("12.500 W" → "12.5 W"),
    /// for chart axis labels.
    pub fn format_axis(self, v: f64) -> String {
        let s = self.format(v);
        let (num, rest) = s.split_at(s.find(' ').unwrap_or(s.len()));
        if !num.contains('.') {
            return s;
        }
        format!("{}{rest}", num.trim_end_matches('0').trim_end_matches('.'))
    }

    /// Formats a value HWiNFO-style: thousands separators, unit suffix.
    pub fn format(self, v: f64) -> String {
        if self == Unit::YesNo {
            return if v >= 0.5 { "Yes".into() } else { "No".into() };
        }
        let n = group_thousands(v, self.decimals());
        match self {
            Unit::Ratio => format!("{n} x"),
            Unit::Count => n,
            _ => format!("{n} {}", self.suffix()),
        }
    }
}

fn group_thousands(v: f64, decimals: usize) -> String {
    let s = format!("{:.*}", decimals, v.abs());
    let (int, frac) = match s.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (s.as_str(), None),
    };
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(f);
    }
    if v < 0.0 && s.chars().any(|c| c != '0' && c != '.') {
        out.insert(0, '-');
    }
    out
}

/// A single reading produced by a collector during one poll.
#[derive(Clone)]
pub struct Reading {
    pub id: String,
    pub label: String,
    pub unit: Unit,
    pub value: Option<f64>,
}

/// A group of readings (one hardware device) produced by a collector.
#[derive(Clone)]
pub struct GroupReading {
    pub id: String,
    pub name: String,
    pub readings: Vec<Reading>,
}

impl GroupReading {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self { id: id.into(), name: name.into(), readings: Vec::new() }
    }

    pub fn push(&mut self, id: impl Into<String>, label: impl Into<String>, unit: Unit, value: Option<f64>) {
        let id = format!("{}/{}", self.id, id.into());
        self.readings.push(Reading { id, label: label.into(), unit, value });
    }
}

pub struct Sensor {
    pub id: String,
    pub label: String,
    pub unit: Unit,
    pub value: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    sum: f64,
    count: u64,
    /// (seconds since monitoring start, value)
    pub history: VecDeque<[f64; 2]>,
}

impl Sensor {
    fn new(r: &Reading) -> Self {
        Self {
            id: r.id.clone(),
            label: r.label.clone(),
            unit: r.unit,
            value: None,
            min: None,
            max: None,
            sum: 0.0,
            count: 0,
            history: VecDeque::new(),
        }
    }

    fn update(&mut self, value: Option<f64>, t: f64) {
        // inf/NaN (e.g. a rate over a zero interval) would show as "inf" and poison the average.
        let value = value.filter(|v| v.is_finite());
        self.value = value;
        if let Some(v) = value {
            self.min = Some(self.min.map_or(v, |m| m.min(v)));
            self.max = Some(self.max.map_or(v, |m| m.max(v)));
            self.sum += v;
            self.count += 1;
            if self.history.len() >= HISTORY_LEN {
                self.history.pop_front();
            }
            self.history.push_back([t, v]);
        }
    }

    pub fn avg(&self) -> Option<f64> {
        (self.count > 0).then(|| self.sum / self.count as f64)
    }

    pub fn reset(&mut self) {
        self.min = self.value;
        self.max = self.value;
        self.sum = self.value.unwrap_or(0.0);
        self.count = u64::from(self.value.is_some());
        self.history.clear();
    }
}

pub struct Group {
    pub id: String,
    pub name: String,
    pub sensors: Vec<Sensor>,
}

pub struct Model {
    pub groups: Vec<Group>,
    pub started: Instant,
    pub polls: u64,
    pub last_poll_ms: f64,
}

impl Model {
    pub fn new() -> Self {
        Self { groups: Vec::new(), started: Instant::now(), polls: 0, last_poll_ms: 0.0 }
    }

    pub fn elapsed_secs(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Merges one poll's readings into the model, keeping first-seen order.
    pub fn apply(&mut self, readings: Vec<GroupReading>) {
        let t = self.elapsed_secs();
        for gr in readings {
            let gi = match self.groups.iter().position(|g| g.id == gr.id) {
                Some(i) => i,
                None => {
                    self.groups.push(Group { id: gr.id.clone(), name: gr.name.clone(), sensors: Vec::new() });
                    self.groups.len() - 1
                }
            };
            let group = &mut self.groups[gi];
            group.name = gr.name;
            for r in gr.readings {
                let si = match group.sensors.iter().position(|s| s.id == r.id) {
                    Some(i) => i,
                    None => {
                        group.sensors.push(Sensor::new(&r));
                        group.sensors.len() - 1
                    }
                };
                group.sensors[si].update(r.value, t);
            }
        }
        self.polls += 1;
    }

    pub fn reset(&mut self) {
        self.started = Instant::now();
        for g in &mut self.groups {
            for s in &mut g.sensors {
                s.reset();
            }
        }
    }

    pub fn find(&self, id: &str) -> Option<&Sensor> {
        self.groups.iter().flat_map(|g| &g.sensors).find(|s| s.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting() {
        assert_eq!(Unit::MHz.format(2394.56), "2,394.6 MHz");
        assert_eq!(Unit::Celsius.format(45.2), "45 °C");
        assert_eq!(Unit::Watt.format(-12.5), "-12.500 W");
        assert_eq!(Unit::MB.format(1234567.0), "1,234,567 MB");
        assert_eq!(Unit::YesNo.format(0.0), "No");
        assert_eq!(Unit::Ratio.format(24.0), "24.0 x");
        assert_eq!(Unit::MBps.format_axis(11.9), "11.9 MB/s");
        assert_eq!(Unit::Watt.format_axis(3.0), "3 W");
        assert_eq!(Unit::Celsius.format_axis(25.0), "25 °C");
        assert_eq!(Unit::MB.format_axis(1500.0), "1,500 MB");
        assert_eq!(Unit::Celsius.format(-0.2), "0 °C", "no negative zero");
        assert_eq!(Unit::Count.format(1000.0), "1,000");
    }

    fn poll(m: &mut Model, v: Option<f64>) {
        let mut g = GroupReading::new("g", "Group");
        g.push("s", "Sensor", Unit::Watt, v);
        m.apply(vec![g]);
    }

    #[test]
    fn statistics() {
        let mut m = Model::new();
        for v in [Some(10.0), None, Some(30.0), Some(f64::NAN), Some(f64::INFINITY), Some(20.0)] {
            poll(&mut m, v);
        }
        let s = m.find("g/s").unwrap();
        assert_eq!((s.value, s.min, s.max, s.avg()), (Some(20.0), Some(10.0), Some(30.0), Some(20.0)));
        assert_eq!(s.history.len(), 3);
        assert_eq!(m.groups.len(), 1);
        assert_eq!(m.groups[0].sensors.len(), 1);

        poll(&mut m, Some(f64::NAN));
        assert_eq!(m.find("g/s").unwrap().value, None);

        m.reset();
        poll(&mut m, Some(5.0));
        let s = m.find("g/s").unwrap();
        assert_eq!((s.min, s.max, s.avg()), (Some(5.0), Some(5.0), Some(5.0)));
    }

    #[test]
    fn history_is_bounded() {
        let mut m = Model::new();
        for i in 0..HISTORY_LEN + 10 {
            poll(&mut m, Some(i as f64));
        }
        let h = &m.find("g/s").unwrap().history;
        assert_eq!(h.len(), HISTORY_LEN);
        assert_eq!(h.front().unwrap()[1], 10.0);
    }
}
