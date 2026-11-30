# Research notes

Notes from reverse-engineering the original Double telepresence robot (Double 1) so a Mac can drive it without the old iPad app. Everything here was found on 2026-11-30 against one robot, serial `10-004982`, base firmware 22.

- [transport.md](transport.md) covers how the iPad SDK reaches the robot, what the robot advertises over Bluetooth, and why the Mac can skip iAP entirely.
- [drcom-protocol.md](drcom-protocol.md) is the packet format, the known command IDs, and a captured exchange with the robot.
- [prior-art.md](prior-art.md) lists the open-source projects I looked at. None of them speak the protocol directly.

Each doc marks what was confirmed on hardware and what only comes from reading the SDK binary.

The source for all of this is Double's iOS SDK, `doublerobotics/Basic-Control-SDK-iOS` at commit `217b889` (SDK version 0.9.1). A local copy sits in `Basic-Control-SDK-iOS/`, which is gitignored.
