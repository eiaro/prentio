# Versioning

Prentio has three independently versioned release streams. A release in one
stream never requires a release in another.

| Stream | Format | Tag | Changelog |
| --- | --- | --- | --- |
| Firmware | SemVer `MAJOR.MINOR.PATCH` | `fw/v0.1.0` | `firmware/CHANGELOG.md` |
| Hardware | Board revision `Rev A.0` | `hw/rev-a.0` | `hardware/CHANGELOG.md` |
| Product | SemVer `MAJOR.MINOR.PATCH` | `v0.1.0` | `CHANGELOG.md` |

Tags are created only by the maintainer. No version has been released yet.

## Firmware

Firmware follows [Semantic Versioning 2.0.0](https://semver.org/).

- Pre-releases use `-alpha.N`, `-beta.N`, and `-rc.N`, for example
  `fw/v0.2.0-beta.1`.
- Tags: `fw/v<version>`.

A change is **breaking** if a user or integrator must act to keep a working
setup. Examples:

- Persisted configuration cannot be read without a reset or manual migration.
- Network-facing behavior changes incompatibly (printing protocol behavior,
  discovery records, administration interface or API).
- The flash layout changes so that an over-the-air update is impossible and a
  wired reflash is required.
- Support for a hardware revision is dropped.

**Before 1.0.0:** breaking changes increment MINOR (`0.3.x` to `0.4.0`); all
other changes increment PATCH. Breaking changes are still listed explicitly in
the changelog.

**From 1.0.0:** breaking changes increment MAJOR, backward-compatible features
increment MINOR, and fixes increment PATCH.

## Hardware

Hardware uses physical board revisions of the form `Rev <letter>.<number>`.

- **Number** (`Rev A.0` to `Rev A.1`): incremental change that keeps the
  board interchangeable for firmware and users. Examples: component
  substitutions, routing fixes, silkscreen corrections.
- **Letter** (`Rev A.1` to `Rev B.0`): redesign or incompatible change.
  Examples: different microcontroller, changed pin assignments or connectors,
  changed power input, mechanically incompatible outline, or any change that
  requires different firmware.
- Letters `I` and `O` are skipped to avoid confusion with digits.
- Tags: `hw/rev-<letter>.<number>` in lowercase, for example `hw/rev-a.0`.

### Revision states

A revision moves through these states. The state is recorded in
`hardware/CHANGELOG.md`; it is not part of the identifier.

1. **Unreleased.** Design work on the main branch toward the next revision.
   Files may change freely. The changelog lists it as `Rev X.Y (unreleased)`.
2. **Prototype.** Design files have been sent for fabrication. The revision
   is tagged at that commit and its design and manufacturing files are frozen.
3. **Released.** A prototype revision that has been hardware-verified and
   declared suitable for use. Release does not change the files.

Once a revision has been sent for fabrication, its identifier and design files
must never be changed or reused. Any later change, however small, becomes the
next revision. A revision that fails validation is marked as such in the
changelog and is not reused.

The revision identifier is printed on the PCB silkscreen.

## Product releases

A product release names a tested combination of hardware revisions and
firmware. Product versions follow SemVer and are tagged `v<version>`.
Product version numbers are independent of firmware version numbers.

Each product release entry in `CHANGELOG.md` states:

- Supported hardware revisions.
- Included or recommended firmware version.
- Hardware/firmware compatibility, as recorded in
  [compatibility.md](compatibility.md).
- Known limitations.
- Validation status and the evidence for it.
- The manufacturing and firmware artifacts that belong to the release.
