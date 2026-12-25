## DornGuard (unreleased)

<!-- Draft for the next release. The "Prepare release" commit renames this file
to vX.Y.Z.md, fills in the version, the ruleset version and the links, and
starts a new draft. Add an entry here with every user-visible change. -->

- `java.return-null-collection` no longer reports `return null` in a method
  that returns `byte[]` or `char[]`. Such an array is one value, such as encoded
  bytes, an address or a password, and an empty one is a different valid value,
  so returning it instead of null would hide the failure. Other arrays, such as
  `int[]` and `byte[][]`, are still reported.
- A literal `>` or `&` in HTML text, such as `<title>Admin > Detail</title>`,
  no longer leaves a template partially parsed. HTML allows both, but Semgrep's
  parser stopped there, so the rest of the file went unchecked and the check
  failed unless `thymeleaf_partial_parsing: warning` was set. DornGuard now
  parses a copy with those characters blanked out, keeping line and column
  numbers. The file itself is not changed.
- `dornguard-ignore` comments now also work in Kotlin, JavaScript, TypeScript
  and Go. `dornguard rules explain` already described them for these languages,
  but the comments had no effect. A full scan also lists the ones that match no
  finding.
- `check --changed` runs a full scan when a `tsconfig*.json` file changed and a
  rule that uses type information is active. It reported no changes before.
- A failed Git command now reports Git's own error message.
- Updated `serde_json` to 1.0.157 for RUSTSEC-2026-0649, RUSTSEC-2026-0650 and
  RUSTSEC-2026-0659.

Release archives are available for Linux x86-64 (AMD64), Linux ARM64 and macOS
ARM64.
