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
    --iso           bootuj ISO z build/vm zamiast obrazu dysku
                      (dysk instalacyjny: build/vm/install.img)
    --greeter-screenshot P
                    zrzut ekranu greeterze tuigreet PRZED logowaniem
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
KERNEL = os.path.join(REPO, "build/root/boot/vmlinuz-linux-zen")
INITRD = os.path.join(REPO, "build/root/boot/initramfs-linux-zen.img")
SOCK = os.path.join(REPO, "build/vm/console.sock")
MONITOR_SOCK = os.path.join(REPO, "build/vm/monitor.sock")
LOG = os.path.join(REPO, "build/vm/console-probe.log")


def strip_ansi(data):
    return re.sub(rb"\x1b\[[0-9;]*[A-Za-z]", b"", data)


def read_until_quiet(sock, first_timeout, quiet=1.2, overall=60.0, echo=None):
    """Czyta odpowiedź komendy do markera __PROBE_END__ (osobna komenda
    printf wysłana po komendzie; shell wykonuje ją dopiero po jej końcu,
    a echo wpisywanych znaków nie zawiera markera w postaci ciągłej)."""
    data = b""
    deadline = time.time() + overall
    sock.settimeout(10.0)
    while time.time() < deadline:
        try:
            chunk = sock.recv(65536)
        except (socket.timeout, TimeoutError):
            continue
        if not chunk:
            break
        data += chunk
        if b"__PROBE_END__" in strip_ansi(data):
            break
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
            if re.search(rb"root@[^\s]*[^\n]*# $", strip_ansi(bytes(buffer))):
                return
            continue
        if time.time() - last_data > 2.0:
            try:
                sock.sendall(b"\r\n")
            except OSError:
                pass
            last_data = time.time()
    raise TimeoutError("nie doczekaliśmy się shella gościa (prompt #)")


def read_until_marker(sock, buffer, marker, timeout=30.0):
    """Czyta konsolę do wystąpienia markera, co 2 s ciszy wysyłając Enter."""
    start = len(buffer)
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
            if marker in bytes(buffer[start:]):
                return
            continue
        if time.time() - last_data > 2.0:
            try:
                sock.sendall(b"\r\n")
            except OSError:
                pass
            last_data = time.time()
    raise TimeoutError(f"nie doczekaliśmy się markera {marker!r}")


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
        if arg in ("--screenshot", "--greeter-screenshot", "--timeout"):
            if arg == "--timeout" and i + 1 < len(argv):
                timeout = float(argv[i + 1])
            skip_next = True
            continue
        if arg.startswith("--"):
            continue
        commands.append(arg)
    commands = commands or ["trictl status"]

    iso_mode = "--iso" in argv
    if iso_mode:
        import glob as _glob
        candidates = sorted(_glob.glob(os.path.join(REPO, "build/vm/fern-linux-*-x86_64.iso")))
        if not candidates:
            print("brak ISO w build/vm — najpierw scripts/qemu/build-iso.sh", file=sys.stderr)
            return 2
        iso_path = max(candidates, key=os.path.getmtime)
        install_disk = os.path.join(REPO, "build/vm/install.img")
        if os.path.islink(install_disk) or (os.path.exists(install_disk) and not os.path.isfile(install_disk)):
            print(f"Nieprawidłowy plik obrazu: {install_disk}", file=sys.stderr)
            return 2
        if not os.path.exists(install_disk):
            with open(install_disk, "xb") as handle:
                handle.truncate(20 * 1024 ** 3)
    else:
        iso_path = None
        install_disk = None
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

    if iso_mode:
        boot_args = [
            "-machine", "q35", "-cdrom", iso_path, "-boot", "order=d",
            "-drive", f"file={install_disk},if=virtio,format=raw",
        ]
    else:
        boot_args = [
            "-drive", f"file={IMG},if=virtio,format=raw",
            "-kernel", KERNEL,
            "-initrd", INITRD,
            "-append", "root=/dev/vda rw console=ttyS0 loglevel=7 init=/usr/bin/trinit",
        ]
    qemu = subprocess.Popen(
        [
            "qemu-system-x86_64",
            "-enable-kvm", "-cpu", "host", "-m", "4096" if iso_mode else "2048",
            *boot_args,
            "-display", "none",
            "-serial", f"unix:{SOCK},server,nowait",
            "-monitor", f"unix:{MONITOR_SOCK},server,nowait",
            "-vga", "virtio" if iso_mode else "std",
            "-nic", "user,model=e1000",
            "-device", "intel-hda", "-device", "hda-duplex",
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

        # Logowanie na konsoli szeregowej (agetty bez autologin).
        # ISO: odliczanie syslinux (15 s) + boot live zjada domyślne 30 s.
        read_until_marker(sock, buffer, b"login:", timeout=120.0 if iso_mode else 30.0)
        sock.sendall(b"root\r\n")
        read_until_marker(sock, buffer, b"Password:")
        sock.sendall(b"root\r\n")
        wait_for_prompt(sock, buffer)
        print("--- shell gościa gotowy ---", flush=True)

        if "--login-test" in argv:
            greeter_shot = None
            for i, arg in enumerate(argv):
                if arg == "--greeter-screenshot" and i + 1 < len(argv):
                    greeter_shot = argv[i + 1]
            if greeter_shot:
                time.sleep(4)
                # Zrzut framebuffera przez fbgrab w gościu (screendump
                # monitora nie łapie tekstowego VT1 na std VGA).
                sock.sendall(b"fbgrab /tmp/greeter.ppm; echo FBSTART; base64 /tmp/greeter.ppm; echo FBEND\r\n")
                sock.sendall(b"printf '__PROBE\\137END__\\n'\r\n")
                out = read_until_quiet(sock, 20.0, overall=60.0)
                buffer += out
                text = out.decode(errors="replace").replace("\r\n", "\n")
                if "\nFBSTART\n" in text and "\nFBEND\n" in text:
                    import base64 as _b64
                    payload = text.split("\nFBSTART\n", 1)[1].split("\nFBEND\n", 1)[0]
                    payload = "".join(payload.split())
                    try:
                        raw = _b64.b64decode(payload)
                        dest = greeter_shot
                        if not os.path.isabs(dest):
                            dest = os.path.join(REPO, dest)
                        with open(dest, "wb") as handle:
                            handle.write(raw)
                        print(f"--- zrzut greeterze (fbgrab): {dest} ({len(raw)} B) ---", flush=True)
                    except Exception as error:
                        print(f"UWAGA: dekodowanie FB nieudane: {error}", file=sys.stderr)
                else:
                    print("UWAGA: brak danych FB w odpowiedzi gościa", file=sys.stderr)
            print("--- logowanie przez tuigreet (monitor sendkey) ---", flush=True)
            time.sleep(6)
            login_via_monitor()
            time.sleep(6)

        for command in commands:
            print(f"$ {command}", flush=True)
            sock.sendall((command + "\r\n").encode())
            sock.sendall(b"printf '__PROBE\\137END__\\n'\r\n")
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
            sock.sendall(b"printf '__PROBE\\137END__\\n'\r\n")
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
