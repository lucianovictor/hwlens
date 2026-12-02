//! Sensor alerts: a sensor "fires" when its current value goes above/below the
//! configured limits. A desktop notification is sent once per excursion.

use crate::config::Alert;
use crate::model::Model;
use std::collections::{BTreeMap, BTreeSet};

pub fn is_out_of_range(a: &Alert, v: f64) -> bool {
    a.enabled && (a.above.is_some_and(|l| v > l) || a.below.is_some_and(|l| v < l))
}

pub fn evaluate(model: &Model, alerts: &BTreeMap<String, Alert>, firing: &mut BTreeSet<String>) {
    firing.retain(|id| alerts.contains_key(id));
    for (id, a) in alerts {
        let Some(s) = model.find(id) else { continue };
        let Some(v) = s.value else { continue };
        if is_out_of_range(a, v) {
            if firing.insert(id.clone()) && a.notify {
                let limit = match (a.above, a.below) {
                    (Some(l), _) if v > l => format!("above {}", s.unit.format(l)),
                    (_, Some(l)) => format!("below {}", s.unit.format(l)),
                    _ => String::new(),
                };
                notify(&format!("⚠ {}", s.label), &format!("{} ({limit})", s.unit.format(v)));
            }
        } else {
            firing.remove(id);
        }
    }
}

fn notify(title: &str, body: &str) {
    let _ = std::process::Command::new("notify-send")
        .args(["--app-name=HWLens", "--icon=dialog-warning", "--urgency=critical", title, body])
        .spawn()
        .map(|mut c| std::thread::spawn(move || c.wait()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range() {
        let a = Alert { above: Some(80.0), below: Some(10.0), ..Default::default() };
        assert!(is_out_of_range(&a, 81.0));
        assert!(is_out_of_range(&a, 9.0));
        assert!(!is_out_of_range(&a, 50.0));
        assert!(!is_out_of_range(&Alert { enabled: false, ..a }, 90.0));
    }
}
