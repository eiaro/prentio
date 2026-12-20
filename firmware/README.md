# Firmware

Native Rust firmware for Prentio, using [Prent](https://github.com/eiaro/prent)
for printer protocols.

**Status:** builds for the target. It detects USB devices on the USB OTG
port and finds their raw printer interface (`src/usb.rs`). It provides a
Prent `TransportFactory` for that printer (`src/usb/transport.rs`). A
manual print test runs only on serial console commands: `status`, and
`print <media>` (for example `print 62`), which prints a test label
(`src/print_test.rs`). It connects to Wi-Fi as a DHCP station, when built
with credentials (`src/wifi_station.rs`, see DEVELOPMENT.md). Nothing has
been flashed or tested on hardware.
Building: [DEVELOPMENT.md](DEVELOPMENT.md).

Target: ESP32-S31 on the ESP32-S31-Function-CoreBoard-1, Rust `std` on
ESP-IDF (`riscv32imafc-esp-espidf`, `MCU=esp32s31`). See
[issue #1](https://github.com/eiaro/prentio/issues/1). Firmware
must keep working on this board, independently of any custom Prentio PCB.

- Versioning: SemVer, tagged `fw/vX.Y.Z`. See
  [../docs/versioning.md](../docs/versioning.md).
- Changes: [CHANGELOG.md](CHANGELOG.md).
- License: MIT.
