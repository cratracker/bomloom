# Bomloom

Generate a software bill of materials (SBOM) from a release checkout, find missing evidence and preview repairs before writing a new file. Made by [CRA Tracker](https://cratracker.com/?ref=bomloom). Apache-2.0. No account required.

```sh
bomloom generate . --name Atlas --version 2.4.0 -o release.cdx.json
bomloom check release.cdx.json --fail-below 80
bomloom doctor release.cdx.json --dry-run
```

All three commands run locally. Only `doctor --online` sends package identifiers to public data sources. Review the inventory before sharing it. Lockfiles can contain private names, development dependencies and versions that never ship.

## Install

From a checkout, use the pinned Rust toolchain, a C compiler and CMake.

```sh
cargo install --locked --path .
bomloom --version
```

After a release is published, the installers in the checkout select Linux or macOS on x86_64 or arm64, or Windows x86_64. Run `sh install.sh` or `.\install.ps1` in PowerShell. Add `$HOME/.local/bin` to PATH. Set `BOMLOOM_VERSION` to a tag and `BOMLOOM_INSTALL_DIR` to change the destination. The installers verify the release archive against SHA256SUMS before installing. To verify provenance separately, use `gh attestation verify ARCHIVE --repo cratracker/bomloom --signer-workflow cratracker/bomloom/.github/workflows/release.yml`.

A terminal session shows a short introduction on stderr.

```text
Bomloom 0.1.0 by CRA Tracker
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

Pass a lockfile, its manifest or a directory. Discovery skips symlinks, VCS metadata, .github, .venv, .yarn, node_modules, target and vendor. A directory combines projects into one inventory with the first named root in depth and path order. Prefer one release per run. Without a lock, Bomloom accepts literal pins from a selected project's package.json, Cargo.toml or pyproject.toml. It never runs package managers or chooses a version for a range.

The generator retains development components with `bomloom:scope=dev` in a CycloneDX property or SPDX package comment. Other entries carry `runtime-or-unknown`. Package URLs identify rows. Multiple paths to the same URL can collapse, including builds from different sources. The graph follows recorded selectors and unambiguous package names. Unresolved declarations produce a warning. A missing version stays absent. Use the root overrides when the manifest lacks product information. Hashes describe the available locked artifacts, sometimes several platform distributions. They do not prove which bytes the build shipped.

## Check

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

Licence parsing is strict. Bomloom accepts explicit spelling equivalents such as `Apache 2.0` and upgrades deprecated SPDX identifiers such as `GPL-2.0+` to `GPL-2.0-or-later`. It keeps ambiguous labels such as `GPL`, `LGPL`, `BSD` and `Apache` as written. Generated and enriched records use CycloneDX licence names or SPDX `licenseComments` for free text. When normalizing a spelling, Bomloom retains the original in `bomloom:original-license` or `licenseComments`.

`--dry-run` prints a field diff without writing an SBOM. The preview escapes terminal controls and bidirectional formatting characters. The default repair preserves declared facts, with structural corrections and equivalent spelling changes. `--overwrite` permits replacing populated fields with registry metadata and applying the target version to a differently labelled document. It cannot convert arbitrary schemas or replace an existing output file. Remaining schema errors stop the write. Keep the original and inspect the changes. Doctor records field, source and application date in `metadata.properties` under `bomloom:change`, or in the SPDX document comment because 2.3 has no general properties array.

### Optional enrichment and data sources

`--online` prints the package URLs and destination hosts before asking for confirmation. `--yes` skips the question in CI and retains the disclosure. This also applies to an online dry run. **Do not approve private names.** A registry lookup can disclose an internal project or return a public namesake. Only simple, supported versioned purls are eligible. No SBOM file, local path, access token or registry configuration is uploaded.

Use `--exclude` once per private name pattern, especially with `--yes`. Quote patterns to prevent shell expansion. Bomloom matches the complete decoded package name case-sensitively, without the ecosystem or version. Use `*` for any sequence including slashes, `?` for one character and `[a-z]` for a range. Invalid patterns stop the lookup.

```sh
bomloom doctor release.cdx.json --online --yes --exclude '@acme/*' --exclude 'internal-*' -o reviewed.json
```

For Go, export [GOPRIVATE and GONOPROXY](https://go.dev/ref/mod#private-modules) in the process environment. Bomloom skips the union of their comma-separated module prefix patterns, even when both variables are set. In these Go patterns `*` and `?` stay within a path segment. It does not run `go env` or read settings saved only through `go env -w`. The disclosure counts excluded packages without printing their names. Exclusions apply before cache access and requests to every host. The repair diff and the inventory can still contain private names.

| Source | Use and terms |
|---|---|
| [npm](https://docs.npmjs.com/policies/open-source-terms/), [crates.io](https://crates.io/policies/data-access), [PyPI](https://policies.python.org/pypi.org/Terms-of-Use/), [Go proxy](https://proxy.golang.org/) | Version and latest metadata from registry.npmjs.org, crates.io, pypi.org or proxy.golang.org. Respect each service's conditions and the authors' rights in package data. |
| [Google Open Source Insights](https://docs.deps.dev/api/v3/#terms) | api.deps.dev supplies licence, deprecation and project-link evidence. [Google API terms](https://developers.google.com/terms) apply. Generated data is attributed to Google Open Source Insights under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Bomloom selects and reformats fields. Aggregated records retain their original terms. |
| [ClearlyDefined](https://docs.clearlydefined.io/docs/get-involved/using-data) | api.clearlydefined.io supplies declared licence evidence. [Curated data](https://github.com/clearlydefined/curated-data/blob/master/LICENSE) is CC0. Keep upstream attribution and check the package's licence separately. |

Metadata varies by source. Bomloom uses published authors as authors or originators. It ignores supplier claims in all online responses, including with `--overwrite`. Single-artifact checksums, HTTPS repository and homepage links, latest versions and deprecation hints are added where available. Review these suggestions before distribution. Keep attribution with enriched exports. A source outage yields a partial result. The tool uses fixed HTTPS hosts, no redirects, an eight-second request timeout, at least 1.1 seconds between requests per host and pauses a host on rate limits. It processes at most 100 eligible packages, with a 180-second request budget, 2 MiB per answer and 64 MiB total. Proxy variables are ignored. TLS uses bundled trust roots, so corporate interception certificates may prevent requests.

Successful responses can be cached for 24 hours in `~/.bomloom-cache`. On Unix the directory must belong to the effective user with no group or other permissions. Bomloom creates it with mode 0700. If it cannot verify ownership and permissions, including on Windows, it warns and continues without caching. Changes from cached responses show `source=cache:HOST`. The date records when the change was applied. Cache files can reveal package names and can be altered by other processes running as the same user. **On persistent CI runners set HOME to a fresh, private directory for each job** and remove it after the job.

## GitHub Action

Pin the published action to a reviewed full commit SHA. Replace both placeholders below. The source build uses the pinned toolchain and Cargo.lock in an isolated temporary directory. Cargo runs with a clean environment containing PATH, HOME, RUSTUP_HOME and a fresh CARGO_HOME, plus required system and temporary paths on Windows. Dependency builds still run with the runner account’s file and network access. Setup can download dependencies and use runner minutes. Analysis is offline. The prebuilt installer path stays disabled until verified archive checksums are committed.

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
