# HWLens

A HWiNFO64-style hardware sensor monitor for Linux, written in Rust with egui.

## Features

- **Sensor Status window**: every sensor grouped by device, with **Current / Minimum / Maximum / Average** columns
  - System memory (physical, virtual, page file)
  - CPU: per-core clocks and ratios (P-core/E-core aware), per-thread usage, total/max usage
  - CPU DTS: per-core temperatures, distance to TjMAX, package temperature, thermal throttling
  - CPU power via RAPL (package, IA cores, GT cores, platform). See *Permissions* below
  - Embedded controller / ACPI / Super I/O chips (any hwmon device): temperatures, fans, voltages
  - GPU: Intel (i915/xe) clock, RC6 residency and per-engine usage (Render/3D, Video, Copy… from DRM
    client stats, like `nvtop`); AMD (amdgpu) load, VRAM, temperatures, power
  - Drives: temperatures plus read/write activity, rates and totals
  - Network adapters: totals and current rates
  - CPU C-state residency per core (C0/C1E/C6/C8/C10…), PL1/PL2/PL4 power limits
  - Wi-Fi signal strength (dBm) and link quality
  - Battery: voltage, capacity, charge level, wear level, charge/discharge rate
- Click a group header to collapse it. Double-click a sensor to open its **graph** in its own window
- Right-click a sensor to show its graph, rename it, hide it or reset its stats
- **Reset** button clears Min/Max/Average and the timer
- **CSV logging** in HWiNFO's format (Date, Time, one column per sensor, device names in the last row)
- **System Summary** window: CPU (CPUID, cache, features), GPU, motherboard/BIOS, memory, drives, OS
- **Root sensors** (🔒 button, asks for your password via polkit): a small helper started with `pkexec`
  adds per-thread **effective clocks** and **core VID** (MSRs), **CPU power** (RAPL), full **NVMe S.M.A.R.T.**
  (remaining life, host reads/writes, power-on hours, errors) and **memory module details** (SMBIOS).
  It only answers fixed commands and exits together with HWLens
- **Alerts**: right-click → *Alert Settings…* to set upper/lower limits. Values out of range turn red and
  send a desktop notification
- **System tray**: a HWLens icon (show window, reset, logging, exit) plus right-click → *Show in Tray*
  to put any sensor's live value in the tray, like HWiNFO
- **Plasma widget** (*HWLens Sensors*): shows the sensors you mark with right-click → *Show in Plasma Widget*
- **NVIDIA GPUs** via NVML: temperature, clocks, loads, VRAM, power, fan, PCIe throughput, performance limits
- **Save Report** (HTML or TXT) of the whole System Information tree
- **System Information** window (HWiNFO's main window): tree with CPU, motherboard/BIOS, memory modules,
  PCI bus, video, monitors (EDID), drives and partitions, audio, network, USB and battery
- Start with the system (minimized) and minimize-to-tray on close
- Settings: scan interval (100 ms – 10 s), light/dark theme, font size, hidden sensors, log folder.
  Saved to `~/.config/hwlens/config.json`

## Install

Downloads are on the [Releases](https://github.com/lucianovictor/hwlens/releases) page.

### Arch / CachyOS

From the AUR: `hwlens` (latest release) or `hwlens-git` (latest commit), e.g. `paru -S hwlens`.
Or build from this source tree:

```sh
cd packaging/arch && makepkg -si
```

This installs `/usr/bin/hwlens`, the menu entry and icon, the polkit policy (password asked once per
session, with a HWLens-specific message) and the Plasma widget. If you installed the widget by hand
before, remove that copy: `kpackagetool6 -t Plasma/Applet -r org.hwlens.sensors`.

### AppImage (any distro)

```sh
chmod +x HWLens-*-x86_64.AppImage && ./HWLens-*-x86_64.AppImage
```

Everything works, including root sensors (pkexec shows its generic password prompt). The Plasma widget
is not included; install it from the source tree (see below).

### Binary tarball

```sh
tar xf hwlens-*-x86_64-linux.tar.gz && cd hwlens-*-x86_64-linux
sudo packaging/install-files.sh hwlens / /usr/local
```

### Flatpak

```sh
flatpak install --user HWLens-*-x86_64.flatpak
```

The sandbox limits what HWLens can see: **root sensors are not available** (no effective clocks, core
VID, RAPL power, full NVMe S.M.A.R.T. or memory module details), per-engine GPU usage can't see host
processes, and alert notifications are not sent. Prefer the native package or the AppImage.

## Build & run

```sh
cargo build --release
./target/release/hwlens            # sensor window
./target/release/hwlens --summary  # also open the System Summary
./target/release/hwlens --info     # also open System Information
./target/release/hwlens --minimized
./target/release/hwlens --dump --root   # print sensors including the root helper's (asks password)
./target/release/hwlens --dump     # print all sensors to the terminal
./target/release/hwlens --bench    # time each collector (wall and CPU ms per poll)
```

## Plasma widget

```sh
kpackagetool6 --type Plasma/Applet --install plasmoid/org.hwlens.sensors   # first time
kpackagetool6 --type Plasma/Applet --upgrade plasmoid/org.hwlens.sensors   # after changes
```

Then right-click the panel → *Add Widgets…* → *HWLens Sensors*. HWLens must be running.

## Permissions

CPU power readings (RAPL) are root-only on modern kernels. Either click 🔒 *Root sensors*, or make them
readable for normal users permanently with:

```sh
./install-permissions.sh
```

## License

MIT, see [LICENSE](LICENSE).

## Credits

Icons: [Phosphor Icons](https://phosphoricons.com) (MIT, `assets/fonts/Phosphor-LICENSE-MIT.txt`).
