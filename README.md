# freeclip

Audio-only recorder and replay clipper for Linux and Windows. Output is Opus
(48 kHz stereo, 128 kbit/s) in your Downloads folder.

| Default | Action |
|---|---|
| Alt+G | Start recording |
| Alt+H | Stop recording |
| Alt+K | Turn the replay buffer on or off |
| Alt+J | Save the last 30 seconds (replay buffer must be on) |

The microphone and desktop audio are mixed into one track. Either can be set to
"None". Recording and the replay buffer can run at the same time.

## Requirements

- Rust (stable), from https://rustup.rs
- ffmpeg with libopus, on PATH or next to the audiorec executable
- Linux: `pactl` and `parec` (PulseAudio, or PipeWire with pipewire-pulse)

Debian/Ubuntu:

    sudo apt install ffmpeg pulseaudio-utils build-essential pkg-config \
        libx11-dev libxkbcommon-dev libxkbcommon-x11-0 libgl1-mesa-dev

Fedora (ffmpeg-free includes libopus):

    sudo dnf install ffmpeg-free pulseaudio-utils gcc pkgconf-pkg-config \
        libX11-devel libxkbcommon-devel libxkbcommon-x11 mesa-libGL-devel

Arch Linux:

    sudo pacman -S --needed ffmpeg libpulse base-devel pkgconf \
        libx11 libxkbcommon libxkbcommon-x11 libglvnd mesa

Windows:

    winget install Gyan.FFmpeg
    (Rust's installer will offer the Visual Studio C++ build tools.)

## Build and run

    cargo build --release
    ./target/release/audiorec          # Windows: target\release\audiorec.exe

## Notes

- Keep the program running (minimized is fine). Closing the window quits and
  finalizes any recording in progress.
- Wayland does not let applications grab global hotkeys. Bind the commands
  `freeclip record`, `stop`, `clip`, `replay` (use the full path to the binary)
  in your desktop's keyboard settings.
- Linux "All desktop audio" mixes every output sink that exists when capture
  starts. A sink plugged in later is picked up after you stop and start again.
  If you use virtual sinks that forward to a hardware sink (EasyEffects, loopback
  modules), pick one sink instead, or the sound may be doubled.
- Windows records the current default output device. After switching outputs,
  stop and start capture again.
- Settings live in `~/.config/audiorec/config.txt` or
  `%APPDATA%\audiorec\config.txt`.

## Tests (Linux, no crates needed)

    rustc --edition 2021 --test src/backend/mod.rs -o /tmp/audiorec-tests && /tmp/audiorec-tests
