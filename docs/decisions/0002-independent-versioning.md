# 0002: Independent hardware and firmware versioning

- Status: Accepted
- Date: 2026-12-20

## Context

Firmware changes far more often than hardware, one firmware version may
support several board revisions, and manufactured boards cannot be changed
after fabrication.

## Decision

Use three independent release streams, as described in
[versioning.md](../versioning.md):

- Firmware: SemVer, tagged `fw/vX.Y.Z`.
- Hardware: board revisions `Rev A.0`, tagged `hw/rev-a.0`, frozen once sent
  for fabrication.
- Product: SemVer, tagged `vX.Y.Z`, referencing specific firmware and
  hardware.

Compatibility between them is recorded in
[compatibility.md](../compatibility.md).

## Consequences

- Firmware and hardware can be released without a product release.
- Compatibility must be tracked explicitly rather than implied by matching
  version numbers.
- Tag prefixes keep the streams separate in a single repository.
