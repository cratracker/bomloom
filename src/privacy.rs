//! Do not reconstruct a URL from a failed parse, even for diagnostics.
use super::*;

pub struct Url<'a> {
    pub scheme: &'a str,
    pub host: &'a str,
    pub authority: &'a str,
    pub path: &'a str,
}
pub fn parse_url(raw: &str) -> Option<Url<'_>> {
    if !raw.is_ascii()
        || raw.contains('\\')
        || raw.bytes().any(|b| b.is_ascii_control() || b == b' ')
    {
        return None;
    }
    let base = raw.split(['?', '#']).next()?;
    let (scheme, rest) = base.split_once("://")?;
    if !matches!(scheme, "http" | "https" | "git" | "ssh") {
        return None;
    }
    let boundary = rest.find('/').unwrap_or(rest.len());
    let (auth, path) = rest.split_at(boundary);
    let authority = auth.split_once('@').map_or(auth, |(_, host)| host);
    if authority.contains('@')
        || path
            .split('/')
            .any(|p| p.trim_start_matches('@').contains('@'))
    {
        return None;
    }
    let host = if authority.starts_with('[') {
        let (addr, suffix) = authority.split_once(']')?;
        addr[1..].parse::<std::net::Ipv6Addr>().ok()?;
        if !suffix.is_empty() {
            suffix.strip_prefix(':')?.parse::<u16>().ok()?;
        }
        &authority[..addr.len() + 1]
    } else {
        let host = if let Some((host, port)) = authority.split_once(':') {
            if !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            port.parse::<u16>().ok()?;
            host
        } else {
            authority
        };
        if host.len() > 253
            || !host.split('.').all(|part| {
                !part.is_empty()
                    && part.len() <= 63
                    && !part.starts_with('-')
                    && !part.ends_with('-')
                    && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return None;
        }
        host
    };
    base.parse::<ureq::http::Uri>().ok()?;
    Some(Url {
        scheme,
        host,
        authority,
        path,
    })
}

// The old generator percent-encoded the same URL again inside the purl.
// Decode ASCII escapes before checking. Never include a match in diagnostics.
pub fn decode(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.contains('%') {
        return s.into();
    }
    let mut out = Vec::with_capacity(s.len());
    let mut bytes = s.as_bytes();
    while let Some((&first, rest)) = bytes.split_first() {
        if first == b'%'
            && rest.len() >= 2
            && let Some(a) = (rest[0] as char).to_digit(16)
            && let Some(b) = (rest[1] as char).to_digit(16)
        {
            out.push((16 * a + b) as u8);
            bytes = &rest[2..];
        } else {
            out.push(first);
            bytes = rest;
        }
    }
    String::from_utf8_lossy(&out).into_owned().into()
}
// Long, diverse opaque labels warrant review. A match is not proof of a secret.
// Exclude ordinary hyphenated words, short labels and IPv6 literals.
pub fn random_label(s: &str) -> bool {
    if s.len() < 20
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return false;
    }
    let mut seen = [false; 128];
    for b in s.bytes() {
        seen[b as usize] = true;
    }
    let variety = seen.iter().filter(|&&b| b).count();
    let digits = s.bytes().filter(u8::is_ascii_digit).count();
    (s.bytes().all(|b| b.is_ascii_hexdigit()) && variety >= 8)
        || (variety >= 12 && (digits >= 4 || s.bytes().filter(u8::is_ascii_uppercase).count() >= 3))
}

use regex::Regex;
use std::sync::LazyLock;
static URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)([a-z][a-z0-9+.-]*://|^//)([^/?#\s]*)([^?#\s]*)").unwrap());
static PARAM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)([?&;])([a-z0-9_.%-]+)=([^&#;\s]*)").unwrap());

fn secret_key(name: &str) -> bool {
    let name = decode(name).to_ascii_lowercase();
    name.split(['_', '-', '.']).any(|s| {
        matches!(
            s,
            "token"
                | "key"
                | "secret"
                | "credential"
                | "password"
                | "auth"
                | "signature"
                | "sig"
                | "apikey"
                | "accesstoken"
                | "clientsecret"
                | "privatekey"
                | "accesskey"
                | "authtoken"
        )
    })
}

#[derive(Default)]
struct Finding {
    certain: bool,
    review: bool,
    locator: Option<String>,
    replacement: Option<String>,
}

// Operate on authority and query boundaries, never on a colon in a port,
// an @scope in a path, or a URL embedded in prose.
fn filter(raw: &str, mask: bool, finding: &mut Finding) -> String {
    let mut out = String::new();
    let mut last = 0;
    for m in URL.captures_iter(raw) {
        let auth = m.get(2).unwrap();
        let scheme = m[1].to_ascii_lowercase();
        let (user, host) = auth
            .as_str()
            .rsplit_once('@')
            .unwrap_or(("", auth.as_str()));
        let public_user = matches!(
            scheme.as_str(),
            "http://" | "https://" | "git+https://" | "git+http://" | "//"
        );
        if !user.is_empty() && (public_user || user.contains(':')) {
            finding.certain = true;
            out.push_str(&raw[last..auth.start()]);
            if !public_user {
                out.push_str(user.split_once(':').unwrap().0);
                out.push_str(if mask { ":***@" } else { "@" });
            } else if mask {
                out.push_str("***@");
            }
            last = auth.end() - host.len();
        }
        let domain = host.split(':').next().unwrap_or("");
        finding.review |= domain.split('.').any(random_label) || m[3].split('/').any(random_label);
    }
    out.push_str(&raw[last..]);
    if !out.contains(['?', '&', ';']) {
        return out;
    }
    let mut result = String::new();
    last = 0;
    for m in PARAM.captures_iter(&out) {
        if !secret_key(&m[2]) || m[3].is_empty() {
            continue;
        }
        finding.certain = true;
        let item = m.get(0).unwrap();
        let value = m.get(3).unwrap();
        if mask {
            result.push_str(&out[last..value.start()]);
            result.push_str("***");
        } else {
            result.push_str(&out[last..item.start()]);
            if &m[1] == "?" && out[item.end()..].starts_with('&') {
                result.push('?');
            }
        }
        last = item.end();
    }
    result.push_str(&out[last..]);
    if !mask && finding.certain {
        result = result.replace("?&", "?").replace("?#", "#");
        if result.ends_with('?') {
            result.pop();
        }
    }
    result
}

fn analyze(key: &str, raw: &str, mask: bool) -> Finding {
    let mut f = Finding::default();
    if !raw.contains([':', '%', '?', '/']) {
        return f;
    }
    let purl = key == "purl";
    let identity = matches!(key, "name" | "version" | "versionInfo" | "purl");
    let head = if purl {
        raw.split('?').next().unwrap_or("")
    } else {
        raw
    };
    let once = decode(head);
    let decoded = decode(&once);
    if identity
        && let Some(m) = URL.find(&decoded)
        && (purl || m.start() == 0 || decoded[..m.start()].ends_with('@'))
    {
        let loc = &decoded[m.start()..];
        let _ = filter(loc, mask, &mut f);
        if purl {
            let _ = filter(raw, mask, &mut f);
        }
        f.locator = Some(loc.into());
        return f;
    }
    if identity && !purl {
        return f;
    }
    let clean = if purl && let Some((base, query)) = raw.split_once('?') {
        // Only decode a qualifier's own value, so its escaped separators
        // cannot change the boundaries of adjacent qualifiers.
        let (query, fragment) = query.split_at(query.find('#').unwrap_or(query.len()));
        let mut kept = base.to_owned();
        let mut separator = '?';
        for part in query.split('&') {
            let mut changed = None;
            if let Some((k, v)) = part.split_once('=') {
                if secret_key(k) && !v.is_empty() {
                    f.certain = true;
                    if !mask {
                        continue;
                    }
                    changed = Some(format!("{k}=***"));
                } else {
                    let decoded = decode(v);
                    let value = filter(&decoded, mask, &mut f);
                    if value != decoded {
                        let value = if decoded != v && !mask {
                            render::encode(&value)
                        } else {
                            value
                        };
                        changed = Some(format!("{k}={value}"));
                    }
                }
            }
            kept.push(separator);
            kept.push_str(changed.as_deref().unwrap_or(part));
            separator = '&';
        }
        kept.push_str(fragment);
        kept
    } else {
        filter(raw, mask, &mut f)
    };
    // A document namespace identifies an SBOM, typically with a hash or UUID.
    if key == "documentNamespace" {
        f.review = false;
    }
    if f.certain {
        f.replacement = Some(clean);
    }
    f
}

pub fn sensitive(key: &str, s: &str) -> bool {
    let f = analyze(key, s, false);
    f.certain || f.locator.is_some()
}

fn label(key: &str) -> &'static str {
    match key {
        "name" => "name",
        "version" => "version",
        "versionInfo" => "versionInfo",
        "purl" => "purl",
        "referenceLocator" => "referenceLocator",
        "url" => "url",
        "sourceInfo" => "sourceInfo",
        "homepage" => "homepage",
        "downloadLocation" => "downloadLocation",
        "documentNamespace" => "documentNamespace",
        "value" => "value",
        "repository" => "repository",
        "vcs" => "vcs",
        "website" => "website",
        _ => "URL field",
    }
}

fn field(key: &str, is_purl: bool) -> &str {
    if key == "referenceLocator" && is_purl {
        "purl"
    } else {
        key
    }
}
fn skip(key: &str) -> bool {
    matches!(
        key,
        "licenses"
            | "license"
            | "licenseComments"
            | "licenseDeclared"
            | "licenseConcluded"
            | "description"
            | "comment"
            | "copyrightText"
            | "text"
    )
}
pub fn warnings(doc: &Value) -> BTreeSet<String> {
    fn walk(v: &Value, key: &str, is_purl: bool, alerts: &mut BTreeSet<String>) {
        match v {
            Value::String(s) => {
                let f = analyze(field(key, is_purl), s, false);
                let field = label(key);
                if f.certain {
                    alerts.insert(format!("{field} contains authentication data. Rotate affected credentials and replace exposed copies."));
                }
                if f.locator.is_some() {
                    alerts.insert(format!(
                        "Raw URL in {field}. Doctor will project it to a source."
                    ));
                }
                if f.review && !f.certain && f.locator.is_none() {
                    alerts.insert(format!(
                        "Review the opaque host label or path segment in {field}."
                    ));
                }
            }
            Value::Object(o) => {
                let purl = o
                    .get("referenceType")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s.eq_ignore_ascii_case("purl"));
                for (k, x) in o {
                    if !skip(k) {
                        walk(x, k, purl, alerts);
                    }
                }
            }
            Value::Array(a) => {
                for item in a {
                    walk(item, key, is_purl, alerts)
                }
            }
            _ => {}
        }
    }
    let mut alerts = BTreeSet::new();
    walk(doc, "", false, &mut alerts);
    alerts
}

// The preview uses the same decisions as repair but keeps a masked old
// value at its original JSON pointer. It never echoes a raw legacy locator.
pub fn scrub(doc: &mut Value, mask: bool) -> Vec<String> {
    fn walk(
        v: &mut Value,
        key: &str,
        mask: bool,
        changes: &mut BTreeMap<String, usize>,
    ) -> Option<render::Source> {
        match v {
            Value::Array(items) => {
                let mut origin = None;
                items.retain_mut(|item| {
                    if let Some(src) = walk(item, key, mask, changes) {
                        origin = Some(src);
                        return false;
                    }
                    true
                });
                return origin;
            }
            Value::Object(obj) => {
                let purl = obj
                    .get("referenceType")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s.eq_ignore_ascii_case("purl"));
                let mut origin = None;
                obj.retain(|k, x| {
                    if skip(k) {
                        return true;
                    }
                    if let Value::String(s) = x {
                        let f = analyze(field(k, purl), s, mask);
                        if let Some(loc) = f.locator {
                            let src = generate::source::project(&loc);
                            *changes
                                .entry(format!("{} URL projected to source", label(k)))
                                .or_default() += 1;
                            if mask {
                                let safe = if src.repository.is_empty() {
                                    &src.tarball
                                } else {
                                    &src.repository
                                };
                                *s = format!("{safe}/***");
                                return true;
                            }
                            origin = Some(src);
                            if k == "name" {
                                *s = "redacted".into();
                                return true;
                            }
                            return false;
                        }
                        if let Some(clean) = f.replacement {
                            *changes
                                .entry(format!("{} authentication data removed", label(k)))
                                .or_default() += 1;
                            *s = clean;
                        }
                    } else if let Some(src) = walk(x, k, mask, changes) {
                        origin = Some(src);
                    }
                    true
                });
                if let Some(src) = origin {
                    if key == "externalRefs" {
                        return Some(src);
                    }
                    src.attach(v, key == "packages" || v.get("spdxVersion").is_some());
                }
            }
            Value::String(s) => {
                let f = analyze(key, s, mask);
                if let Some(clean) = f.replacement {
                    *changes
                        .entry(format!("{} authentication data removed", label(key)))
                        .or_default() += 1;
                    *s = clean;
                }
            }
            _ => {}
        }
        None
    }
    let mut changes = BTreeMap::new();
    walk(doc, "", mask, &mut changes);
    changes
        .into_iter()
        .map(|(k, n)| format!("{k} ({n})"))
        .collect()
}
