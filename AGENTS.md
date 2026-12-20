# Engineering guidelines

This file is the authoritative guidance for all coding agents (Claude, Codex,
and others) and human contributors working on Prentio. Tool-specific files
such as `CLAUDE.md` refer here and must not duplicate it.

## Project boundaries

- Prentio is an embedded print server: networking, discovery, connectivity,
  configuration, and hardware.
- Printer-specific protocols and command sets belong in
  [Prent](https://github.com/eiaro/prent). Do not reimplement them here;
  contribute them to Prent instead.
- Prentio is independent of Tusj and other label design applications. It is
  not a label editor, layout engine, or document processing platform.

## Repository map

- `firmware/`: Rust firmware. MIT.
- `hardware/`: hardware design files. CERN-OHL-W-2.0.
- `docs/`: architecture, versioning, compatibility. MIT.

## Engineering principles

- Keep implementations lightweight and appropriate for embedded systems.
- Consider RAM, flash, power consumption, and hardware constraints in every
  design.
- Avoid unnecessary dependencies, dynamic allocation, and unbounded
  buffering. Bound every queue and buffer, and handle the full case.
- Prefer established open standards and protocols over proprietary
  alternatives.
- Do not introduce architectural abstractions without a demonstrated need.

## Documentation philosophy

Less is more.

- GitHub Issues are the primary record of tasks, research and decisions.
- Do not duplicate issue content in repository documentation.
- README files describe the current state and how to use the software.
- Document interfaces, constraints and non-obvious implementation details.
- Do not create ADRs, research reports, planning documents or additional
  Markdown files unless explicitly requested by the maintainer.
- Update existing documentation rather than creating new documents.
- Prefer working code and automated tests over prose.
- Keep documentation concise, actionable and synchronized with the code.

## Versioning and hardware

- Firmware shall support development and testing on commercially available
  development boards, independently of the custom Prentio PCB. Do not make
  firmware depend on features only the custom PCB provides without a
  documented reason.
- Hardware and firmware are versioned independently. Follow
  [docs/versioning.md](docs/versioning.md).
- Never change or reuse a hardware revision identifier, or its design files,
  once that revision has been sent for fabrication.
- Do not silently change pin assignments, electrical interfaces, or
  connectors. Any such change must be explicit in the change description and
  in `hardware/CHANGELOG.md`.
- Never claim physical validation without actual hardware testing. Update
  [docs/compatibility.md](docs/compatibility.md) only with evidence.
- Record hardware tests with the exact board revision (or exact third-party
  board name) and firmware version or commit.
- Preserve reproducible firmware builds and manufacturing outputs once those
  capabilities exist.

## Licensing and provenance

- Files under `hardware/` are CERN-OHL-W-2.0; all other files are MIT. See
  [LICENSE](LICENSE).
- Do not add third-party code, design files, libraries, or assets without
  recording their source and license. Only add material whose license is
  compatible with the project.
- Do not invent copyright holders or authorship.

## Repository hygiene

- Do not commit secrets, credentials, Wi-Fi configuration, local tool
  settings, or unnecessary generated artifacts.
- Do not ignore or delete original hardware design sources or
  release-critical manufacturing outputs.

## Actions requiring maintainer authorization

- Physically activating hardware: flashing, powering, or connecting devices
  or printers.
- Pushing, publishing, merging, tagging, or releasing anything.
