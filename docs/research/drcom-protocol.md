# DRCom protocol

DRCom is the packet protocol between the iPad app and the robot's controller board, which the SDK calls "Betty" (class `DCBetty`). It runs over any byte stream. On the original Double that stream is the Bluetooth link described in [transport.md](transport.md).

## Packet layout

Confirmed on hardware, in both directions.

A raw packet:

| Offset | Size | Field |
|---|---|---|
| 0 | 1 | Start byte, always `0x00` |
| 1 | 2 | Length, big-endian. Counts the whole raw packet including start byte and checksum, so it is `data.len() + 6`. |
| 3 | 1 | Ack type |
| 4 | 1 | Command |
| 5 | n | Data |
| 5 + n | 1 | Checksum: sum of bytes 1 through 4 + n, truncated to 8 bits. The start byte is not included. |

On the wire, every raw byte goes out as a two-byte pair. The first byte is sent as `00 xx`, every following byte as `01 xx`. Since `00` only appears as a pair's first byte at the start of a packet, the receiver can treat `00 00` as a sync marker.

The SDK's parser resyncs whenever it sees `00` followed by `00`.

## Ack types

| Value | Meaning |
|---|---|
| 1 | Fire and forget |
| 2 | Sender wants an ack |
| 3 | This packet is an ack |

An ack echoes the command of the packet it acknowledges and carries one data byte, that packet's checksum. The SDK keeps type 2 packets in a pending list and retries them on a timer until the matching ack arrives. `-[DCBetty acknowledgeCommand:key:]` builds the reply when the robot sends a type 2 packet.

Confirmed on hardware for the robot acking our request. Not yet tested is the robot's behaviour when we don't ack its type 2 replies. It didn't visibly retransmit within about 6 seconds.

## Commands

Command IDs come from the `mov w2, #imm` and `mov w4, #imm` right before each `sendCommand:withData:acknowledgement:` call in the arm64 slice. Tried on hardware: `0x05`, `0x0c`, `0x0d`, `0x1f`, `0x20`, `0x25` and `0x26`.

### App to robot

| Cmd | Ack | SDK method | Status |
|---|---|---|---|
| `0x01` | 2 | `-[DCBetty requestConstants]` | static only |
| `0x05` | 1 | `-[DCBetty sendUserDrive:turn:]` | confirmed, payload below |
| `0x06` | 2 | `-[DCBetty startGraphData]` | static only |
| `0x07` | 2 | `-[DCBetty stopGraphData]` | static only |
| `0x0b` | 1 | `-[DCBetty sendPoleCommand:]` | static only, payload decoded below |
| `0x0c` | 2 | `-[DCBetty deployKickstand]` | confirmed, no data |
| `0x0d` | 2 | `-[DCBetty retractKickstand]` | confirmed, no data |
| `0x1f` | 1 | `-[DCBetty requestStatusData]` | confirmed, robot replies `0x20` |
| `0x25` | 2 | `-[DCBetty requestVersionData]` | confirmed, robot acks then replies `0x26` |
| `0x28` | 2 | `-[DCBetty turnByDegrees:]`, `turnByDegrees:whileDriving:` | static only |
| `0x29` | 2 | `-[DRDouble poleUp]` | static only, no data |
| `0x2a` | 2 | `-[DRDouble poleDown]` | static only, no data |
| `0x2b` | 2 | `-[DRDouble poleStop]` | static only, no data |
| `0x33`, `0x3a`, `0x37` | ?, ?, 2 | `-[DRDouble headPowerOn]` sends all three | static only |
| `0x34`, `0x3b`, `0x38` | ?, ?, 2 | `-[DRDouble headPowerOff]` sends all three | static only |
| `0x3c` | 2 | `-[DRDouble startTravelData]` | static only |
| `0x3d` | 2 | `-[DRDouble stopTravelData]` | static only |

A `?` means the value came from a register rather than an immediate.

Two groups are dangerous and should stay off-limits until there's a reason to touch them:

- Constants. `sendConstants:length:` and `sendConstantsAngle:...` write the balance controller's tuning values (angle, angle velocity, wheel, wheel velocity, integral, calibration, boosts). The Double balances on two wheels. Bad values could drop it on the floor.
- Bootloader. `0x13`, `0x15`, `0x17`, `0x19` and `0x1b` come from `loadHexData:...`, `sendBootloaderPing`, `bootloaderDidLaunch` and `bootloaderSendNextData`. These reflash the controller firmware.

## Drive, `0x05`

From `-[DCBetty sendUserDrive:turn:]`, `-[DRDouble drive:turn:]`, `-[DRDouble variableDrive:turn:]` and `-[DRDouble fireDriveTimer]`. Confirmed on hardware on 2026-12-01: after retracting the kickstands, the robot drove with this payload.

The payload is two bytes, `[drive, turn]`, sent with ack type 1. Each byte is 1 to 254 with 127 as neutral. `sendUserDrive:turn:` clamps both to 1..=254 before sending.

The public API only stores floats: `drive:turn:` sets drive to 1.0, -1.0 or 0 for forward, backward and stop, and clamps turn to -1.0..1.0. `variableDrive:turn:` clamps both. The conversion happens in `fireDriveTimer`:

```text
drive_byte = clamp(127 + floor(drive * 127), 1, 254)
turn_byte  = clamp(127 + floor(turn * -127), 1, 254)
```

The math is in `double`. Turn is negated, so turn +1.0 becomes byte 1 and -1.0 becomes 254. Positive turn rotates the robot clockwise seen from above, confirmed on hardware. Full forward is 254, full backward is 1.

`-[DRDouble init]` schedules `fireDriveTimer` every 0.2 seconds. Each tick it:

1. Resets drive and turn to 0.
2. Calls the delegate's `doubleDriveShouldUpdate:`, where the app calls `drive:turn:` again if it still wants to move.
3. Halves drive if `poleHeightPercent` is above 0.5.
4. Sends `sendUserDrive:turn:`.

Nothing in the drive path touches the kickstands. Apps call `retractKickstands` (`0x0d`) explicitly. On hardware, 0.4 s at drive 0.2 with the kickstands deployed (status byte 2 = 1) did nothing. After `0x0d` the robot stood up and the same command drove it. The robot ignores drive while parked.

So the SDK sends a drive packet five times a second, always, and a tick without an update sends stop. Whether the robot itself stops when packets stop is unknown. Treat it as a watchdog until proven otherwise, and always end with explicit stops.

## Pole, `0x0b` and `0x29` to `0x2b`

`poleUp`, `poleDown` and `poleStop` send `0x29`, `0x2a` and `0x2b` with ack type 2 and no data.

`-[DCBetty movePoleWithValue:]` takes an integer, computes `speed = clamp(value / 200.0, -1, 1)`, then `127 + floor(speed * 127)`, and passes it to `setPoleSpeed:` and `sendPoleCommand:`. That sends one byte, clamped to 1..=254, as `0x0b` with ack type 1.

### Robot to app

| Cmd | Ack | Meaning | Status |
|---|---|---|---|
| `0x20` | 2 | Status | confirmed |
| `0x26` | 2 | Version and serial | confirmed |
| any | 3 | Ack for one of our type 2 packets | confirmed for `0x25` |

The parser dispatches on `cmd - 2` through a jump table with 61 entries, so the robot can send other commands too. Travel data and graph data are the obvious ones not yet mapped.

## Status reply, `0x20`

Field meanings come from the SDK's debug format string `"Battery: %d%%, Pole: %d%%, Kickstand: %d, isChargingRobot: %d, isChargingiPad: %d"`, which reads data bytes 0 to 4 in order. The SDK also reads byte 8 when the data is at least 9 bytes long.

| Data byte | Field | At 24% | At 100% |
|---|---|---|---|
| 0 | Robot battery, percent | `0x18` | `0x64` |
| 1 | Pole height, percent | `0x00` | `0x00` |
| 2 | Kickstand state | `0x01` | `0x01` |
| 3 | Robot charging | `0x01` | `0x01` |
| 4 | iPad charging | `0x01` | `0x01` |
| 5 to 7 | unknown | `00 00 00` | `00 00 00` |
| 8 | Probably fully charged | `0x00` | `0x01` |
| 9 to 14 | unknown | `00 00 00 00 01 00` | `00 00 00 00 01 00` |

Byte 8 flipped from 0 to 1 when the battery reached 100%, and `DCBetty` has a "fully charged" field at `0xb93` next to "charging" at `0xb92`. Both captures were on the charger.

The SDK maps the raw kickstand byte to its public enum through the `lJTI31_2` jump table in `processByte:`. Resolved, and matching hardware traces from 2026-12-01:

| Raw | `DRKickstandState` | Seen on hardware |
|---|---|---|
| 0, 12+ | unknown | |
| 1 | deployed | parked |
| 2, 3 | retracted | 2 while standing |
| 4, 5, 6 | deploying | 4, 5, 6 in order, about 6 s in total |
| 7 to 11 | retracting | 9, then 10 for at least 5 s while balancing |

The robot reports finer phases than the SDK exposes. What each sub-step means is unknown.

## Version reply, `0x26`

| Data bytes | Captured value | Likely meaning |
|---|---|---|
| 0 | `0x04` | Hardware version |
| 1 | `0x16` | Firmware version, 22 |
| 2 | `0x03` | Bootloader version |
| 3 onward | `10-004982` in ASCII | Serial number |

The serial is certain since it matches the Bluetooth name. The order of the three version bytes is a guess based on the order of `hardwareVersion`, `firmwareVersion` and `bootloaderVersion` in `DCBetty`'s ivar layout.

The SDK's last change was "Fixed travel data on firmware 25 and above". This robot is on 22, so travel data may use the older format.

## Reduced mode

On 2026-11-30 the robot was in a different mode, with its LED blinking white. Holding the power button put it back into the normal charging indication: orange while charging, green when full. In that mode the same requests, from both `rfcomm.swift` and the Rust client, got:

- Version: hardware 4, firmware 0, bootloader 3, same serial.
- Status: ack type 1 instead of 2, and 11 data bytes, all zero except the last: `00 00 00 00 00 00 00 00 00 00 01`.

Firmware 0 with a valid bootloader version suggests the bootloader or a fallback was answering instead of the main firmware. Check that firmware reads 22 before sending anything that moves the robot.

## Captured exchange

RFCOMM channel 1, 2026-11-30. Timestamps are seconds since the script started.

```text
2.264 TX: 00 00 01 00 01 06 01 02 01 25 01 2d                       version request
2.340 RX: 00 00
2.342 RX: 01 00 01 07 01 03 01 25 01 2d 01 5c                         ack, cmd 0x25, key 0x2d
          00 00 01 00 01 12 01 02 01 26 01 04 01 16 01 03 01 31 01 30
          01 2d 01 30 01 30 01 34 01 39 01 38 01 32 01 1c             version reply
3.317 TX: 00 00 01 00 01 06 01 01 01 1f 01 26                       status request
3.380 RX: 00
3.381 RX: 00 01 00 01 15 01 02 01 20 01 18 01 00 01 01 01 01 01 01
          01 00 01 00 01 00 01 00 01 00 01 00 01 00 01 00 01 01 01 00
          01 53                                                        status reply
```

Bytes arrive split across reads at arbitrary points, including in the middle of a pair. The decoder has to work on a stream, not per read.

Decoded:

```text
len=7  ack=3 cmd=0x25 data=[2d]
len=18 ack=2 cmd=0x26 data=[04 16 03 31 30 2d 30 30 34 39 38 32]
len=21 ack=2 cmd=0x20 data=[18 00 01 01 01 00 00 00 00 00 00 00 00 01 00]
```

All three checksums verify.

## Encoder reference

The Python used to build the test packets:

```python
def encode(ack: int, cmd: int, data: bytes = b"") -> bytes:
    n = len(data) + 6
    raw = bytes([0, n >> 8, n & 0xFF, ack, cmd]) + data
    raw += bytes([sum(raw[1:]) & 0xFF])
    return b"".join(bytes([0 if i == 0 else 1, b]) for i, b in enumerate(raw))

assert encode(1, 0x1F).hex() == "0000010001060101011f0126"
assert encode(2, 0x25).hex() == "00000100010601020125012d"
```

## How this was found

The framework binary is a fat Mach-O with one relocatable object per architecture, not an archive.

1. `lipo -thin arm64 DoubleControlSDK -output sdk_arm64.o`
2. `xcrun llvm-objdump -d -r --no-show-raw-insn sdk_arm64.o`. Without `-r` every call and selector load shows up as an unresolved address.
3. Selector loads point at local labels like `l617`. To name them, map each label in `__objc_selrefs` through its relocation to the string in `__objc_methname`. `__objc_classrefs` and `__cfstring` work the same way. Get label addresses from `nm -a`.
4. Jump tables such as `lJTI31_1` sit in `__text` as signed 32-bit offsets from the `adr` instruction that uses them.

The useful methods:

- `+[DCBettyPacket packetWithAcknowledgement:command:data:delegate:]`, `-calculateChecksum` and `-dataRepresentation` define the send side.
- `-[DCBetty processByte:]` is the receive state machine and the dispatch for every incoming command. It's about 2400 instructions.
- `-[DCBetty openSessionForProtocol:]` shows the connect sequence. It sends `requestVersionData` then `requestStatusData`, with no other handshake.
