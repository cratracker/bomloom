use super::*;
use check::{has_license, present, url};
use doctor::array;
use render::{encode, hash, set_license};
use sha2::{Digest, Sha256};
use std::time::{Instant, SystemTime};

pub fn plan(purl: &str) -> Option<Vec<String>> {
    let (eco, rest) = purl.strip_prefix("pkg:")?.split_once('/')?;
    let (raw, v) = rest.rsplit_once('@')?;
    let name = raw.replace("%40", "@");
    let plain = |s: &str| {
        !s.is_empty()
            && !matches!(s, "." | "..")
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    };
    if name.len() > 256
        || v.len() > 128
        || !plain(v)
        || !name.trim_start_matches('@').split('/').all(plain)
    {
        return None;
    }
    let n = encode(&name);
    let (host, cd, system) = match eco {
        "npm"
            if !name.contains('/') && !name.contains('@')
                || name.starts_with('@') && name.matches('/').count() == 1 =>
        {
            ("registry.npmjs.org", "npm/npmjs", "npm")
        }
        "cargo" if plain(&name) => ("crates.io", "crate/cratesio", "cargo"),
        "pypi" if plain(&name) => ("pypi.org", "pypi/pypi", "pypi"),
        "golang" if !name.contains('@') => ("proxy.golang.org", "go/golang", "go"),
        _ => return None,
    };
    let (ns, base) = name.rsplit_once('/').unwrap_or(("-", &name));
    let cd = format!(
        "https://api.clearlydefined.io/definitions/{cd}/{}/{}/{v}",
        encode(ns),
        encode(base)
    );
    let deps = format!("https://api.deps.dev/v3/systems/{system}/packages/{n}");
    let mut urls = match eco {
        "npm" => vec![
            format!("https://{host}/{n}/{v}"),
            format!("https://{host}/{n}/latest"),
        ],
        "pypi" => vec![
            format!("https://{host}/pypi/{n}/{v}/json"),
            format!("https://{host}/pypi/{n}/json"),
        ],
        "cargo" => vec![
            format!("https://{host}/api/v1/crates/{n}/{v}"),
            format!("https://{host}/api/v1/crates/{n}"),
        ],
        _ => {
            let escape = |s: &str| {
                s.chars().fold(String::new(), |mut out, c| {
                    if c.is_ascii_uppercase() {
                        out.push('!')
                    }
                    out.push(c.to_ascii_lowercase());
                    out
                })
            };
            let prefix = format!("https://{host}/{}", escape(&name));
            vec![
                format!("{prefix}/@v/{}.info", escape(v)),
                format!("{prefix}/@latest"),
            ]
        }
    };
    urls.extend([format!("{deps}/versions/{v}"), cd]);
    Some(urls)
}
fn host(url: &str) -> &str {
    url.split('/').nth(2).unwrap_or("")
}
#[cfg(unix)]
fn private_cache() -> Option<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let home = PathBuf::from(std::env::var_os("HOME")?);
    if !home.is_absolute() {
        return None;
    }
    let p = home.join(".bomloom-cache");
    if let Err(e) = fs::DirBuilder::new().mode(0o700).create(&p)
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return None;
    }
    let m = p.symlink_metadata().ok()?;
    (m.is_dir() && m.uid() == rustix::process::geteuid().as_raw() && m.mode() & 0o077 == 0)
        .then_some(p)
}

fn cache_dir() -> Option<PathBuf> {
    #[cfg(unix)]
    if let Some(dir) = private_cache() {
        return Some(dir);
    }
    eprintln!("Bomloom cache disabled: cannot verify a private, user-owned cache directory");
    None
}

pub struct Answer {
    data: Value,
    cached: bool,
}
impl From<Value> for Answer {
    fn from(data: Value) -> Self {
        Self {
            data,
            cached: false,
        }
    }
}
pub fn client() -> impl FnMut(&str) -> Result<Answer> {
    // Defer all filesystem access until after disclosure and consent.
    let mut directory = None;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .into();
    let mut last = BTreeMap::<String, Instant>::new();
    let mut blocked = BTreeSet::<String>::new();
    let mut remaining = 64 * 1024 * 1024usize;
    let start = Instant::now();
    move |url| {
        const CAP: usize = 2 * 1024 * 1024;
        if remaining < CAP || start.elapsed() > Duration::from_secs(180) {
            return Err("request budget reached".into());
        }
        let h = host(url);
        let cache = directory
            .get_or_insert_with(cache_dir)
            .as_ref()
            .map(|p| p.join(format!("{:x}.json", Sha256::digest(url))));
        if let Some(path) = &cache
            && let Ok(meta) = path.symlink_metadata()
            && meta.is_file()
        {
            if meta
                .modified()
                .ok()
                .and_then(|t| SystemTime::now().duration_since(t).ok())
                .is_some_and(|age| age < Duration::from_secs(86400))
            {
                let data = read(path, CAP)?;
                remaining -= data.len();
                return Ok(Answer {
                    data: parse(&data)?,
                    cached: true,
                });
            }
            let _ = fs::remove_file(path);
        }
        if blocked.contains(h) {
            return Err("source paused".into());
        }
        if let Some(t) = last.get(h) {
            std::thread::sleep(Duration::from_millis(1100).saturating_sub(t.elapsed()))
        }
        last.insert(h.into(), Instant::now());
        let response = agent
            .get(url)
            .header(
                "User-Agent",
                concat!(
                    "bomloom/",
                    env!("CARGO_PKG_VERSION"),
                    " (https://github.com/cratracker/bomloom)"
                ),
            )
            .call();
        let response = match response {
            Ok(r) if r.status() == 200 => r,
            Err(ureq::Error::StatusCode(404)) => return Err("no entry".into()),
            _ => {
                blocked.insert(h.into());
                return Err("source unavailable".into());
            }
        };
        let mut s = String::new();
        let result = response
            .into_body()
            .into_reader()
            .take(CAP as u64 + 1)
            .read_to_string(&mut s);
        remaining = remaining.saturating_sub(if result.is_ok() { s.len() } else { CAP });
        if result.is_err() || s.len() > CAP {
            return Err("invalid or oversized response".into());
        }
        let doc = parse(&s)?;
        if let Some(path) = cache {
            let _ = write_new(&path, &s);
        }
        Ok(doc.into())
    }
}
fn pick<'a>(vals: &[&'a Value]) -> &'a str {
    vals.iter()
        .map(|x| text(x))
        .find(|x| !x.is_empty() && x.len() <= 512 && !x.chars().any(char::is_control))
        .unwrap_or("")
}
#[derive(Default)]
struct Facts {
    lic: String,
    author: String,
    repo: String,
    home: String,
    digest: Option<(String, String)>,
    latest: String,
    deprecated: bool,
}
fn facts(h: &str, v: &Value, latest: bool) -> Facts {
    let mut f = Facts::default();
    let info = &v["info"];
    let ver = &v["version"];
    if latest {
        f.latest = pick(&[
            ver,
            &v["Version"],
            &v["crate"]["max_stable_version"],
            &info["version"],
        ])
        .into();
        return f;
    }
    f.lic = [
        &v["license"],
        &ver["license"],
        &info["license_expression"],
        &info["license"],
        &v["licensed"]["declared"],
        match list(&v["licenses"]) {
            [only] => only,
            _ => &Value::Null,
        },
    ]
    .into_iter()
    .filter_map(Value::as_str)
    .find(|s| !s.trim().is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
    .unwrap_or("")
    .into();
    f.author = pick(&[
        &v["author"]["name"],
        &v["author"],
        &info["author"],
        &ver["published_by"]["name"],
    ])
    .into();
    f.home = pick(&[
        &v["homepage"],
        &ver["homepage"],
        &info["home_page"],
        &info["project_urls"]["Homepage"],
    ])
    .into();
    f.repo = pick(&[
        &v["repository"]["url"],
        &v["repository"],
        &ver["repository"],
        &info["project_urls"]["Repository"],
        &info["project_urls"]["Source"],
        &v["Origin"]["URL"],
    ])
    .trim_start_matches("git+")
    .trim_end_matches(".git")
    .into();
    for link in list(&v["links"]) {
        match text(&link["label"]) {
            "SOURCE_REPO" => f.repo = pick(&[&link["url"]]).into(),
            "HOMEPAGE" => f.home = pick(&[&link["url"]]).into(),
            _ => {}
        }
    }
    f.deprecated =
        v["isDeprecated"] == true || present(&v["deprecated"]) || v["deprecated"] == true;
    f.digest = match h {
        "registry.npmjs.org" => hash(text(&v["dist"]["integrity"])),
        "crates.io" => hash(&format!("sha256:{}", text(&ver["checksum"]))),
        "pypi.org" if list(&v["urls"]).len() == 1 => hash(&format!(
            "sha256:{}",
            text(&v["urls"][0]["digests"]["sha256"])
        )),
        _ => None,
    };
    f
}
fn add(c: &mut Value, sp: bool, f: Facts, overwrite: bool) -> Result<Vec<&'static str>> {
    let mut fields = vec![];
    if !f.lic.is_empty()
        && (overwrite || !(has_license(c, sp) || sp && present(&c["licenseComments"])))
    {
        if overwrite && has_license(c, sp) {
            if sp && present(&c["licenseDeclared"]) && render::license(&f.lic).is_some() {
                let prior = c["licenseDeclared"].as_str().unwrap_or("").to_owned();
                render::original_license(c, true, &prior)?;
            } else if !sp {
                let prior = c["licenses"].to_string();
                render::original_license(c, false, &prior)?;
            }
        }
        set_license(c, sp, &f.lic)?;
        fields.push("licence");
    }
    if !f.author.is_empty() {
        if sp && (overwrite || !present(&c["originator"])) {
            c["originator"] = json!(format!("Person: {}", f.author));
            fields.push("originator")
        }
        if !sp && (overwrite || list(&c["authors"]).is_empty() && !present(&c["author"])) {
            c["authors"] = json!([{"name":f.author}]);
            fields.push("authors")
        }
    }
    let key = if sp { "checksums" } else { "hashes" };
    if let Some((alg, h)) = f.digest
        && (overwrite || list(&c[key]).is_empty())
    {
        c[key] = if sp {
            json!([{"algorithm":alg.replace('-',""),"checksumValue":h}])
        } else {
            json!([{"alg":alg,"content":h}])
        };
        fields.push("checksum")
    }
    for (k, v) in [("website", f.home), ("vcs", f.repo)] {
        if !v.starts_with("https://")
            || v.parse::<ureq::http::Uri>()
                .ok()
                .is_none_or(|u| u.host().is_none())
            || v.contains(['@', '?', '#'])
            || v.chars().any(char::is_whitespace)
        {
            continue;
        }
        if sp {
            let field = if k == "website" {
                "homepage"
            } else {
                "sourceInfo"
            };
            if overwrite || !present(&c[field]) {
                c[field] = json!(v);
                fields.push(field)
            }
        } else {
            let refs = array(c, "externalReferences")?;
            if let Some(r) = refs.iter_mut().find(|r| r["type"] == k) {
                if !overwrite {
                    continue;
                }
                r["url"] = json!(v)
            } else {
                refs.push(json!({"type":k,"url":v}))
            }
            fields.push(k)
        }
    }
    for (k, v) in [
        ("latest", f.latest.as_str()),
        ("deprecated", if f.deprecated { "true" } else { "" }),
    ] {
        if v.is_empty() {
            continue;
        }
        let key = format!("bomloom:{k}");
        if sp {
            let old = text(&c["comment"]);
            if old.contains(&key) {
                continue;
            }
            c["comment"] = json!(format!("{old}\n{key}={v}"))
        } else {
            if check::prop(c, &key) {
                continue;
            }
            array(c, "properties")?.push(json!({"name":key,"value":v}))
        }
        fields.push(k);
    }
    Ok(fields)
}
pub fn enrich<T: Into<Answer>>(
    d: &mut Value,
    sp: bool,
    a: &Args,
    log: &mut Vec<String>,
    fetch: &mut dyn FnMut(&str) -> Result<T>,
) -> Result<()> {
    let field = if sp { "packages" } else { "components" };
    let filters = exclude::Filters::new(&a.exclude)?;
    let mut excluded = 0;
    let mut jobs = vec![];
    let mut omitted = 0;
    for (i, c) in list(&d[field]).iter().enumerate() {
        let u = url(c, sp);
        if filters.excludes(u) {
            excluded += 1;
            continue;
        }
        if jobs.len() < 100
            && let Some(urls) = plan(u)
        {
            eprintln!(
                "{u} -> {}, api.deps.dev, api.clearlydefined.io (version and latest metadata)",
                host(&urls[0])
            );
            jobs.push((i, urls))
        } else {
            omitted += 1
        }
    }
    eprintln!("Excluded {excluded} packages by privacy filters");
    if omitted > 0 {
        eprintln!("Skipped {omitted} unsupported, unversioned or over-budget packages")
    }
    if jobs.is_empty() {
        return Ok(());
    }
    if !a.yes {
        eprint!("Send these package names and versions? Type yes to continue: ");
        let mut s = String::new();
        std::io::BufRead::read_line(&mut std::io::stdin().lock().take(16), &mut s).map_err(err)?;
        if s.trim() != "yes" {
            return Err("cancelled".into());
        }
    }
    let mut failed = 0;
    for (i, urls) in jobs {
        let c = &mut d[field][i];
        for (index, u) in urls.iter().enumerate() {
            let Ok(data) = fetch(u) else {
                failed += 1;
                continue;
            };
            let h = host(u);
            let Answer { data, cached } = data.into();
            let source = if cached { "cache:" } else { "" };
            let f = facts(h, &data, index == 1);
            for change in add(c, sp, f, a.overwrite && index < 2)? {
                log.push(format!("{field}[{i}].{change} source={source}{h}"))
            }
        }
    }
    if failed > 0 {
        eprintln!("Partial enrichment: {failed} unavailable responses")
    }
    Ok(())
}

#[cfg(test)]
mod audit {
    use super::*;
    #[test]
    fn registry_never_sets_supplier_even_with_overwrite() {
        for sp in [false, true] {
            for supplier in [json!("Fake"), json!({"name":"Fake"})] {
                let mut c = json!({"supplier":"Existing"});
                let f = facts(
                    "registry.npmjs.org",
                    &json!({"supplier":supplier,"info":{"supplier":"Fake"},"author":"One"}),
                    false,
                );
                let fields = add(&mut c, sp, f, true).unwrap();
                assert!(!fields.contains(&"supplier"));
                assert_eq!(c["supplier"], "Existing");
                assert!(fields.contains(&if sp { "originator" } else { "authors" }));
            }
        }
    }

    #[test]
    fn ambiguous_registry_licence_is_preserved() {
        for name in ["GPL", "LGPL", "BSD", "Apache", "GPLv2"] {
            for sp in [true, false] {
                let mut c = json!({});
                let f = facts("registry.npmjs.org", &json!({"license":name}), false);
                add(&mut c, sp, f, false).unwrap();
                let more = facts("api.deps.dev", &json!({"licenses":["MIT"]}), false);
                add(&mut c, sp, more, false).unwrap();
                if sp {
                    assert_eq!(c["licenseComments"], name);
                    assert!(!present(&c["licenseDeclared"]));
                } else {
                    assert_eq!(c["licenses"], json!([{"license":{"name":name}}]));
                }
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn insecure_cache_is_refused() {
        use std::{os::unix::fs::PermissionsExt, process::Command};
        if std::env::var_os("BOMLOOM_CACHE_TEST_CHILD").is_some() {
            assert!(cache_dir().is_none());
            return;
        }
        let dir = std::env::temp_dir().join(format!("bomloom-cache-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let cache = dir.join(".bomloom-cache");
        fs::create_dir(&cache).unwrap();
        for mode in [0o777, 0o710, 0o701] {
            fs::set_permissions(&cache, fs::Permissions::from_mode(mode)).unwrap();
            let child = Command::new(std::env::current_exe().unwrap())
                .env("HOME", &dir)
                .env("BOMLOOM_CACHE_TEST_CHILD", "1")
                .args([
                    "--exact",
                    "online::audit::insecure_cache_is_refused",
                    "--nocapture",
                ])
                .output()
                .unwrap();
            assert!(
                child.status.success()
                    && String::from_utf8_lossy(&child.stderr).contains("cache disabled"),
                "{mode:o}"
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
