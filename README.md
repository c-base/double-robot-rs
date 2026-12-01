# double-robot-rs

Drive an original Double telepresence robot (the Double 1) from a Mac. No iPad, no Double app. The robot's base speaks a small serial protocol over Bluetooth RFCOMM, and this repo talks to it directly.

Double's iOS SDK is the only documentation there is, so everything here came from disassembling it and poking at one robot. Driving, turning, the kickstands and the status readout all work on that robot. The pole commands are wired up but less tested, and nobody knows yet whether the robot stops by itself when commands stop arriving.

## Running it

You need macOS and a robot switched on near the Mac. If the robot isn't paired yet, pass its Bluetooth address once. The first connection pairs it without a PIN.

```sh
cargo run -p double-cli -- devices     # paired Bluetooth devices
cargo run -p double-cli -- info        # firmware version, battery, pole, kickstand
cargo run -p double-cli -- teleop      # drive with WASD or the arrow keys
```

It picks the first paired device whose name starts with "Double ". Pass an address or set `DOUBLE_ADDRESS` to choose another one. Run with no arguments to see the other commands.

In teleop, press `u` to stand the robot up first. It ignores drive while parked on its kickstands. `p` parks it again and `q` quits. Teleop works best in a terminal that reports key release (Ghostty, kitty, WezTerm, recent iTerm2), because the robot then stops the moment you let go of a key.

This moves a real robot with an iPad on top. Start at low speed with someone standing next to it.

## Layout

The workspace is split into small crates, one per layer:

- `drcom` encodes and decodes DRCom packets.
- `double-proto` has the commands and replies.
- `double-session` handles acks and resends over any byte stream.
- `double-bt-macos` opens the RFCOMM link through IOBluetooth.
- `double-cli` builds the `double` binary.

Only `double-bt-macos` uses macOS APIs. Another transport would only need to provide a `Read + Write` link for the session.

The protocol notes are in [docs/research](docs/research/README.md). They mark what was confirmed on hardware and what only comes from the SDK.

## License

MIT or Apache-2.0.
