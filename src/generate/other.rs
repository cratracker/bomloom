use super::*;
pub(super) fn cargo(p: &mut Project, d: &Value, m: &Value) -> Result<()> {
    let root = text(&m["package"]["name"]);
    // A complete Cargo.lock lists the project's own crates (no source) and every package a package
    // depends on. Packages sort by name, so a cut loses some; an SBOM claims to be complete, so a cut
    // file is refused and the first missing package named
    let rows = list(&d["package"]);
    if !rows.is_empty() && rows.iter().all(|r| r.get("source").is_some()) {
        return Err("the Cargo.lock lists none of the project's own crates; the file may have been cut short".into());
    }
    let pairs: std::collections::BTreeSet<(&str, &str)> = rows
        .iter()
        .map(|r| (text(&r["name"]), text(&r["version"])))
        .collect();
    let names: std::collections::BTreeSet<&str> = pairs.iter().map(|(n, _)| *n).collect();
    for row in rows {
        for item in list(&row["dependencies"]) {
            let mut pieces = text(item).split_whitespace();
            let dep = pieces.next().unwrap_or("");
            let found = match pieces.next() {
                Some(v) => pairs.contains(&(dep, v)),
                None => names.contains(dep),
            };
            if !found {
                return Err(format!(
                    "{} depends on {dep}, but the Cargo.lock does not list it; the file may have been cut short",
                    text(&row["name"])
                ));
            }
        }
    }
    for row in list(&d["package"]) {
        let n = text(&row["name"]);
        let v = text(&row["version"]);
        if v.is_empty() {
            return Err("missing Cargo version".into());
        }
        let local = row.get("source").is_none();
        let src = if local && n == root {
            p.root.version = v.into();
            String::new()
        } else {
            let url = match text(&row["source"]) {
                "registry+https://github.com/rust-lang/crates.io-index"
                | "sparse+https://index.crates.io/" => p.add("cargo", n, v, row)?,
                "" => p.sourced("cargo", n, v, row, "file:")?,
                raw => p.sourced(
                    "cargo",
                    n,
                    v,
                    row,
                    raw.strip_prefix("registry+")
                        .or_else(|| raw.strip_prefix("sparse+"))
                        .unwrap_or(raw),
                )?,
            };
            if local && root.is_empty() {
                p.dep("", n, &format!("{n}@{v}"), false)?
            }
            if let Some(h) = hash(&format!("sha256:{}", text(&row["checksum"]))) {
                p.pkgs.get_mut(&url).unwrap().hashes.insert(h);
            }
            url
        };
        for item in list(&row["dependencies"]) {
            let mut pieces = text(item).split_whitespace();
            let dep = pieces.next().ok_or("invalid cargo dependency")?;
            let key = format!("{dep}@{}", pieces.next().unwrap_or(""));
            let dev = src.is_empty()
                && m["dev-dependencies"].get(dep).is_some()
                && m["dependencies"].get(dep).is_none();
            p.dep(&src, dep, &key, dev)?;
        }
    }
    Ok(())
}
pub(super) fn go(p: &mut Project, sum: &str, m: &str) -> Result<()> {
    // replace may follow require, and either directive may use a block.
    // Never use the original module's public identity or go.sum for a fork.
    let mut replacements = BTreeMap::new();
    let mut replacing = false;
    for line in m.lines() {
        let line = line.split("//").next().unwrap_or("").trim();
        if line == ")" {
            replacing = false;
            continue;
        }
        let spec = if replacing {
            line
        } else if let Some(rest) = line
            .strip_prefix("replace")
            .filter(|s| s.starts_with(char::is_whitespace))
        {
            rest.trim()
        } else {
            continue;
        };
        if spec == "(" {
            replacing = true;
            continue;
        }
        if spec.is_empty() {
            continue;
        }
        let (from, to) = spec.split_once("=>").ok_or("invalid Go replacement")?;
        let mut fields = from.split_whitespace();
        let name = fields
            .next()
            .ok_or("missing Go replacement module")?
            .trim_matches(['"', '`']);
        let ver = fields.next().unwrap_or("").trim_matches(['"', '`']);
        let target = to.trim().trim_matches(['"', '`']);
        replacements.insert((name, ver), target);
    }
    let mut block = false;
    for line in m.lines() {
        let parts: Vec<_> = line
            .split("//")
            .next()
            .unwrap_or("")
            .split_whitespace()
            .collect();
        match parts.as_slice() {
            ["module", n] => p.root.name = n.to_string(),
            ["require", "("] => block = true,
            [")"] => block = false,
            ["require", n, v] | [n, v] if block || parts[0] == "require" => {
                let n = n.trim_matches(['"', '`']);
                let v = v.trim_matches(['"', '`']);
                let key = if let Some(target) = replacements
                    .get(&(n, v))
                    .or_else(|| replacements.get(&(n, "")))
                {
                    let local = target.starts_with(['.', '/', '\\'])
                        || target.as_bytes().get(1) == Some(&b':');
                    let loc = if local {
                        format!("file:{target}")
                    } else {
                        "replace:".into()
                    };
                    p.sourced("golang", n, v, &Value::Null, &loc)?
                } else {
                    p.add("golang", n, v, &Value::Null)?
                };
                if !line.contains("// indirect") {
                    p.alias(&key, &key)?;
                    p.dep("", n, &key, false)?
                }
            }
            _ => {}
        }
    }
    for line in sum.lines().filter(|x| !x.trim().is_empty()) {
        let parts: Vec<_> = line.split_whitespace().collect();
        let [n, v, h] = parts.as_slice() else {
            return Err("invalid go.sum".into());
        };
        if v.ends_with("/go.mod") {
            continue;
        }
        let key = purl("golang", n, v);
        if !m.is_empty() && !p.pkgs.contains_key(&key) {
            continue;
        }
        let key = p.add("golang", n, v, &Value::Null)?;
        p.pkgs
            .get_mut(&key)
            .unwrap()
            .hashes
            .insert(hash(h).ok_or("invalid Go digest")?);
    }
    Ok(())
}
fn pydeps(p: &mut Project, from: &str, deps: &Value, dev: bool) -> Result<()> {
    for (n, item) in map(deps) {
        if n != "python" {
            let n = normalize("pypi", n);
            p.dep(from, &n, &format!("{n}@{}", text(item)), dev)?
        }
    }
    for item in list(deps) {
        let n = choose(&[&item["name"], item])
            .split(['[', '<', '>', '=', '!', '~', ' ', ';', '@'])
            .next()
            .unwrap_or("");
        let n = normalize("pypi", n);
        p.dep(from, &n, &format!("{n}@{}", text(&item["version"])), dev)?;
    }
    Ok(())
}
pub(super) fn python(p: &mut Project, d: &Value, m: &Value) -> Result<()> {
    let poetry = &m["tool"]["poetry"];
    for deps in [&poetry["dependencies"], &m["project"]["dependencies"]] {
        pydeps(p, "", deps, false)?
    }
    pydeps(p, "", &poetry["dev-dependencies"], true)?;
    for (key, group) in map(&poetry["group"]) {
        pydeps(p, "", &group["dependencies"], key == "dev")?
    }
    for (key, group) in map(&m["dependency-groups"]) {
        pydeps(p, "", group, key == "dev")?
    }
    for row in list(&d["package"]) {
        let n = text(&row["name"]);
        let v = text(&row["version"]);
        let src = if row["source"]["editable"] == "." || row["source"]["virtual"] == "." {
            p.root.name = n.into();
            p.root.version = v.into();
            String::new()
        } else {
            let source = &row["source"];
            let registry = choose(&[&source["registry"], &source["url"]]);
            let canonical = registry.trim_end_matches('/') == "https://pypi.org/simple"
                && (source.get("registry").is_some() || source["type"] == "legacy")
                && source.get("git").is_none();
            let key = if source.is_null() || canonical {
                p.add("pypi", n, v, row)?
            } else {
                let path = choose(&[
                    &source["directory"],
                    &source["editable"],
                    &source["virtual"],
                    &source["path"],
                ]);
                let loc = if !path.is_empty() {
                    format!("file:{path}")
                } else if source["type"] == "git" || source.get("git").is_some() {
                    let git = choose(&[&source["git"], &source["url"]]);
                    format!("git+{}", git.trim_start_matches("git+"))
                } else {
                    registry.into()
                };
                p.sourced("pypi", n, v, row, &loc)?
            };
            let pkg = p.pkgs.get_mut(&key).unwrap();
            pkg.dev = row["category"] == "dev" || row["groups"] == json!(["dev"]);
            for file in list(&row["files"])
                .iter()
                .chain(list(&row["wheels"]))
                .chain([&row["sdist"]])
            {
                if let Some(h) = hash(text(&file["hash"])) {
                    pkg.hashes.insert(h);
                }
            }
            key
        };
        pydeps(p, &src, &row["dependencies"], false)?;
        for (_, deps) in map(&row["dev-dependencies"]) {
            pydeps(p, &src, deps, true)?
        }
    }
    Ok(())
}
pub(super) fn requirements(p: &mut Project, s: &str) -> Result<()> {
    let joined = s.replace("\\\r\n", " ").replace("\\\n", " ");
    for line in joined.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut terms = line.split(';').next().unwrap_or("").split("--hash=");
        let (n, v) = terms
            .next()
            .unwrap_or("")
            .split_once("==")
            .ok_or("expected pinned name==version")?;
        let n = n.split('[').next().unwrap_or("").trim();
        let v = v.trim();
        let pin = v.split('?').next().unwrap_or("");
        if pin.is_empty()
            || pin.contains(['*', '=', ',', ' ', '/', '@'])
            || !n
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        {
            return Err("invalid requirement pin".into());
        }
        let key = p.add("pypi", n, v, &Value::Null)?;
        p.dep(
            "",
            &normalize("pypi", n),
            &format!("{}@{v}", normalize("pypi", n)),
            false,
        )?;
        for item in terms {
            p.pkgs
                .get_mut(&key)
                .unwrap()
                .hashes
                .insert(hash(item.trim()).ok_or("invalid requirement hash")?);
        }
    }
    Ok(())
}
pub(super) fn manifest_only(p: &mut Project, m: &Value, lock: &str) -> Result<()> {
    if lock == "Cargo.toml" {
        for group in ["dependencies", "dev-dependencies", "build-dependencies"] {
            for (n, spec) in map(&m[group]) {
                let v = choose(&[spec, &spec["version"]])
                    .strip_prefix('=')
                    .ok_or("supply Cargo.lock for ranges")?;
                if v.is_empty() || v.contains([',', '*', ' ', '<', '>']) {
                    return Err("invalid pin".into());
                }
                let real = if text(&spec["package"]).is_empty() {
                    n
                } else {
                    text(&spec["package"])
                };
                let url = if let Some(path) = spec.get("path").and_then(Value::as_str) {
                    p.sourced("cargo", real, v, spec, &format!("file:{path}"))?
                } else if spec.get("git").is_some()
                    || spec.get("registry").is_some()
                    || spec.get("registry-index").is_some()
                {
                    p.sourced("cargo", real, v, spec, text(&spec["git"]))?
                } else {
                    p.add("cargo", real, v, &Value::Null)?
                };
                p.alias(&url, &url)?;
                p.dep("", real, &url, group == "dev-dependencies")?;
            }
        }
    } else {
        for dep in list(&m["project"]["dependencies"]) {
            requirements(p, text(dep))?
        }
        for (n, spec) in map(&m["tool"]["poetry"]["dependencies"]) {
            if n != "python" {
                let v = text(spec);
                if !v.starts_with(|c: char| c.is_ascii_digit())
                    || v.contains(['^', '>', '<', '*', ',', '~'])
                {
                    return Err("supply poetry.lock for ranges".into());
                }
                requirements(p, &format!("{n}=={v}"))?;
            }
        }
    }
    Ok(())
}
