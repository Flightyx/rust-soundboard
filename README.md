# Soundboard

Soundboard routes a microphone to a virtual output device and mixes configured MP3 clips into that output through global shortcuts. It supports Windows, Linux, and macOS, and displays a system tray icon while it is running.

## Features

- Routes the configured input microphone to a virtual output device.
- Resamples between differing device sample rates with `rubato`.
- Applies configurable linear microphone gain.
- Loads root-level MP3 clips at startup and mixes active clips with the microphone signal.
- Registers global shortcuts, so clips trigger while another application is focused.
- Shows a system tray icon with the tooltip `Soundboard is running`.

## Requirements

- Rust stable with Cargo.
- An input device and a virtual output device configured for your platform.
- MP3 files in the project root.
- On Linux, the desktop session must expose a system tray and global-hotkey support requires X11. Wayland-only sessions may not support global shortcuts.

## Setup

1. Build and start the program:

   ```sh
   cargo run --release
   ```

2. On first run, the program creates the root `config.toml` from `templates/config.toml`.
3. Update the device name substrings and songs in `config.toml`.
4. Place every configured MP3 beside `Cargo.toml`.
5. Keep the process running. The tray icon confirms that it is active; close the process to exit.

## Platform audio setup

### Windows: VB-CABLE

1. Install [VB-CABLE](https://vb-audio.com/Cable/).
2. Set `output_device` to a substring that matches the VB-CABLE playback endpoint, usually `CABLE Input`.
3. In Discord or another target application, select the VB-CABLE recording endpoint, usually `CABLE Output`, as its microphone.
4. The first generated config defaults to `CABLE Input`.

### Linux: PipeWire or PulseAudio

1. Create a virtual sink with a monitor source. For PipeWire, use a WirePlumber or PipeWire-compatible loopback/virtual-sink configuration. For PulseAudio, create one with `pactl load-module module-null-sink sink_name=soundboard`.
2. Set `output_device` to a substring of the virtual sink shown by the system audio device list. The generated default is `PipeWire`; change it if your device is named differently.
3. In the target application, select the virtual sink's monitor source as its microphone.
4. On Debian/Ubuntu systems, install native tray requirements before building:

   ```sh
   sudo apt install libgtk-3-dev libxdo-dev libappindicator3-dev
   ```

   Use the distribution-equivalent GTK3, xdo, and AppIndicator packages elsewhere.

### macOS: BlackHole

1. Install [BlackHole](https://existential.audio/blackhole/), typically the 2-channel edition.
2. Create a Multi-Output Device in Audio MIDI Setup if you also need to monitor the audio locally.
3. Set `output_device` to `BlackHole` or another matching substring.
4. In the target application, choose the BlackHole input device as its microphone.
5. Grant microphone permission to the terminal or application that launches Soundboard when macOS prompts for it.
6. The first generated config defaults to `BlackHole`.

## Configuration

Device names are matched case-insensitively against `cpal::Device::description().name()`. The match can be a substring.

```toml
input_device = "EarPods"
output_device = "CABLE Input"
input_volume = 1.0

[[songs]]
file = "deg-deg-sussy.mp3"
shortcut = "CTRL+O"

[[songs]]
file = "another-song.mp3"
shortcut = "CTRL+P"
```

- `input_volume` is linear gain: `1.0` preserves volume, `0.5` halves it, and `2.0` doubles it.
- Each `file` must name an `.mp3` file in the project root; paths to other directories are rejected.
- Each `shortcut` must be unique and use `global-hotkey` syntax, such as `CTRL+O`, `CTRL+P`, `CTRL+SHIFT+K`, or `ALT+1`.
- Triggering a song restarts that song. Different songs may play concurrently and are mixed with the microphone audio.

## Input stream underrun/overrun reports

The audio backend can report an input underrun or overrun when it misses a real-time deadline. Soundboard requests a larger callback buffer when the selected device supports it and rate-limits repeated reports to one every five seconds. The report may still occur if the operating system, driver, USB bus, or another application cannot service the device in time.

If you hear dropouts, set the EarPods and virtual device to the same sample rate in the operating system audio settings, close other low-latency audio software, and reconnect the USB headset. If audio is clean, a rate-limited report alone does not mean the MP3 mixer has stopped working.

## Project layout

- `src/main.rs` coordinates the application lifecycle.
- `src/config.rs` creates, loads, and validates `config.toml`.
- `src/audio/` selects audio devices, routes microphone audio, decodes MP3 files, resamples audio, and performs mixing.
- `src/hotkeys.rs` registers global shortcuts and processes platform events.
- `src/tray.rs` creates the cross-platform system tray icon.
- `templates/config.toml` is the first-run configuration template.

## Validation

Run the project checks with:

```sh
cargo fmt --check
cargo check
cargo test
cargo clippy -- -D warnings
```
