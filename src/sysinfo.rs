//! "System Information" tree (HWiNFO's main window): devices on the left,
//! Feature / Description table on the right.

use crate::collect::util::*;
use crate::collect::{gpu, storage};
use crate::summary::Summary;
use std::path::Path;

pub struct Node {
    pub label: String,
    pub icon: &'static str,
    /// (feature, description). A feature starting with '#' is a section header.
    pub props: Vec<(String, String)>,
    pub children: Vec<Node>,
}

impl Node {
    fn new(icon: &'static str, label: impl Into<String>) -> Self {
        Self { label: label.into(), icon, props: Vec::new(), children: Vec::new() }
    }
    fn p(&mut self, k: &str, v: impl Into<String>) {
        let v = v.into();
        if !v.trim().is_empty() {
            self.props.push((k.into(), v));
        }
    }
    fn section(&mut self, title: &str) {
        self.props.push((format!("#{title}"), String::new()));
    }
}

// ------------------------------------------------------------------ SMBIOS

struct Smbios<'a> {
    kind: u8,
    data: &'a [u8],
    strings: Vec<&'a [u8]>,
}

impl Smbios<'_> {
    fn u8(&self, off: usize) -> Option<u8> {
        self.data.get(off).copied()
    }
    fn u16(&self, off: usize) -> Option<u16> {
        Some(u16::from_le_bytes([*self.data.get(off)?, *self.data.get(off + 1)?]))
    }
    fn u32(&self, off: usize) -> Option<u32> {
        Some(u32::from_le_bytes(self.data.get(off..off + 4)?.try_into().ok()?))
    }
    fn s(&self, off: usize) -> String {
        let i = self.u8(off).unwrap_or(0) as usize;
        if i == 0 {
            return String::new();
        }
        self.strings.get(i - 1).map(|b| String::from_utf8_lossy(b).trim().to_string()).unwrap_or_default()
    }
}

fn parse_smbios(raw: &[u8]) -> Vec<Smbios<'_>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= raw.len() {
        let kind = raw[i];
        let len = raw[i + 1] as usize;
        if len < 4 || i + len > raw.len() {
            break;
        }
        let data = &raw[i..i + len];
        let mut j = i + len;
        let mut strings = Vec::new();
        // String set: NUL-terminated strings ended by an extra NUL. A structure without
        // strings is followed by two NULs (e.g. type 16, right before the memory devices).
        if raw.get(j) == Some(&0) {
            j += 2;
        } else {
            loop {
                let start = j;
                while j < raw.len() && raw[j] != 0 {
                    j += 1;
                }
                if j >= raw.len() {
                    break;
                }
                strings.push(&raw[start..j]);
                j += 1;
                if raw.get(j) == Some(&0) {
                    j += 1;
                    break;
                }
            }
        }
        out.push(Smbios { kind, data, strings });
        if kind == 127 {
            break;
        }
        i = j;
    }
    out
}

fn mem_type(t: u8) -> &'static str {
    match t {
        0x12 => "DDR",
        0x13 => "DDR2",
        0x18 => "DDR3",
        0x1A => "DDR4",
        0x1B => "LPDDR",
        0x1C => "LPDDR2",
        0x1D => "LPDDR3",
        0x1E => "LPDDR4",
        0x22 => "DDR5",
        0x23 => "LPDDR5",
        _ => "Unknown",
    }
}

fn form_factor(f: u8) -> &'static str {
    match f {
        0x09 => "DIMM",
        0x0B => "Row of chips (soldered)",
        0x0D => "SO-DIMM",
        0x0F => "FB-DIMM",
        0x10 => "Die",
        _ => "Other",
    }
}

fn memory_node(dmi: Option<&[u8]>, total_gb: f64) -> Node {
    let mut n = Node::new("🧠", "Memory");
    n.p("Total Memory Size", format!("{total_gb:.1} GB (usable)"));
    let Some(raw) = dmi else {
        n.p("Modules", "Start the root helper (🔒 Root sensors) to read module details");
        return n;
    };
    let tables = parse_smbios(raw);
    if let Some(arr) = tables.iter().find(|t| t.kind == 16) {
        if let Some(kb) = arr.u32(0x07).filter(|v| *v != 0x8000_0000) {
            n.p("Maximum Supported Memory Size", format!("{} GB", kb / 1048576));
        }
        if let Some(slots) = arr.u16(0x0D) {
            n.p("Memory Slots", slots.to_string());
        }
    }
    for t in tables.iter().filter(|t| t.kind == 17) {
        let size_mb = match t.u16(0x0C) {
            Some(0) | None => continue, // empty slot
            Some(0x7FFF) => t.u32(0x1C).unwrap_or(0) as u64,
            Some(v) if v & 0x8000 != 0 => u64::from(v & 0x7FFF) / 1024,
            Some(v) => u64::from(v),
        };
        let locator = t.s(0x10);
        let mut m = Node::new("▬", format!("Row: {} - {} GB {}", locator, size_mb / 1024, mem_type(t.u8(0x12).unwrap_or(0))));
        m.section("Module");
        m.p("Location", format!("{} / {}", t.s(0x11), locator));
        m.p("Module Size", format!("{} GB", size_mb as f64 / 1024.0));
        m.p("Memory Type", mem_type(t.u8(0x12).unwrap_or(0)));
        m.p("Form Factor", form_factor(t.u8(0x0E).unwrap_or(0)));
        m.p("Manufacturer", t.s(0x17));
        m.p("Part Number", t.s(0x1A));
        if let Some(w) = t.u16(0x0A) {
            m.p("Data Width", format!("{w} bits"));
        }
        if let Some(r) = t.u8(0x1B).map(|a| a & 0x0F).filter(|r| *r != 0) {
            m.p("Ranks", r.to_string());
        }
        m.section("Speed");
        if let Some(sp) = t.u16(0x15).filter(|v| *v != 0) {
            m.p("Maximum Speed", format!("{sp} MT/s"));
        }
        if let Some(sp) = t.u16(0x20).filter(|v| *v != 0) {
            m.p("Configured Speed", format!("{sp} MT/s ({:.1} MHz clock)", f64::from(sp) / 2.0));
        }
        if let Some(mv) = t.u16(0x26).filter(|v| *v != 0) {
            m.p("Configured Voltage", format!("{:.3} V", f64::from(mv) / 1000.0));
        }
        n.children.push(m);
    }
    n
}

// ------------------------------------------------------------------ EDID

fn edid_node(name: &str, edid: &[u8]) -> Option<Node> {
    if edid.len() < 128 || edid[0..8] != [0, 255, 255, 255, 255, 255, 255, 0] {
        return None;
    }
    let mfg = u16::from_be_bytes([edid[8], edid[9]]);
    let letter = |s: u16| (((mfg >> s) & 0x1F) as u8 + b'A' - 1) as char;
    let vendor: String = [letter(10), letter(5), letter(0)].iter().collect();
    let product = u16::from_le_bytes([edid[10], edid[11]]);
    let mut model = String::new();
    for d in (54..126).step_by(18) {
        if edid[d] == 0 && edid[d + 1] == 0 && edid[d + 3] == 0xFC {
            model = String::from_utf8_lossy(&edid[d + 5..d + 18]).trim_end_matches(['\n', ' ', '\0']).trim().to_string();
        }
    }
    let label = if model.is_empty() { format!("{vendor} {product:04X}") } else { model.clone() };
    let mut n = Node::new("🖵", format!("{label} [{name}]"));
    n.section("Monitor");
    n.p("Monitor Name", label);
    n.p("Manufacturer ID", vendor);
    n.p("Product ID", format!("{product:04X}"));
    n.p("Connector", name.to_string());
    if edid[17] > 0 {
        n.p("Date Of Manufacture", format!("Week {}, {}", edid[16], 1990 + u32::from(edid[17])));
    }
    n.p("EDID Version", format!("{}.{}", edid[18], edid[19]));
    let (w, h) = (f64::from(edid[21]), f64::from(edid[22]));
    if w > 0.0 && h > 0.0 {
        n.p("Max. Visible Display Size", format!("{w} cm x {h} cm ({:.1}\")", (w * w + h * h).sqrt() / 2.54));
    }
    let d = &edid[54..72];
    let clock = u32::from(u16::from_le_bytes([d[0], d[1]])) * 10_000;
    if clock > 0 {
        let ha = u32::from(d[2]) | (u32::from(d[4] & 0xF0) << 4);
        let hb = u32::from(d[3]) | (u32::from(d[4] & 0x0F) << 8);
        let va = u32::from(d[5]) | (u32::from(d[7] & 0xF0) << 4);
        let vb = u32::from(d[6]) | (u32::from(d[7] & 0x0F) << 8);
        let total = (ha + hb) * (va + vb);
        n.section("Preferred Mode");
        if total > 0 {
            let hz = f64::from(clock) / f64::from(total);
            n.p("Resolution", format!("{ha} x {va} @ {hz:.0} Hz"));
        } else {
            n.p("Resolution", format!("{ha} x {va}"));
        }
        n.p("Pixel Clock", format!("{:.2} MHz", f64::from(clock) / 1e6));
    }
    Some(n)
}

// ------------------------------------------------------------------ PCI / USB

fn pci_class(class: u32) -> &'static str {
    match class >> 8 {
        0x0100 => "SCSI Controller",
        0x0101 => "IDE Controller",
        0x0104 => "RAID Controller",
        0x0106 => "SATA Controller",
        0x0108 => "NVMe Controller",
        0x0200 => "Ethernet Controller",
        0x0280 => "Network Controller",
        0x0300 => "VGA Compatible Controller",
        0x0302 => "3D Controller",
        0x0380 => "Display Controller",
        0x0401 => "Audio Device",
        0x0403 => "Audio Device (HD Audio)",
        0x0480 => "Multimedia Controller",
        0x0500 => "RAM Memory",
        0x0580 => "Memory Controller",
        0x0600 => "Host Bridge",
        0x0601 => "ISA Bridge (LPC/eSPI)",
        0x0604 => "PCI-to-PCI Bridge",
        0x0680 => "Bridge",
        0x0700 => "Serial Controller",
        0x0780 => "Communication Controller",
        0x0880 => "System Peripheral",
        0x0C03 => "USB Controller",
        0x0C05 => "SMBus Controller",
        0x0C80 => "Serial Bus Controller",
        0x1180 => "Signal Processing Controller",
        c if c >> 8 == 0x01 => "Storage Controller",
        c if c >> 8 == 0x02 => "Network Controller",
        c if c >> 8 == 0x03 => "Display Controller",
        c if c >> 8 == 0x04 => "Multimedia Controller",
        c if c >> 8 == 0x06 => "Bridge",
        c if c >> 8 == 0x0C => "Serial Bus Controller",
        _ => "Other Device",
    }
}

fn pci_node(dev: &Path) -> Node {
    let addr = file_name(dev);
    let class = read_str(dev.join("class")).and_then(|c| u32::from_str_radix(c.trim_start_matches("0x"), 16).ok()).unwrap_or(0);
    let name = pci_name(dev).unwrap_or_else(|| addr.clone());
    let mut n = Node::new("🔌", name.clone());
    n.section("PCI Device");
    n.p("Device Name", name);
    n.p("Device Class", pci_class(class));
    n.p("Bus Address", addr);
    let hex = |f: &str| read_str(dev.join(f)).unwrap_or_default().trim_start_matches("0x").to_uppercase();
    n.p("Vendor / Device ID", format!("{} / {}", hex("vendor"), hex("device")));
    n.p("Subsystem ID", format!("{} / {}", hex("subsystem_vendor"), hex("subsystem_device")));
    n.p("Revision", hex("revision"));
    if let Ok(drv) = std::fs::read_link(dev.join("driver")) {
        n.p("Kernel Driver", file_name(&drv));
    }
    if let (Some(s), Some(w)) = (read_str(dev.join("current_link_speed")), read_str(dev.join("current_link_width"))) {
        let max = format!(
            "{} x{}",
            read_str(dev.join("max_link_speed")).unwrap_or_default(),
            read_str(dev.join("max_link_width")).unwrap_or_default()
        );
        n.p("PCIe Link (current)", format!("{s} x{w}"));
        n.p("PCIe Link (maximum)", max);
    }
    n
}

fn usb_nodes() -> Vec<Node> {
    let mut v = Vec::new();
    for d in list_dir("/sys/bus/usb/devices") {
        let Some(vid) = read_str(d.join("idVendor")) else { continue };
        let pid = read_str(d.join("idProduct")).unwrap_or_default();
        let product = read_str(d.join("product")).unwrap_or_else(|| format!("USB Device {vid}:{pid}"));
        let mut n = Node::new("🔌", product.clone());
        n.section("USB Device");
        n.p("Product", product);
        n.p("Manufacturer", read_str(d.join("manufacturer")).unwrap_or_default());
        n.p("Vendor / Product ID", format!("{} / {}", vid.to_uppercase(), pid.to_uppercase()));
        n.p("USB Version", read_str(d.join("version")).unwrap_or_default());
        if let Some(sp) = read_str(d.join("speed")) {
            n.p(
                "Speed",
                match sp.as_str() {
                    "1.5" => "Low Speed (1.5 Mbit/s)".into(),
                    "12" => "Full Speed (12 Mbit/s)".into(),
                    "480" => "High Speed (480 Mbit/s)".into(),
                    "5000" => "SuperSpeed (5 Gbit/s)".into(),
                    "10000" => "SuperSpeed+ (10 Gbit/s)".into(),
                    "20000" => "SuperSpeed+ (20 Gbit/s)".into(),
                    s => format!("{s} Mbit/s"),
                },
            );
        }
        n.p("Port", file_name(&d));
        if let Some(ma) = read_str(d.join("bMaxPower")) {
            n.p("Max Power", ma);
        }
        v.push(n);
    }
    v
}

// ------------------------------------------------------------------ tree

pub fn gather(dmi: Option<&[u8]>, nvidia: &[String]) -> Node {
    let sm = Summary::gather();
    let mut root = Node::new("🖥", read_str("/proc/sys/kernel/hostname").unwrap_or_else(|| "Computer".into()));
    root.section("Computer");
    root.p("Computer Name", root.label.clone());
    root.p("Computer Brand Name", sm.system.clone());
    root.section("Operating System");
    root.p("Operating System", sm.os.clone());
    root.p("Kernel", sm.kernel.clone());
    root.p("Desktop", sm.desktop.clone());
    if let Some(up) = read_str("/proc/uptime").and_then(|u| u.split_whitespace().next()?.parse::<f64>().ok()) {
        let s = up as u64;
        root.p("Uptime", format!("{}d {}h {}m", s / 86400, (s / 3600) % 24, (s / 60) % 60));
    }

    // CPU
    let mut cpus = Node::new("🔲", "Central Processor(s)");
    let mut cpu = Node::new("🔲", sm.cpu_name.clone());
    cpu.section("General Information");
    cpu.p("Processor Name", sm.cpu_name.clone());
    cpu.p("Original Processor Name", sm.cpu_raw.clone());
    cpu.p("Vendor", sm.vendor.clone());
    cpu.p("CPUID", sm.family_model.clone());
    cpu.p("Microcode Update Revision", sm.microcode.clone());
    cpu.p("Number of Cores", sm.cores.clone());
    cpu.p("Number of Logical CPUs", sm.threads.to_string());
    cpu.section("Clocks");
    let mhz = |v: Option<f64>| v.map(|v| format!("{v:.0} MHz")).unwrap_or_default();
    cpu.p("Base Clock", mhz(sm.base_mhz));
    cpu.p("Maximum Turbo Clock", mhz(sm.max_mhz));
    cpu.p("Minimum Clock", mhz(sm.min_mhz));
    cpu.section("Cache");
    for c in &sm.caches {
        cpu.p(&format!("L{}{} Cache", c.level, c.kind), format!("{} x {}", c.count, c.size));
    }
    cpu.section("Instruction Set Extensions");
    for (name, has) in &sm.features {
        cpu.p(name, if *has { "Supported" } else { "Not Supported" });
    }
    cpus.children.push(cpu);
    root.children.push(cpus);

    // Motherboard
    let mut mb = Node::new("🟩", "Motherboard");
    mb.section("Motherboard");
    mb.p("Computer Brand Name", sm.system.clone());
    mb.p("Motherboard Model", sm.board.clone());
    mb.p("Motherboard Chipset", sm.chipset.clone());
    mb.section("BIOS");
    mb.p("BIOS", sm.bios.clone());
    mb.p("BIOS Date", sm.bios_date.clone());
    mb.p("Boot Mode", if Path::new("/sys/firmware/efi").exists() { "UEFI" } else { "Legacy BIOS" });
    if let Some(sb) = read_u64("/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c")
        .or_else(|| std::fs::read("/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c").ok().and_then(|b| b.last().map(|v| u64::from(*v))))
    {
        mb.p("Secure Boot", if sb == 1 { "Enabled" } else { "Disabled" });
    }
    root.children.push(mb);

    root.children.push(memory_node(dmi, sm.mem_total_gb));

    // Bus
    let mut bus = Node::new("🚌", "Bus");
    let mut pci = Node::new("🚌", "PCI Bus");
    for d in list_dir("/sys/bus/pci/devices") {
        pci.children.push(pci_node(&d));
    }
    pci.p("Devices", pci.children.len().to_string());
    bus.children.push(pci);
    root.children.push(bus);

    // Video
    let mut video = Node::new("🎮", "Video Adapter");
    for g in gpu::list_gpus() {
        let mut n = pci_node(&g.dev);
        n.icon = "🎮";
        n.label = g.name.clone();
        if let Some(v) = read_f64(g.dev.join("mem_info_vram_total")) {
            n.p("Video Memory", format!("{:.0} MB", v / 1048576.0));
        }
        if let Some(m) = read_f64(g.card.join("gt_RP0_freq_mhz")) {
            n.p("Maximum GPU Clock", format!("{m:.0} MHz"));
        }
        if let Some(m) = read_f64(g.card.join("gt_RPn_freq_mhz")) {
            n.p("Minimum GPU Clock", format!("{m:.0} MHz"));
        }
        video.children.push(n);
    }
    for name in nvidia {
        let mut n = Node::new("🎮", name.clone());
        n.p("Device Name", name.clone());
        n.p("Source", "NVIDIA Management Library (NVML)");
        video.children.push(n);
    }
    root.children.push(video);

    // Monitors
    let mut mon = Node::new("🖵", "Monitor");
    for c in list_dir("/sys/class/drm") {
        let name = file_name(&c);
        if !name.contains('-') || read_str(c.join("status")).as_deref() != Some("connected") {
            continue;
        }
        let edid = std::fs::read(c.join("edid")).unwrap_or_default();
        let conn = name.split_once('-').map(|(_, r)| r.to_string()).unwrap_or(name);
        if let Some(n) = edid_node(&conn, &edid) {
            mon.children.push(n);
        }
    }
    root.children.push(mon);

    // Drives
    let mut drives = Node::new("💾", "Drives");
    for d in storage::list_drives() {
        let b = Path::new("/sys/block").join(&d.dev);
        let mut n = Node::new("💾", d.model.clone());
        n.section("Drive");
        n.p("Drive Model", d.model.clone());
        n.p("Device", format!("/dev/{}", d.dev));
        if let Some(sz) = read_f64(b.join("size")) {
            n.p("Drive Capacity", format!("{:.1} GB ({:.0} sectors)", sz * 512.0 / 1e9, sz));
        }
        n.p("Firmware Revision", read_str(b.join("device/firmware_rev")).or_else(|| read_str(b.join("device/rev"))).unwrap_or_default());
        n.p("Media Rotation", if read_u64(b.join("queue/rotational")) == Some(1) { "HDD (rotational)" } else { "SSD" });
        n.p("Logical / Physical Sector", format!(
            "{} / {} bytes",
            read_str(b.join("queue/logical_block_size")).unwrap_or_default(),
            read_str(b.join("queue/physical_block_size")).unwrap_or_default()
        ));
        if let Some(ctrl) = &d.ctrl {
            let c = Path::new("/sys/class/nvme").join(ctrl);
            n.section("NVMe");
            n.p("Transport", read_str(c.join("transport")).unwrap_or_default());
            n.p("Queue Count", read_str(c.join("queue_count")).unwrap_or_default());
            if let Ok(pci) = std::fs::canonicalize(c.join("device"))
                && let (Some(s), Some(w)) = (read_str(pci.join("current_link_speed")), read_str(pci.join("current_link_width")))
            {
                n.p("PCIe Link", format!("{s} x{w}"));
            }
        }
        let parts: Vec<String> = list_dir(&b).iter().map(|p| file_name(p)).filter(|p| p.starts_with(&d.dev)).collect();
        if !parts.is_empty() {
            n.section("Partitions");
            for p in parts {
                let sz = read_f64(b.join(&p).join("size")).unwrap_or(0.0) * 512.0 / 1e9;
                n.p(&p, format!("{sz:.1} GB"));
            }
        }
        drives.children.push(n);
    }
    root.children.push(drives);

    // Audio
    let mut audio = Node::new("🔊", "Audio");
    for line in std::fs::read_to_string("/proc/asound/cards").unwrap_or_default().lines() {
        if let Some((idx, rest)) = line.trim_start().split_once(' ')
            && idx.parse::<u32>().is_ok()
        {
            let name = rest.split_once("]: ").map(|(_, r)| r.trim()).unwrap_or(rest).to_string();
            let mut n = Node::new("🔊", name.clone());
            n.p("Sound Card", name);
            n.p("Card Index", idx);
            if let Ok(d) = std::fs::canonicalize(format!("/sys/class/sound/card{idx}/device"))
                && d.join("vendor").exists()
            {
                n.p("Controller", pci_name(&d).unwrap_or_default());
            }
            let codecs: Vec<String> = list_dir(format!("/proc/asound/card{idx}"))
                .iter()
                .filter(|p| file_name(p).starts_with("codec#"))
                .filter_map(|p| std::fs::read_to_string(p).ok()?.lines().next().map(|l| l.trim_start_matches("Codec: ").to_string()))
                .collect();
            for c in codecs {
                n.p("Codec", c);
            }
            audio.children.push(n);
        }
    }
    root.children.push(audio);

    // Network
    let mut net = Node::new("🌐", "Network");
    for p in list_dir("/sys/class/net").into_iter().filter(|p| p.join("device").exists()) {
        let iface = file_name(&p);
        let dev = std::fs::canonicalize(p.join("device")).unwrap_or_default();
        let name = pci_name(&dev).unwrap_or_else(|| iface.clone());
        let mut n = Node::new("🌐", name.clone());
        n.p("Network Card", name);
        n.p("Interface", iface.clone());
        n.p("Type", if p.join("wireless").exists() || p.join("phy80211").exists() { "Wireless" } else { "Ethernet" });
        if let Ok(drv) = std::fs::read_link(p.join("device/driver")) {
            n.p("Driver", file_name(&drv));
        }
        n.p("State", read_str(p.join("operstate")).unwrap_or_default());
        if let Some(sp) = read_str(p.join("speed")).filter(|s| !s.starts_with('-')) {
            n.p("Link Speed", format!("{sp} Mbit/s"));
        }
        n.p("MTU", read_str(p.join("mtu")).unwrap_or_default());
        net.children.push(n);
    }
    root.children.push(net);

    // Ports
    let mut ports = Node::new("🔌", "Ports");
    let mut usb = Node::new("🔌", "USB");
    usb.children = usb_nodes();
    ports.children.push(usb);
    root.children.push(ports);

    // Battery
    let bats: Vec<_> = list_dir("/sys/class/power_supply")
        .into_iter()
        .filter(|p| read_str(p.join("type")).as_deref() == Some("Battery") && read_str(p.join("scope")).as_deref() != Some("Device"))
        .collect();
    if !bats.is_empty() {
        let mut bnode = Node::new("🔋", "Battery");
        for b in bats {
            let model = read_str(b.join("model_name")).unwrap_or_else(|| file_name(&b));
            let mut n = Node::new("🔋", model.clone());
            n.p("Battery Name", model);
            n.p("Manufacturer", read_str(b.join("manufacturer")).unwrap_or_default());
            n.p("Chemistry", read_str(b.join("technology")).unwrap_or_default());
            let wh = |f: &str| read_f64(b.join(f)).map(|v| format!("{:.2} Wh", v / 1e6)).unwrap_or_default();
            n.p("Designed Capacity", wh("energy_full_design"));
            n.p("Full Charged Capacity", wh("energy_full"));
            n.p("Cycle Count", read_str(b.join("cycle_count")).unwrap_or_default());
            n.p("Status", read_str(b.join("status")).unwrap_or_default());
            if let Some(t) = read_str(b.join("charge_control_end_threshold")) {
                n.p("Charge Limit", format!("{t} %"));
            }
            bnode.children.push(n);
        }
        root.children.push(bnode);
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smbios_type17() {
        // Type 16 (memory array) has no strings: its string set is just two NULs.
        let mut t = vec![0u8; 0x17];
        t[0] = 16;
        t[1] = 0x17;
        t[0x0D..0x0F].copy_from_slice(&2u16.to_le_bytes());
        t.extend_from_slice(&[0, 0]);
        // Minimal type 17 (len 0x28) + strings "DIMM A", "BANK 0", "Samsung", "M471"
        let start = t.len();
        t.resize(start + 0x28, 0);
        let t17 = &mut t[start..];
        t17[0] = 17;
        t17[1] = 0x28;
        t17[0x0C..0x0E].copy_from_slice(&8192u16.to_le_bytes());
        t17[0x0E] = 0x0D;
        t17[0x10] = 1;
        t17[0x11] = 2;
        t17[0x12] = 0x1A;
        t17[0x15..0x17].copy_from_slice(&3200u16.to_le_bytes());
        t17[0x17] = 3;
        t17[0x1A] = 4;
        t.extend_from_slice(b"DIMM A\0BANK 0\0Samsung\0M471\0\0");
        t.extend_from_slice(&[127, 4, 0, 0, 0, 0]);
        let n = memory_node(Some(&t), 8.0);
        assert_eq!(n.children.len(), 1);
        assert_eq!(n.children[0].label, "Row: DIMM A - 8 GB DDR4");
        assert!(n.children[0].props.iter().any(|(k, v)| k == "Form Factor" && v == "SO-DIMM"));
        assert!(n.children[0].props.iter().any(|(k, v)| k == "Manufacturer" && v == "Samsung"));
        assert!(n.props.iter().any(|(k, v)| k == "Memory Slots" && v == "2"));
    }
}

// ------------------------------------------------------------------ reports

fn text_node(out: &mut String, n: &Node, depth: usize) {
    let pad = "  ".repeat(depth);
    out.push_str(&format!("{pad}{}\n", n.label));
    let width = n.props.iter().filter(|(k, _)| !k.starts_with('#')).map(|(k, _)| k.chars().count()).max().unwrap_or(0);
    for (k, v) in &n.props {
        match k.strip_prefix('#') {
            Some(title) => out.push_str(&format!("{pad}  [{title}]\n")),
            None => out.push_str(&format!("{pad}    {k:<width$}  {v}\n")),
        }
    }
    if !n.props.is_empty() {
        out.push('\n');
    }
    for c in &n.children {
        text_node(out, c, depth + 1);
    }
}

/// Plain-text report of the whole tree.
pub fn to_text(root: &Node) -> String {
    let mut s = format!(
        "HWLens System Report\nGenerated {}\n{}\n\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        "=".repeat(60)
    );
    text_node(&mut s, root, 0);
    s
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn html_node(out: &mut String, n: &Node, depth: usize) {
    let h = (depth + 2).min(6);
    out.push_str(&format!("<section><h{h}>{} {}</h{h}>\n", n.icon, esc(&n.label)));
    if !n.props.is_empty() {
        out.push_str("<table>\n");
        for (k, v) in &n.props {
            match k.strip_prefix('#') {
                Some(t) => out.push_str(&format!("<tr class=sec><th colspan=2>{}</th></tr>\n", esc(t))),
                None => {
                    let cls = match v.as_str() {
                        "Supported" => " class=yes",
                        "Not Supported" => " class=no",
                        _ => "",
                    };
                    out.push_str(&format!("<tr><td>{}</td><td{cls}>{}</td></tr>\n", esc(k), esc(v)));
                }
            }
        }
        out.push_str("</table>\n");
    }
    for c in &n.children {
        html_node(out, c, depth + 1);
    }
    out.push_str("</section>\n");
}

/// Self-contained HTML report of the whole tree.
pub fn to_html(root: &Node) -> String {
    let mut s = String::from(
        "<!DOCTYPE html><html><head><meta charset=utf-8><title>HWLens System Report</title><style>\
         body{font:14px system-ui,sans-serif;margin:2em auto;max-width:960px;color:#1e293b;background:#f8fafc}\
         h1{color:#1d4ed8}section section{margin-left:1.2em}\
         table{border-collapse:collapse;width:100%;margin:.4em 0 1em;background:#fff;box-shadow:0 1px 2px #0002}\
         td,th{padding:3px 10px;border-bottom:1px solid #e2e8f0;text-align:left;vertical-align:top}\
         td:first-child{width:38%;color:#475569}tr.sec th{background:#dbeafe}\
         .yes{color:#15803d}.no{color:#94a3b8}</style></head><body>",
    );
    s.push_str(&format!(
        "<h1>HWLens System Report</h1><p>Generated {}</p>",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
    ));
    html_node(&mut s, root, 0);
    s.push_str("</body></html>\n");
    s
}

#[cfg(test)]
mod report_tests {
    use super::*;

    #[test]
    fn reports_escape_and_nest() {
        let mut root = Node::new("🖥", "pc");
        root.section("General");
        root.p("Name", "<x>");
        root.children.push(Node::new("🔲", "CPU"));
        let t = to_text(&root);
        assert!(t.contains("  [General]") && t.contains("Name  <x>") && t.contains("\n  CPU\n"));
        let h = to_html(&root);
        assert!(h.contains("&lt;x&gt;") && h.contains("<h3>🔲 CPU</h3>"));
    }
}
