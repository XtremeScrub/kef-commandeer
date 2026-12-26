# KEF Commandeer

**Open control stack for the KEF LSX (gen 1, model SP3994).** A native Windows control
app, an iOS/iPadOS remote, and a lean-firmware project for a speaker KEF stopped
caring about in 2019.

![lsxctl main window](lsxctl/shots/final_main.png)

The original LSX sounds good and behaves badly: the official app is slow, its control
server is single-session and wedges, and the "EQ" is two coarse shelving sliders with
no numbers. KEF Commandeer takes the thing back.

| Part | What | Status |
|---|---|---|
| **lsxctl** | Rust native Windows control app — one small `.exe`, talks straight to the speaker on TCP 50001, no server / no internet | **v0.1 — download from Releases** (streaming / DLNA push next) |
| **LSX Remote** | iOS / iPadOS app (SwiftUI, direct LAN) — **one app for what KEF Connect and KEF Stream did**: control + browse/stream | planned (CI-built, AltStore install path) |
| **Lean firmware** | tuning-first patch set for the stock image: config tier first (no feature removal — Spotify Connect, multiroom, factory reset stay); code/DSP only with a proven recovery path | research stage — **nothing flashed or distributed** |

## Download

Grab `lsxctl-0.1.0-windows-x64.exe` from the
[Releases](../../releases) page (Windows 10/11 x64, single file, no installer).

First launch: the app defaults to `192.168.1.101:50001` — open **Settings** and set
your speaker's LAN address, then *Save & connect*. See
[`lsxctl/README.md`](lsxctl/README.md) for what it does (volume dial, mute, sources,
power, transport, Desk/Wall EQ with numeric dB, auto-standby, L/R invert, device info)
and how the single-session control link is handled.

## Repository layout

```
lsxctl/                Rust workspace
  crates/kef-protocol  TCP 50001 protocol, session client, unit tests (no deps)
  crates/lsxctl-app    egui/eframe UI + worker thread
  tools/mock_speaker.py  Python mock speaker for development and tests
  shots/               UI screenshots
  scripts/             build helpers (Windows-native or cross-compile)
firmware/              firmware tooling — research notes only for now (no vendor code)
docs/ROADMAP.md        phases, gates and the live risk register
.github/workflows/     CI: tests, Windows build, release assets
```

## How it works (short version)

The LSX master exposes an undocumented, unauthenticated control protocol on **TCP
50001**: `'G' reg` reads a register, `'S' reg len payload` writes one, replies come
back as `'R' reg len payload crc8`. Writes never echo — every write is verified by
reading the register back. The speaker's control server is effectively
**single-session** and stops listening after a client disappears, so any well-behaved
client keeps one connection, polls only while the user is active and releases the link
when idle (lsxctl does this after 15 s).

The protocol was mapped by earlier public reverse-engineering work —
[BadLiveware/kef-lsx](https://github.com/BadLiveware/kef-lsx),
[basnijholt/aiokef](https://github.com/basnijholt/aiokef) — and the platform notes in
[zarif98/kef-lsx-notes](https://github.com/zarif98/kef-lsx-notes). None of their code
is bundled here; their repositories are the place to look for wire-format research.

## Legal & safety

- Independent hobby project. **Not affiliated with, endorsed by, or supported by KEF.**
  KEF and LSX are trademarks of their respective owners.
- **No KEF firmware, no KEF/BridgeCo code and no third-party reverse-engineering
  scripts are distributed here.** Firmware tooling (when it exists) will only patch
  firmware images the user downloads themselves from KEF's public update servers, and
  only ever touches the application segments — never the bootloader.
- Flashing modified firmware can brick a speaker. Nothing here is for unattended use;
  every firmware step carries an explicit pre-flight checklist and rollback plan.
- Licence: [MIT](LICENSE) for the code in this repository.
