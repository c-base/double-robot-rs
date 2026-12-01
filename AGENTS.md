# AGENTS.md

This file provides guidance to coding agents when working with code in this repository.

Drives an original Double telepresence robot (Double 1) from a Mac over Bluetooth RFCOMM, using the reverse-engineered DRCom protocol. Protocol and transport facts live in `docs/research/` (start at its `README.md`). Read `drcom-protocol.md` before touching commands or message parsing. When hardware confirms or contradicts something, update it there and keep its confirmed-vs-SDK-only marking. The SDK being reverse-engineered sits in `Basic-Control-SDK-iOS/` (gitignored).

## Commands

```sh
cargo clippy --workspace --all-targets   # lints: clippy pedantic, unsafe denied outside double-bt-macos
cargo test --workspace
cargo test -p drcom --test capture <name>   # one test
cargo run -p double-cli -- <subcommand>     # no args prints usage
```

## Crate layering

Each crate owns one layer and depends only on the ones above it:

1. `drcom`: wire codec (packet framing, checksums, byte-pair escaping, a resyncing decoder). No dependencies.
2. `double-proto`: command IDs, typed outgoing `Request`/`Motion` and incoming `Message`, the byte formulas taken from the SDK.
3. `double-session`: acks and retries over any `Read + Write`. It acks every type 2 packet from the robot and resends ours until acked. Transport-agnostic, so tests use a fake link.
4. `double-bt-macos`: the RFCOMM link. IOBluetooth only works on the main thread, so `double_bt_macos::run` takes over the main thread to pump the run loop and runs your closure on a worker; `RfcommLink` forwards to the main thread over channels. All robot code must run inside `run`. Reads follow the session's contract: `TimedOut`/`WouldBlock` when idle, `Ok(0)` when closed.
5. `double-cli`: the `double` binary. `robot.rs` has the one-shot commands, `teleop.rs` keyboard driving.

Tests are light on purpose (quick prototyping). They replay real captured bytes from the robot.

## Robot safety

- Ask the user before running anything that moves the robot: `drive`, `kickstand`, `teleop`, or any new motion command. Run read-only commands (`devices`, `info`) freely.
- Never send the balance-constant commands (the SDK's `sendConstants*`) or bootloader commands (`0x13`, `0x15`, `0x17`, `0x19`, `0x1b`). They can tip the robot over or reflash it. `double-proto` leaves them out on purpose.
- Keep `$$$` (`0x24 0x24 0x24`) off the link; it drops the Bluetooth module into its command mode.
- Drive must be streamed every 200 ms and followed by a stop, the way the SDK does. Whether the robot has a watchdog that stops it on its own is untested, so every exit path sends stop.

## Conventions

- Version control is jj, not raw git. Commit messages are conventional (`feat:`, `docs:`, `fix:`). Auto-track only covers `src/` paths at the repo root, so run `jj file track <path>` for new files elsewhere, which includes everything under `crates/`.
- Prose (docs, READMEs, PR bodies) uses sentence-case headings, plain words, and commas or periods in place of em dashes.
- Leave Claude's memory directory alone; the user turned memory off.
