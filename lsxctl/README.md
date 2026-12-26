# lsxctl — KEF LSX (gen 1) control app for Windows

Native Windows control app for the original KEF LSX. One `.exe`, straight to the
speaker on TCP 50001 — no server, no NAS, no internet, no login.

![main window](shots/final_main.png)

## What it does

| Control | Notes |
|---|---|
| Volume 0–100 | Drag the dial, mouse wheel, Up/Down keys. Optimistic UI, value written & read back |
| Mute | Toggle, without losing the level |
| Source | Wi-Fi / Optical / Aux / USB / Bluetooth — selecting one powers the speaker on |
| Power | On / Standby. Moves auto-standby to 60 min before switching off (stock firmware bug) |
| Transport | prev / play-pause / next (Wi-Fi source only, dimmed otherwise) |
| Desk EQ | −6.0 … 0.0 dB in 0.5 steps, numeric value shown |
| Wall EQ | −6.0 … 0.0 dB in 0.5 steps, numeric value shown |
| Auto standby | 20 min / 60 min / Never |
| Invert L/R | speaker L/R placement setting |
| Device info | model, firmware, device name + Refresh |

Behaviour that matters on this speaker:

- **Single-session control server.** The app keeps one TCP connection, polls once a
  second while you're active, and **releases the link 15 s after the last action** so
  the KEF phone app and the remote still work. Settings → "Release link now" does it
  immediately.
- **Writes are verified**: the protocol never echoes SET values, so every write is
  read back and mismatches are surfaced in the status bar.
- **Reconnects by itself**: while the speaker is unreachable the app retries about
  once a second, backing off; status bar and pill show the state and the last error.
- **Config** lives in `%APPDATA%\lsxctl\config.txt` (`host=…`, `port=…`). Default is
  `192.168.1.101:50001`. Use Settings to change it.

Not on TCP 50001 (stock firmware limitation, use the KEF app): treble trim, bass
extension, sub high/low-pass, sub gain/polarity, phase correction.

## Run

1. Grab `lsxctl-0.1.0-windows-x64.exe` from the repo's **Releases** page (or build it
   below) and run it — nothing to install.
2. Settings → set the speaker IP if it is not `192.168.1.101` → *Save & connect*.

Requirements: Windows 10/11 x64 with a normal GPU driver (OpenGL 3 via opengl32).

## Build

Layout:

```
crates/kef-protocol   protocol + session client, no dependencies, unit tests
crates/lsxctl-app     egui/eframe UI + worker thread
tools/mock_speaker.py Python mock of the speaker on TCP 50001 (dev/testing)
scripts/zigcc         Zig-based cross-linker for x86_64-pc-windows-gnu
scripts/build-windows.sh
shots/                UI screenshots (taken by the app itself under Xvfb)
```

On Windows with Rust installed (`rustup` + MSVC build tools):

```powershell
cargo test
cargo build --release
# -> target\release\lsxctl.exe
```

Cross-compiling from Linux (optional — the CI builds the Windows exe natively on a
`windows-latest` runner):

```bash
rustup target add x86_64-pc-windows-gnu
# needs Zig 0.17 at ~/.local/zig/zig and three extra import libs
# (libsynchronization.a, libmsvcrt.a, libpthread.a) in ~/.local/xwin/lib
cp .cargo/config.toml.example .cargo/config.toml   # then fix the absolute linker path
cargo test
scripts/build-windows.sh        # -> dist/lsxctl-0.1.0-windows-x64.exe
```

Why Zig: the Linux box used for development has no mingw-w64 gcc. `scripts/zigcc`
wraps `zig cc`, strips rustc's `-Wl,-Bstatic/-Bdynamic` (Zig switches to a lookup mode
that rejects mingw import libs after `-Bstatic`) and adds `-L` for the
`windows-targets` import lib plus the three import libs Zig 0.17 does not ship.
`rustflags = ["-C","link-self-contained=no"]` avoids rustc's own lib-lookup path.

## Test

```bash
cargo test                                  # 5 tests: framing, codecs, service on mock TCP server, worker loop
python3 tools/mock_speaker.py 50001 &       # standalone mock speaker
```

Dev aid: set `LSXCTL_SHOT=/path/out.png` (and `LSXCTL_SHOT_SETTINGS=1` for the
settings window) to save one screenshot of the running app after 3 s and exit.

## Known limits / next

- No auto-discovery yet (mDNS/SSDP don't cross the double NAT; IP + port only).
- No tray icon, no global media keys, no profiles/presets yet.
- v0.1 speaks the stock 50001 protocol only; deeper EQ needs the firmware work
  (see `../docs/ROADMAP.md`).
- iOS/iPadOS app (D2) not started — awaits the distribution path decision.
