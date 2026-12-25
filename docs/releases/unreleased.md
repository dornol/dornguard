## DornGuard (unreleased)

<!-- Draft for the next release. The "Prepare release" commit renames this file
to vX.Y.Z.md, fills in the version, the ruleset version and the links, and
starts a new draft. Add an entry here with every user-visible change. -->

- `java.return-null-collection` no longer reports `return null` in a method
  that returns `byte[]` or `char[]`. Such an array is one value, such as encoded
  bytes, an address or a password, and an empty one is a different valid value,
  so returning it instead of null would hide the failure. Other arrays, such as
  `int[]` and `byte[][]`, are still reported.
- Updated `serde_json` to 1.0.157 for RUSTSEC-2026-0649, RUSTSEC-2026-0650 and
  RUSTSEC-2026-0659.

Release archives are available for Linux x86-64 (AMD64), Linux ARM64 and macOS
ARM64.
