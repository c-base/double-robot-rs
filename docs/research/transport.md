# Transport

## How the official SDK talks to the robot

The iOS SDK uses Apple's ExternalAccessory framework. The robot is an MFi accessory with the protocol string `com.doublerobotics.pancho`, and the SDK opens an `EASession` for it. That session hands the app a plain `NSInputStream`/`NSOutputStream` pair. Everything above that is Double's own packet protocol, which the SDK calls DRCom. See [drcom-protocol.md](drcom-protocol.md).

On the original Double the iPad reaches the base over Bluetooth, paired from Settings > Bluetooth. The USB port inside the iPad mount only charges the iPad. Plugging a cable from that port into a Mac does nothing useful. Sources: the [Double user manual](https://www.doublerobotics.com/Double-User-Manual.pdf) and [IEEE Spectrum's launch coverage](https://spectrum.ieee.org/double-robotics-taking-on-telepresence-with-mobile-ipad-base).

The SDK binary only ships `armv7` and `arm64` iOS device slices, so it can't be linked into a macOS program anyway.

## What the robot advertises

Confirmed on hardware.

| Field | Value |
|---|---|
| Name | `Double 10-004982` (the suffix is the serial number) |
| Address | `00:06:66:68:E3:32` |
| Class of device | `0x002704`, which is "wearable, wristwatch". macOS lists it as a watch. |
| Bluetooth module | Roving Networks, going by the `00:06:66` OUI. Probably an RN-41 or RN-42 with iAP firmware. |

SDP records:

| RFCOMM channel | Service class UUID | Name | Meaning |
|---|---|---|---|
| 1 | `0x1101` | `RN-SPP` | Standard Serial Port Profile |
| 2 | `00000000-deca-fade-deca-deafdecacaff` | none | Apple iAP |

The `...decacaff` UUID is the original iAP (iAP1) over Bluetooth. iAP2 uses `...decacafe`. I'm going from memory on that pairing and haven't checked it against a spec.

## Channel 1 carries DRCom directly

Confirmed on hardware. Opening RFCOMM channel 1 and writing DRCom packets gets DRCom replies back. No iAP handshake, no authentication. The Roving Networks module seems to route both the SPP and iAP links to the same UART on the robot's controller board.

This means a Mac client only needs:

1. An RFCOMM connection to channel 1.
2. The DRCom framing.

The robot sends nothing on its own. A 20 second passive listen on a fresh connection received zero bytes. It answers requests.

## Doing RFCOMM from macOS

Classic Bluetooth RFCOMM on macOS only goes through Apple's IOBluetooth framework, which is Objective-C.

- Swift can call it directly. `IOBluetoothDevice.openRFCOMMChannelSync(_:withChannelID:delegate:)` plus an `IOBluetoothRFCOMMChannelDelegate` is about 50 lines. This is what the test script used.
- From Rust, [`objc2-io-bluetooth`](https://crates.io/crates/objc2-io-bluetooth) (0.3.2) has generated bindings. The delegate has to be defined as an Objective-C class with `objc2`'s class macros, and something has to pump a run loop. Workable, few examples around.
- `btleplug` is BLE only and can't do RFCOMM. `bluer` is Linux only.

A reasonable split is to put the transport behind a `Read + Write` style trait. Start with a small Swift helper that pipes bytes over stdin/stdout or a Unix socket, then swap in `objc2-io-bluetooth` later if it's worth it.

macOS gates Bluetooth behind a privacy permission (`NSBluetoothAlwaysUsageDescription`). Running from a terminal that already has Bluetooth access worked. A bare CLI binary launched some other way may get refused or killed, and might need to live inside a minimal `.app` bundle.

## Gotchas seen during testing

- The robot pairs without a PIN. The first `openConnection()` from the Mac paired it silently. If the iPad stops seeing the robot, remove the pairing in System Settings > Bluetooth.
- The baseband connection took about 8 seconds to come up.
- An SDP query against an unconnected device timed out after 30 seconds. Opening the connection first, then querying, returned results right away.
- Roving Networks modules enter a remote command mode when they receive `$$$` shortly after power-on. Stray bytes could reconfigure the module. Only send well-formed DRCom packets, and keep test payloads free of `0x24` runs.
