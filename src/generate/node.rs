use super::*;
const GROUPS: [&str; 3] = ["dependencies", "devDependencies", "optionalDependencies"];
pub(super) fn split(key: &str) -> Result<(&str, &str)> {
    let i = key
        .char_indices()
        .skip(1)
        .find(|(_, c)| *c == '@')
        .ok_or("expected package locator")?
        .0;
    Ok((&key[..i], &key[i + 1..]))
}
pub(super) fn groups(p: &mut Project, from: &str, e: &Value) -> Result<()> {
    for group in GROUPS {
        for (n, item) in map(&e[group]) {
            let spec = choose(&[item, &item["version"]])
                .split('(')
                .next()
                .unwrap_or("");
            let mut key = format!("{n}@{spec}");
            if p.selectors.contains_key(&format!("{n}@npm:{spec}")) {
                key = format!("{n}@npm:{spec}")
            }
            p.dep(from, n, &key, group == "devDependencies")?;
        }
    }
    Ok(())
}
fn nested(p: &mut Project, src: &str, deps: &Value) -> Result<()> {
    for (n, e) in map(deps) {
        // npm v1 writes an alias ("strw": "npm:string-width@4.2.3") into the version: the package is the real one
        let raw = text(&e["version"]);
        let alias = raw.strip_prefix("npm:").and_then(|r| split(r).ok());
        let (real, v) = alias.unwrap_or((n.as_str(), raw));
        let key = p.add("npm", real, v, e)?;
        if alias.is_some() {
            p.alias(&format!("{n}@{raw}"), &key)?;
        }
        let dev = e["dev"] == true;
        p.dep(src, n, &format!("{n}@{}", text(&e["version"])), dev)?;
        for (dep, spec) in map(&e["requires"]) {
            p.dep(&key, dep, &format!("{dep}@{}", text(spec)), false)?
        }
        nested(p, &key, &e["dependencies"])?;
    }
    Ok(())
}
/// package-lock v1: each `requires` name must be found in the entry's own nested dependencies or in a
/// level above (Node's lookup).
fn requires_listed<'a>(deps: &'a Value, above: &[&'a Value], depth: usize) -> Result<()> {
    if depth > 64 {
        return Err("npm dependencies nested too deeply".into());
    }
    let mut chain = vec![deps];
    chain.extend_from_slice(above);
    for (name, e) in map(deps) {
        for (dep, _) in map(&e["requires"]) {
            if !e["dependencies"][dep.as_str()].is_object()
                && !chain.iter().any(|l| l[dep.as_str()].is_object())
            {
                return Err(format!(
                    "{name} requires {dep}, but the package-lock.json does not list it; the file may be damaged"
                ));
            }
        }
        if e["dependencies"].is_object() {
            requires_listed(&e["dependencies"], &chain, depth + 1)?;
        }
    }
    Ok(())
}

pub(super) fn npm(p: &mut Project, v: &Value) -> Result<()> {
    let a = &v["packages"];
    p.root.name = choose(&[&a[""]["name"], &v["name"]]).into();
    p.root.version = choose(&[&a[""]["version"], &v["version"]]).into();
    // an SBOM claims to be complete, so a package-lock with a dependency that has no
    // entry, or a v2/v3 file without the project's own entry "", is refused
    if v["lockfileVersion"] == 1 {
        requires_listed(&v["dependencies"], &[], 0)?;
        return nested(p, "", &v["dependencies"]);
    }
    if !matches!(v["lockfileVersion"].as_u64(), Some(2 | 3)) || !a.is_object() {
        return Err("expected npm lock v1-v3".into());
    }
    if !a[""].is_object() && map(a).any(|(path, _)| path.contains("node_modules/")) {
        return Err("the package-lock.json has no entry of the project itself (\"\"); the file may be damaged".into());
    }
    for (path, e) in map(a) {
        if e["link"] == true {
            continue;
        }
        let own = !path.contains("node_modules/");
        for group in ["dependencies", "devDependencies"] {
            if group == "devDependencies" && !own {
                continue;
            }
            for (dep, _) in map(&e[group]) {
                let mut base = path.as_str();
                let found = loop {
                    let at = if base.is_empty() {
                        format!("node_modules/{dep}")
                    } else {
                        format!("{base}/node_modules/{dep}")
                    };
                    if a[at.as_str()].is_object() {
                        break true;
                    }
                    if base.is_empty() {
                        break false;
                    }
                    base = base.rsplit_once("/node_modules/").map_or("", |(b, _)| b);
                };
                if !found {
                    let who = if path.is_empty() {
                        "the project"
                    } else {
                        path.as_str()
                    };
                    return Err(format!(
                        "{who} depends on {dep}, but the package-lock.json does not list it; the file may be damaged"
                    ));
                }
            }
        }
    }
    let mut paths = BTreeMap::new();
    let private: BTreeMap<&str, &str> = map(a)
        .filter(|(path, _)| path.contains("node_modules/"))
        .filter_map(|(path, e)| {
            let r = text(&e["resolved"]);
            let n = if text(&e["name"]).is_empty() {
                path.rsplit("node_modules/").next().unwrap_or(path)
            } else {
                text(&e["name"])
            };
            (r.contains("://") && !r.starts_with("git") && !source::public_tarball(r))
                .then_some((n, r))
        })
        .collect();
    for (path, e) in map(a) {
        if path.len() > 2048 || !e.is_object() {
            return Err("invalid npm package entry".into());
        }
        if path.is_empty() {
            meta(&mut p.root, e);
            continue;
        }
        // A link is another installed path to the recorded workspace folder.
        let target = text(&e["resolved"]);
        let workspace = e["link"] == true
            && !target.is_empty()
            && !target.contains("node_modules/")
            && a[target].is_object()
            && a[target]["link"] != true;
        if workspace {
            continue;
        }
        let label = path.rsplit("node_modules/").next().unwrap_or(path);
        let n = if text(&e["name"]).is_empty() {
            label
        } else {
            text(&e["name"])
        };
        let url = if path.split('/').any(|part| part == "node_modules") {
            // npm may leave out `resolved` on one copy of a package and write a private address on
            // another: a name with a private address anywhere in the file is private everywhere in it
            match private.get(n) {
                Some(addr) if text(&e["resolved"]).is_empty() => {
                    let mut row = e.clone();
                    row["resolved"] = json!(addr);
                    p.add("npm", n, text(&e["version"]), &row)?
                }
                _ => p.add("npm", n, text(&e["version"]), e)?,
            }
        } else {
            p.sourced("npm", n, text(&e["version"]), e, &format!("file:{path}"))?
        };
        if e["dev"] == true {
            p.pkgs.get_mut(&url).unwrap().dev = true
        }
        p.alias(label, &url)?;
        paths.insert(path.as_str(), url);
    }
    for (path, e) in map(a) {
        if e["link"] == true
            && !paths.contains_key(path.as_str())
            && let Some(url) = paths.get(text(&e["resolved"])).cloned()
        {
            p.charge(url.len())?;
            paths.insert(path, url);
        }
    }
    for (path, e) in map(a) {
        if e["link"] == true {
            continue;
        }
        let src = paths.get(path.as_str()).map_or("", String::as_str);
        for group in GROUPS {
            for (n, spec) in map(&e[group]) {
                validate(n)?;
                let mut parent = path.as_str();
                let mut key = format!("{n}@{}", text(spec));
                loop {
                    let k = if parent.is_empty() {
                        format!("node_modules/{n}")
                    } else {
                        format!("{parent}/node_modules/{n}")
                    };
                    if let Some(url) = paths.get(k.as_str()) {
                        p.alias(url, url)?;
                        key = url.clone();
                        break;
                    }
                    if parent.is_empty() {
                        break;
                    }
                    parent = parent
                        .rsplit_once("/node_modules/")
                        .map_or("", |(base, _)| base);
                }
                p.dep(src, n, &key, group == "devDependencies")?;
            }
        }
    }
    Ok(())
}
fn yaml_one(s: &str) -> Result<Value> {
    let mut docs = yaml::documents(s)?;
    if docs.len() != 1 {
        return Err("expected one YAML document".into());
    }
    Ok(docs.remove(0))
}
// pnpm/docs/lockfile.md: only a boot importer may precede the project.
fn boot_pair(boot: &Value, project: &Value) -> bool {
    let root = &boot["importers"]["."];
    let boot_keys = ["configDependencies", "packageManagerDependencies"];
    boot["lockfileVersion"] == "9.0"
        && project["lockfileVersion"] == boot["lockfileVersion"]
        && map(boot).all(|(k, _)| {
            matches!(
                k.as_str(),
                "lockfileVersion" | "importers" | "packages" | "snapshots"
            )
        })
        && map(&boot["importers"]).count() == 1
        && map(root).all(|(k, v)| boot_keys.contains(&k.as_str()) && v.is_object())
        && boot_keys.iter().any(|k| map(&root[*k]).next().is_some())
        && [boot, project]
            .iter()
            .all(|d| d["packages"].is_object() && d["snapshots"].is_object())
        && project["importers"]["."].is_object()
        && map(&project["importers"]).all(|(_, importer)| {
            importer.is_object() && boot_keys.iter().all(|k| importer.get(*k).is_none())
        })
}

pub(super) fn pnpm(p: &mut Project, s: &str) -> Result<()> {
    // Parse the entire stream once so both documents share the same node budget.
    let docs = yaml::documents(s)?;
    let d = match docs.as_slice() {
        [one] => one,
        [boot, project] if boot_pair(boot, project) => {
            p.boot = Some(map(&boot["packages"]).count());
            eprintln!(
                "Warning: skipped pnpm boot document ({} package entries for the package manager and config dependencies). Only project dependencies are included.",
                map(&boot["packages"]).count()
            );
            project
        }
        _ => {
            return Err(
                "expected one pnpm project document, optionally preceded by its boot document"
                    .into(),
            );
        }
    };
    if !text(&d["lockfileVersion"]).starts_with("9.") {
        return Err("expected pnpm lockfileVersion 9.0; run `pnpm install --lockfile-only` with pnpm 9 or later (pnpm 9 to 12 write 9.0) and use the new pnpm-lock.yaml".into());
    }
    if d.get("packages").is_some_and(|v| !v.is_object()) {
        return Err("invalid pnpm packages".into());
    }
    let hints = source::hints(d);
    for (k, e) in map(&d["packages"]) {
        let url = source::pnpm(p, k, e, &hints)?;
        p.alias(k, &url)?;
        groups(p, &url, e)?;
    }
    for (_, e) in map(&d["importers"]) {
        // YAML cut at a line break still parses and the projects come first: every registry version a
        // project points at must be listed, or the file is refused
        for group in GROUPS {
            for (n, item) in map(&e[group]) {
                let spec = text(&item["specifier"]);
                let v = choose(&[item, &item["version"]]);
                let v = v.split('(').next().unwrap_or("");
                let registry_spec = ![
                    "file:",
                    "link:",
                    "workspace:",
                    "portal:",
                    "git",
                    "github:",
                    "gitlab:",
                    "bitbucket:",
                    "http:",
                    "https:",
                ]
                .iter()
                .any(|x| spec.starts_with(x));
                if registry_spec
                    && v.as_bytes().first().is_some_and(u8::is_ascii_digit)
                    && !d["packages"][format!("{n}@{v}").as_str()].is_object()
                {
                    return Err(format!(
                        "the project depends on {n} {v}, but the pnpm lockfile does not list that package; the file may have been cut short"
                    ));
                }
            }
        }
        groups(p, "", e)?
    }
    // the dependencies of each package are in `snapshots`, after the packages: a project with packages
    // and no snapshots was cut, and every registry version a snapshot points at must be listed
    if d.get("importers").is_some()
        && map(&d["packages"]).next().is_some()
        && d.get("snapshots").is_none()
    {
        return Err("the pnpm lockfile's packages are not followed by their snapshots; the file may have been cut short".into());
    }
    for (k, e) in map(&d["snapshots"]) {
        for (n, r) in map(&e["dependencies"]) {
            let r = text(r);
            let target = if r.as_bytes().first().is_some_and(u8::is_ascii_digit) {
                Some((n.as_str(), r))
            } else {
                split(r)
                    .ok()
                    .filter(|(_, v)| v.as_bytes().first().is_some_and(u8::is_ascii_digit))
            };
            if let Some((name, v)) = target {
                let v = v.split('(').next().unwrap_or("");
                if !d["packages"][format!("{name}@{v}").as_str()].is_object() {
                    return Err(format!(
                        "{k} depends on {name} {v}, but the pnpm lockfile does not list that package; the file may have been cut short"
                    ));
                }
            }
        }
        let key = k.split('(').next().unwrap_or("");
        if let Some(Some(src)) = p.selectors.get(key).cloned() {
            groups(p, &src, e)?
        }
    }
    Ok(())
}
pub(super) fn yarn(p: &mut Project, s: &str) -> Result<()> {
    if s.lines().any(|l| l.starts_with("__metadata:")) {
        let d = yaml_one(s)?;
        // a cut file keeps the entries before the cut: every registry dependency must have an entry (by
        // name, since `resolutions` remap descriptors)
        let names: BTreeSet<&str> = map(&d)
            .flat_map(|(k, _)| k.split(", "))
            .map(|k| split(k).map_or(k, |(n, _)| n))
            .collect();
        // the project's own entry (`name@workspace:.`) sorts among the packages: a cut can lose it
        if map(&d).any(|(k, _)| k != "__metadata")
            && !map(&d).any(|(_, e)| text(&e["resolution"]).ends_with("@workspace:."))
        {
            return Err("the yarn.lock has no entry of the project itself (name@workspace:.); the file may have been cut short".into());
        }
        // any range (Yarn 2 and 3 write `^1.0.0`, Yarn 4 `npm:^1.0.0`); optional ones aside
        for (_, e) in map(&d) {
            for (dep, _) in map(&e["dependencies"]) {
                let optional = &e["dependenciesMeta"][dep.as_str()]["optional"];
                if *optional != true && *optional != "true" && !names.contains(dep.as_str()) {
                    return Err(format!(
                        "an entry depends on {dep}, but the yarn.lock does not list it; the file may have been cut short"
                    ));
                }
            }
        }
        for (k, e) in map(&d) {
            if k == "__metadata" {
                continue;
            }
            let resolution = text(&e["resolution"]);
            let (n, loc) = split(resolution)?;
            let (n, loc) = if source::ambiguous(resolution, loc) {
                ("", resolution)
            } else {
                (n, loc)
            };
            if loc == "workspace:." {
                p.root.name = n.into();
                groups(p, "", e)?;
                continue;
            }
            let ver = text(&e["version"]);
            let patched = source::patch(n, loc, ver);
            // `::__archiveUrl=<url>`: Yarn binds the tarball when it is off the default registry path.
            // A private registry must not become a public package URL.
            let archive = loc
                .split_once("::")
                .and_then(|(_, q)| q.split('&').find_map(|kv| kv.strip_prefix("__archiveUrl=")));
            let url = if let (Some(a), true, false) = (archive, loc.starts_with("npm:"), patched) {
                let mut row = e.clone();
                // an empty address is still one the file gives: not the public registry
                let url = crate::privacy::decode(a);
                row["resolved"] = json!(if url.is_empty() {
                    "(empty)"
                } else {
                    url.as_ref()
                });
                p.add("npm", n, ver, &row)?
            } else if loc.starts_with("npm:") || patched {
                p.add("npm", n, ver, e)?
            } else {
                source::add(p, n, loc, ver, true, e)?
            };
            for key in k.split(", ") {
                p.alias(key, &url)?
            }
            groups(p, &url, e)?;
            if !patched
                && let Some(c) = text(&e["checksum"])
                    .rsplit('/')
                    .next()
                    .filter(|h| h.len() == 128)
            {
                // Berry hashes its cached archive. Keep the distinction from a registry tarball.
                if let Some(h) = hash(&format!("sha512:{c}")) {
                    p.pkgs.get_mut(&url).unwrap().hashes.insert(h);
                }
            }
        }
        return Ok(());
    }
    let mut lines = s
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .peekable();
    let mut names = BTreeSet::new();
    let mut wanted = vec![];
    while let Some(header) = lines.next() {
        let keys = header.strip_suffix(':').ok_or("invalid yarn entry")?;
        let mut row = json!({});
        let mut deps = vec![];
        let mut in_deps = false;
        while let Some(line) = lines.next_if(|l| l.starts_with(' ')) {
            if line.starts_with("    ") && in_deps {
                let (n, v) = line
                    .trim()
                    .split_once(' ')
                    .ok_or("invalid yarn dependency")?;
                deps.push((n.trim_matches('"'), v.trim_matches('"')));
                continue;
            }
            in_deps = matches!(line.trim(), "dependencies:" | "optionalDependencies:");
            if let Some((field, val)) = line.trim().split_once(' ') {
                row[field] = json!(val.trim_matches('"'))
            }
        }
        let ver = text(&row["version"]);
        if ver.is_empty() {
            return Err("missing Yarn version".into());
        }
        let mut url = String::new();
        for key in keys.split(", ") {
            let key = key.trim_matches('"');
            let (n, range) = split(key)?;
            if url.is_empty() {
                let real = range
                    .strip_prefix("npm:")
                    .and_then(|r| r.rsplit_once('@'))
                    .map_or(n, |(r, _)| r);
                let real = if source::ambiguous(key, range) {
                    ""
                } else {
                    real
                };
                url = p.add("npm", real, ver, &row)?
            }
            p.alias(key, &url)?;
        }
        for key in keys.split(", ") {
            let key = key.trim_matches('"');
            names.insert(split(key).map_or(key, |(n, _)| n));
        }
        for (n, v) in deps {
            wanted.push(n);
            p.dep(&url, n, &format!("{n}@{v}"), false)?
        }
    }
    // a cut file keeps the entries before the cut: every dependency of an entry must have one
    if let Some(dep) = wanted.iter().find(|d| !names.contains(*d)) {
        return Err(format!(
            "a package depends on {dep}, but the yarn.lock does not list it; the file may have been cut short"
        ));
    }
    Ok(())
}
pub(super) fn manifest_only(p: &mut Project, manifest: &Value) -> Result<()> {
    for group in GROUPS {
        for (n, spec) in map(&manifest[group]) {
            let version = text(spec).trim_start_matches('=');
            let numeric = version.split(['-', '+']).next().unwrap_or("");
            if numeric.split('.').count() != 3
                || !numeric.split('.').all(|piece| piece.parse::<u64>().is_ok())
                || !version
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
            {
                return Err("unresolved manifest range. Supply a lockfile".into());
            }
            p.add("npm", n, version, &Value::Null)?;
        }
    }
    Ok(())
}
