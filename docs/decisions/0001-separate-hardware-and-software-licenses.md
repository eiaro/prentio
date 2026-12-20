# 0001: Separate hardware and software licenses

- Status: Accepted
- Date: 2026-12-20

## Context

Prentio contains both software (firmware, tools, documentation) and hardware
design files. Software licenses do not address manufacturing, physical
products, or design-file notices well.

The project wants companies to be able to build, sell, and integrate Prentio
hardware, while keeping improvements to the original board design available
to everyone.

## Decision

- Everything under `hardware/` is licensed under CERN-OHL-W-2.0 (weakly
  reciprocal).
- Everything else, including firmware, tools, and documentation, is licensed
  under MIT.
- License texts live in `LICENSES/` under their SPDX identifiers; the root
  `LICENSE` file states which applies where.
- The copyright holder is Ronny Eia.

## Rationale

CERN-OHL-W-2.0 encourages commercial adoption while ensuring that distributed
modifications to the original hardware design remain open:

- Anyone may manufacture and sell products based on the design.
- Whoever distributes products or design files based on a modified design
  must make the modified design source available under the same licence.
- Reciprocity is limited to the design itself. Separate designs that only
  connect to it through a documented interface (External Material in the
  licence) may use any license, so the board can be integrated into
  proprietary products.

MIT keeps the firmware easy to reuse and consistent with the Rust embedded
ecosystem and with Prent.

## Consequences

- The license follows file location, so hardware files must stay under
  `hardware/`.
- Hardware design files should carry a CERN-OHL-W-2.0 notice and the Source
  Location (the repository URL) where the format allows, for example on the
  schematic title block and PCB silkscreen.
- Third-party material keeps its own license and must be identified.
  Third-party symbols, footprints, or models added to `hardware/` must be
  licensed in a way that allows distribution with CERN-OHL-W-2.0 sources.
