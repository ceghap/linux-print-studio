#!/usr/bin/env bash
set -euo pipefail

echo "==> Canon E470 Wireless Studio: Linux Dependency Installer"

if [[ $EUID -eq 0 ]]; then
  SUDO=""
else
  SUDO="sudo"
fi

detect_distro() {
  if [[ -f /etc/os-release ]]; then
    # shellcheck disable=SC1091
    . /etc/os-release
    echo "${ID:-unknown} ${ID_LIKE:-}"
  else
    echo "unknown"
  fi
}

DISTRO_INFO="$(detect_distro)"
echo "Detected OS: $DISTRO_INFO"

if command -v pacman >/dev/null 2>&1; then
  echo "==> Installing base dependencies via pacman (Arch / CachyOS / Manjaro)..."
  $SUDO pacman -S --needed --noconfirm \
    cups avahi sane xdg-utils polkit gutenprint \
    vulkan-icd-loader wayland libxkbcommon fontconfig freetype2

  echo "==> Enabling CUPS and Avahi services..."
  $SUDO systemctl enable --now cups.service avahi-daemon.service

  if ! command -v scangearmp2 >/dev/null 2>&1 || ! lpinfo -m 2>/dev/null | grep -qi "e470"; then
    echo ""
    echo "==> Canon proprietary drivers (optional if Gutenprint works for you):"
    if command -v paru >/dev/null 2>&1; then
      echo "    paru -S cnijfilter2 scangearmp2"
    elif command -v yay >/dev/null 2>&1; then
      echo "    yay -S cnijfilter2 scangearmp2"
    else
      echo "    Install 'cnijfilter2' and 'scangearmp2' from the AUR."
    fi
  fi

elif command -v apt-get >/dev/null 2>&1; then
  echo "==> Installing base dependencies via apt (Debian / Ubuntu / Mint / Pop!_OS)..."
  $SUDO apt-get update
  $SUDO apt-get install -y \
    cups cups-client avahi-daemon avahi-utils sane-utils xdg-utils policykit-1 \
    printer-driver-gutenprint \
    libvulkan1 libwayland-client0 libxkbcommon0 libfontconfig1 libfreetype6 \
    pkg-config libwayland-dev libxkbcommon-dev libfontconfig1-dev libfreetype6-dev

  echo "==> Enabling CUPS and Avahi services..."
  $SUDO systemctl enable --now cups avahi-daemon

  echo ""
  echo "==> Note: For Canon's official driver & ScanGear MP2 on Debian/Ubuntu,"
  echo "    download the .deb archives (cnijfilter2 / scangearmp2) from Canon Support."

elif command -v dnf >/dev/null 2>&1; then
  echo "==> Installing base dependencies via dnf (Fedora / RHEL)..."
  $SUDO dnf install -y \
    cups avahi avahi-tools sane-backends xdg-utils polkit gutenprint-cups \
    vulkan-loader wayland-devel libxkbcommon-devel fontconfig-devel freetype-devel

  echo "==> Enabling CUPS and Avahi services..."
  $SUDO systemctl enable --now cups avahi-daemon

  echo ""
  echo "==> Note: For Canon's official driver & ScanGear MP2 on Fedora,"
  echo "    download the .rpm archives (cnijfilter2 / scangearmp2) from Canon Support."

elif command -v zypper >/dev/null 2>&1; then
  echo "==> Installing base dependencies via zypper (openSUSE)..."
  $SUDO zypper install -y \
    cups avahi avahi-utils sane-backends xdg-utils polkit gutenprint \
    libvulkan1 wayland-devel libxkbcommon-devel fontconfig-devel freetype2-devel

  echo "==> Enabling CUPS and Avahi services..."
  $SUDO systemctl enable --now cups avahi-daemon

else
  echo "Unsupported package manager. Please install manually:"
  echo "  - CUPS (lp, lpstat, lpadmin, lpinfo, cancel) + gutenprint or cnijfilter2"
  echo "  - Avahi (avahi-browse, avahi-daemon)"
  echo "  - SANE (scanimage)"
  echo "  - xdg-utils, polkit, vulkan, wayland, libxkbcommon, fontconfig, freetype2"
  exit 1
fi

echo ""
echo "==> Done! You can now build and run the app with:"
echo "    cargo run"
