use super::*;
pub(super) fn cargo(p: &mut Project, d: &Value, m: &Value) -> Result<()> {
    let root = text(&m["package"]["name"]);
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
            let url = p.add("cargo", n, v, row)?;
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
                let key = p.add("golang", n, v, &Value::Null)?;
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
        p.add("golang", n, v, &Value::Null)?;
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
            let key = p.add("pypi", n, v, row)?;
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
        if v.is_empty()
            || v.contains(['*', '=', ',', ' ', '/', '@'])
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
                let url = p.add("cargo", real, v, &Value::Null)?;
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
