# Print Studio (Linux)

A native Linux desktop app built with **Rust** and **GPUI (`gpui 0.3.0`)** to discover, configure, print to, and scan from **wireless printers and scanners** over Wi-Fi (IPP Everywhere / AirPrint, LPD/JetDirect, Canon CHMP, and SANE / eSCL).

Works on **any Linux distribution** (Arch/CachyOS, Ubuntu/Debian, Fedora, openSUSE, etc.) with standard CUPS, Avahi, and SANE tools installed.

## Features

- **Wireless Discovery**: Finds network printers on your LAN via mDNS (`avahi-browse` for `_ipp._tcp`, `_ipps._tcp`, `_printer._tcp`, and `_canon-chmp._tcp`) and probes open printer ports (`80`, `443`, `515`, `631`, `9100`).
- **One-Click Wireless CUPS Queue Setup**: Automatically configures driverless IPP Everywhere queues (`ipp://<ip>/ipp/print` with `-m everywhere`) for modern HP, Brother, Epson, and Canon printers — and falls back to `socket://<ip>:9100` + matching PPD (e.g., `canone470.ppd`) for legacy/CHMP models.
- **Wireless Printing & File Preview**: Native file picker (`rfd`) with inline preview for images, text/code files, PDFs (via `pdftoppm`), and Office documents (`.doc`, `.docx`, `.odt`, `.xlsx`, `.pptx` via LibreOffice), plus copies, paper size (`A4`, `Letter`, `4x6`), color mode, print quality, fit-to-page, and live job queue monitoring/cancellation (`lpstat -o`, `cancel`).
- **Wireless & USB Scanning**: SANE (`scanimage`) integration (including `sane-airscan` / eSCL Wi-Fi scanners) with DPI (`75`, `150`, `300`, `600`), color mode (`Color`, `Gray`, `Lineart`), output format (`PNG`, `JPEG`, `TIFF`), in-app GPUI image preview, and an optional 1-click launcher for Canon's `scangearmp2` if installed.
- **In-App Dependency Checks**: The **Overview** tab checks required and optional tools (`avahi-browse`, CUPS CLI, `scanimage`, `pdftoppm`, `libreoffice`, `xdg-open`) and highlights anything missing.
- **Web UI Shortcut**: Opens the printer's built-in HTTP console (`http://<ip>/`) for ink levels and Wi-Fi settings.

## System Requirements (Linux)

- Rust toolchain (`rustc` / `cargo`) — only if building from source
- GPUI Linux runtime (`vulkan`, `wayland-client`, `xkbcommon`, `fontconfig`, `freetype2`)
- CUPS (`lp`, `lpstat`, `lpadmin`, `lpinfo`, `cancel`)
- Avahi (`avahi-browse`)
- SANE (`scanimage`, plus `sane-airscan` for driverless Wi-Fi scanning)
- Optional: `poppler` (`pdftoppm` for PDF preview), `libreoffice` (for `.doc`/`.docx` preview), `xdg-utils` (`xdg-open`), `polkit` (`pkexec`), and `cnijfilter2` / `scangearmp2` (for Canon PIXMA E470)

## Installation

### Option 1: Prebuilt Packages (Recommended)
Download the latest release from the **Releases** page:
- **Any Linux distro (AppImage)**: download `.AppImage`, run `chmod +x print-studio-*.AppImage && ./print-studio-*.AppImage` (run `./scripts/install-deps.sh` if CUPS/Avahi/SANE aren't installed yet)
- **Ubuntu / Debian / Mint / Pop!\_OS**: install the `.deb` package (`sudo apt install ./print-studio_*.deb`)
- **Fedora / RHEL / openSUSE**: install the `.rpm` package (`sudo dnf install ./print-studio-*.rpm`)
- **Arch / CachyOS / Tarball**: extract the `.tar.gz` archive, run `./scripts/install-deps.sh` for system tools, and launch `./print-studio`.

### Option 2: Build from Source

Run the included cross-distro dependency installer:

```bash
./scripts/install-deps.sh
```

Or install manually per distro:

### Arch / CachyOS / Manjaro
```bash
sudo pacman -S --needed cups avahi sane sane-airscan xdg-utils polkit gutenprint \
  poppler vulkan-icd-loader wayland libxkbcommon fontconfig freetype2
sudo systemctl enable --now cups.service avahi-daemon.service
```

### Ubuntu / Debian / Mint / Pop!\_OS
```bash
sudo apt-get update
sudo apt-get install -y cups cups-client avahi-daemon avahi-utils sane-utils sane-airscan \
  xdg-utils policykit-1 printer-driver-gutenprint poppler-utils \
  libvulkan1 libwayland-client0 libxkbcommon0 libfontconfig1 libfreetype6 \
  pkg-config libwayland-dev libxkbcommon-dev libfontconfig1-dev libfreetype6-dev
sudo systemctl enable --now cups avahi-daemon
```

### Fedora
```bash
sudo dnf install -y cups avahi avahi-tools sane-backends sane-airscan xdg-utils polkit \
  gutenprint-cups poppler-utils vulkan-loader wayland-devel libxkbcommon-devel fontconfig-devel freetype-devel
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
