# Changelog

## 0.1.2

Upgrade if your lockfiles contain private packages, or if you use `doctor --online` on SBOMs that do.

### Security

- 0.1.1 wrote a public `pkg:npm/` package URL for some private packages: a pnpm package with a private `resolution.registry`, a Yarn Berry package with a private or empty `__archiveUrl`, and a package-lock entry without an address when another copy of the package names a private one. They are non-registry entries now. Regenerate SBOMs that contain such packages.
- `doctor --online` no longer offers to look up a component whose download address (CycloneDX `distribution`, SPDX `downloadLocation`) names a private registry. Only public registries, other public addresses of an ecosystem, and repository or release addresses on github.com, gitlab.com, bitbucket.org and codeberg.org count as public.

### Fixed

- `generate` refuses a lockfile that was cut short or merged badly and names what is missing. This covers package-lock.json, pnpm, Yarn and Cargo.lock. 0.1.1 wrote a short SBOM and exited 0. A Yarn 1 file does not list the project's own dependencies, so some cuts cannot be seen.
- npm lockfile v1 aliases (`"strw": "npm:string-width@4.2.3"`) are written as the real package. 0.1.1 left it out.
- `doctor --online` skips a component whose version and package URL disagree. A Go version with a `go` prefix agrees.
- A pnpm lockfile older than version 9 is refused with the command that updates it.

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
