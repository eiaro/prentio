# Architecture

> This describes the intended architecture. Nothing here is implemented yet,
> and it will change as decisions are recorded in [decisions/](decisions/).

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

## Open decisions

Each of these needs an ADR before implementation depends on it:

- ESP32 variant.
- Rust execution environment (`no_std` or `std`), HAL, and async runtime or
  RTOS.
- USB host architecture.
- Bluetooth scope (Classic, LE, or both).
- Which document formats are accepted from clients, and where conversion, if
  any, happens.
- Persistent configuration storage and update mechanism.
- PCB CAD tool.
