# Bomloom

Build an SBOM from a release checkout. See which packages lack versions or identifiers, then preview changes before saving a new file. Made by [CRA Tracker](https://cratracker.com/?ref=bomloom). Apache-2.0. No account required.

```sh
bomloom generate . --name Atlas --version 2.4.0 -o release.cdx.json
bomloom check release.cdx.json --fail-below 80
bomloom doctor release.cdx.json --dry-run
```

The 80 in this example is a threshold for data quality. The score measures fields and relationships in this file, as [How the score works](#how-the-score-works) explains.

All three commands run locally. Only `doctor --online` sends package identifiers to public data sources. Review the inventory before sharing it. Lockfiles can contain private names, development dependencies and versions that never ship.

## Install

From a checkout, use the pinned Rust toolchain, a C compiler and CMake.

```sh
cargo install --locked --path .
bomloom --version
```

The installers in the checkout select Linux or macOS on x86_64 or arm64, or Windows x86_64. Run `sh install.sh` or `.\install.ps1` in PowerShell. Add `$HOME/.local/bin` to PATH. Set `BOMLOOM_VERSION` to a tag and `BOMLOOM_INSTALL_DIR` to change the destination. The installers verify the release archive against SHA256SUMS before installing. To verify provenance separately, use `gh attestation verify ARCHIVE --repo cratracker/bomloom --signer-workflow cratracker/bomloom/.github/workflows/release.yml`.

A terminal session shows a short introduction on stderr.

```text
Bomloom 0.1.2 by CRA Tracker
https://cratracker.com/?ref=bomloom
https://cratracker.com/cra/sbom?ref=bomloom
```

Check and doctor also print a link to the free release check and tracking. Both messages disappear with `--quiet`, `NO_BANNER=1`, `CI=true`, non-terminal stderr or JSON/Markdown on stdout. All output is colour-free. Warnings and the network confirmation remain visible. Links contain only the fixed source marker. There is no telemetry.

## Generate

```sh
bomloom generate package-lock.json > app.cdx.json
bomloom generate Cargo.lock --format spdx --timestamp 2026-12-23T00:00:00Z -o app.spdx.json
bomloom generate ./service --name api --version 4.3.2 --format cyclonedx
```

The default is CycloneDX 1.6 JSON. `--format spdx` selects SPDX 2.3 JSON. Use a fixed RFC 3339 timestamp for reproducible output. Bomloom uses UTC whole seconds, deterministic component ordering and a content-derived SPDX document namespace. `-o` always requires a new file.

| Input | Evidence available offline |
|---|---|
| npm package-lock and npm-shrinkwrap v1–3 | Installed paths, nested dependencies, development flags, declared licences and integrity. A workspace folder and its link contribute one entry with the folder version. |
| pnpm v9 | Importers, packages, snapshots, integrity and the sibling package.json. Peer variants with the same package URL share one row. |
| Yarn Classic v1 and Berry | Lock selectors, dependency declarations and package.json. Classic integrity and recognizable Berry cache checksums refer to different archive formats. |
| Cargo.lock | Cargo.toml root, dependency lists, dev declarations and SHA-256 checksums. For virtual workspaces supply a product name and version. |
| go.mod and go.sum | Required modules, direct edges and h1 digests of module content. Historical sums and go.mod-only checksums do not establish shipped dependencies. A checksum file alone cannot identify direct edges. |
| poetry.lock, uv.lock and pinned requirements.txt | pyproject.toml identity, named dependency links, recorded hashes and development groups. Pins use `name==version`. No includes, custom indexes or environment resolution. |

### What a source reveals

Bomloom separates public registry packages from direct downloads, Git and local sources. Private mirrors are handled like direct downloads. URL paths can contain access tokens even when a URL has no username or query string. Bomloom limits the source information it copies from a lockfile into either format.

- Git on github.com, bitbucket.org and codeberg.org keeps `https://host/owner/repository`. GitLab.com keeps the full group and subgroup path to the repository. Bomloom retains a full 40- or 64-digit hexadecimal commit when available. It withholds the entire path if a retained segment looks random. Review private repository names before sharing.
- Other source URLs keep only scheme and host, with a `bomloom:path-withheld` marker explaining why. If a host label looks random, Bomloom keeps only the parent domain when available. This origin alone cannot identify or retrieve the artifact. Userinfo, ports, queries and other fragments are discarded.
- Local dependencies carry `bomloom:local=true`. A simple project-relative path can be included. Absolute paths, parent segments and ambiguous paths are withheld because they can identify users or disclose files outside the project. Bomloom does not open these paths.
- Invalid locators are counted and dropped. Their components remain. Missing or invalid package identities can use the neutral name `redacted` with a warning. A URL basename never supplies a package name.

Bomloom counts these non-registry entries and marks them with `bomloom:source=non-registry` in a CycloneDX property or SPDX package comment. They have no inferred public package URL. Keep the marker so `doctor --online` skips them even with an explicit ecosystem hint. CycloneDX uses external references and properties for sources. SPDX uses `downloadLocation` and `sourceInfo`.

Workspace members, Cargo dependencies outside the standard crates.io index, private uv and Poetry sources and Go modules with matching `replace` directives are excluded from public lookups. A replaced Go requirement retains the declared name and version without the original module checksum. Bomloom does not infer a purl for an SPDX document root from a dependency ecosystem hint.

A Yarn Berry patch keeps the npm purl only when the decoded wrapper names the same package at the exact locked npm version. The row carries `bomloom:patched=true`. No patch path or registry checksum is added, including during online repair with `--overwrite`. Other wrappers stay outside public lookups. Lockfiles do not always identify private registry overrides, including Yarn `npmScopes`. Use `--exclude` for private names even if the locator says `npm:`.

For a [two-document pnpm lockfile](https://github.com/pnpm/pnpm/blob/main/pnpm/docs/lockfile.md), Bomloom inventories the project graph in the second document. It warns with the number of package entries skipped from the boot document and records the count as `bomloom:skipped` with value `pnpm-boot:N` in CycloneDX metadata or the SPDX document comment. These can include pnpm itself, configuration packages and their dependencies. Audit them separately if you need an inventory of everything installed during the build. Both documents share the YAML limits. Other multi-document layouts are rejected.

Pass a lockfile, its manifest or a directory. Discovery skips symlinks, VCS metadata, .github, .venv, .yarn, node_modules, target and vendor. A directory combines projects into one inventory with the first named root in depth and path order. Prefer one release per run. Without a lock, Bomloom accepts literal pins from a selected project's package.json, Cargo.toml or pyproject.toml. It never runs package managers or chooses a version for a range.

The generator retains development components with `bomloom:scope=dev` in a CycloneDX property or SPDX package comment. Other entries carry `runtime-or-unknown`. Package URLs identify registry rows. Multiple paths to the same URL can collapse, including builds from different sources. The graph follows recorded selectors and unambiguous package names. Unresolved declarations produce a warning. A missing version stays absent. Use the root overrides when the manifest lacks product information. Hashes describe the available locked artifacts, sometimes several platform distributions. They do not prove which bytes the build shipped.

## Check

**Upgrading from 0.1.0?** Run `bomloom check` on existing SBOMs before sharing them. Security hints distinguish authentication data, misplaced URLs in identity fields and opaque values to review. It does not change the quality score. A clean check cannot rule out every secret, including arbitrary tokens embedded in a path. See the [security notice](CHANGELOG.md#security) for recovery steps.

```sh
bomloom check app.cdx.json
bomloom check app.spdx.json --format markdown -o quality.md
bomloom check app.cdx.json --format json --fail-below 85
```

The terminal, Markdown and JSON reports show field coverage, graph and root checks, the score, fixes and links. JSON includes the first schema error location, provenance and the score change since the last recorded doctor input. Treat embedded history as a statement by the document producer. It is editable.

**Exit status.** 0 means the requested check completed at or above the threshold, 1 means below it, 2 means usage, input, processing or I/O error. The default threshold is 0. Set a positive threshold to reject schema failures in CI. Invalid JSON stops processing. A recognizable inventory that fails its schema receives a report and score 0.

### How the score works

Bomloom scores evidence present in the file. The score does not establish conformity, inventory completeness, component safety or licence rights. A schema failure or zero dependency rows gives zero. Otherwise add these points.

| Evidence | Points |
|---|---:|
| Supported version and valid schema | 20 |
| Parseable timestamp and named author or generating tool | 5 each |
| Every dependency has a unique nonempty document reference | 10 |
| Resolvable graph with an edge from the root to a dependency | 10 |
| Names, versions, package URLs and recognized hex checksums | 10 each × fraction of rows covered |
| Suppliers and licences | 5 each × fraction of rows covered |

Sum the six fractional terms and round down once. Coverage percentages round down independently. The denominator excludes the CycloneDX metadata component or first described SPDX package. Unspecified and NOASSERTION values earn no coverage. A graph needs at least one edge, unique IDs, known endpoints and no self-edge. Presence of an edge cannot establish that all direct dependencies are listed. For example, generating from Bomloom's Cargo.lock yields **90/100**. The lock supplies the identities, relationships and checksums, leaving supplier and licence evidence to collect.

### Standards and limits of the checks

- The [CycloneDX 1.6](https://cyclonedx.org/docs/1.6/json/) and [SPDX 2.3](https://github.com/spdx/spdx-spec/blob/v2.3/schemas/spdx-schema.json) JSON schemas and referenced CycloneDX schemas are bundled. Unsupported versions fail the version gate. No schema URL in the input is fetched. Schema validation cannot verify the truth of metadata.
- [NTIA minimum elements, 2021, section IV](https://www.ntia.gov/sites/default/files/publications/sbom_minimum_elements_report_0.pdf) inform the checks for supplier, component name, version, lookup identifier, relationships, author and timestamp. Bomloom uses a purl or CPE as lookup evidence. It does not evaluate organizational practices.
- [BSI TR-03183-2 v2.1.0, sections 4 and 5.2](https://www.bsi.bund.de/SharedDocs/Downloads/EN/BSI/Publications/TechGuidelines/TR03183/BSI-TR-03183-2_v2_1_0.pdf?__blob=publicationFile&v=6) informs additional checks for creator contacts, timestamp, names, versions, graph, licence evidence, SHA-512, file names and executable, archive and structured properties. Section 4 lists CycloneDX 1.6+ and SPDX 3.0.1+ for new documents. SPDX 2.3 can pass its own schema while still receiving that warning. Review applicability, detail levels, distribution licences, completeness declarations and actual file hashes yourself. The additional BSI diagnostics do not change the generic score.
- [CRA Annex I, Part II(1)](https://eur-lex.europa.eu/eli/reg/2024/2847/oj) calls for machine-readable inventory covering at least top-level dependencies. Check actual shipped contents against that list. Supplier, version, unique references and timestamp help the team use the evidence. The score and its weights are Bomloom's own.

## Doctor

```sh
bomloom doctor incomplete.json --ecosystem npm --dry-run
bomloom doctor incomplete.json --ecosystem npm --name Atlas --version 2.4.0 -o repaired.json
bomloom check repaired.json --format json
bomloom doctor repaired.json --online -o enriched.json
```

Doctor works on flat, unsigned CycloneDX 1.6 and SPDX 2.3 package lists. It adds missing document and root metadata, records the tool and time, assigns missing or duplicate references, normalizes common SPDX licence spellings and purls, merges compatible duplicate rows and repairs or removes broken dependency links. For reused IDs the first holder keeps the original reference. Review ambiguous cases. It never infers edges from co-occurrence. Supply `--ecosystem npm|cargo|pypi|golang` only for a known single ecosystem. Otherwise per-component properties such as `ecosystem` can guide inference. A package needs a name and version for inference.

Licence parsing is strict. An exact full title from the bundled SPDX list maps to its unique current identifier, ignoring case and surrounding whitespace. For example, `MIT License` becomes `MIT`. Bomloom accepts explicit spelling equivalents such as `Apache 2.0` and upgrades deprecated SPDX identifiers such as `GPL-2.0+` to `GPL-2.0-or-later`. It keeps ambiguous labels such as `GPL`, `LGPL`, `BSD` and `Apache` as written. Generated and enriched records use CycloneDX licence names or SPDX `licenseComments` for free text. When normalizing a spelling, Bomloom retains the original in `bomloom:original-license` or `licenseComments`.

Check and doctor name affected fields. Doctor handles URL evidence before enrichment, even without `--overwrite`.

- Nonempty HTTP(S) userinfo, passwords in other URL authorities and query parameters such as `access_token`, `api_key`, `client_secret`, `password`, `auth` and `signature` trigger rotation advice. Doctor removes those parts and keeps the rest of the URL. The preview masks the removed data with `***`.
- A raw URL in a name, version or purl identity is converted to the limited source information described above. An unsafe name becomes `redacted`. This alone does not trigger rotation advice.
- Long, varied strings in URL paths or host labels can prompt a review. The heuristic looks for at least 20 characters with a mix of letters and digits, uppercase letters or varied hexadecimal digits. This review leaves existing values unchanged.
- Ordinary SSH usernames, registry ports and scopes, licence texts and standard purl qualifiers such as `repository_url`, `vcs_url` and `download_url` are preserved. Review free text separately. A repaired copy cannot revoke a secret.

`--dry-run` prints a field diff without writing an SBOM. The preview escapes terminal controls and bidirectional formatting characters. The default repair preserves declared facts, with structural corrections and equivalent spelling changes. `--overwrite` permits replacing populated fields with registry metadata and applying the target version to a differently labelled document. It cannot convert arbitrary schemas or replace an existing output file. Remaining schema errors stop the write. Keep the original and inspect the changes. Doctor records field, source and application date in `metadata.properties` under `bomloom:change`, or in the SPDX document comment because 2.3 has no general properties array.

### Optional enrichment and data sources

`--online` prints the package URLs and destination hosts before asking for confirmation. `--yes` skips the question in CI and retains the disclosure. This also applies to an online dry run. **Do not approve private names.** A registry lookup can disclose an internal project or return a public namesake. Only simple, supported versioned purls are eligible. No SBOM file, local path, access token or registry configuration is uploaded.

Use `--exclude` once per private name pattern, especially with `--yes`. Quote patterns to prevent shell expansion. Bomloom matches the complete decoded package name case-sensitively, without the ecosystem or version. Use `*` for any sequence including slashes, `?` for one character and `[a-z]` for a range. Invalid patterns stop the lookup.

```sh
bomloom doctor release.cdx.json --online --yes --exclude '@acme/*' --exclude 'internal-*' -o reviewed.json
```

For Go, export [GOPRIVATE and GONOPROXY](https://go.dev/ref/mod#private-modules) in the process environment. Bomloom skips the union of their comma-separated module prefix patterns, even when both variables are set. In these Go patterns `*` and `?` stay within a path segment. It does not run `go env` or read settings saved only through `go env -w`. The disclosure counts excluded packages without printing their names. Exclusions apply before cache access and requests to every host. The repair diff and the inventory can still contain private names.

For multiple eligible packages, Bomloom first sends the disclosed ecosystem, name and version to [GetVersionBatch](https://docs.deps.dev/api/v3alpha/#getversionbatch) at `POST https://api.deps.dev/v3alpha/versionbatch`. The [v3alpha API](https://docs.deps.dev/api/) is experimental and may change. The service accepts up to 5,000 version keys per request. Bomloom sends at most 100 per batch, follows up to eight pages per batch and processes up to 100 batches per run within the time and byte limits below. It matches replies by the echoed request. It uses a single licence expression when supplied and skips `non-standard` or multiple licences whose relationship is unknown.

A separate pass checks up to ten packages per run at their registries for authors, artifact hashes and latest versions. For single packages or missing batch results, that pass can use the stable deps.dev v3 version endpoint. ClearlyDefined can supply missing licences. The disclosure lists possible fallback hosts before you consent.

The summary counts packages changed, skipped or still missing licence evidence, plus remaining batch and registry work. To continue, use the saved output as input, keep the same exclusions and choose a new output file. Progress is stored as positions in the filtered inventory in the change history. A completed pass restarts on the next run and can reuse cached answers. Changing the list or exclusions can shift positions. A dry run saves no progress.

```sh
bomloom doctor reviewed.json --online --exclude '@acme/*' --exclude 'internal-*' -o next.json
```

| Source | Use and terms |
|---|---|
| [npm](https://docs.npmjs.com/policies/open-source-terms/), [crates.io](https://crates.io/policies/data-access), [PyPI](https://policies.python.org/pypi.org/Terms-of-Use/), [Go proxy](https://proxy.golang.org/) | Version and latest metadata from registry.npmjs.org, crates.io, pypi.org or proxy.golang.org. Respect each service's conditions and the authors' rights in package data. |
| [Google Open Source Insights](https://docs.deps.dev/api/v3alpha/#terms) | api.deps.dev supplies licence, deprecation and project-link evidence. [Google API terms](https://developers.google.com/terms) apply. Generated data is attributed to Google Open Source Insights under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Bomloom selects and reformats fields. Aggregated records retain their original terms. API responses may be cached. |
| [ClearlyDefined](https://docs.clearlydefined.io/docs/get-involved/using-data) | api.clearlydefined.io supplies declared licence evidence. [Curated data](https://github.com/clearlydefined/curated-data/blob/master/LICENSE) is CC0. Keep upstream attribution and check the package's licence separately. |

Metadata varies by source. Bomloom uses published authors as authors or originators. It ignores supplier claims in all online responses, including with `--overwrite`. For links supplied by public registries, Bomloom keeps HTTPS paths, strips userinfo, query and fragment, and rejects control, bidirectional and other non-ASCII characters. Single-artifact checksums, HTTPS repository and homepage links, latest versions and deprecation hints are added where available. Review these suggestions before distribution. Keep attribution with enriched exports. A source outage yields a partial result. The tool uses fixed HTTPS hosts, no redirects, an eight-second request timeout, at least 1.1 seconds between requests per host and pauses a host on rate limits. The request budget is 180 seconds, 2 MiB per answer and 64 MiB total. Proxy variables are ignored. TLS uses bundled trust roots, so corporate interception certificates may prevent requests.

Successful responses can be cached for 24 hours in `~/.bomloom-cache`. On Unix the directory must belong to the effective user with no group or other permissions. Bomloom creates it with mode 0700. If it cannot verify ownership and permissions, including on Windows, it warns and continues without caching. Changes from cached responses show `source=cache:HOST`. The date records when the change was applied. Cache files can reveal package names and can be altered by other processes running as the same user. **On persistent CI runners set HOME to a fresh, private directory for each job** and remove it after the job.

## GitHub Action

Pin the action to a reviewed full commit SHA and replace both placeholders below. By default it downloads the v0.1.1 release archive and checks it against the checksums committed in action.yml. For the 0.1.1 changes, set `build-from-source: 'true'` to build with the pinned toolchain and Cargo.lock in an isolated temporary directory. That build runs with a clean environment, but dependency build scripts still have the runner account's file and network access. Analysis is offline.

```yaml
permissions:
  contents: read
steps:
  - uses: actions/checkout@d23441a48e516b6c34aea4fa41551a30e30af803
    with:
      persist-credentials: false
  - uses: cratracker/bomloom@REPLACE_WITH_COMMIT_SHA
    id: inventory
    with:
      mode: generate
      path: .
      format: cyclonedx
  - uses: cratracker/bomloom@REPLACE_WITH_COMMIT_SHA
    with:
      mode: check
      path: ${{ steps.inventory.outputs.file }}
      fail-below: '80'
```

`mode: generate` is the default. `mode: check` writes Markdown to the step summary by default. `mode: doctor` runs offline and writes a new file. The `file` output points to a runner temporary path. No uploads, tokens or issue writes are required.

## Limits and development

UTF-8 inputs, 16 MiB per file, 32 MiB combined generation inputs, 256 discovered files, 100,000 directory entries, 32 directory levels, 50,000 dependency rows and 200,000 edges. JSON is bounded to 48 levels and 750,000 nodes. YAML rejects anchors, tags and aliases. The command deadline is 30 seconds offline and five minutes with online enrichment. Split larger inventories. Inspect the result before relying on it.

JSON depth and node checks run after parsing. Large arrays can consume hundreds of MiB, and deeply nested npm dependency paths can be CPU intensive. Use resource limits for untrusted input. Keep parent directories under your control because final-file symlink checks cannot prevent swapping an intermediate directory. A timeout can leave a partial output. Discard output from failed commands.

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
sh tests/install.sh
bash tests/action.sh
bash tests/notices.sh
```

After a dependency update, run `cargo run --locked --example notices` and review `DEPENDENCIES.md` and `THIRD_PARTY_NOTICES.txt`. The generator reads locked Cargo sources across all targets. Review new nested licences and omitted upstream texts when updating crates. CI and release builds reject stale files. Both archive formats include the notices. Restrict release tags and configure release approvals in the publishing repository.

The test suite uses synthetic projects and recorded response shapes without live requests. Release automation builds Linux, macOS and Windows binaries, generates a release inventory, attests artifacts and prepares a draft for human review.

Other tools to consider include [sbomqs](https://github.com/interlynk-io/sbomqs) and [sbom-tools](https://github.com/sbom-tool/sbom-tools) for quality analysis, [Microsoft sbom-tool](https://github.com/microsoft/sbom-tool), [Syft](https://github.com/anchore/syft) and [cdxgen](https://github.com/cdxgen/cdxgen) for inventory generation, and [bomber](https://github.com/devops-kung-fu/bomber) for vulnerability lookup. For a free release check and tracking, visit [CRA Tracker](https://cratracker.com/?ref=bomloom).
