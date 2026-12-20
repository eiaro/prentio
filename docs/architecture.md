# Architecture

> This describes the intended architecture. Nothing here is implemented yet,
> and it will change as decisions are made in GitHub issues.

## Overview

```text
 Network clients                     Prentio device                       Printers
 (desktop, mobile,  ── IPP ──▶  ┌───────────────────────────┐
  other hosts)                  │ Network printing (IPP)    │
                    ◀─ mDNS ──  │ Discovery (mDNS/DNS-SD)   │
 Browser  ───── HTTP ────────▶  │ Web administration        │
                                │ Job handling (bounded)    │
                                │ Prent (printer protocols) │
                                │ Transports: USB host, BT  │ ── USB / BT ──▶  Printer
                                └───────────────────────────┘
```

## Responsibilities

- **Network printing:** accept jobs from clients through standard protocols,
  preferably IPP.
- **Discovery:** advertise configured printers through mDNS/DNS-SD.
- **Job handling:** pass jobs to the printer with bounded memory, without
  unbounded spooling.
- **Prent:** encode output in the printer's native protocol. All
  printer-specific knowledge lives in Prent.
- **Transports:** USB host and, where the hardware supports it, Bluetooth.
- **Administration:** a small local web interface for configuration, status,
  and diagnostics.
- **Hardware:** an open-source board designed for this purpose.

## Principles

- Firmware supports development and testing on commercially available
  development boards, independently of the custom Prentio PCB. The custom
  board is one supported target, not a prerequisite.

## Non-goals

- Label editing, layout, or general document rendering.
- Dependence on a cloud service or a companion computer.
- Coupling to Tusj or any other design application.

## Platform

ESP32-S31 on the ESP32-S31-Function-CoreBoard-1, with Rust `std` on ESP-IDF.
Selected in [issue #1](https://github.com/eiaro/prentio/issues/1).
The USB printer transport implements `prent::Transport` over the ESP-IDF USB
Host Library and enforces its own transfer timeouts.

## Open decisions

Each is decided in a GitHub issue before implementation depends on it:

- Bluetooth scope and profiles (Classic SPP, LE, or both), after checking
  Classic support on the board's module.
- Async runtime or threading model within ESP-IDF.
- Which document formats are accepted from clients, and where conversion, if
  any, happens.
- Persistent configuration storage and update mechanism.
- PCB CAD tool.
