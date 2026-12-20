# Prentio

**Universal embedded print server. Powered by Prent.**

> **Status: early stage.** Prentio is at the planning stage. No firmware
> or hardware exists yet, and nothing described below works today.

## What it is

Prentio aims to be a small, standalone print server built on ESP32-S31 hardware
and native Rust firmware. It is meant to sit between network printing clients
and physical printers, with no dedicated computer, Raspberry Pi, or
proprietary cloud service in between.

## The problem

Many label, receipt, and small-format printers connect only over USB or
Bluetooth, or speak vendor-specific protocols. Sharing them on a network
today usually means keeping a general-purpose computer running as a print
host. Prentio intends to replace that host with a low-power, purpose-built
device that speaks standard network printing protocols.

## Relationship with Prent

[Prent](https://github.com/eiaro/prent) is an independently maintained,
native Rust printing library. Prent is responsible for printer-specific
protocols and command sets. Prentio is responsible for everything around
it: networking, discovery, device connectivity, configuration, and the
hardware itself. Printer protocol support belongs in Prent, not Prentio.

Prentio is independent of Tusj and other label design applications. It is
not a label editor, layout engine, or document processing platform.

## Intended architecture

Planned, not implemented:

- Network printing through standard protocols, preferably IPP.
- Discovery through mDNS/DNS-SD.
- Printer connectivity over USB host and, where the hardware allows,
  Bluetooth.
- A lightweight local web interface for configuration, status, and
  diagnostics.
- Open-source custom PCB hardware.

See [docs/architecture.md](docs/architecture.md) for the platform and open
decisions.

## Repository layout

| Path | Contents |
| --- | --- |
| `firmware/` | Rust firmware for the ESP32-S31 ([development setup](firmware/DEVELOPMENT.md)) |
| `hardware/` | PCB and hardware design files (not yet started) |
| `docs/` | Architecture, versioning, compatibility |
| `LICENSES/` | Full license texts |

Firmware and hardware are versioned independently. See
[docs/versioning.md](docs/versioning.md) and
[docs/compatibility.md](docs/compatibility.md).

## Licensing

- Hardware design files in `hardware/`:
  [CERN-OHL-W-2.0](LICENSES/CERN-OHL-W-2.0.txt).
- Everything else, including firmware, tools, and documentation:
  [MIT](LICENSES/MIT.txt).

CERN-OHL-W-2.0 encourages commercial adoption while ensuring that
distributed modifications to the original hardware design remain open.
Designs that only connect to the board through its interfaces may use any
license. MIT keeps the firmware easy to reuse, consistent with Prent.

See [LICENSE](LICENSE) for the exact rules. Third-party material keeps its
own license.

## Contributing

Engineering guidelines for contributors and coding agents are in
[AGENTS.md](AGENTS.md).
