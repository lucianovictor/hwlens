//! Background polling thread: runs every collector at the configured
//! interval and merges results into the shared model.

pub mod battery;
pub mod cpu;
mod drm_clients;
pub mod gpu;
pub mod hwmon;
pub mod network;
pub mod nvidia;
pub mod storage;
pub mod system;
pub mod util;

use crate::config::Alert;
use crate::helper::{HelperClient, HelperData};
use crate::logger::CsvLogger;
use crate::model::{GroupReading, Model};
use crate::tray::{TrayCmd, TrayManager};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Shared {
    pub model: Model,
    pub interval_ms: u64,
    pub logger: Option<CsvLogger>,
    pub log_error: Option<String>,
    pub rapl_denied: bool,

    // Root helper
    pub helper: Arc<Mutex<Option<HelperClient>>>,
    pub helper_status: HelperStatus,
    pub dmi: Option<Vec<u8>>,

    // Settings mirrored from the UI config (synced when it changes)
    pub alerts: BTreeMap<String, Alert>,
    pub firing: BTreeSet<String>,
    pub tray_main: bool,
    /// (sensor id, display label)
    pub tray_items: Vec<(String, String)>,
    pub widget_items: Vec<(String, String)>,
}

#[derive(Clone, PartialEq)]
pub enum HelperStatus {
    Off,
    Starting,
    On,
    Failed(String),
}

impl Shared {
    pub fn new(interval_ms: u64) -> Self {
        Self {
            model: Model::new(),
            interval_ms,
            logger: None,
            log_error: None,
            rapl_denied: false,
            helper: Arc::new(Mutex::new(None)),
            helper_status: HelperStatus::Off,
            dmi: None,
            alerts: BTreeMap::new(),
            firing: BTreeSet::new(),
            tray_main: true,
            tray_items: Vec::new(),
            widget_items: Vec::new(),
        }
    }
}

pub type SharedRef = Arc<Mutex<Shared>>;

/// Starts the root helper in the background (pkexec shows its password dialog).
pub fn start_helper(shared: &SharedRef) {
    {
        let mut s = shared.lock().unwrap();
        if matches!(s.helper_status, HelperStatus::Starting | HelperStatus::On) {
            return;
        }
        s.helper_status = HelperStatus::Starting;
    }
    let shared = shared.clone();
    std::thread::spawn(move || match HelperClient::start() {
        Ok(mut c) => {
            let dmi = c.dmi();
            let mut s = shared.lock().unwrap();
            s.dmi = dmi;
            *s.helper.lock().unwrap() = Some(c);
            s.helper_status = HelperStatus::On;
        }
        Err(e) => shared.lock().unwrap().helper_status = HelperStatus::Failed(e),
    });
}

pub struct Collectors {
    pub cpu: cpu::Cpu,
    sys: system::System,
    hw: hwmon::Hwmon,
    gpu: gpu::Gpu,
    nv: nvidia::Nvidia,
    sto: storage::Storage,
    net: network::Network,
    bat: battery::Battery,
}

impl Collectors {
    pub fn new() -> Self {
        Self {
            cpu: cpu::Cpu::new(),
            sys: system::System::new(),
            hw: hwmon::Hwmon::new(),
            gpu: gpu::Gpu::new(),
            nv: nvidia::Nvidia::new(),
            sto: storage::Storage::new(),
            net: network::Network::new(),
            bat: battery::Battery::new(),
        }
    }

    /// Polls everything. Order matches HWiNFO: System, CPU, board/EC, GPU, drives, network, battery.
    pub fn poll(&mut self, helper: Option<&HelperData>) -> Vec<GroupReading> {
        let mut out = Vec::new();
        self.sys.poll(&mut out);
        self.cpu.poll(&mut out, helper);
        self.hw.poll(&mut out);
        self.gpu.poll(&mut out);
        self.nv.poll(&mut out, self.gpu.devs.len());
        self.sto.poll(&mut out, helper);
        self.net.poll(&mut out);
        self.bat.poll(&mut out);
        out
    }

    /// Like `poll`, but returns each collector's (wall time, thread CPU time) for `--bench`.
    pub fn poll_timed(&mut self) -> Vec<(&'static str, Duration, Duration)> {
        fn cpu_time() -> Duration {
            let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
            // SAFETY: valid pointer to a timespec; CLOCK_THREAD_CPUTIME_ID is always supported on Linux.
            unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
            Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32)
        }
        let mut out = Vec::new();
        let mut times = Vec::new();
        let mut t = |name: &'static str, f: &mut dyn FnMut(&mut Vec<GroupReading>)| {
            let (s, c) = (Instant::now(), cpu_time());
            f(&mut out);
            times.push((name, s.elapsed(), cpu_time() - c));
        };
        t("system", &mut |o| self.sys.poll(o));
        t("cpu", &mut |o| self.cpu.poll(o, None));
        t("hwmon", &mut |o| self.hw.poll(o));
        t("gpu", &mut |o| self.gpu.poll(o));
        let n = self.gpu.devs.len();
        t("nvidia", &mut |o| self.nv.poll(o, n));
        t("storage", &mut |o| self.sto.poll(o, None));
        t("network", &mut |o| self.net.poll(o));
        t("battery", &mut |o| self.bat.poll(o));
        times
    }
}

pub fn spawn(shared: SharedRef, repaint: eframe::egui::Context, tray_tx: Sender<TrayCmd>) {
    std::thread::Builder::new()
        .name("collector".into())
        .spawn(move || {
            let mut c = Collectors::new();
            let helper_slot = {
                let mut s = shared.lock().unwrap();
                s.rapl_denied = c.cpu.rapl_denied;
                s.helper.clone()
            };
            let mut tray = TrayManager::new(tray_tx, repaint.clone());

            loop {
                let start = Instant::now();
                let helper_data = {
                    let mut slot = helper_slot.lock().unwrap();
                    let d = slot.as_mut().and_then(|h| h.poll());
                    if slot.is_some() && d.is_none() {
                        *slot = None; // helper died
                        shared.lock().unwrap().helper_status = HelperStatus::Failed("helper exited".into());
                    }
                    d
                };
                let out = c.poll(helper_data.as_ref());
                let poll_ms = start.elapsed().as_secs_f64() * 1000.0;

                let interval = {
                    let mut s = shared.lock().unwrap();
                    s.model.apply(out);
                    s.model.last_poll_ms = poll_ms;
                    let Shared { model, logger, log_error, alerts, firing, tray_main, tray_items, widget_items, .. } = &mut *s;
                    if let Some(l) = logger {
                        if let Err(e) = l.write_row(model) {
                            *log_error = Some(e.to_string());
                            *logger = None;
                        }
                    }
                    crate::alerts::evaluate(model, alerts, firing);
                    tray.sync(model, *tray_main, tray_items, firing);
                    crate::widget::write(model, widget_items, firing);
                    s.interval_ms
                };
                repaint.request_repaint();

                // Sleep in short slices so interval changes apply quickly.
                let deadline = start + Duration::from_millis(interval);
                while Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(25).min(deadline.saturating_duration_since(Instant::now())));
                    if shared.lock().unwrap().interval_ms != interval {
                        break;
                    }
                }
            }
        })
        .expect("spawn collector thread");
}
