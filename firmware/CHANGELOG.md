# Firmware changelog

All notable firmware changes are recorded here. Versions follow
[Semantic Versioning](https://semver.org/) and are tagged `fw/vX.Y.Z`.
Breaking changes are marked **Breaking**.

## Unreleased

- Build environment for the ESP32-S31 (Rust std on ESP-IDF v6.1.1).
- USB Host: detects devices, logs their descriptors, finds the printer
  interface and its bulk endpoints, and releases devices on disconnect.
  Not yet tested on hardware.
