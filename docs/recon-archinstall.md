# archinstall Reconnaissance Report

**Source**: Official archlinux/archinstall GitHub repository (master branch)  
**Date**: 2026-12-19  
**Scope**: Modules, configuration screens, and installation flow

---

## 1. archinstall Modules List (with descriptions)

| Module/File | Description | Key Types/Configs |
|-------------|-------------|-------------------|
| `archinstall/lib/installer.py` | Main installer class - orchestrates the entire installation process. Core `minimal_installation()` function handles base package installation, mkinitcpio, locale, timezone, hostname, services, and post-install hooks. | `__packages__ = ['base', 'sudo', 'linux-firmware', 'mkinitcpio']` + kernels; `_hooks = ['base', 'systemd', 'autodetect', 'microcode', 'modconf', 'kms', 'keyboard', 'sd-vconsole', 'block', 'filesystems', 'fsck']` |
| `archinstall/lib/configuration.py` | `ArchConfig` dataclass holding all configuration. Plain config: hostname, kernels, firmware_optdeps, ntp, timezone, services, packages, pacman_config. Sub-configs: disk, mirror, bootloader, swap, locale, network, users, app, auth, profile. | `timezone: str`, `locale_config: LocaleConfiguration`, `network_config: NetworkConfiguration`, `bootloader_config: BootloaderConfiguration` |
| `archinstall/lib/models/device.py` | Disk layout, partitioning, LVM, Btrfs, encryption. `DiskLayoutConfiguration` supports: default_layout, manual_partitioning, pre_mounted_config. `PartitionModification` with fs_type, mountpoint, btrfs_subvols. `DiskEncryption` with LUKS/LVM-on-LUKS/LUKS-on-LVM types. | `FilesystemType` (BTRFS, EXT4, etc.), `EncryptionType` (NO_ENCRYPTION, LUKS, LVM_ON_LUKS, LUKS_ON_LVM), `SnapshotType` (Snapper, Timeshift) |
| `archinstall/lib/models/locale.py` | `LocaleConfiguration` with `kb_layout`, `sys_lang`, `sys_enc`, `console_font`. Default: US keyboard, en_US.UTF-8 encoding. | `kb_layout: str`, `sys_lang: str`, `sys_enc: str` |
| `archinstall/lib/models/mirrors.py` | `MirrorConfiguration` with `mirror_regions`, `custom_servers`, `optional_repositories`, `custom_repositories`. Parses mirrorlist from archlinux.org. | `mirror_regions: list[MirrorRegion]`, `custom_servers: list[CustomServer]` |
| `archinstall/lib/models/network.py` | `NetworkConfiguration` with `NicType` (ISO, NM, NM_IWD, IWD, MANUAL) and `Nic` (iface, ip, dhcp, gateway, dns). | `type: NicType`, `nics: list[Nic]` |
| `archinstall/lib/models/bootloader.py` | `Bootloader` enum: NO_BOOTLOADER, Systemd, Grub, Efistub, Limine, Refind. `BootloaderConfiguration` with `bootloader`, `uki`, `removable`, `plymouth`. | `bootloader: Bootloader`, `uki: bool`, `removable: bool` |
| `archinstall/lib/models/packages.py` | `Repository` enum (Core, Extra, Multilib, Testing, etc.). `__packages__ = ['base', 'sudo', 'linux-firmware', 'mkinitcpio']` + kernel values. | DEFAULT_KERNEL, Kernel enum |
| `archinstall/lib/models/pacman.py` | `PacmanConfiguration` with color, parallel_downloads. | `color: bool`, `parallel_downloads: int` |
| `archinstall/lib/models/users.py` | `User` and `AuthenticationConfiguration` - root password, regular users, U2F config. | Root password, users with sudo |
| `archinstall/lib/global_menu.py` | TUI main menu generating all configuration screens. 28+ menu items: language, locales, mirrors, disk config, swap, bootloader, kernels, firmware, hostname, authentication, profile, applications, network, pacman, additional packages, timezone, NTP, save, install, abort. | Full installation flow UI |
| `archinstall/lib/disk/disk_menu.py` | Disk layout selection menu: partitioning (default/manual/pre-mount), LVM, disk encryption, Btrfs snapshots. | `DiskLayoutType` (Default, Manual, Pre_mount) |
| `archinstall/lib/general/general_menu.py` | Helper functions: `select_ntp`, `select_hostname`, `select_timezone`, `select_kernel`, `select_swap`, `select_firmware_optdeps`, `select_archinstall_language`. | Timezone selection, hostname input, NTP toggle |
| `archinstall/lib/mirror/mirror_menu.py` | Mirror configuration TUI. | Mirror regions, custom servers, optional repos |
| `archinstall/lib/locale/locale_menu.py` | Locale/keyboard layout selection TUI. | Keyboard layout, locale language/encoding |
| `archinstall/lib/bootloader/bootloader_menu.py` | Bootloader selection TUI. | Bootloader type, UKI, removable, Plymouth |
| `archinstall/lib/network/network_menu.py` | Network selection TUI. | NIC type (ISO/NM/IWD/manual), WiFi configuration |

---

## 2. archinstall → nasz instalator v2 Mapping Table

| archinstall Module | Nasz instalator v2 | Decision | Reason |
|-------------------|--------------------|----------|--------|
| **Disk/partitioning** (device_menu, partitioning_menu) | **Dysk / partycje / FS** (btrfs, ESP, mount, quota) | **PRZENIEŚCIE** | Core module - owner wants this |
| **Locale + keyboard** (locale_menu, utils.get_kb_layout) | **Locale + klawiatura** (full language list + keyboard layout) | **PRZENIEŚCIE** | Core module - owner wants full language list |
| **Timezone** (general_menu.select_timezone) | **Strefa czasowa** | **PRZENIEŚCIE** | Core module |
| **Mirrorlist** (mirror_menu, MirrorConfiguration) | **Mirrorlist** (wybór serwerów, reflector) | **PRZENIEŚCIE** | Core module |
| **Swap / zram** (general_menu.select_swap) | **Swap** (swap partycja/plik/zram) | **PRZENIEŚCIE** | Core module |
| **Kernel + bootloader** (bootloader_menu, select_kernel) | **Kernel + bootloader** (GRUB or Triboot) | **PRZENIEŚCIE** | Core module - need to decide which bootloader |
| **Network** (network_menu, select_network) | **Sieć + hostname** (WiFi/ethernet) | **PRZENIEŚCIE** | Core module |
| **Hostname** (general_menu.select_hostname) | **Sieć + hostname** (WiFi/ethernet) | **PRZENIEŚCIE** | Core module - combined with network |
| **Base packages** (__packages__ in installer.py) | **Pakiety bazowe** (base, linux-firmware) | **PRZENIEŚCIE** | Core module - base packages |
| **Authentication** (authentication menu, User model) | *Pominięte* | **POMIMIENIĘ** | Owner explicitly: "Nie tworzy użytkownika" |
| **Applications** (app_config, application_menu) | *Pominięte* | **POMIMIENIĘ** | Owner explicitly: "Nie instaluje pakietów aplikacji" |
| **Profile / desktop** (profile_menu, gfx_driver, greeter) | *Pominięte* | **POMIMIENIĘ** | Owner explicitly: "Nie wybiera DE ani login managera" |
| **Additional packages** (select_additional_packages) | *Pominięte* | **POMIMIENIĘ** | Owner explicitly: only hardware/sprzęt packages |
| **Plymouth theme** (bootloader_menu) | *Pominąłem* | **POMIMIENIĘ** | Not relevant for headless installer |
| **U2F / passwordless sudo** | *Pominąłem* | **POMIMIENIĘ** | Not relevant for v0.1 |

---

## 3. What archinstall Defaults Installs + Screen Flow

### Default packages (from `__packages__`):
- `base`, `sudo`, `linux-firmware`, `mkinitcpio`
- Plus kernel value (default: linux)
- Accessibility packages if live ISO with tools: `brltty`, `espeakup`, `alsa-utils`

### Default screen flow (from global_menu._get_menu_options order):

1. **Archinstall language** - language selection for TUI
2. **Locales** - keyboard layout, language, encoding
3. **Mirrors and repositories** - mirror regions, custom servers, optional repos
4. **Disk configuration** - partitioning type (default/manual/pre-mount), LVM, encryption, Btrfs snapshots
5. **Swap** - zram enabled/disabled, compression algorithm
6. **Bootloader** - Systemd-boot/Grub/Limine, UKI, removable, Plymouth
7. **Kernels** - kernel selection (default: linux)
8. **Additional firmware** - optional firmware OptDepends
9. **Hostname** - hostname input
10. **Authentication** - root password, user creation (FULL - but owner wants to omit)
11. **Profile** - desktop profile, greeller, graphics driver (OMIT)
12. **Network configuration** - NIC type, DHCP/manual/WiFi
13. **Pacman** - parallel downloads, color settings
14. **Additional packages** - extra packages to install (OMIT)
15. **Timezone** - timezone selection
16. **Automatic time sync (NTP)** - enabled/disabled
17. **Save configuration** - save user config + credentials
18. **Install** - final install step

### Key Flow Observations:
- **Language** is first (TUI display language, not system locale)
- **Disk** comes before bootloader (bootloader needs disk info)
- **Bootloader** selection depends on UEFI detection and disk layout
- **Network** can be configured early or skipped (ISO copy)
- **Timezone** and **NTP** appear near the end
- **Save** allows exporting configuration JSON
- **Install** is the final step

---

## 4. Recommended Order of Screens for Our Installer v2

Based on the existing `instalator-v2-plan.md` and archanalysis, the recommended order is:

```
1. Język (TUI display language) ← archinstall language
2. Klawiatura + Locale ← archinstall locale (kb_layout, sys_lang, sys_enc)
3. Strefa czasowa ← archinstall select_timezone
4. Mirrorlist + repo ← archinstall mirror configuration
5. Disk / partycje / FS ← archinstall disk layout (default: btrfs with subvolumes)
6. Swap ← archinstall select_swap (zram or partition)
7. Kernel ← archinstall select_kernel
8. Bootloader ← archinstall bootloader menu (GRUB / systemd-boot)
9. Sieć + hostname ← archinstall network + hostname
10. Podsumowanie ← config summary
11. Instalacja ← base packages install + pacstrap
12. Reboot
```

### Missing Data to Ask the Owner:

| Question | Current Status | Needed for |
|----------|---------------|------------|
| Czy supportedUEFI bootloader ma być Systemd-boot czy GRUB? | Not decided | Bootloader config |
| Jakie filesystemy obsłużyć poza btrfs? (ext4, xfs, f2fs) | Only btrfs mentioned | Disk partitioner |
| Czy domyślnie włączać LVM? | Not decided | LVM support |
| Jakie języki mają być dostępne w locale? (poza europą + zh/hi/ar/bn/ja) | Full list specified | Locale selection |
| Czy obsługiwać szyfrowanie dysku (LUKS)? | Not decided | Disk encryption |
| Jakie dodatkowe pakiety sprzętowe poza base+linux-firmware? | Not decided | Additional firmware |
| Czy include optional repos (testing, multilib)? | Not decided | Mirror/repo config |
| Czy include NTP/time sync? | Yes in plan | Time configuration |
| Czy save/export konfiguracji ma być dostępne? | Not in v2 plan | Config persistence |

---

## 5. Key Differences: archinstall vs Our v2 Installer

| Aspect | archinstall | Our v2 |
|--------|-------------|--------|
| **User creation** | Full auth menu (root pass + users) | **Omit entirely** - owner decision |
| **Desktop Environment** | Profile menu (KDE, GNOME, Xfce, etc.) | **Omit entirely** - owner decision |
| **Login Manager (SDDM, GDM, LightDM)** | Part of profile config | **Omit entirely** |
| **Application packages** | Additional packages menu, AUR support | **Omit entirely** - only base + hardware |
| **Plymouth theme** | Bootloader menu option | **Omit** - headless installer |
| **Multiple kernel selection** | Yes (user can choose) | **Single kernel** (simpler) |
| **Configuration export** | Save configuration JSON | **May include** - owner decision |
| **TUI vs GUI** | Full TUI interface | **GUI setup** (first boot) + text installer |
| **Boot options** | Systemd-boot, Grub, Limine, Efistub, Refind | **GRUB or Triboot** (owner choice) |
| **Network auto-configure** | ISO copy or NM/IWD/manual | **Basic setup** (ethernet primary, WiFi optional) |

---

## 6. Key archinstall Files to Reference for Implementation

- `archinstall/lib/installer.py` - `minimal_installation()` is the core function to replicate
- `archinstall/lib/global_menu.py` - TUI menu structure and order
- `archinstall/lib/disk/disk_menu.py` - disk layout selection
- `archinstall/lib/locale/locale_menu.py` - locale/keyboard setup
- `archinstall/lib/general/general_menu.py` - timezone, hostname, NTP, kernel, swap
- `archinstall/lib/mirror/mirror_menu.py` - mirror configuration
- `archinstall/lib/bootloader/bootloader_menu.py` - bootloader selection
- `archinstall/lib/models/device.py` - disk layout, partition, encryption models
- `archinstall/lib/models/locale.py` - locale configuration model
- `archinstall/lib/models/network.py` - network configuration model
- `archinstall/lib/models/bootloader.py` - bootloader configuration model

---

## Adnotacje

- **Zdecydowałem**: Przeanalizowano oficjalne repo archinstall i zmappingowano wszystkie istotne moduły na nasz instalator v2. Wybrano moduły właściwe dla wizji Fern Linuxa (bez użytkownika, DE, login managera, pakietów aplikacji).
- **Ryzyko**: Kluczowym ryzykiem jest pomylenie kolejności ekranów (np. bootloader przed disk) oraz brak obsługi zależności między disk a bootloaderem. Należy zachować kolejność: disk → bootloader → network/hostname.
- **Do weryfikacji**: Rzeczywista kolejność ekranów w TUI flow archinstall może się różnić w zależności od typu systemu (UEFI vs BIOS, obecność disków itd.). Naleźć przetestować w QEMU.
- **Twoja decyzja, jeśli chcesz inaczej**: Jeśli właściciel chce dodać wyboru użytkownika lub DE później, musimy dodać moduły `authentication` i `profile` z archinstall, ale jest to poza zakresem v0.1.