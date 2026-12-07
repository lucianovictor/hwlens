//! CSV logging in HWiNFO's format: Date, Time, then one column per sensor
//! ("Label [unit]"); a final row lists each column's group (device) name.

use crate::model::Model;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;

pub struct CsvLogger {
    pub path: PathBuf,
    out: BufWriter<File>,
    ids: Vec<String>,
    groups: Vec<String>,
    pub rows: u64,
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

impl CsvLogger {
    /// `columns`: (sensor id, display label, group name) for every logged sensor.
    pub fn start(path: PathBuf, columns: Vec<(String, String, String)>, model: &Model) -> io::Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut out = BufWriter::new(File::create(&path)?);
        let mut header = vec![quote("Date"), quote("Time")];
        for (id, label, _) in &columns {
            let unit = model.find(id).map(|s| s.unit.suffix()).unwrap_or("");
            header.push(quote(&if unit.is_empty() { label.clone() } else { format!("{label} [{unit}]") }));
        }
        writeln!(out, "{}", header.join(","))?;
        let groups = columns.iter().map(|c| c.2.clone()).collect();
        let ids = columns.into_iter().map(|c| c.0).collect();
        Ok(Self { path, out, ids, groups, rows: 0 })
    }

    pub fn write_row(&mut self, model: &Model) -> io::Result<()> {
        let now = chrono::Local::now();
        let mut row = vec![now.format("%d.%m.%Y").to_string(), now.format("%H:%M:%S%.3f").to_string()];
        for id in &self.ids {
            row.push(model.find(id).and_then(|s| s.value).map(|v| format!("{v:.3}")).unwrap_or_default());
        }
        writeln!(self.out, "{}", row.join(","))?;
        self.rows += 1;
        if self.rows.is_multiple_of(10) {
            self.out.flush()?;
        }
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<PathBuf> {
        let mut footer = vec![String::new(), String::new()];
        footer.extend(self.groups.iter().map(|g| quote(g)));
        writeln!(self.out, "{}", footer.join(","))?;
        self.out.flush()?;
        Ok(self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{GroupReading, Unit};

    #[test]
    fn writes_header_rows_and_footer() {
        let mut m = Model::new();
        let mut g = GroupReading::new("cpu", "CPU");
        g.push("t", "Core \"0\"", Unit::Celsius, Some(50.0));
        m.apply(vec![g]);
        let path = std::env::temp_dir().join(format!("hwlens-test-{}.csv", std::process::id()));
        let mut l = CsvLogger::start(path.clone(), vec![("cpu/t".into(), "Core \"0\"".into(), "CPU".into())], &m).unwrap();
        l.write_row(&m).unwrap();
        l.finish().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], r#""Date","Time","Core ""0"" [°C]""#);
        assert!(lines[1].ends_with(",50.000"));
        assert_eq!(lines[2], r#",,"CPU""#);
    }
}
