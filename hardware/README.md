# Hardware

Open-source hardware design for Prentio.

**Status:** not started. No board revision exists. Development uses the
ESP32-S31-Function-CoreBoard-1; custom PCB work starts only after a prototype
on that board is physically verified.

- Revisions: `Rev A.0`, `Rev A.1`, `Rev B.0`, tagged `hw/rev-a.0` and so on.
  A revision is frozen once sent for fabrication. See
  [../docs/versioning.md](../docs/versioning.md).
- The revision identifier is printed on the PCB silkscreen.
- Changes, revision states, and pin or interface changes:
  [CHANGELOG.md](CHANGELOG.md).
- License: everything in this directory is CERN-OHL-W-2.0
  ([text](../LICENSES/CERN-OHL-W-2.0.txt)). Hardware files must stay in this
  directory. Where the format allows, design files carry the license notice
  and the Source Location (`https://github.com/eiaro/prentio`), for example
  in the schematic title block and on the PCB silkscreen. Third-party
  symbols, footprints and models must have a license that allows
  distribution with CERN-OHL-W-2.0 sources.
