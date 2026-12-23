# Changelog

## 0.1.1

### Fixed

- Generation accepts pnpm v9 boot and project documents together. It inventories the project and reports the skipped boot package count. Git, tarball and local dependencies, including Yarn Berry resolutions, stay in the inventory without public registry lookups.
- Online doctor batches licence and deprecation lookups through deps.dev and records progress for bounded follow-up registry requests on large inventories.
- Unambiguous SPDX full licence names such as `MIT License` resolve to their identifiers while preserving the original text. Ambiguous names stay as written.
- Workspace members, Git or alternative-registry Cargo and Python dependencies and replaced Go requirements stay out of public lookups. Verified same-name Yarn Berry npm patches retain their identity with a patch marker and no registry checksum.
- GitLab source links retain subgroups. Generation withholds opaque source labels and paths.

### Security

Bomloom 0.1.0 could copy credentials from dependency URLs into CycloneDX and SPDX SBOMs. This affects npm and Yarn users whose lockfiles put authenticated URLs in version fields and pnpm users with URLs in package keys. Credentials could appear in clear text in a version and percent-encoded in a package URL. An npm root version could also carry a URL. An authenticated URL only in npm's `resolved` field did not trigger that particular leak.

1. Upgrade to 0.1.1. Check the version actually used by CI, including any pinned Action binary.
2. Run `bomloom check old.json` locally with 0.1.1. Inspect previously shared files, build artifacts and logs. A quality score does not establish that a document is safe to share.
3. Revoke or rotate any potentially exposed credential promptly. Remove affected artifacts where possible and notify recipients. Editing a local copy cannot undo exposure.
4. Regenerate from a lockfile using 0.1.1. If regeneration is unavailable, preview `bomloom doctor old.json --dry-run`, then write a separate file with `bomloom doctor old.json -o repaired.json`. Review the result before distributing it.

Generation now withholds potentially sensitive source paths and rejects malformed locators. Check and doctor advise rotation for authentication data. Doctor removes only the affected URL parts and masks them in previews. Opaque labels prompt review without changing the existing URL. Detection cannot identify arbitrary secrets embedded in paths or free text.
