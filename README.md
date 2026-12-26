# Canon E470 Wireless Studio (Linux)

A native Linux desktop app built with **Rust** and **GPUI (`gpui 0.3.0`)** to discover, configure, print to, and scan from a **Canon PIXMA E470** over Wi-Fi.

Works on **any Linux distribution** (Arch/CachyOS, Ubuntu/Debian, Fedora, openSUSE, etc.) with standard CUPS, Avahi, and SANE tools installed.

## Features

- **Wireless Discovery**: Finds the Canon E470 on the local network via mDNS (`avahi-browse` for `_canon-chmp._tcp` and `_ipp._tcp`) and probes open printer ports (`80`, `443`, `515`, `631`, `9100`).
- **One-Click Wireless CUPS Queue Setup**: Configures `Canon-E470-WiFi` (`socket://<ip>:9100`) using the installed `canone470.ppd` (or Gutenprint) driver via `lpadmin` / `pkexec`.
- **Wireless Printing**: Native file picker (`rfd`) for PDF, PNG, JPG, and TXT files with copies, paper size (`A4`, `Letter`, `4x6`), color mode (`RGB`, `Gray`), print quality (`Draft`, `Normal`, `High`), fit-to-page, and live job queue monitoring/cancellation (`lpstat -o`, `cancel`).
- **Wireless Scanning**: SANE (`scanimage`) integration with DPI (`75`, `150`, `300`, `600`), color mode (`Color`, `Gray`, `Lineart`), output format (`PNG`, `JPEG`, `TIFF`), in-app GPUI image preview, and a 1-click launcher for Canon's `scangearmp2` (for Canon CHMP Wi-Fi scanning).
- **In-App Dependency Checks**: The **Overview** tab checks required and optional tools (`avahi-browse`, CUPS CLI, Canon E470 PPD, `scanimage`, `scangearmp2`, `xdg-open`) and highlights anything missing.
- **Web UI Shortcut**: Opens the printer's built-in HTTP console (`http://<ip>/`) for ink levels and Wi-Fi settings.

## System Requirements (Linux)

- Rust toolchain (`rustc` / `cargo`)
- GPUI Linux dependencies (`vulkan`, `wayland-client`, `xkbcommon`, `fontconfig`, `freetype2`)
- CUPS (`lp`, `lpstat`, `lpadmin`, `lpinfo`, `cancel`) + Canon E470 PPD (`canone470.ppd` from `cnijfilter2` or Gutenprint)
- Avahi (`avahi-browse`)
- SANE (`scanimage`) and optionally Canon `scangearmp2`
- `xdg-utils` (`xdg-open`) and `polkit` (`pkexec` for CUPS admin prompts)

## Installation

### Option 1: Prebuilt Packages (Recommended)
Download the latest release from the **Releases** page:
- **Any Linux distro (AppImage)**: download `.AppImage`, run `chmod +x canon-e470-studio-*.AppImage && ./canon-e470-studio-*.AppImage` (run `./scripts/install-deps.sh` if CUPS/Avahi/SANE aren't installed yet)
- **Ubuntu / Debian / Mint / Pop!\_OS**: install the `.deb` package (`sudo apt install ./canon-e470-studio_*.deb`)
- **Fedora / RHEL / openSUSE**: install the `.rpm` package (`sudo dnf install ./canon-e470-studio-*.rpm`)
- **Arch / CachyOS / Tarball**: extract the `.tar.gz` archive, run `./scripts/install-deps.sh` for system tools, and launch `./canon-e470-studio`.

### Option 2: Build from Source

You can run the included cross-distro helper script:

```bash
./scripts/install-deps.sh
```

Or install manually per distro:

### Arch / CachyOS / Manjaro
```bash
sudo pacman -S --needed cups avahi sane xdg-utils polkit gutenprint \
  vulkan-icd-loader wayland libxkbcommon fontconfig freetype2
sudo systemctl enable --now cups.service avahi-daemon.service

# Optional (recommended for Canon E470 PPD & CHMP Wi-Fi scanning):
paru -S cnijfilter2 scangearmp2
```

### Ubuntu / Debian / Mint / Pop!\_OS
```bash
sudo apt-get update
sudo apt-get install -y cups cups-client avahi-daemon avahi-utils sane-utils \
  xdg-utils policykit-1 printer-driver-gutenprint \
  libvulkan1 libwayland-client0 libxkbcommon0 libfontconfig1 libfreetype6 \
  pkg-config libwayland-dev libxkbcommon-dev libfontconfig1-dev libfreetype6-dev
sudo systemctl enable --now cups avahi-daemon
```
*(For Canon's official `cnijfilter2` / `scangearmp2` `.deb` packages, download them from Canon Support.)*

### Fedora
```bash
sudo dnf install -y cups avahi avahi-tools sane-backends xdg-utils polkit \
  gutenprint-cups vulkan-loader wayland-devel libxkbcommon-devel fontconfig-devel freetype-devel
sudo systemctl enable --now cups avahi-daemon
```

## Build & Run

```bash
cargo run
```

Run tests:

```bash
cargo test
```
