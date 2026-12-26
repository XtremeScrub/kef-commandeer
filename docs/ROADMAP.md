# Roadmap, phases & risk register

Public version of the working plan. Private working notes (home-network details,
check-in log) stay out of this repository.

## 1. Goal

Make the KEF LSX (gen 1) feel like a polished, fast, reliable product again, across
three deliverables:

| # | Deliverable | Runs on | Talks to |
|---|---|---|---|
| D1 | **lsxctl** — Rust native Windows control app | Windows 10/11 x64 | speaker TCP 50001 over LAN — no server, no internet |
| D2 | **LSX Remote** — iOS / iPadOS app | iPhone + iPad | speaker TCP 50001 over LAN |
| D3 | **Lean firmware** for the speaker itself | LSX master (Microchip CY920 ARM9 streamer + ADI ADAU1451 DSP) | — |

Success criteria ("polished"):

- Apps launch in <1 s, show live state within 200 ms, controls respond in <150 ms UI /
  <300 ms audible.
- No host, no cloud, no login; an internet outage changes nothing.
- Control reliability: speaker's 50001 endpoint reachable ≥99.9 % of checks; clients
  handle the single-session server, the idle-close quirk and the stall bug
  transparently.
- Measure first: cold boot → audio, standby → audio, input-switch latency, 24 h
  dropout count, control-server uptime — then set targets from those numbers.

## 2. What "lean firmware" can and cannot be

It **cannot** be a clean-slate rewrite: the streaming firmware is Microchip/BridgeCo
**JukeBlox on ThreadX** (ARM9, no sources, scatter-loaded; the vendor DSP program is
generated graphically with SigmaStudio, not hand-written C). There is no realistic path
to a JukeBlox replacement for the CY920.

It **can** be a stripped, patched, hardened version of the stock image:

| Tier | What changes | Safety lever | Status |
|---|---|---|---|
| F0 | Re-pack the stock payload byte-identical | proves toolchain, upload path, rollback | planned first step |
| F1 | **Config tier** — the CNE text config (seg1): tuning only (device naming, wake/standby, AirPlay buffering) — **no feature removal**: Spotify Connect, multiroom and the KEF Connect factory-reset path must keep working | edits config text, recompute CRC-32 | ready (gated) |
| F2 | **Code tier** — seg0 patches: fast boot path, control-server always-listening / multi-session / wedge fix, mDNS/DHCP-renew resilience, watchdog, telemetry hook, input-switch simplification | **blocked** on decoding the scatter/region format and on a proven recovery path | research only |
| F3 | **DSP tier** — real PEQ, sub HP/LP with slopes and delay, loudness, limiter tuning | ADAU1451 program load path unverified; strict safety bounds required | research only |

Public facts behind this plan (from the reference RE notes, not from this repo):
firmware images are BridgeCo `bCoD` containers protected by **CRC-32 only — not
cryptographically signed**; the DSP is an ADAU1451; there is a BridgeCo debug shell on
the physical UART1; whether a failed boot auto-enters BSL/XModem is unconfirmed, so the
plan assumes it does **not**.

## 3. Phases and gates

| Phase | Work | Output | Gate |
|---|---|---|---|
| **P0** | Protocol baseline, read-only: register sweep, control-server behaviour over 24 h, timings | protocol spec + baseline numbers | — |
| **P1** | lsxctl (Windows app) on the stock protocol — **done, v0.1** | `lsxctl.exe` + source | review on hardware |
| **P2** | LSX Remote (iOS/iPadOS): SwiftUI, same feature set | CI-built unsigned `.ipa`, installed via AltStore | works on the phone |
| **P3** | Firmware research spike (read-only): decode scatter/region format → memory map; CNE map; upload handler; DSP load path; session/watchdog code | feasibility memo + ranked patch list | **G1 — memo reviewed before anything else** |
| **P4** | F0 dry-run: re-pack stock byte-identical; verify; wired flash | tooling + proof the flash path works | **G2 — pre-flash check-in** |
| **P5** | F1 config-tier build | patched `.fw` v1 | **G3 — check-in per image** |
| **P6** | F2 code-tier patches | patched `.fw` v2 | **G4 — check-in + recovery path in place** |
| **P7** | F3 DSP research / prototype | PEQ + sub-integration prototype | **G5 — check-in + safety bounds** |

Hard rule: **no write to the speaker without a pre-flash check-in** covering image
sha256, changed bytes, CRC proof, upload method, rollback steps and recovery plan — and
an explicit go-ahead. No unattended or automatic flashing.

## 4. Risk register

Likelihoods are engineering estimates, not measurements.

| ID | Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|---|
| F1 | Flash of a modified image leaves the master unbootable | 3–5 % dry-run/config · 10–20 % code tier | High | dry-run repack first; CRC-verify; wired Ethernet + stable power during flash; stock rollback image; never touch the bootloader |
| F2 | Failed boot does **not** auto-enter BSL/XModem → rescue needs fine-pitch UART or the rescue pin | 40–50 % (unconfirmed) | High | assume it does not; settle UART access (or a donor unit) before any code-tier flash |
| F3 | Code segment cannot be rebuilt reliably (scatter-loaded / compressed regions undecoded) | ~60 % blocks code tier until cracked | Medium — schedule | Ghidra GUI spike; in-place trampoline patches for single-function fixes; config tier delivers value meanwhile |
| F4 | Upload path rejects a modified image (format / version / manifest checks) | 20–30 % | Low | study the upload handler; match version fields; BSL XModem fallback |
| F5 | Image boots but crashes later in some input/network state | 20–30 % (code tier) | Medium | emulation harness + protocol replay + input matrix; 48 h soak; watchdog; rollback one flash away |
| F6 | DSP/EQ overhaul unreachable via firmware (ADAU1451 load path not in the image) | 50–60 % | Medium | read-only spike first; app + existing register EQ carry the UX |
| F7 | Bad DSP values damage the drivers | <5 % with bounds enforced | High | keep stock HPF/limiters; no boost outside the stock envelope; measure with a mic |
| F8 | "Lean" config removal breaks a flow (pairing, wake, fallback input) | 10–20 % | Low (rollback) | one key per build; test matrix per flash |
| F9 | Flash interrupted by power or link loss | <1 % wired · 3–5 % Wi-Fi | High | wired upload; link check; short window |
| F10 | Version rules block reflashing or later official updates | 5–10 % | Low | keep stock image + manifest offline; version field editable |
| F11 | Residual slowness/dropouts are environmental (Wi-Fi, double NAT) not firmware | 50–60 % partly | Medium — expectations | measure before/after; move the speaker to a single-NAT 5 GHz network where possible |
| A1 | Single-session 50001 collisions (our app + phone + official app) | 100 % behaviour | Medium UX | connect on demand, release after 15 s idle, reconnect with backoff, show "in use" state; firmware multi-session fix later |
| A2 | App cannot auto-discover the speaker on another subnet | ~70 % | Low–medium | saved IP + manual entry (+ unicast scan planned) |
| A3 | Stock 50001 lacks treble trim / bass extension / phase / sub settings | ~50 % missing | Low | read-only register sweep; feature-detect in UI; firmware tier later |
| A4 | iOS distribution friction without a Mac / paid account | known | Medium — delay | CI-built unsigned `.ipa` + AltStore (free Apple ID, 7-day re-sign) |
| A5 | egui look not polished enough on first pass | 20–30 % | Low | custom widgets; Tauri shell as fallback |

## 5. Decisions on record

- Build order: **Windows app first, then read-only firmware research**.
- iOS distribution: **CI (GitHub Actions macOS) → unsigned `.ipa` → AltStore** with a free
  Apple ID (7-day re-sign).
- Firmware posture: **config tier only** until a proven recovery path (UART pickup /
  donor unit) exists. Code tier and DSP tier are read-only research until then.
- Networking: the apps stay LAN-direct and use saved-IP configuration; no dependency on
  mDNS discovery working across NAT.
- Product direction: **more features + efficiency, not fewer** — keep Spotify Connect,
  keep Sirius/multiroom dormant-and-intact, keep the KEF Connect factory-reset button
  working (hard acceptance criterion for every firmware image); one unified app does
  control **and** streaming (DLNA/UPnP browsing + push) on iOS and Windows.

## 6. Protocol reference (stock firmware)

Registers used by lsxctl (TCP 50001; more detail in `lsxctl/crates/kef-protocol`):

| Reg | Meaning |
|---|---|
| `0x10` | module/firmware version (XML-ish text) |
| `0x17` | model (XML `<Model>SP3994</Model>`) |
| `0x20` | device name |
| `0x25` | volume 0–100, bit 7 = mute |
| `0x28` / `0x29` | Desk / Wall EQ, index + 128 (`0xff` = not exposed) |
| `0x30` | bitfield: `0x80` power-off, `0x40` L/R invert, `0x30` standby (00=20 min, 01=60 min, 10=never), `0x0f` input (2=wifi, 9=bt, a=aux, b=optical, c=usb) |
| `0x31` | transport: `0x81` play/pause, `0x82` next, `0x83` prev |

Known stock-firmware bug: powering off while auto-standby is 20 min wedges the control
server — lsxctl moves standby to 60 min first.
