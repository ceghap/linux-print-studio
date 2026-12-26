# Canon E470 Wireless Studio (Linux)

A native Linux desktop app built with **Rust** and **GPUI (`gpui 0.3.0`)** to discover, configure, print to, and scan from a **Canon PIXMA E470** over Wi-Fi.

## Features

- **Wireless Discovery**: Finds the Canon E470 on the local network via mDNS (`avahi-browse` for `_canon-chmp._tcp` and `_ipp._tcp`) and probes open printer ports (`80`, `443`, `515`, `631`, `9100`).
- **One-Click Wireless CUPS Queue Setup**: Configures `Canon-E470-WiFi` (`socket://<ip>:9100`) using the installed `canone470.ppd` (or Gutenprint) driver via `lpadmin` / `pkexec`.
- **Wireless Printing**: Native file picker (`rfd`) for PDF, PNG, JPG, and TXT files with copies, paper size (`A4`, `Letter`, `4x6`), color mode (`RGB`, `Gray`), print quality (`Draft`, `Normal`, `High`), fit-to-page, and live job queue monitoring/cancellation (`lpstat -o`, `cancel`).
- **Wireless Scanning**: SANE (`scanimage`) integration with DPI (`75`, `150`, `300`, `600`), color mode (`Color`, `Gray`, `Lineart`), output format (`PNG`, `JPEG`, `TIFF`), in-app GPUI image preview, and a 1-click launcher for Canon's `scangearmp2` (for Canon CHMP Wi-Fi scanning).
- **Web UI Shortcut**: Opens the printer's built-in HTTP console (`http://<ip>/`) for ink levels and Wi-Fi settings.

## System Requirements (Linux)

- Rust toolchain (`rustc` / `cargo`)
- GPUI Linux dependencies (`vulkan`, `wayland-client`, `xkbcommon`, `fontconfig`, `freetype2`)
- CUPS (`lp`, `lpstat`, `lpadmin`, `lpinfo`, `cancel`) + Canon E470 PPD (`canone470.ppd` or Gutenprint)
- Avahi (`avahi-browse`)
- SANE (`scanimage`) and optionally Canon `scangearmp2`

## Build & Run

```bash
cargo run
```

Run tests:

```bash
cargo test
```
