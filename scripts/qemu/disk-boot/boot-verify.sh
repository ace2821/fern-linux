#!/bin/bash
# Weryfikacja bootu z dysku (faza 4 bootloadera, bramki 4a/4b).
#
# Uruchamiana jako usługa TriNita po mount-fstab. Dowodzi, że system
# wystartował z bootloadera na ESP (bez -kernel/-append QEMU): wypisuje
# /proc/cmdline, obecność /sys/firmware/efi, zamontowane subwoluminy
# (findmnt) i plik testowy w /home. Wynik idzie na ttyS0 (serial.log)
# i do /home/fern/boot-verify.log, na końcu maszyna się wyłącza.
set -u
# /home (subwolumin @home) musi być zamontowane zanim zapiszemy log.
for i in $(seq 1 60); do findmnt -M /home >/dev/null 2>&1 && break; sleep 1; done
LOG=/home/fern/boot-verify.log
if [ -c /dev/ttyS0 ] && [ -w /dev/ttyS0 ]; then
    exec > >(tee -a "$LOG" > /dev/ttyS0) 2>&1
else
    exec >>"$LOG" 2>&1
fi
echo "=== BOOT VERIFY START ==="
echo "cmdline: $(cat /proc/cmdline)"
if [ -d /sys/firmware/efi ]; then
    echo "efi: yes"
else
    echo "efi: NO"
fi
echo "--- findmnt (btrfs/vfat) ---"
findmnt -R / -o TARGET,SOURCE,FSTYPE,OPTIONS | grep -E "TARGET|btrfs|vfat" || true
echo "--- pliki ---"
echo "home: $(cat /home/fern/plik-testowy 2>&1)"
echo "TESTFILE: $(cat /etc/TESTFILE 2>&1)"
echo "=== BOOT VERIFY END ==="
sync
trictl poweroff || true
sleep 3
