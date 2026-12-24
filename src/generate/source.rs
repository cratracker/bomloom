//! Shared lockfile origins. Raw locators are internal selectors only.
use super::*;
use render::Source;

fn version(s: &str) -> bool {
    s.trim_start_matches('v')
        .starts_with(|c: char| c.is_ascii_digit())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-+_".contains(&c))
}

pub(super) fn name(s: &str) -> bool {
    let parts = s.strip_prefix('@').map(|x| x.split_once('/'));
    let plain = |x: &str| {
        !x.is_empty()
            && !x.starts_with(['.', '_'])
            && x.len() <= 255
            && x.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._~-".contains(&c))
    };
    match parts {
        Some(Some((org, pkg))) => plain(org) && plain(pkg),
        Some(None) => false,
        None => plain(s),
    }
}

fn commit(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

// A bare scp selector's prefix is a username, never a package name.
fn scp_address(s: &str) -> Option<(&str, &str)> {
    let base = s.split(['?', '#']).next()?;
    let (_, address) = base.split_once('@')?;
    let (host, path) = address.split_once(':')?;
    if base.contains("://")
        || !name(host)
        || matches!(
            host,
            "file" | "link" | "portal" | "github" | "npm" | "workspace" | "patch"
        )
        || !(host.contains('.') || path.contains('/') || path.ends_with(".git"))
    {
        return None;
    }
    Some((host, path))
}

fn github(locator: &str) -> Option<(&str, &str, &str)> {
    let path = locator.split('?').next()?;
    let path = path
        .strip_prefix("github.com/")
        .or_else(|| path.strip_prefix("github:"))?;
    let mut parts = path.split(['/', '#']);
    let (org, repo) = (parts.next()?, parts.next()?);
    if !name(org) || !name(repo) {
        return None;
    }
    Some((org, repo, parts.next().unwrap_or("")))
}

fn local(raw: &str, src: &mut Source) {
    src.local = true;
    let path = raw
        .split("::")
        .next()
        .unwrap_or("")
        .split(['?', '#'])
        .next()
        .unwrap_or("");
    if !path.starts_with('/')
        && !path.contains([':', '\\', '%', '@', '~'])
        && !path.chars().any(|c| c.is_control() || !c.is_ascii())
        && !path.split('/').any(|part| part == "..")
    {
        src.path = path.into();
    }
}

fn public_registry(raw: &str) -> bool {
    raw.split_once("://").is_some_and(|(scheme, rest)| {
        matches!(scheme, "http" | "https")
            && matches!(
                rest.split('/').next(),
                Some("registry.npmjs.org" | "registry.yarnpkg.com")
            )
    })
}

pub(super) fn public_tarball(raw: &str) -> bool {
    let Some((scheme, rest)) = raw.split_once("://") else {
        return false;
    };
    matches!(scheme, "http" | "https")
        && rest.split_once('/').is_some_and(|(host, path)| {
            matches!(host, "registry.npmjs.org" | "registry.yarnpkg.com") && path.contains("/-/")
        })
}

// The only projection from a lockfile locator into a serializable source.
// Never guess whether a particular path segment contains a secret.
fn inspect(s: &str, src: &mut Source, repo: bool) {
    if let Some(path) = ["file:", "link:", "portal:", "workspace:"]
        .iter()
        .find_map(|prefix| s.strip_prefix(prefix))
    {
        local(path, src);
        return;
    }
    if s == "replace:" {
        // A replacement module has a different identity. No URL was supplied.
        return;
    }
    if s.starts_with("patch:") {
        // Patched package archives are distinct from their registry originals.
        src.local = true;
        return;
    }
    if s.starts_with("./") || s.starts_with("../") || s.starts_with('/') {
        local(s, src);
        return;
    }
    let normalized;
    let raw = if let Some((org, project, rev)) = github(s) {
        normalized = format!("git+https://github.com/{org}/{project}#{rev}");
        &normalized
    } else if let Some((host, path)) = scp_address(s) {
        normalized = format!(
            "ssh://{host}/{path}#{}",
            s.split_once('#').map_or("", |(_, rev)| rev)
        );
        &normalized
    } else {
        s
    };
    let Some(url) = privacy::parse_url(raw.strip_prefix("git+").unwrap_or(raw)) else {
        src.invalid += 1;
        return;
    };
    let git = repo
        || raw.starts_with("git+")
        || matches!(url.scheme, "git" | "ssh")
        || url.path.ends_with(".git")
        || raw.contains("#commit=")
        || raw
            .split_once('#')
            .is_some_and(|(_, rev)| commit(rev) && !url.path.ends_with(".tgz"));
    let host = url.host.to_ascii_lowercase();
    if git
        && matches!(
            host.as_str(),
            "github.com" | "gitlab.com" | "bitbucket.org" | "codeberg.org"
        )
    {
        let mut parts = Vec::new();
        for segment in url.path.trim_matches('/').split('/') {
            if segment == "-" && host == "gitlab.com" {
                break;
            }
            let part = segment.strip_suffix(".git").unwrap_or(segment);
            if !name(part) || parts.len() >= 128 {
                src.invalid += 1;
                return;
            }
            parts.push(part);
            if segment.ends_with(".git") || (host != "gitlab.com" && parts.len() == 2) {
                break;
            }
        }
        if parts.len() < 2 {
            src.invalid += 1;
            return;
        }
        if !parts.iter().any(|part| privacy::random_label(part)) {
            src.repository = format!("https://{host}/{}", parts.join("/"));
            if let Some((_, fragment)) = raw.split_once('#') {
                let rev = fragment.strip_prefix("commit=").unwrap_or(fragment);
                if commit(rev) {
                    src.commit = rev.into();
                }
            }
            return;
        }
    }
    src.withheld = true;
    let mut parent = url.host;
    let mut labels = url.host;
    while !labels.is_empty() {
        let (label, rest) = labels.split_once('.').unwrap_or((labels, ""));
        if privacy::random_label(label) {
            parent = rest;
        }
        labels = rest;
    }
    if parent.is_empty() {
        return;
    }
    let origin = format!("{}://{}", url.scheme, parent.to_ascii_lowercase());
    if git {
        src.repository = origin;
        src.commit.clear()
    } else {
        src.tarball = origin;
    }
}

// All readers use this projection and Project::insert's single decision about
// whether a package can have a public identity.
pub(crate) fn project(locator: &str) -> Source {
    let mut src = Source::default();
    inspect(locator, &mut src, false);
    src
}

pub(super) fn patch(n: &str, loc: &str, v: &str) -> bool {
    let Some((wrapped, _)) = loc.strip_prefix("patch:").and_then(|s| s.split_once('#')) else {
        return false;
    };
    name(n) && version(v) && privacy::decode(wrapped) == format!("{n}@npm:{v}")
}

pub(super) fn add(
    p: &mut Project,
    n: &str,
    locator: &str,
    hint: &str,
    bare: bool,
    e: &Value,
) -> Result<String> {
    let r = &e["resolution"];
    // pnpm writes `registry` when a package comes from a registry other than the configured one: a
    // private one is a non-registry source like a private tarball
    let private_registry =
        !text(&r["registry"]).is_empty() && !public_registry(text(&r["registry"]));
    let download = if private_registry {
        text(&r["registry"])
    } else {
        choose(&[&e["resolved"], &r["tarball"]])
    };
    let repo = text(&r["repo"]);
    let path = text(&r["directory"]);
    let direct = bare || (!locator.is_empty() && !version(locator));
    let from = text(&e["from"]);
    let direct_from = from.starts_with("github:")
        || from.starts_with("file:")
        || from.starts_with("git@")
        || (from.contains("://") && !public_tarball(from));
    let external = direct
        || direct_from
        || !text(&r["type"]).is_empty()
        || !text(&r["commit"]).is_empty()
        || !repo.is_empty()
        || !path.is_empty()
        || private_registry
        || (!download.is_empty() && !public_tarball(download));
    if !external {
        return p.insert("npm", n, locator, e, None);
    }
    let mut src = Source::default();
    if direct_from {
        inspect(from, &mut src, false);
    }
    if direct {
        inspect(locator, &mut src, false);
    }
    if !download.is_empty() {
        inspect(download, &mut src, false);
    }
    if !repo.is_empty() {
        inspect(repo, &mut src, true);
    }
    if src
        .repository
        .strip_prefix("https://")
        .is_some_and(|s| s.contains('/'))
        && commit(text(&r["commit"]))
    {
        src.commit = text(&r["commit"]).into();
    }
    if !path.is_empty() {
        local(path, &mut src);
    }
    let v = [text(&e["version"]), if bare { "" } else { locator }, hint]
        .into_iter()
        .find(|v| version(v))
        .unwrap_or("");
    let selector = if src.unknown() || src.withheld || src.local {
        if download.is_empty() {
            locator
        } else {
            download
        }
    } else {
        ""
    };
    let id = p.insert("npm", n, v, e, Some((src, selector)))?;
    if v != locator {
        p.alias(&format!("{n}@{locator}"), &id)?;
    }
    Ok(id)
}

type Hints<'a> = BTreeMap<String, Option<(&'a str, &'a str)>>;
fn hint_key(s: &str) -> String {
    if let Some((org, repo, _)) = github(s) {
        format!("github:{org}/{repo}")
    } else {
        s.to_owned()
    }
}
pub(super) fn hints(d: &Value) -> Hints<'_> {
    let mut hints = Hints::new();
    for (_, im) in map(&d["importers"]) {
        for group in ["dependencies", "devDependencies", "optionalDependencies"] {
            for (n, item) in map(&im[group]) {
                let v = choose(&[item, &item["version"]]);
                for key in [text(&item["specifier"]), v] {
                    if !key.contains([':', '/']) {
                        continue;
                    }
                    let new = Some((n.as_str(), v));
                    hints
                        .entry(hint_key(key))
                        .and_modify(|prior| {
                            if *prior != new {
                                *prior = None
                            }
                        })
                        .or_insert(new);
                }
            }
        }
    }
    hints
}

// A user@host path or nested authority is not a package@selector.
pub(super) fn ambiguous(key: &str, loc: &str) -> bool {
    let first = loc.split(['/', ':', '(']).next().unwrap_or("");
    scp_address(key).is_some()
        || first.contains('@')
        || (first.contains('.')
            && loc.contains('/')
            && !loc.starts_with("./")
            && !loc.starts_with("../")
            && !loc.contains('('))
}

pub(super) fn pnpm(p: &mut Project, key: &str, e: &Value, hints: &Hints) -> Result<String> {
    if key.is_empty() || !e.is_object() || e.get("resolution").is_some_and(|r| !r.is_object()) {
        return Err("invalid pnpm package entry".into());
    }
    let (label, loc) = node::split(key)
        .ok()
        .filter(|(n, loc)| {
            name(n)
                && !ambiguous(key, loc)
                && (!loc.contains('.')
                    || version(loc.split('(').next().unwrap_or(""))
                    || loc.contains(':'))
        })
        .unwrap_or(("", key));
    let (alias, v) = hints
        .get(&hint_key(loc))
        .copied()
        .flatten()
        .unwrap_or_default();
    let n = [text(&e["name"]), label, alias]
        .into_iter()
        .find(|s| name(s))
        .unwrap_or("");
    let plain = loc.split('(').next().unwrap_or("");
    let loc = if !label.is_empty() && version(plain) {
        plain
    } else {
        loc
    };
    add(p, n, loc, v, label.is_empty() || loc.is_empty(), e)
}
