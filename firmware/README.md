# Firmware — research stage (no binaries, no vendor code)

Nothing in this folder flashes anything yet. This is the plan of record for the
firmware part of KEF Commandeer; see [`../docs/ROADMAP.md`](../docs/ROADMAP.md) for the
phases, gates and risk register.

## Where the firmware comes from

KEF publishes LSX firmware through an undocumented manifest on its public CDN
(`assets.kef.com/pm/pm_firmware/lsx/LSXUpdate.json`), which currently points at
`KEF_LSX_V520_S270_D100.fw`. That file is KEF / BridgeCo proprietary code — **it is
not stored in this repository and must not be redistributed**. Tooling here (when
published) will operate on images you download yourself.

## What is publicly known about the image

- Container: BridgeCo `bCoD` with a CRC-32 body check and a three-segment table;
  integrity is **CRC-32 only, the image is not cryptographically signed**.
- Segments: main ARM9 image (ThreadX + KnOS/JukeBlox), a text CNE config, and FFS
  resources (web UI etc.).
- Bootloader / BSL lives in a separate flash partition that is not part of the
  downloadable image, and a failed boot's auto-recovery is unconfirmed — plan assumes
  it does not auto-recover.
- The audio DSP (ADAU1451) runs a program that is not shipped as C source; its load
  path is still an open question.

Platform reverse-engineering notes and the container parser live in
[zarif98/kef-lsx-notes](https://github.com/zarif98/kef-lsx-notes) (no licence stated —
read there, link here, don't copy).

## Planned order

1. **F0** — re-pack the stock payload byte-identical, validate CRCs, flash it wired
   and confirm the upload + rollback path works without changing behaviour.
2. **F1** — config tier: edit only CNE keys (unused services off, device naming,
   standby/wake tuning, segments 1–2), flash only after a per-image check-in.
3. **F2/F3** — code and DSP tiers: research only until a recovery path is proven.

## Hard rules

- Never modify the bootloader/BSL — application segments only.
- Wired Ethernet, stable power, readback verification, stock image at hand for rollback.
- Every flashed image gets a signed-off check-in: sha256, changed bytes, CRC proof,
  upload route, rollback and recovery steps.
- Distribute patch tools, never patched images.
