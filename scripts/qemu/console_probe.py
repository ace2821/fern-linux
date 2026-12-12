#!/usr/bin/env python3
"""Sonda konsoli gościa QEMU (etap 6/7): bootuje Fern Linux z konsolą
szeregową na gnieździe Unix, czeka na autologin root shell, wykonuje
podane komendy i (domyślnie) wyłącza gościa przez `trictl poweroff`.

Użycie:
    scripts/qemu/console_probe.py "trictl status" "ip -brief addr"

    --no-poweroff   nie wysyłaj końcowego `trictl poweroff` (QEMU
                    kończymy wtedy z timeoutu komend / Ctrl+C)
    --screenshot P  przed wyłączeniem: monitor screendump do pliku PPM
    --login-test    zaloguj się w tuigreet (fern/fern) klawiszami monitora
                    i uruchom sesję (trinit --user -> labwc)
    --timeout N     ogólny limit sekund na komendę (domyślnie 30)

Wyjście: transkrypt konsoli na stdout; kod 0, gdy QEMU skończył się
sukcesem (albo gdy --no-poweroff i komendy się wykonały).
Wymaga obrazu z scripts/qemu/build-rootfs.sh (z getty autologin).
"""

import os
import select
import socket
import subprocess
import sys
import re
import time

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
IMG = os.path.join(REPO, "build/vm/fern-linux.img")
KERNEL = os.path.join(REPO, "build/root/boot/vmlinuz-linux")
INITRD = os.path.join(REPO, "build/root/boot/initramfs-linux.img")
SOCK = os.path.join(REPO, "build/vm/console.sock")
MONITOR_SOCK = os.path.join(REPO, "build/vm/monitor.sock")
LOG = os.path.join(REPO, "build/vm/console-probe.log")


def read_until_quiet(sock, first_timeout, quiet=1.2, overall=60.0):
    """Czyta odpowiedź komendy: do promptu shella (`# ` na końcu linii)
    albo do ciszy (gdy komenda nic nie wypisuje)."""
    data = b""
    deadline = time.time() + overall
    sock.settimeout(10.0)
    try:
        while time.time() < deadline:
            chunk = sock.recv(65536)
            if not chunk:
                break
            data += chunk
            if re.search(rb"\[root@[^\]]*\][^\n]*# $", data):
                break
            # Cisza nie kończy komendy (np. sleep w środku polecenia) —
            # kończy ją dopiero prompt albo ogólny limit czasu powyżej.
    except (socket.timeout, TimeoutError):
        pass
    return data


def wait_for_prompt(sock, buffer, timeout=60.0):
    """Czeka na znak zachęty shella (#). Co 2 s ciszy wysyła Enter —
    prompt agetty mógł polecieć przed naszym połączeniem."""
    deadline = time.time() + timeout
    last_data = time.time()
    sock.settimeout(1.0)
    while time.time() < deadline:
        try:
            chunk = sock.recv(65536)
        except (socket.timeout, TimeoutError):
            chunk = b""
        if chunk:
            buffer += chunk
            last_data = time.time()
            if re.search(rb"\[root@[^\]]*\][^\n]*# $", bytes(buffer)):
                return
            continue
        if time.time() - last_data > 2.0:
            try:
                sock.sendall(b"\r\n")
            except OSError:
                pass
            last_data = time.time()
    raise TimeoutError("nie doczekaliśmy się shella gościa (prompt #)")


def monitor_send(command):
    """Wysyła jedną komendę monitora QEMU i czyta odpowiedź."""
    mon = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    mon.settimeout(5)
    mon.connect(MONITOR_SOCK)
    mon.sendall((command + "\n").encode())
    try:
        mon.recv(65536)
    except (socket.timeout, TimeoutError):
        pass
    mon.close()


def login_via_monitor():
    """Wpisuje fern/fern do tuigreet klawiszami PS/2 przez monitor."""
    for word in ("fern", "fern"):
        for char in word:
            monitor_send(f"sendkey {char}")
            time.sleep(0.4)
        monitor_send("sendkey ret")
        time.sleep(2.5)


def main(argv):
    no_poweroff = "--no-poweroff" in argv
    timeout = 60.0
    commands = []
    skip_next = False
    for i, arg in enumerate(argv):
        if skip_next:
            skip_next = False
            continue
        if arg in ("--screenshot", "--timeout"):
            if arg == "--timeout" and i + 1 < len(argv):
                timeout = float(argv[i + 1])
            skip_next = True
            continue
        if arg.startswith("--"):
            continue
        commands.append(arg)
    commands = commands or ["trictl status"]

    for path in (IMG, KERNEL, INITRD):
        if not os.path.isfile(path):
            print(f"brak pliku: {path} — najpierw scripts/qemu/build-rootfs.sh", file=sys.stderr)
            return 2

    screenshot = None
    for i, arg in enumerate(argv):
        if arg == "--screenshot" and i + 1 < len(argv):
            screenshot = argv[i + 1]
    if os.path.exists(SOCK):
        os.unlink(SOCK)
    if os.path.exists(MONITOR_SOCK):
        os.unlink(MONITOR_SOCK)
    os.makedirs(os.path.dirname(SOCK), exist_ok=True)

    qemu = subprocess.Popen(
        [
            "qemu-system-x86_64",
            "-enable-kvm", "-cpu", "host", "-m", "2048",
            "-drive", f"file={IMG},if=virtio,format=raw",
            "-kernel", KERNEL,
            "-initrd", INITRD,
            "-append", "root=/dev/vda rw console=ttyS0 loglevel=7 init=/usr/bin/trinit",
            "-display", "none",
            "-serial", f"unix:{SOCK},server,nowait",
            "-monitor", f"unix:{MONITOR_SOCK},server,nowait",
            "-vga", "std",
            "-nic", "user,model=e1000",
            "-no-reboot",
        ],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )

    buffer = bytearray()
    try:
        # Połączenie z konsolą (QEMU tworzy gniazdo przy starcie).
        deadline = time.time() + 30
        sock = None
        while time.time() < deadline:
            try:
                sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                sock.connect(SOCK)
                break
            except OSError:
                if sock:
                    sock.close()
                sock = None
                time.sleep(0.3)
        if sock is None:
            raise TimeoutError("nie mogę połączyć się z konsolą QEMU")

        wait_for_prompt(sock, buffer)
        print("--- shell gościa gotowy ---", flush=True)

        if "--login-test" in argv:
            print("--- logowanie przez tuigreet (monitor sendkey) ---", flush=True)
            time.sleep(6)
            login_via_monitor()
            time.sleep(6)

        for command in commands:
            print(f"$ {command}", flush=True)
            sock.sendall((command + "\r\n").encode())
            out = read_until_quiet(sock, timeout, overall=timeout)
            buffer += out
            sys.stdout.write(out.decode(errors="replace"))
            sys.stdout.flush()

        if screenshot:
            try:
                mon = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                mon.settimeout(5)
                mon.connect(MONITOR_SOCK)
                mon.sendall(f"screendump {screenshot}\n".encode())
                time.sleep(1.5)
                mon.close()
                print(f"--- zrzut ekranu: {screenshot} ---", flush=True)
            except OSError as error:
                print(f"UWAGA: screendump nieudany: {error}", file=sys.stderr)

        if not no_poweroff:
            print("$ trictl poweroff", flush=True)
            sock.sendall(b"trictl poweroff\r\n")
            out = read_until_quiet(sock, 10.0, overall=30.0)
            buffer += out
            sys.stdout.write(out.decode(errors="replace"))
            sys.stdout.flush()
        sock.close()
    finally:
        try:
            code = qemu.wait(timeout=30)
        except subprocess.TimeoutExpired:
            qemu.terminate()
            try:
                code = qemu.wait(timeout=10)
            except subprocess.TimeoutExpired:
                qemu.kill()
                code = qemu.wait()
        with open(LOG, "wb") as handle:
            handle.write(bytes(buffer))

    print(f"--- QEMU zakończył się z kodem {code}; transkrypt: {LOG} ---")
    return 0 if code == 0 else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
