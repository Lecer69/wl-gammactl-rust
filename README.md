# wl-gammactl-rust

A simple tool to adjust contrast, brightness, gamma, saturation, and color temperature on Wayland outputs.

Inspired by [wl-gammactl](https://github.com/mischw/wl-gammactl/).

Supported compositors (Wayland only):

- **wlroots-based compositors** (Hyprland, Sway, …) via `wlr-gamma-control-unstable-v1`.
- **KDE Plasma 6 (KWin)**. KWin does not implement the wlroots protocol; the app generates an ICC profile containing the gamma ramp in its `vcgt` (video card gamma table) tag and installs it on each output through KScreen. KScreen persists that profile, so a CLI adjustment stays applied after the process exits and `--reset` puts the original profile back.

> **Note:** GNOME is not supported yet.

## Requirements

- [Cargo](https://doc.rust-lang.org/cargo/getting-started/installation.html) (Rust's build tool/package manager)
- On KDE Plasma: `kscreen-doctor`, provided by `libkscreen` (already installed in a Plasma session)

## Installation

### From AUR

```bash
yay -S wl-gammactl-rust
```

### From source

```bash
cd /tmp
git clone https://github.com/Lecer69/wl-gammactl-rust
cd wl-gammactl-rust
cargo build --release
sudo install -Dm755 target/release/wl-gammactl-rust /usr/local/bin/wl-gammactl-rust
sudo install -Dm644 wl-gammactl-rust.desktop /usr/local/share/applications/wl-gammactl-rust.desktop
sudo install -Dm644 wl-gammactl-rust.png /usr/local/share/pixmaps/wl-gammactl-rust.png
```

### Switching from a source install to the AUR package

A source install in `/usr/local` takes priority over the AUR package, so remove it first:

```bash
sudo rm -f /usr/local/bin/wl-gammactl-rust \
           /usr/local/share/applications/wl-gammactl-rust.desktop \
           /usr/local/share/pixmaps/wl-gammactl-rust.png
```

The AUR package also prints this command if it finds an old install.

## Usage

### GUI

```bash
wl-gammactl-rust
```

### CLI

```bash
wl-gammactl-rust -c 1.5 -b 1.2 -g 1.0 -s 1.0 -t 4500
```

On KDE Plasma the CLI applies the profile and exits; it remains active until you run `--reset` or apply another profile. The GUI restores the original profile when its window is closed.

Options:
- `-c, --contrast <FLOAT>` — Contrast (default: 1.0)
- `-b, --brightness <FLOAT>` — Brightness (default: 1.0)
- `-g, --gamma <FLOAT>` — Gamma (default: 1.0)
- `-s, --saturation <FLOAT>` — Saturation (default: 1.0)
- `-t, --temperature <KELVIN>` — Color temperature, 1700–25000 (default: 6500, neutral). Lower is warmer, higher is cooler.
- `--reset` — Restore the compositor's original gamma ramp / color profile and exit.

## License

Unlicense (public domain)

---

This is my first Public Rust project! Thank you for using it with ❤️