use super::*;

const BATCH_SIZE: usize = 100;
const MAX_BATCHES: usize = 100;
const REGISTRY_WINDOW: usize = 10;

// Resume by position in the filtered inventory, never by trusting a stored URL or name.
fn cursor(history: &[String], key: &str, count: usize) -> usize {
    history
        .iter()
        .rev()
        .filter_map(|line| line.strip_prefix(key))
        .find_map(|rest| rest.split_whitespace().next()?.parse().ok())
        .filter(|&n| n < count)
        .unwrap_or(0)
}

struct Output<'a> {
    rows: &'a mut Value,
    field: &'static str,
    sp: bool,
    log: &'a mut Vec<String>,
    changed: BTreeSet<usize>,
    matched: BTreeSet<usize>,
}

impl Output<'_> {
    fn apply(
        &mut self,
        i: usize,
        url: &str,
        cached: bool,
        facts: Facts,
        overwrite: bool,
    ) -> Result<()> {
        let changes = add(&mut self.rows[i], self.sp, facts, overwrite)?;
        let source = if cached { "cache:" } else { "" };
        for change in changes {
            self.changed.insert(i);
            self.log.push(format!(
                "{}[{i}].{change} source={source}{}",
                self.field,
                host(url)
            ));
        }
        Ok(())
    }

    fn batch<T: Into<Answer>>(
        &mut self,
        jobs: &[(usize, Lookup)],
        fetch: &mut Fetch<'_, T>,
    ) -> Result<bool> {
        let mut pending = BTreeMap::<String, Vec<usize>>::new();
        let mut requests = Vec::new();
        for (i, job) in jobs {
            let rows = pending.entry(job.request.to_string()).or_default();
            if rows.is_empty() {
                requests.push(&job.request);
            }
            rows.push(*i);
        }
        let mut body = json!({"requests":requests});
        let mut tokens = BTreeSet::new();
        // Keep the original request list unchanged on subsequent pages.
        for _ in 0..8 {
            let Ok(response) = fetch(BATCH, Some(&body)) else {
                return Ok(false);
            };
            let Answer { data, cached } = response.into();
            let Some(replies) = data["responses"].as_array() else {
                return Ok(false);
            };
            for reply in replies {
                // Results may arrive out of order. The returned version key can
                // be canonicalized, so match only the API's echoed input key.
                let Some(indices) = pending.remove(&reply["request"].to_string()) else {
                    continue;
                };
                let version = &reply["version"];
                if !version.is_object() {
                    continue;
                }
                for i in indices {
                    self.matched.insert(i);
                    self.apply(i, BATCH, cached, facts(host(BATCH), version, false), false)?;
                }
            }
            let token = text(&data["nextPageToken"]);
            if token.is_empty() {
                // Missing versions have an echoed request and no version. A
                // missing echo means the batch itself was incomplete.
                return Ok(pending.is_empty());
            }
            if token.len() > 4096 || !tokens.insert(token.to_owned()) {
                return Ok(false);
            }
            body["pageToken"] = json!(token);
        }
        Ok(false)
    }
}

/// Whether an SBOM download address proves no private registry: a public registry, another public
/// address of the ecosystem, or a public source host (the same table as PUBLIC_ADDRESSES and
/// SOURCE_HOSTS in packages/core/src/classify.ts, with their sources). Syft writes the crates.io index
/// (github.com/rust-lang/crates.io-index) and the package.json `repository` here. `npm.pkg.github.com`
/// is a different host and stays private. On a source host only a repository address, or a release
/// or archive file of one, is neutral: GitLab and Codeberg serve their package registries on the
/// same host (`/api/v4/.../packages/npm`, `/api/packages/...`), so any other path there is private.
fn public_address(eco: &str, address: &str) -> bool {
    let Some((host, path, query)) = address_parts(address) else {
        return false;
    };
    let ecosystem: &[&str] = match eco {
        // registries; npm package pages (docs.npmjs.com)
        "npm" => &[
            "registry.npmjs.org",
            "registry.yarnpkg.com",
            "www.npmjs.com",
        ],
        // registries; the old PyPI host (warehouse.pypa.io)
        "pypi" => &["pypi.org", "files.pythonhosted.org", "pypi.python.org"],
        // registries; the sparse index and documentation (doc.rust-lang.org/cargo, docs.rs)
        "cargo" => &[
            "crates.io",
            "static.crates.io",
            "index.crates.io",
            "docs.rs",
        ],
        // proxy; checksum database, package pages, the Go project (go.dev/ref/mod)
        "golang" => &[
            "proxy.golang.org",
            "sum.golang.org",
            "pkg.go.dev",
            "go.googlesource.com",
            "golang.org",
            "go.dev",
        ],
        _ => &[],
    };
    ecosystem.contains(&host.as_str())
        || (["github.com", "gitlab.com", "bitbucket.org", "codeberg.org"].contains(&host.as_str())
            && !query
            && repository_address(&host, path))
}

/// The host, path and whether there is a query, of a URL or of `git@host:path`.
fn address_parts(a: &str) -> Option<(String, &str, bool)> {
    let (authority, rest) = match a.split_once("://") {
        Some((_, rest)) => {
            let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            (&rest[..end], &rest[end..])
        }
        None => a.split_once(':')?,
    };
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = host.split(':').next().unwrap_or(host);
    if host.is_empty() || host.contains(char::is_whitespace) {
        return None;
    }
    let before_fragment = rest.split('#').next().unwrap_or("");
    let (path, query) = match before_fragment.split_once('?') {
        Some((p, _)) => (p, true),
        None => (before_fragment, false),
    };
    Some((host.to_ascii_lowercase(), path, query))
}

/// A repository (`/owner/repo`, `/owner/repo.git`, GitLab `/group/sub/repo`) or a release or archive
/// file of one; the same rule as isRepositoryAddress in packages/core/src/classify.ts.
fn repository_address(host: &str, path: &str) -> bool {
    let s: Vec<&str> = path.split('/').filter(|x| !x.is_empty()).collect();
    let (owner, kind, next) = (
        s.first().copied().unwrap_or(""),
        s.get(2).copied().unwrap_or(""),
        s.get(3).copied().unwrap_or(""),
    );
    if s.len() < 2
        || matches!(
            owner.to_ascii_lowercase().as_str(),
            "api"
                | "-"
                | "v2"
                | "orgs"
                | "users"
                | "download"
                | "downloads"
                | "packages"
                | "raw"
                | "settings"
        )
    {
        return false;
    }
    if host == "gitlab.com" {
        return match s.iter().position(|x| *x == "-") {
            None => true,
            Some(dash) => {
                dash >= 2 && matches!(s.get(dash + 1).copied(), Some("archive" | "releases"))
            }
        };
    }
    if s.len() == 2 {
        return true;
    }
    if host == "bitbucket.org" {
        return matches!(kind, "get" | "downloads") && s.len() > 3;
    }
    (matches!(kind, "archive" | "tarball" | "zipball") && s.len() > 3)
        || (kind == "releases" && next == "download" && s.len() > 5)
}

pub fn enrich<T: Into<Answer>>(
    d: &mut Value,
    sp: bool,
    a: &Args,
    log: &mut Vec<String>,
    fetch: &mut Fetch<'_, T>,
) -> Result<()> {
    let field = if sp { "packages" } else { "components" };
    let filters = exclude::Filters::new(&a.exclude)?;
    let mut excluded = 0;
    let mut jobs = vec![];
    let mut omitted = 0;
    for (i, c) in list(&d[field]).iter().enumerate() {
        let u = url(c, sp);
        // a component whose version and package URL disagree would be looked up as the purl's version
        // and shown as the other: skipped, not guessed
        let shown = text(&c[if sp { "versionInfo" } else { "version" }]);
        let named = u
            .split(['?', '#'])
            .next()
            .and_then(|p| p.rsplit_once('@'))
            .map(|(_, v)| crate::privacy::decode(v));
        // a download address on a host that is not a public registry of the ecosystem (`npm sbom` writes
        // the private registry here): its name is not offered for lookup. Absent and NOASSERTION change nothing
        // every address counts, not only the first
        let addresses: Vec<&str> = if sp {
            vec![text(&c["downloadLocation"])]
        } else {
            list(&c["externalReferences"])
                .iter()
                .filter(|r| r["type"] == "distribution")
                .map(|r| text(&r["url"]))
                .collect()
        };
        let eco = u
            .strip_prefix("pkg:")
            .and_then(|s| s.split_once('/'))
            .map_or("", |(e, _)| e);
        let private = addresses
            .iter()
            .any(|a| !matches!(*a, "" | "NOASSERTION" | "NONE") && !public_address(eco, a));
        // a Go version is written `go1.27.5` for the standard library (Syft), `v1.2.3` for modules
        let bare = |v: &str| {
            let v = v.strip_prefix("go").unwrap_or(v);
            v.trim_start_matches('v').to_string()
        };
        let disagree =
            private || named.is_some_and(|v| !shown.is_empty() && bare(&v) != bare(shown));
        if render::non_registry(c, sp) {
            omitted += 1;
        } else if filters.excludes(u) {
            excluded += 1;
        } else if disagree {
            omitted += 1;
        } else if let Some(job) = plan(u) {
            jobs.push((i, job));
        } else {
            omitted += 1;
        }
    }
    let count = jobs.len();
    let history = doctor::history(d, sp);
    let start = cursor(&history, "online batch-next=", count);
    let end = count.min(start + MAX_BATCHES * BATCH_SIZE);
    let reg = cursor(&history, "online registry-next=", count);
    let stop = count.min(reg + REGISTRY_WINDOW);
    eprintln!("Excluded {excluded} packages by privacy filters");
    eprintln!("Skipped {omitted} non-registry, unsupported or unversioned packages");
    if count == 0 {
        eprintln!("Enriched 0 packages. No eligible packages left.");
        return Ok(());
    }
    if count > 1 {
        eprintln!("POST {BATCH} (ecosystem, name and version for licence, links and deprecation)");
    }
    for (pos, (i, job)) in jobs.iter().enumerate() {
        let batch = count > 1 && (start..end).contains(&pos);
        let registry = (reg..stop).contains(&pos);
        if !batch && !registry {
            continue;
        }
        let u = url(&d[field][*i], sp);
        if registry {
            let prefix = if batch {
                format!("POST {BATCH}, ")
            } else {
                String::new()
            };
            eprintln!(
                "{u} -> {prefix}GET {} (version and latest), fallback api.deps.dev/v3 and api.clearlydefined.io",
                host(&job.urls[0])
            );
        } else {
            eprintln!("{u} -> POST {BATCH}");
        }
    }
    if !a.yes {
        eprint!("Send these package names and versions? Type yes to continue: ");
        let mut s = String::new();
        std::io::BufRead::read_line(&mut std::io::stdin().lock().take(16), &mut s).map_err(err)?;
        if s.trim() != "yes" {
            return Err("cancelled".into());
        }
    }
    let mut output = Output {
        rows: &mut d[field],
        field,
        sp,
        log,
        changed: BTreeSet::new(),
        matched: BTreeSet::new(),
    };
    let mut failed = 0;
    let mut next = start;
    if count > 1 {
        for chunk in jobs[start..end].chunks(BATCH_SIZE) {
            if !output.batch(chunk, fetch)? {
                failed += 1;
                break;
            }
            next += chunk.len();
        }
    } else {
        next = count;
    }
    // A small rolling window gets registry-only evidence, plus a stable
    // per-version fallback if the experimental batch service is unavailable.
    let mut reg_next = reg;
    for (i, job) in &jobs[reg..stop] {
        let mut attempted = false;
        for (index, u) in job.urls.iter().enumerate() {
            if index == 2 && output.matched.contains(i) {
                continue;
            }
            if index == 3
                && (has_license(&output.rows[*i], sp)
                    || sp && present(&output.rows[*i]["licenseComments"]))
            {
                continue;
            }
            let response = match fetch(u, None) {
                Ok(data) => data,
                Err(e) => {
                    failed += 1;
                    if e == "request budget reached" {
                        break;
                    }
                    attempted = true;
                    continue;
                }
            };
            attempted = true;
            let Answer { data, cached } = response.into();
            output.apply(
                *i,
                u,
                cached,
                facts(host(u), &data, index == 1),
                a.overwrite && index < 2,
            )?;
        }
        if !attempted {
            break;
        }
        reg_next += 1;
    }
    let missing = jobs
        .iter()
        .filter(|(i, _)| !has_license(&output.rows[*i], sp))
        .count();
    let enriched = output.changed.len();
    eprintln!(
        "Enriched {enriched} of {count} eligible packages, {} unchanged, {} skipped, {missing} still without licence evidence.",
        count - enriched,
        omitted + excluded
    );
    if failed > 0 {
        eprintln!("Partial enrichment: {failed} unavailable requests or incomplete batches.");
    }
    if count > REGISTRY_WINDOW || next < count {
        output.log.push(format!(
            "online registry-next={} source=offline",
            reg_next % count
        ));
        output
            .log
            .push(format!("online batch-next={} source=offline", next % count));
    }
    if reg > 0 {
        eprintln!(
            "Resumed at registry offset {reg}. The first {reg} packages were outside this registry window."
        );
    }
    eprintln!(
        "{} batch lookups and {} registry checks left in this pass.",
        count - next,
        count - reg_next
    );
    if reg_next < count || next < count || failed > 0 || missing > 0 {
        eprintln!(
            "Continue with doctor on the saved output using --online, the same exclusions and a new -o file. A dry run saves no progress."
        );
    }
    Ok(())
}
