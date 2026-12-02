//! Exports selected sensors to $XDG_RUNTIME_DIR/hwlens/widget.json,
//! which the HWLens Plasma widget reads.

use crate::model::Model;
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::PathBuf;

#[derive(Serialize)]
struct Item<'a> {
    label: &'a str,
    value: String,
    raw: Option<f64>,
    unit: &'a str,
    alert: bool,
}

#[derive(Serialize)]
struct File<'a> {
    updated: u64,
    sensors: Vec<Item<'a>>,
}

pub fn path() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("hwlens/widget.json"))
}

pub fn write(model: &Model, items: &[(String, String)], firing: &BTreeSet<String>) {
    let Some(path) = path() else { return };
    let sensors = items
        .iter()
        .filter_map(|(id, label)| {
            let s = model.find(id)?;
            Some(Item {
                label,
                value: s.value.map(|v| s.unit.format(v)).unwrap_or_default(),
                raw: s.value,
                unit: s.unit.suffix(),
                alert: firing.contains(id),
            })
        })
        .collect();
    let updated = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let Ok(json) = serde_json::to_string(&File { updated, sensors }) else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Write then rename so the widget never reads a half-written file.
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, json).is_ok() {
        let _ = std::fs::rename(tmp, path);
    }
}
