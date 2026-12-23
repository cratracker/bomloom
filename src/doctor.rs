use super::*;
use check::{present, url};
use render::{external, license, namespace, purl, spdx_package, tool};
pub fn history(v: &Value, sp: bool) -> Vec<String> {
    if sp {
        text(&v["comment"])
            .lines()
            .filter_map(|s| s.strip_prefix("bomloom: ").map(str::to_owned))
            .collect()
    } else {
        list(&v["metadata"]["properties"])
            .iter()
            .filter(|x| x["name"] == "bomloom:change")
            .map(|x| text(&x["value"]).into())
            .collect()
    }
}
pub fn array<'a>(v: &'a mut Value, key: &str) -> Result<&'a mut Vec<Value>> {
    if !v.is_object() {
        return Err(format!("invalid parent for {key}"));
    }
    if v[key].is_null() {
        v[key] = json!([])
    }
    v[key]
        .as_array_mut()
        .ok_or_else(|| format!("expected array for {key}"))
}
fn fill(v: &mut Value, key: &str, value: Value, where_: &str, log: &mut Vec<String>) {
    if v.get(key)
        .is_none_or(|x| x.is_null() || x.as_str().is_some_and(|s| s.trim().is_empty()))
    {
        v[key] = value;
        log.push(format!("{where_}.{key} added"))
    }
}
fn object(v: &Value) -> Result<()> {
    if v.is_object() {
        Ok(())
    } else {
        Err("expected object in SBOM".into())
    }
}
fn naming(
    c: &mut Value,
    sp: bool,
    root: bool,
    a: &Args,
    at: &str,
    log: &mut Vec<String>,
) -> Result<()> {
    let old = url(c, sp);
    let name = text(&c["name"]);
    let version = text(&c[if sp { "versionInfo" } else { "version" }]);
    if name.len() + version.len() + old.len() > 4096 {
        return Err("oversized identity".into());
    }
    let hinted = if root || render::non_registry(c, sp) {
        ""
    } else if !a.eco.is_empty() {
        a.eco.as_str()
    } else {
        list(&c["properties"])
            .iter()
            .find(|x| {
                matches!(
                    text(&x["name"]),
                    "ecosystem" | "package-manager" | "bomloom:ecosystem"
                )
            })
            .map_or("", |x| text(&x["value"]))
    };
    let eco = match hinted {
        "npm" | "yarn" | "pnpm" => "npm",
        "cargo" | "crates.io" => "cargo",
        "pip" | "python" | "pypi" => "pypi",
        "golang" | "go" => "golang",
        _ => "",
    };
    let normalized = if old.is_empty() && !eco.is_empty() && !name.is_empty() && !version.is_empty()
    {
        Some(purl(eco, name, version))
    } else if let Some((kind, rest)) = old.split_once('/')
        && kind.to_ascii_lowercase().starts_with("pkg:")
    {
        let mut u = format!("{}/{}", kind.to_ascii_lowercase(), rest);
        if u.starts_with("pkg:npm/@") {
            u = u.replacen("/@", "/%40", 1)
        }
        if !version.is_empty() && !rest.trim_start_matches('@').contains(['@', '?', '#']) {
            u.push('@');
            u.push_str(&render::encode(version))
        }
        (u != old).then_some(u)
    } else {
        None
    };
    if let Some(u) = normalized {
        if sp {
            let refs = array(c, "externalRefs")?;
            if let Some(r) = refs.iter_mut().find(|r| r["referenceType"] == "purl") {
                r["referenceLocator"] = json!(u)
            } else {
                refs.push(external(&u))
            }
        } else {
            c["purl"] = json!(u)
        }
        log.push(format!("{at}.purl normalized or inferred"));
    }
    if sp {
        let l = c["licenseDeclared"].as_str().unwrap_or("").to_owned();
        if !matches!(l.as_str(), "" | "NOASSERTION" | "NONE") && l.len() <= 512 {
            let declared = license(&l).unwrap_or_else(|| "NOASSERTION".into());
            if declared != l {
                render::original_license(c, true, &l)?;
                c["licenseDeclared"] = json!(declared);
                log.push(format!(
                    "{at}.licenseDeclared normalized, original in licenseComments"
                ))
            }
        }
    } else if let Some(items) = c.get_mut("licenses").and_then(Value::as_array_mut) {
        let mut originals = Vec::new();
        for item in items {
            let declared = item["expression"].as_str().unwrap_or("");
            if !declared.is_empty() && declared.len() <= 512 {
                match license(declared) {
                    Some(expr) if expr != declared => {
                        originals.push(declared.to_owned());
                        item["expression"] = json!(expr);
                        log.push(format!("{at}.expression normalized"));
                    }
                    None if map(item).count() == 1 => {
                        *item = json!({"license":{"name":declared}});
                        log.push(format!("{at}.expression retained as licence name"));
                        continue;
                    }
                    _ => {}
                }
            }
            let Some(l) = item.get_mut("license") else {
                continue;
            };
            if !l.is_object() {
                continue;
            }
            let key = if present(&l["id"]) { "id" } else { "name" };
            let raw = l[key].as_str().unwrap_or("");
            if let Some(x) = license(raw).filter(|x| spdx::license_id(x).is_some()) {
                if key == "id" && raw == x {
                    continue;
                }
                if l[key] != x {
                    originals.push(l[key].as_str().unwrap_or("").to_owned());
                }
                if key == "name" {
                    l.as_object_mut().unwrap().remove("name");
                }
                l["id"] = json!(x);
                log.push(format!("{at}.license normalized"));
            } else if key == "id" && !raw.is_empty() && l.get("name").is_none() {
                l["name"] = json!(raw);
                l.as_object_mut().unwrap().remove("id");
                log.push(format!("{at}.license.id retained as licence name"));
            }
        }
        for raw in originals {
            render::original_license(c, false, &raw)?;
        }
    }
    Ok(())
}
fn metadata(d: &mut Value, sp: bool, a: &Args, log: &mut Vec<String>) -> Result<()> {
    let (fmt, expected) = if sp {
        ("spdxVersion", "SPDX-2.3")
    } else {
        ("specVersion", "1.6")
    };
    if present(&d[fmt]) && d[fmt] != expected && !a.overwrite {
        return Err(
            "different declared spec version. Review compatibility before --overwrite".into(),
        );
    }
    if d[fmt] != expected {
        d[fmt] = json!(expected);
        log.push(format!("{fmt} set to {expected}"))
    }
    let name = if a.name.is_empty() {
        "project"
    } else {
        &a.name
    };
    if sp {
        for (k, x) in [
            ("SPDXID", "SPDXRef-DOCUMENT"),
            ("dataLicense", "CC0-1.0"),
            ("name", name),
        ] {
            fill(d, k, json!(x), "document", log)
        }
        fill(d, "creationInfo", json!({}), "document", log);
        let info = &mut d["creationInfo"];
        object(info)?;
        fill(info, "created", json!(a.date), "creationInfo", log);
        let creators = array(info, "creators")?;
        let tool = json!(format!("Tool: bomloom-{VERSION}"));
        if !creators.contains(&tool) {
            creators.push(tool);
            log.push("creationInfo.creators added tool".into())
        }
        if !present(&d["documentNamespace"]) {
            d["documentNamespace"] = json!(namespace(d));
            log.push("documentNamespace added".into())
        }
        let known: BTreeSet<_> = list(&d["packages"])
            .iter()
            .chain(list(&d["files"]))
            .filter(|x| present(&x["SPDXID"]))
            .map(|x| text(&x["SPDXID"]).to_owned())
            .collect();
        if let Some(ids) = d.get_mut("documentDescribes").and_then(Value::as_array_mut) {
            let count = ids.len();
            ids.retain(|id| known.contains(text(id)));
            if count != ids.len() {
                log.push("documentDescribes removed broken references".into())
            }
        }
        if list(&d["documentDescribes"]).is_empty() {
            let described = list(&d["relationships"])
                .iter()
                .find(|r| {
                    r["relationshipType"] == "DESCRIBES"
                        && known.contains(text(&r["relatedSpdxElement"]))
                })
                .map(|r| r["relatedSpdxElement"].clone());
            let root = if let Some(id) = described {
                id
            } else if let Some(c) = list(&d["packages"])
                .iter()
                .find(|c| c["name"] == d["name"] && present(&c["SPDXID"]))
            {
                c["SPDXID"].clone()
            } else {
                let mut id = "SPDXRef-Root".to_owned();
                let used: BTreeSet<_> = list(&d["packages"])
                    .iter()
                    .map(|x| text(&x["SPDXID"]))
                    .collect();
                for i in 0..=used.len() {
                    if !used.contains(id.as_str()) {
                        break;
                    }
                    id = format!("SPDXRef-Root-{i}")
                }
                let pkg = spdx_package(&id, text(&d["name"]), &a.version);
                array(d, "packages")?.push(pkg);
                log.push(
                    "packages added document root with unknown fields marked NOASSERTION".into(),
                );
                json!(id)
            };
            d["documentDescribes"] = json!([root]);
            log.push("documentDescribes linked root".into())
        }
    } else {
        fill(d, "bomFormat", json!("CycloneDX"), "document", log);
        fill(d, "version", json!(1), "document", log);
        fill(d, "metadata", json!({}), "document", log);
        let m = &mut d["metadata"];
        object(m)?;
        fill(m, "timestamp", json!(a.date), "metadata", log);
        fill(m, "component", json!({}), "metadata", log);
        let root = &mut m["component"];
        object(root)?;
        for (k, x) in [
            ("name", name),
            ("type", "application"),
            ("bom-ref", "bomloom-root"),
        ] {
            fill(root, k, json!(x), "root", log)
        }
        if !a.version.is_empty() {
            fill(root, "version", json!(a.version), "root", log)
        }
        if m["tools"].is_null() {
            m["tools"] = json!({})
        }
        let legacy = m["tools"].is_array();
        let tools = if legacy {
            array(m, "tools")?
        } else {
            array(&mut m["tools"], "components")?
        };
        if !tools.iter().any(|t| t["name"] == "bomloom") {
            tools.push(if legacy {
                json!({"name":"bomloom","version":VERSION})
            } else {
                tool()
            });
            log.push("metadata.tools added tool".into())
        }
    }
    Ok(())
}
fn fix_edges(
    d: &mut Value,
    sp: bool,
    ids: &BTreeSet<String>,
    aliases: &BTreeMap<String, String>,
    log: &mut Vec<String>,
) -> Result<()> {
    let mut count = 0;
    let mut budget = MAX;
    let mut resolve = |field: &mut Value| -> bool {
        let key = text(field);
        if let Some(next) = aliases.get(key) {
            budget = budget.saturating_sub(next.len());
            if budget == 0 {
                return false;
            }
            *field = json!(next);
            count += 1;
            true
        } else {
            ids.contains(key)
                || sp && (key.starts_with("DocumentRef-") || matches!(key, "NONE" | "NOASSERTION"))
        }
    };
    let field = if sp { "relationships" } else { "dependencies" };
    if d.get(field).is_none() {
        return Ok(());
    }
    let rows = array(d, field)?;
    let mut dropped = 0;
    rows.retain_mut(|r| {
        let keep = if !r.is_object() {
            false
        } else if sp {
            resolve(&mut r["spdxElementId"]) && resolve(&mut r["relatedSpdxElement"])
        } else if resolve(&mut r["ref"]) {
            let parent = text(&r["ref"]).to_string();
            for key in ["dependsOn", "provides"] {
                if let Some(children) = r.get_mut(key).and_then(Value::as_array_mut) {
                    let before = children.len();
                    let mut targets = BTreeSet::new();
                    children.retain_mut(|child| {
                        resolve(child)
                            && text(child) != parent
                            && targets.insert(text(child).to_string())
                    });
                    dropped += before - children.len()
                }
            }
            true
        } else {
            false
        };
        if !keep {
            dropped += 1
        }
        keep
    });
    if budget == 0 {
        return Err("reference expansion limit exceeded".into());
    }
    if count + dropped > 0 {
        log.push(format!(
            "{field} redirected {count}, removed {dropped} unresolved or repeated references"
        ))
    }
    Ok(())
}
pub fn repair(d: Value, a: &Args) -> Result<Value> {
    if a.online {
        repair_with(d, a, &mut online::client())
    } else {
        repair_with(d, a, &mut |_, _| Err::<Value, _>("network disabled".into()))
    }
}
pub fn repair_with<T: Into<online::Answer>>(
    mut d: Value,
    a: &Args,
    fetch: &mut online::Fetch<'_, T>,
) -> Result<Value> {
    let sp = check::is_spdx(&d)?;
    for warning in privacy::warnings(&d) {
        eprintln!("{warning}");
    }
    if d.get("signature").is_some() {
        return Err("cannot modify signed document".into());
    }
    let before = check::report(&d)?.score;
    let mut log = privacy::scrub(&mut d, false);
    if a.name.len() > 512 || a.version.len() > 512 {
        return Err("oversized root".into());
    }
    metadata(&mut d, sp, a, &mut log)?;
    let (field, id) = if sp {
        ("packages", "SPDXID")
    } else {
        ("components", "bom-ref")
    };
    let mut used = BTreeSet::new();
    if sp {
        used.insert(text(&d["SPDXID"]).into());
        for k in ["files", "snippets"] {
            for r in list(&d[k]) {
                used.insert(text(&r[id]).to_owned());
            }
        }
    } else {
        used.insert(text(&d["metadata"]["component"][id]).into());
    }
    let mut aliases = BTreeMap::new();
    let mut seen = BTreeMap::new();
    let mut next = 0;
    // SPDX represents the project itself as a package. A dependency
    // ecosystem hint is not evidence that the project is published.
    let roots: BTreeSet<_> = list(&d["documentDescribes"])
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let rows = array(&mut d, field)?;
    let mut kept = Vec::new();
    let reserved: BTreeSet<_> = rows.iter().map(|r| text(&r[id]).to_string()).collect();
    for (i, mut row) in rows.drain(..).enumerate() {
        object(&row)?;
        if row.get("signature").is_some() || !list(&row["components"]).is_empty() {
            return Err("doctor requires flat unsigned components".into());
        }
        let at = format!("{field}[{i}]");
        if !present(&row["name"]) {
            return Err("component name required for repair".into());
        }
        if sp {
            fill(
                &mut row,
                "downloadLocation",
                json!("NOASSERTION"),
                &at,
                &mut log,
            )
        } else {
            fill(&mut row, "type", json!("library"), &at, &mut log)
        }
        let root = sp && roots.contains(text(&row[id]));
        naming(&mut row, sp, root, a, &at, &mut log)?;
        let mut key = text(&row[id]).to_string();
        if key.len() > 512 {
            return Err("oversized reference".into());
        }
        if key.is_empty() || used.contains(&key) {
            loop {
                key = format!("SPDXRef-bomloom-{next}");
                next += 1;
                if !reserved.contains(&key) && !used.contains(&key) {
                    break;
                }
            }
            row[id] = json!(key);
            log.push(format!("{at}.{id} assigned {key}"))
        }
        let u = url(&row, sp);
        if !u.is_empty() || present(&row[if sp { "versionInfo" } else { "version" }]) {
            let pair = (
                u.to_string(),
                text(&row["name"]).to_string(),
                text(&row[if sp { "versionInfo" } else { "version" }]).to_string(),
            );
            if let Some(&j) = seen.get(&pair) {
                let prior: &mut Value = &mut kept[j];
                if map(&row).all(|(k, v)| k == id || prior.get(k).is_none_or(|x| x == v)) {
                    for (k, v) in map(&row) {
                        if k != id && prior.get(k).is_none() {
                            prior[k] = v.clone()
                        }
                    }
                    aliases.insert(key, text(&prior[id]).into());
                    log.push(format!("{at} merged into {field}[{j}]"));
                    continue;
                }
            } else {
                seen.insert(pair, kept.len());
            }
        }
        used.insert(key);
        kept.push(row)
    }
    *rows = kept;
    fix_edges(&mut d, sp, &used, &aliases, &mut log)?;
    let local = log.len();
    if a.online {
        online::enrich(&mut d, sp, a, &mut log, fetch)?
    }
    for (i, s) in log.iter_mut().enumerate() {
        if i < local {
            s.push_str(" source=offline")
        }
        s.push_str(&format!(" date={}", a.date))
    }
    if log.iter().map(String::len).sum::<usize>() > MAX / 2 {
        return Err("change history too large, split this inventory".into());
    }
    if !log.is_empty() {
        log.insert(0, format!("before={before} source=offline date={}", a.date));
        if sp {
            let mut s = text(&d["comment"]).to_string();
            for change in &log {
                if !s.is_empty() {
                    s.push('\n')
                }
                s.push_str("bomloom: ");
                s.push_str(change)
            }
            d["comment"] = json!(s);
        } else {
            let props = array(&mut d["metadata"], "properties")?;
            for l in &log {
                props.push(json!({"name":"bomloom:change","value":l}))
            }
        }
    }
    let after = check::report(&d)?;
    if !a.dry {
        let mut stdout = std::io::stdout().lock();
        for l in &log {
            writeln!(stdout, "{l}").map_err(err)?;
        }
        writeln!(
            stdout,
            "Score {before} -> {} ({:+})",
            after.score,
            after.score as i64 - before as i64
        )
        .map_err(err)?;
    }
    if !after.schema_valid {
        return Err(format!("schema errors remain at {:?}", after.schema_error));
    }
    Ok(d)
}
