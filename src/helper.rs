//! Privileged helper. `hwlens --helper` runs as root (started through pkexec) and
//! answers fixed commands on stdin with one JSON line on stdout:
//!
//! - `poll` → MSRs (APERF/MPERF/PERF_STATUS), RAPL energy counters, NVMe SMART logs
//! - `dmi`  → raw SMBIOS table (for memory modules etc.)
//!
//! It accepts no paths or arguments from the client, and exits when stdin closes
//! (that is, when HWLens exits).

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::FileExt;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Instant;

const MSR_MPERF: u64 = 0xE7;
const MSR_APERF: u64 = 0xE8;
const MSR_PERF_STATUS: u64 = 0x198;

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct CpuMsr {
    pub cpu: usize,
    pub aperf: u64,
    pub mperf: u64,
    pub perf_status: Option<u64>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct NvmeSmart {
    pub ctrl: String,
    pub critical_warning: u8,
    pub temperature_k: u16,
    pub available_spare: u8,
    pub spare_threshold: u8,
    pub percentage_used: u8,
    /// Units of 512,000 bytes (NVMe spec).
    pub data_units_read: u64,
    pub data_units_written: u64,
    pub power_cycles: u64,
    pub power_on_hours: u64,
    pub unsafe_shutdowns: u64,
    pub media_errors: u64,
    pub error_log_entries: u64,
    pub warning_temp_minutes: u32,
    pub critical_temp_minutes: u32,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct HelperData {
    /// Seconds since the helper started (monotonic).
    pub t: f64,
    pub msr: Vec<CpuMsr>,
    /// RAPL zone directory name (e.g. "intel-rapl:0") → energy in µJ.
    pub rapl: Vec<(String, u64)>,
    pub nvme: Vec<NvmeSmart>,
}

// ---------------------------------------------------------------- helper side

#[repr(C)]
#[derive(Default)]
struct NvmePassthruCmd {
    opcode: u8,
    flags: u8,
    rsvd1: u16,
    nsid: u32,
    cdw2: u32,
    cdw3: u32,
    metadata: u64,
    addr: u64,
    metadata_len: u32,
    data_len: u32,
    cdw10: u32,
    cdw11: u32,
    cdw12: u32,
    cdw13: u32,
    cdw14: u32,
    cdw15: u32,
    timeout_ms: u32,
    result: u32,
}

/// _IOWR('N', 0x41, struct nvme_passthru_cmd)
const NVME_IOCTL_ADMIN_CMD: libc::c_ulong = 0xC048_4E41;

fn le_u64(b: &[u8], off: usize) -> u64 {
    // SMART counters are 128-bit; the low 64 bits are plenty.
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

fn nvme_smart(ctrl: &str) -> Option<NvmeSmart> {
    use std::os::fd::AsRawFd;
    let f = File::open(format!("/dev/{ctrl}")).ok()?;
    let mut buf = [0u8; 512];
    let mut cmd = NvmePassthruCmd {
        opcode: 0x02, // Get Log Page
        nsid: 0xFFFF_FFFF,
        addr: buf.as_mut_ptr() as u64,
        data_len: buf.len() as u32,
        cdw10: ((buf.len() as u32 / 4 - 1) << 16) | 0x02, // NUMD | LID=SMART/Health
        ..Default::default()
    };
    // SAFETY: cmd is a correctly laid out nvme_passthru_cmd and buf outlives the call.
    let r = unsafe { libc::ioctl(f.as_raw_fd(), NVME_IOCTL_ADMIN_CMD as _, &mut cmd as *mut NvmePassthruCmd) };
    if r != 0 {
        return None;
    }
    Some(NvmeSmart {
        ctrl: ctrl.to_string(),
        critical_warning: buf[0],
        temperature_k: u16::from_le_bytes([buf[1], buf[2]]),
        available_spare: buf[3],
        spare_threshold: buf[4],
        percentage_used: buf[5],
        data_units_read: le_u64(&buf, 32),
        data_units_written: le_u64(&buf, 48),
        power_cycles: le_u64(&buf, 112),
        power_on_hours: le_u64(&buf, 128),
        unsafe_shutdowns: le_u64(&buf, 144),
        media_errors: le_u64(&buf, 160),
        error_log_entries: le_u64(&buf, 176),
        warning_temp_minutes: u32::from_le_bytes(buf[192..196].try_into().unwrap()),
        critical_temp_minutes: u32::from_le_bytes(buf[196..200].try_into().unwrap()),
    })
}

fn read_msr(f: &File, reg: u64) -> Option<u64> {
    let mut b = [0u8; 8];
    f.read_exact_at(&mut b, reg).ok()?;
    Some(u64::from_le_bytes(b))
}

pub fn run_helper() -> ! {
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } != 0 {
        eprintln!("hwlens --helper must run as root");
        std::process::exit(1);
    }
    let start = Instant::now();
    if !std::path::Path::new("/dev/cpu/0/msr").exists() {
        let _ = Command::new("modprobe").arg("msr").status();
    }
    use crate::collect::util::{list_dir, file_name, parse_cpu_list, read_str, read_u64};
    let cpus = read_str("/sys/devices/system/cpu/online").map(|s| parse_cpu_list(&s)).unwrap_or_default();
    let msr_files: Vec<(usize, File)> = cpus.iter().filter_map(|c| Some((*c, File::open(format!("/dev/cpu/{c}/msr")).ok()?))).collect();
    let intel = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default().contains("GenuineIntel");
    let rapl: Vec<String> = list_dir("/sys/class/powercap").iter().map(|p| file_name(p)).filter(|n| n.starts_with("intel-rapl:")).collect();
    let nvmes: Vec<String> = list_dir("/sys/class/nvme").iter().map(|p| file_name(p)).collect();

    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let _ = writeln!(out, "ready");
    let _ = out.flush();

    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let reply = match line.trim() {
            "poll" => {
                let data = HelperData {
                    t: start.elapsed().as_secs_f64(),
                    msr: msr_files
                        .iter()
                        .filter_map(|(cpu, f)| {
                            Some(CpuMsr {
                                cpu: *cpu,
                                aperf: read_msr(f, MSR_APERF)?,
                                mperf: read_msr(f, MSR_MPERF)?,
                                perf_status: if intel { read_msr(f, MSR_PERF_STATUS) } else { None },
                            })
                        })
                        .collect(),
                    rapl: rapl
                        .iter()
                        .filter_map(|z| Some((z.clone(), read_u64(format!("/sys/class/powercap/{z}/energy_uj"))?)))
                        .collect(),
                    nvme: nvmes.iter().filter_map(|c| nvme_smart(c)).collect(),
                };
                serde_json::to_string(&data).unwrap_or_default()
            }
            "dmi" => {
                let raw = std::fs::read("/sys/firmware/dmi/tables/DMI").unwrap_or_default();
                serde_json::to_string(&raw.iter().map(|b| format!("{b:02x}")).collect::<String>()).unwrap_or_default()
            }
            _ => "null".into(),
        };
        if writeln!(out, "{reply}").and_then(|_| out.flush()).is_err() {
            break;
        }
    }
    std::process::exit(0);
}

// ---------------------------------------------------------------- client side

pub struct HelperClient {
    _child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl HelperClient {
    /// Starts the helper through pkexec. Blocks until the user authenticates.
    pub fn start() -> Result<Self, String> {
        // pkexec runs a host program as root; a Flatpak's binary isn't one.
        let exe = crate::platform::launcher().ok_or("root sensors are not available in the Flatpak version")?;
        let mut child = Command::new("pkexec")
            .arg(exe)
            .arg("--helper")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("pkexec: {e}"))?;
        let stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        stdout.read_line(&mut line).map_err(|e| e.to_string())?;
        if line.trim() != "ready" {
            let _ = child.wait();
            return Err("authentication cancelled or helper failed".into());
        }
        Ok(Self { _child: child, stdin, stdout })
    }

    fn request(&mut self, cmd: &str) -> Option<String> {
        writeln!(self.stdin, "{cmd}").ok()?;
        self.stdin.flush().ok()?;
        let mut line = String::new();
        (self.stdout.read_line(&mut line).ok()? > 0).then_some(line)
    }

    pub fn poll(&mut self) -> Option<HelperData> {
        serde_json::from_str(&self.request("poll")?).ok()
    }

    pub fn dmi(&mut self) -> Option<Vec<u8>> {
        let hex: String = serde_json::from_str(&self.request("dmi")?).ok()?;
        (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()).collect()
    }
}
