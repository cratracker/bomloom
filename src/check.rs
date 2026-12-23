use super::*;
use serde::Serialize;
pub fn is_spdx(v: &Value) -> Result<bool> {
    match (
        v.get("bomFormat").is_some() || v.get("components").is_some(),
        v.get("spdxVersion").is_some() || v.get("packages").is_some(),
    ) {
        (true, false) => Ok(false),
        (false, true) => Ok(true),
        _ => Err("expected one CycloneDX or SPDX document".into()),
    }
}
fn schema_error(v: &Value, spdx: bool) -> Result<Option<String>> {
    let schema: Value = serde_json::from_str(if spdx {
        include_str!("../schemas/spdx-2.3.json")
    } else {
        include_str!("../schemas/bom-1.6.schema.json")
    })
    .map_err(err)?;
    let mut registry = jsonschema::Registry::new();
    if !spdx {
        for s in [
            include_str!("../schemas/spdx.schema.json"),
            include_str!("../schemas/jsf-0.82.schema.json"),
        ] {
            let r: Value = serde_json::from_str(s).map_err(err)?;
            let id = text(&r["$id"]).to_string();
            registry = registry.add(id, r).map_err(err)?;
        }
    }
    let registry = registry.prepare().map_err(err)?;
    let validator = jsonschema::options()
        .with_registry(&registry)
        .should_validate_formats(true)
        .build(&schema)
        .map_err(err)?;
    if (spdx && v["spdxVersion"] != "SPDX-2.3") || (!spdx && v["specVersion"] != "1.6") {
        return Ok(Some("unsupported or missing spec version".into()));
    }
    Ok(validator
        .validate(v)
        .err()
        .map(|e| format!("{} ({})", e.instance_path(), e.schema_path())))
}
pub fn present(v: &Value) -> bool {
    !matches!(text(v), "" | "NONE" | "NOASSERTION" | "unknown" | "UNKNOWN")
}
pub fn url(c: &Value, spdx: bool) -> &str {
    if spdx {
        list(&c["externalRefs"])
            .iter()
            .find(|r| r["referenceType"] == "purl")
            .map_or("", |r| text(&r["referenceLocator"]))
    } else {
        text(&c["purl"])
    }
}
pub fn contact(s: &str) -> bool {
    s.contains('@') || s.contains("https://") || s.contains("http://")
}
fn creator(c: &Value) -> bool {
    contact(text(&c["originator"]))
        || contact(text(&c["author"]))
        || list(&c["authors"])
            .iter()
            .any(|a| contact(text(&a["email"])))
        || list(&c["manufacturer"]["url"])
            .iter()
            .any(|a| contact(text(a)))
        || list(&c["manufacturer"]["contact"])
            .iter()
            .any(|a| contact(text(&a["email"])))
}
pub fn prop(c: &Value, k: &str) -> bool {
    list(&c["properties"])
        .iter()
        .any(|p| p["name"] == k && present(&p["value"]))
}
pub fn has_license(c: &Value, sp: bool) -> bool {
    if sp {
        present(&c["licenseDeclared"]) || present(&c["licenseConcluded"])
    } else {
        list(&c["licenses"]).iter().any(|l| {
            present(&l["expression"])
                || present(&l["license"]["id"])
                || present(&l["license"]["name"])
        })
    }
}
#[derive(Serialize)]
pub struct Report {
    pub score: usize,
    pub gain: Option<i64>,
    pub schema_valid: bool,
    pub schema_error: Option<String>,
    components: usize,
    coverage: BTreeMap<&'static str, usize>,
    graph: bool,
    unique_ids: bool,
    timestamp: bool,
    author: bool,
    top_level: bool,
    provenance: Vec<String>,
    hints: Vec<Hint>,
}
#[derive(Serialize)]
struct Hint {
    profile: &'static str,
    fix: String,
    link: String,
}
impl Report {
    fn hint(&mut self, profile: &'static str, fix: impl Into<String>, page: &str) {
        self.hints.push(Hint {
            profile,
            fix: fix.into(),
            link: format!("https://cratracker.com/cra/{page}?ref=bomloom"),
        })
    }
    pub fn render(&self, format: &str) -> Result<String> {
        if format == "json" {
            return serde_json::to_string_pretty(self).map_err(err);
        }
        let md = match format {
            "" | "terminal" => false,
            "markdown" => true,
            _ => return Err("expected terminal, markdown or json".into()),
        };
        let mut s = format!(
            "{}SBOM quality {}/100{} ({} components)\n\nSchema valid {} | Graph {} | Top-level dependencies {} | Unique IDs {} | Timestamp {} | Author {}\n\n",
            if md { "## " } else { "" },
            self.score,
            self.gain
                .map_or(String::new(), |x| format!(" ({x:+} since doctor input)")),
            self.components,
            self.schema_valid,
            self.graph,
            self.top_level,
            self.unique_ids,
            self.timestamp,
            self.author
        );
        for (k, v) in &self.coverage {
            s.push_str(&format!("- {k} {v}%\n"))
        }
        s.push_str("\nNTIA 2021 / BSI TR-03183-2 v2.1.0 / CRA field checks\n");
        for h in &self.hints {
            s.push_str(&format!("- {}: {} <{}>\n", h.profile, h.fix, h.link))
        }
        if !self.provenance.is_empty() {
            s.push_str(&format!("\nRecorded changes: {}\n", self.provenance.len()))
        }
        Ok(s)
    }
}
pub fn report(v: &Value) -> Result<Report> {
    let sp = is_spdx(v)?;
    let id = if sp { "SPDXID" } else { "bom-ref" };
    let mut rows: Vec<_> = list(&v[if sp { "packages" } else { "components" }])
        .iter()
        .collect();
    let mut i = 0;
    while i < rows.len() {
        if rows.len() > LIMIT + 1 {
            return Err("component limit exceeded".into());
        }
        if !sp {
            rows.extend(list(&rows[i]["components"]))
        }
        i += 1;
    }
    let mut root = if sp {
        text(&v["documentDescribes"][0])
    } else {
        text(&v["metadata"]["component"][id])
    };
    let mut edges = vec![];
    if sp {
        for r in list(&v["relationships"]) {
            let a = text(&r["spdxElementId"]);
            let b = text(&r["relatedSpdxElement"]);
            match text(&r["relationshipType"]) {
                "DESCRIBES" if root.is_empty() => root = b,
                "DESCRIBED_BY" if root.is_empty() => root = a,
                "DEPENDS_ON" | "CONTAINS" => edges.push((a, b)),
                "CONTAINED_BY"
                | "DEPENDENCY_OF"
                | "DEV_DEPENDENCY_OF"
                | "BUILD_DEPENDENCY_OF"
                | "RUNTIME_DEPENDENCY_OF"
                | "OPTIONAL_DEPENDENCY_OF"
                | "TEST_DEPENDENCY_OF" => edges.push((b, a)),
                _ => {}
            }
        }
        if !root.is_empty()
            && let Some(i) = rows.iter().position(|c| c[id] == root)
        {
            rows.remove(i);
        } else {
            root = ""
        }
    } else {
        for d in list(&v["dependencies"]) {
            for to in list(&d["dependsOn"]) {
                edges.push((text(&d["ref"]), text(to)))
            }
        }
    }
    let n = rows.len();
    if n > LIMIT || edges.len() > 200_000 {
        return Err("inventory or graph limit exceeded".into());
    }
    let mut ids = BTreeSet::new();
    if !root.is_empty() {
        ids.insert(root);
    }
    let mut unique = true;
    // Coverage and scoring use exact counts. Percentages are rounded only for display.
    let mut hits = [0usize; 11];
    let mut extras = [0usize; 3];
    for c in &rows {
        let key = text(&c[id]);
        unique &= !key.is_empty() && ids.insert(key);
        let u = url(c, sp);
        let purl = u
            .strip_prefix("pkg:")
            .and_then(|x| x.split_once('/'))
            .is_some_and(|(t, k)| {
                !t.is_empty() && !k.is_empty() && !k.contains(char::is_whitespace)
            });
        let supplier = if sp {
            present(&c["supplier"])
        } else {
            present(&c["supplier"]["name"])
        };
        let mut hash = false;
        let mut sha = false;
        for h in list(&c[if sp { "checksums" } else { "hashes" }]) {
            let alg = text(&h[if sp { "algorithm" } else { "alg" }]).replace('-', "");
            let data = text(&h[if sp { "checksumValue" } else { "content" }]);
            let len = match alg.as_str() {
                "SHA1" => 40,
                "SHA256" => 64,
                "SHA384" => 96,
                "SHA512" => 128,
                "MD5" => 32,
                _ => 0,
            };
            if len != 0 && data.len() == len && data.bytes().all(|b| b.is_ascii_hexdigit()) {
                hash = true;
                sha |= len == 128
            }
        }
        for (i, b) in [
            purl,
            present(&c[if sp { "versionInfo" } else { "version" }]),
            supplier,
            has_license(c, sp),
            hash,
            present(&c["name"]),
            creator(c),
            sha,
            purl || present(&c["cpe"]),
            !key.is_empty(),
            !sp && prop(c, "bsi:component:filename"),
        ]
        .into_iter()
        .enumerate()
        {
            hits[i] += usize::from(b)
        }
        for (i, k) in [
            "bsi:component:executable",
            "bsi:component:archive",
            "bsi:component:structured",
        ]
        .iter()
        .enumerate()
        {
            extras[i] += usize::from(prop(c, k))
        }
    }
    let graph = (sp
        || list(&v["dependencies"])
            .iter()
            .all(|edge| ids.contains(text(&edge["ref"]))))
        && !edges.is_empty()
        && unique
        && edges
            .iter()
            .all(|(a, b)| a != b && ids.contains(a) && ids.contains(b));
    let top = graph && !root.is_empty() && edges.iter().any(|(a, _)| *a == root);
    let m = &v["metadata"];
    let timestamp = OffsetDateTime::parse(
        text(if sp {
            &v["creationInfo"]["created"]
        } else {
            &m["timestamp"]
        }),
        &Rfc3339,
    )
    .is_ok();
    let author = if sp {
        list(&v["creationInfo"]["creators"]).iter().any(present)
    } else {
        list(&m["authors"])
            .iter()
            .chain(list(&m["tools"]))
            .chain(list(&m["tools"]["components"]))
            .any(|a| present(&a["name"]) || present(&a["email"]))
    };
    let schema_error = schema_error(v, sp)?;
    let valid = schema_error.is_none();
    let pct = |x: usize| 100 * x / n.max(1);
    let mut coverage: BTreeMap<_, _> = [
        "purl",
        "version",
        "supplier",
        "licence",
        "hash",
        "name",
        "creator_contact",
        "sha512",
        "identifier",
        "reference",
        "filename",
    ]
    .into_iter()
    .zip(hits.map(pct))
    .collect();
    for (key, n) in ["executable", "archive", "structured"]
        .into_iter()
        .zip(extras)
    {
        coverage.insert(key, pct(n));
    }
    let score = if valid && n > 0 {
        20 + 5 * usize::from(timestamp)
            + 5 * usize::from(author)
            + 10 * usize::from(top)
            + 10 * usize::from(unique)
            + hits
                .iter()
                .zip([10, 10, 5, 5, 10, 10])
                .map(|(h, w)| h * w)
                .sum::<usize>()
                / n
    } else {
        0
    };

    let mut provenance = doctor::history(v, sp);
    provenance.retain(|s| !privacy::sensitive("value", s));
    let gain = provenance
        .iter()
        .rev()
        .find_map(|s| {
            s.strip_prefix("before=")?
                .split_whitespace()
                .next()?
                .parse::<i64>()
                .ok()
        })
        .map(|x| score as i64 - x.clamp(0, 100));
    let mut r = Report {
        score,
        gain,
        schema_valid: valid,
        schema_error,
        components: n,
        coverage,
        graph,
        unique_ids: unique,
        timestamp,
        author,
        top_level: top,
        provenance,
        hints: vec![],
    };
    for warning in privacy::warnings(v) {
        r.hint("Security", warning, "how-to-read-an-sbom");
    }
    if !valid {
        r.hint(
            "Schema",
            "Fix the first schema error shown in JSON or run bomloom doctor",
            "how-to-read-an-sbom",
        )
    }
    if n == 0 {
        r.hint(
            "CRA",
            "No dependency components found. Generate from a resolved lockfile",
            "sbom",
        )
    }
    if !top {
        r.hint(
            "CRA",
            "Link the root to direct dependencies and repair dangling edges",
            "sbom",
        )
    }
    if !unique {
        r.hint(
            "CRA",
            "Assign distinct component references with bomloom doctor",
            "how-to-read-an-sbom",
        )
    }
    if !timestamp || !author {
        r.hint(
            "NTIA 2021",
            "Record a valid timestamp and identify the SBOM author or tool",
            "technical-documentation",
        )
    }
    for (i, (profile, msg, page)) in [
        (
            "Identity",
            "have no purl. Regenerate with bomloom generate",
            "how-to-read-an-sbom",
        ),
        ("NTIA 2021", "lack a version. Pin exact versions", "sbom"),
        (
            "NTIA 2021",
            "lack a supplier. Verify and record the supplying entity",
            "customer-asked-for-an-sbom",
        ),
        (
            "Inventory",
            "lack a licence. Review declared terms",
            "how-to-read-an-sbom",
        ),
        (
            "Integrity",
            "lack a recognized checksum. Include lockfile integrity data",
            "sbom",
        ),
        (
            "NTIA 2021",
            "lack a name. Add the published package name",
            "sbom",
        ),
        (
            "BSI 2.1.0",
            "lack a creator contact. Record email or URL",
            "technical-documentation",
        ),
        (
            "BSI 2.1.0",
            "lack SHA-512. Hash the deployable files where applicable",
            "technical-documentation",
        ),
        (
            "NTIA 2021",
            "lack a purl or CPE. Add a lookup identifier",
            "sbom",
        ),
    ]
    .iter()
    .enumerate()
    {
        if hits[i] < n {
            r.hint(profile, format!("{} components {msg}", n - hits[i]), page)
        }
    }
    if !graph {
        r.hint(
            "NTIA 2021",
            "Document dependency relationships using resolvable IDs",
            "sbom",
        )
    }
    if sp {
        r.hint(
            "BSI 2.1.0",
            "For new documents review section 4. Use SPDX 3.0.1+ or CycloneDX 1.6+",
            "sbom",
        )
    }
    if !creator(m)
        && !list(&v["creationInfo"]["creators"])
            .iter()
            .any(|s| contact(text(s)))
    {
        r.hint(
            "BSI 2.1.0",
            "Provide the SBOM creator email or URL",
            "technical-documentation",
        )
    }
    if hits[10] < n || extras.iter().any(|x| *x < n) || list(&v["compositions"]).is_empty() {
        r.hint(
            "BSI 2.1.0",
            "Review file names, executable/archive/structured flags, distribution licences and graph completeness for fully described files",
            "technical-documentation",
        )
    }
    Ok(r)
}
