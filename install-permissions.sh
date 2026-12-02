#!/bin/sh
# Makes the Intel RAPL energy counters readable by normal users so HWLens can show
# CPU Package / IA Cores / GT Cores power without running as root.
# (The kernel made them root-only in 2020 because of the PLATYPUS side-channel attack;
# re-enabling read access is a trade-off you accept on a personal machine.)
set -e
RULE=/etc/tmpfiles.d/hwlens-rapl.conf
echo "Writing $RULE (needs sudo)"
sudo tee "$RULE" >/dev/null <<'CONF'
z /sys/class/powercap/intel-rapl:*/energy_uj 0444 root root -
z /sys/class/powercap/intel-rapl:*:*/energy_uj 0444 root root -
CONF
sudo systemd-tmpfiles --create "$RULE"
echo "Done. Restart HWLens."
