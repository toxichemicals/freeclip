# freeclip

<<<<<<< HEAD
Audio-only recorder and replay clipper for Linux and Windows. Output is Opus
(48 kHz stereo, 128 kbit/s) in your Downloads folder.
=======
Audio-only recorder and replay clipper for Linux, Windows and Android. Output
is Opus (48 kHz stereo, 128 kbit/s).
>>>>>>> dbbd3e0 (More Features & Android support!)

| Default | Action |
|---|---|
| Alt+G | Start recording |
| Alt+H | Stop recording |
| Alt+K | Turn the replay buffer on or off |
| Alt+J | Save the last 30 seconds (replay buffer must be on) |

<<<<<<< HEAD
The microphone and desktop audio are mixed into one track. Either can be set to
"None". Recording and the replay buffer can run at the same time.
=======
On Linux and Windows the microphone and desktop audio are mixed into one track
and either can be set to "None". Recording and the replay buffer can run at the
same time. Android has the same buttons, with the limits listed below.

## History and editor

The window has three tabs: **Record**, **History** and **Editor**. The same
code runs on Linux, Windows and Android.

**History** lists every recording, replay clip and exported edit, newest first,
with its length and age. It is kept in `history.txt` next to `config.txt`
(the newest 500 entries). "Edit" opens a file in the editor; "Remove from list"
forgets an entry but never deletes the audio.

**Editor** is a timeline with one lane per track. Clips on different lanes play
at the same time (that is how overlaying works). It reads Ogg Opus files (what
freeclip writes; mono or stereo files from other tools work too).

| Command | What it does |
|---|---|
| Play / Stop (Space) | Preview from the playhead (Linux: needs `pacat`, in pulseaudio-utils) |
| Split (S) | Cut the clip under the playhead in two |
| Cut / Copy | Act on the selected range, or on the selected clip |
| Paste | Insert the copy at the playhead and push later audio right |
| Overlay | Lay the copy over the audio at the playhead |
| Delete | Remove the selection. "Close gaps" decides whether later audio moves left |
| Volume slider | 0-200% for the selected clip or range (a range is split out first) |
| Add a clip | Insert or overlay any history entry, or any Opus file by path |
| Undo / Redo | Ctrl+Z / Ctrl+Y, up to 100 steps |
| Export | Mix everything down to a new `edit_<time>.opus` in the output folder |

Tap a clip to select it and put the playhead where you tapped. Drag along the
ruler to select a range. Drag a clip to move it; dropping it on another clip
moves it to a free lane, so the two overlap. Zoom with - / + / Fit.
>>>>>>> dbbd3e0 (More Features & Android support!)

## Requirements

- Rust (stable), from https://rustup.rs
<<<<<<< HEAD
- ffmpeg with libopus, on PATH or next to the audiorec executable
=======
- CMake and a C compiler (libopus is built from source)
- ffmpeg with libopus, on PATH or next to the executable
>>>>>>> dbbd3e0 (More Features & Android support!)
- Linux: `pactl` and `parec` (PulseAudio, or PipeWire with pipewire-pulse)

Debian/Ubuntu:

<<<<<<< HEAD
    sudo apt install ffmpeg pulseaudio-utils build-essential pkg-config \
=======
    sudo apt install ffmpeg pulseaudio-utils build-essential cmake pkg-config \
>>>>>>> dbbd3e0 (More Features & Android support!)
        libx11-dev libxkbcommon-dev libxkbcommon-x11-0 libgl1-mesa-dev

Fedora (ffmpeg-free includes libopus):

<<<<<<< HEAD
    sudo dnf install ffmpeg-free pulseaudio-utils gcc pkgconf-pkg-config \
=======
    sudo dnf install ffmpeg-free pulseaudio-utils gcc cmake pkgconf-pkg-config \
>>>>>>> dbbd3e0 (More Features & Android support!)
        libX11-devel libxkbcommon-devel libxkbcommon-x11 mesa-libGL-devel

Arch Linux:

<<<<<<< HEAD
    sudo pacman -S --needed ffmpeg libpulse base-devel pkgconf \
=======
    sudo pacman -S --needed ffmpeg libpulse base-devel cmake pkgconf \
>>>>>>> dbbd3e0 (More Features & Android support!)
        libx11 libxkbcommon libxkbcommon-x11 libglvnd mesa

Windows:

<<<<<<< HEAD
    winget install Gyan.FFmpeg
    (Rust's installer will offer the Visual Studio C++ build tools.)

## Build and run

    cargo build --release
    ./target/release/audiorec          # Windows: target\release\audiorec.exe
=======
    winget install Gyan.FFmpeg Kitware.CMake
    (Rust's installer will offer the Visual Studio C++ build tools.)

## Build and run (native)

    cargo build --release
    ./target/release/freeclip          # Windows: target\release\freeclip.exe

## Cross-compiling

One command, from any host:

    cargo xtask build <linux|linux-arm64|windows|android|android-arm|android-x86_64|TRIPLE> [--debug]

Output goes to `target/<triple>/release/`, and Android APKs to
`target/apk/freeclip-<abi>.apk`. When the target is the host, this is plain
cargo. Otherwise:

| Host | Linux target | Windows target | Android target |
|---|---|---|---|
| Linux | native / Zig | Zig (windows-gnu) | NDK |
| Windows | Zig | native (MSVC) | NDK |
| Termux | Zig (best effort) | Zig (best effort) | native, no NDK |

Setup for each tool:

- **Zig** (Linux and Windows targets from a foreign host):
  `cargo install cargo-zigbuild`, install Zig (https://ziglang.org/download),
  then `rustup target add x86_64-unknown-linux-gnu x86_64-pc-windows-gnu`.
  Linux binaries are built against glibc 2.28. On a Windows host also install
  Ninja (`winget install Ninja-build.Ninja`).
- **Android from Linux or Windows**:
  `rustup target add aarch64-linux-android`, then install the Android SDK
  command-line tools and run
  `sdkmanager "ndk;27.0.12077973" "build-tools;34.0.0" "platforms;android-34"`.
  Set `ANDROID_HOME` (the NDK is found inside it, or set `ANDROID_NDK_HOME`).
  You also need a JDK (for `keytool` and `apksigner`) and, on Windows, Ninja.
- **Termux**: its Rust builds for Android natively, so the NDK is not used.
  `pkg install rust cmake clang make openjdk-17 aapt2 apksigner` (add
  `zipalign` if `pkg search zipalign` finds it; package names change, so check
  with `pkg search`). `android.jar` is taken from `$PREFIX/share/aapt`, or set
  `ANDROID_JAR`. For Linux and Windows targets from Termux, install rustup from
  https://rustup.rs instead of Termux's `rust` package (it supports
  aarch64-linux-android), then follow the Zig steps above.

Supports Android 6.0 (API 23) and newer. On Termux, `./build_termux.sh` does the extra steps the NDK normally handles:
it links against `libc++_shared` (using the shim in `android-host-bfiles/`) and
bundles it in the APK. Pass the usual xtask arguments, e.g.
`./build_termux.sh android --debug`.

Debug-signed APKs are fine for sideloading. To sign with your own key, set
`ANDROID_KEYSTORE` and `ANDROID_KEYSTORE_PASS`. Install with
`adb install target/apk/freeclip-arm64-v8a.apk`, or on Termux
`termux-open target/apk/freeclip-arm64-v8a.apk`.

## Android

- Records the microphone. Optionally (off by default) it also records the audio
  other apps play, which needs Android 10+ and uses a small Java foreground
  service (`android/java`). Tick "Record their audio"; Android then shows its
  screen-capture dialog each time capture starts (press record again after
  allowing). Apps that block audio capture are not recorded. The build needs a
  JDK (`javac`) and `d8`, which is in the SDK build-tools (or set `D8`);
  `build_termux.sh` fetches it.
- Keep the app open while recording. Android 11+ silences the microphone of
  background apps; a microphone foreground service is the fix and is not done.
- No global hotkeys. Use the on-screen buttons.
- The first time you press record, Android asks for the microphone permission;
  press record again after allowing it.
- Files are saved to `/storage/emulated/0/Download`. The app asks for storage
  access the first time you record: Android 6-10 shows a permission dialog;
  Android 11+ opens Settings, where you switch on "All files access" for
  freeclip and come back. If you decline, recordings go to
  `Android/data/dev.freeclip.recorder/files/Recordings` instead (Android 11+
  hides that folder from most file managers; use
  `adb pull /sdcard/Android/data/dev.freeclip.recorder/files/Recordings`).
- Settings live in the app's private storage.
>>>>>>> dbbd3e0 (More Features & Android support!)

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
<<<<<<< HEAD
- Settings live in `~/.config/audiorec/config.txt` or
  `%APPDATA%\audiorec\config.txt`.

## Tests (Linux, no crates needed)

    rustc --edition 2021 --test src/backend/mod.rs -o /tmp/audiorec-tests && /tmp/audiorec-tests
=======
- Settings live in `~/.config/freeclip/config.txt` or
  `%APPDATA%\freeclip\config.txt`.

## Tests (Linux, no crates needed)

    rustc --edition 2021 --test --cfg standalone src/backend/mod.rs -o /tmp/freeclip-tests \
        -C link-arg=/path/to/libopus.so && /tmp/freeclip-tests
>>>>>>> dbbd3e0 (More Features & Android support!)
