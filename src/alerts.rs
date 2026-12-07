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

/// Sends a desktop notification over D-Bus (org.freedesktop.Notifications), in the
/// background so a slow notification daemon never stalls polling. Works inside Flatpak.
fn notify(title: &str, body: &str) {
    let (title, body) = (title.to_string(), body.to_string());
    std::thread::spawn(move || {
        static BUS: std::sync::OnceLock<Option<zbus::blocking::Connection>> = std::sync::OnceLock::new();
        let Some(conn) = BUS.get_or_init(|| zbus::blocking::Connection::session().ok()) else { return };
        let hints = std::collections::HashMap::from([("urgency", zbus::zvariant::Value::U8(2))]);
        let _ = conn.call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "Notify",
            &("HWLens", 0u32, "dialog-warning", title.as_str(), body.as_str(), Vec::<&str>::new(), hints, -1i32),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shows a real notification: `cargo test -- --ignored notification`
    #[test]
    #[ignore]
    fn notification() {
        notify("⚠ HWLens test", "Desktop notification over D-Bus");
        std::thread::sleep(std::time::Duration::from_secs(1));
    }

    #[test]
    fn range() {
        let a = Alert { above: Some(80.0), below: Some(10.0), ..Default::default() };
        assert!(is_out_of_range(&a, 81.0));
        assert!(is_out_of_range(&a, 9.0));
        assert!(!is_out_of_range(&a, 50.0));
        assert!(!is_out_of_range(&Alert { enabled: false, ..a }, 90.0));
    }
}
