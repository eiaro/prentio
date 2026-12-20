# Firmware changelog

All notable firmware changes are recorded here. Versions follow
[Semantic Versioning](https://semver.org/) and are tagged `fw/vX.Y.Z`.
Breaking changes are marked **Breaking**.

## Unreleased

- Build environment for the ESP32-S31 (Rust std on ESP-IDF v6.1.1).
- USB Host: detects devices, logs their descriptors, finds the printer
  interface and its bulk endpoints, and releases devices on disconnect.
  Not yet tested on hardware.
- USB printer transport for Prent (pinned to `2b9e27c`): claims the raw
  printer interface, bulk IN and OUT transfers, GET_PORT_STATUS, timeouts
  and disconnect handling. A write that fails is never retried. Not yet
  tested on hardware.
- Manual print test through Prent, on serial console commands only:
  `status` identifies the attached printer and reads its status, and
  `print <media>` prints a test label. Not yet tested on hardware.
- Wi-Fi station with DHCP and automatic reconnection (backoff 1 s to
  60 s), with credentials from the build environment. Not yet tested on
  hardware.
- **Breaking:** new partition table (`partitions.csv`) with two 4 MB OTA
  app slots, at 0x10000 instead of 0x8000. Flash with the updated
  espflash command in DEVELOPMENT.md.
