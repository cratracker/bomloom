use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

pub fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char)
        } else {
            out.push_str(&format!("%{b:02X}"))
        }
    }
    out
}
pub fn normalize(eco: &str, n: &str) -> String {
    if eco == "pypi" {
        n.split(['.', '-', '_'])
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-")
            .to_lowercase()
    } else {
        n.to_owned()
    }
}
pub fn purl(eco: &str, name: &str, v: &str) -> String {
    let path = normalize(eco, name)
        .split('/')
        .map(encode)
        .collect::<Vec<_>>()
        .join("/");
    let mut p = format!("pkg:{eco}/{path}");
    if !v.is_empty() {
        p.push('@');
        p.push_str(&encode(v))
    }
    p
}
pub fn namespace(v: &Value) -> String {
    format!(
        "https://spdx.org/spdxdocs/bomloom-{:x}",
        Sha256::digest(v.to_string())
    )
}
pub fn tool() -> Value {
    json!({"type":"application","name":"bomloom","version":VERSION})
}
pub fn license(s: &str) -> Option<String> {
    if s.len() > 512 {
        return None;
    }
    let s = match s.to_ascii_lowercase().as_str() {
        "mit" => "MIT",
        "apache 2.0" | "apache-2.0" | "apache 2" => "Apache-2.0",
        "isc" => "ISC",
        "bsd-3-clause" => "BSD-3-Clause",
        "bsd-2-clause" => "BSD-2-Clause",
        _ => match s {
            "GPL-1.0" => "GPL-1.0-only",
            "GPL-1.0+" => "GPL-1.0-or-later",
            "GPL-2.0" => "GPL-2.0-only",
            "GPL-2.0+" => "GPL-2.0-or-later",
            "GPL-3.0" => "GPL-3.0-only",
            "GPL-3.0+" => "GPL-3.0-or-later",
            "LGPL-2.0" => "LGPL-2.0-only",
            "LGPL-2.0+" => "LGPL-2.0-or-later",
            "LGPL-2.1" => "LGPL-2.1-only",
            "LGPL-2.1+" => "LGPL-2.1-or-later",
            "LGPL-3.0" => "LGPL-3.0-only",
            "LGPL-3.0+" => "LGPL-3.0-or-later",
            "AGPL-1.0" => "AGPL-1.0-only",
            "AGPL-3.0" => "AGPL-3.0-only",
            _ => s,
        },
    };
    spdx::Expression::parse_mode(s, spdx::ParseMode::STRICT)
        .ok()
        .map(|_| s.to_owned())
}

// Keep the evidence alongside an equivalent identifier, even when spelling changes.
pub fn original_license(row: &mut Value, sp: bool, raw: &str) -> Result<()> {
    if sp {
        let prior = row["licenseComments"].as_str().unwrap_or("");
        row["licenseComments"] = if prior.is_empty() {
            json!(raw)
        } else {
            json!(format!("{prior}\n{raw}"))
        };
    } else {
        doctor::array(row, "properties")?
            .push(json!({"name":"bomloom:original-license","value":raw}));
    }
    Ok(())
}

pub fn set_license(row: &mut Value, sp: bool, raw: &str) -> Result<()> {
    if let Some(id) = license(raw) {
        if raw != id {
            original_license(row, sp, raw)?;
        }
        if sp {
            row["licenseDeclared"] = json!(id);
        } else {
            row["licenses"] = json!([{"expression":id}]);
        }
    } else if sp {
        original_license(row, true, raw)?;
    } else {
        row["licenses"] = json!([{"license":{"name":raw}}]);
    }
    Ok(())
}
pub fn hash(raw: &str) -> Option<(String, String)> {
    let (alg, data) = raw.split_once([':', '-'])?;
    let (alg, len) = match alg {
        "h1" | "sha256" => ("SHA-256", 64),
        "sha512" => ("SHA-512", 128),
        "sha384" => ("SHA-384", 96),
        "sha1" => ("SHA-1", 40),
        _ => return None,
    };
    if data.len() > 180 {
        return None;
    }
    let hex = if data.len() == len && data.bytes().all(|b| b.is_ascii_hexdigit()) {
        data.to_lowercase()
    } else {
        STANDARD
            .decode(data)
            .ok()?
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    (hex.len() == len).then(|| (alg.into(), hex))
}
#[derive(Default)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub license: String,
    pub supplier: String,
    pub hashes: BTreeSet<(String, String)>,
    pub dev: bool,
}
#[derive(Default)]
pub struct Graph {
    pub root: Package,
    pub packages: BTreeMap<String, Package>,
    pub edges: BTreeSet<(String, String)>,
    pub work: usize,
}
pub fn spdx_package(id: &str, n: &str, v: &str) -> Value {
    let mut pkg = json!({
        "name": n, "SPDXID": id, "downloadLocation": "NOASSERTION",
        "filesAnalyzed": false, "licenseDeclared": "NOASSERTION",
        "licenseConcluded": "NOASSERTION", "copyrightText": "NOASSERTION"
    });
    if !v.is_empty() {
        pkg["versionInfo"] = json!(v)
    }
    pkg
}
pub fn external(p: &str) -> Value {
    json!({"referenceCategory":"PACKAGE-MANAGER","referenceType":"purl","referenceLocator":p})
}
impl Graph {
    pub fn output(self, a: &Args) -> Result<Value> {
        if self.packages.is_empty() {
            return Err("no locked or pinned components found".into());
        }
        let spdx = match a.format.as_str() {
            "spdx" => true,
            "" | "cyclonedx" => false,
            _ => return Err("expected cyclonedx or spdx".into()),
        };
        let mut ids = BTreeMap::new();
        let mut rows = vec![];
        for (i, (url, p)) in std::iter::once(("", &self.root))
            .chain(self.packages.iter().map(|(k, p)| (k.as_str(), p)))
            .enumerate()
        {
            let id = format!("SPDXRef-{i}");
            ids.insert(url, id.clone());
            let mut row = if spdx {
                spdx_package(&id, &p.name, &p.version)
            } else {
                let mut row = json!({"type":if i==0{"application"}else{"library"},"bom-ref":id,"name":p.name});
                if !p.version.is_empty() {
                    row["version"] = json!(p.version)
                }
                row
            };
            if i != 0 {
                let scope = if p.dev { "dev" } else { "runtime-or-unknown" };
                if spdx {
                    row["externalRefs"] = json!([external(url)]);
                    row["comment"] = json!(format!("bomloom:scope={scope}"));
                } else {
                    row["purl"] = json!(url);
                    row["scope"] = json!(if p.dev { "excluded" } else { "required" });
                    row["properties"] = json!([{"name":"bomloom:scope","value":scope}]);
                }
            }
            if !p.supplier.is_empty() {
                if spdx {
                    row["supplier"] = json!(format!("Organization: {}", p.supplier))
                } else {
                    row["supplier"] = json!({"name":p.supplier})
                }
            }
            if !p.license.is_empty() {
                set_license(&mut row, spdx, &p.license)?;
            }
            if !p.hashes.is_empty() {
                row[if spdx { "checksums" } else { "hashes" }] = Value::Array(
                    p.hashes
                        .iter()
                        .map(|(alg, h)| {
                            if spdx {
                                json!({"algorithm":alg.replace('-',""),"checksumValue":h})
                            } else {
                                json!({"alg":alg,"content":h})
                            }
                        })
                        .collect(),
                );
            }
            rows.push(row);
        }
        let mut deps = BTreeMap::<&str, Vec<&str>>::new();
        let mut relations = vec![];
        for (from, to) in &self.edges {
            let (src, dst) = (&ids[from.as_str()], &ids[to.as_str()]);
            if spdx {
                relations.push(json!({"spdxElementId":src,"relationshipType":"DEPENDS_ON","relatedSpdxElement":dst}))
            } else {
                deps.entry(src).or_default().push(dst)
            }
        }
        if spdx {
            let mut doc = json!({
                "spdxVersion": "SPDX-2.3", "SPDXID": "SPDXRef-DOCUMENT",
                "dataLicense": "CC0-1.0", "name": self.root.name,
                "creationInfo": {"created": a.date, "creators": [format!("Tool: bomloom-{VERSION}")]},
                "documentDescribes": ["SPDXRef-0"], "packages": rows, "relationships": relations
            });
            doc["documentNamespace"] = json!(namespace(&doc));
            Ok(doc)
        } else {
            let root = rows.remove(0);
            let deps: Vec<_> = deps
                .into_iter()
                .map(|(k, v)| json!({"ref":k,"dependsOn":v}))
                .collect();
            Ok(json!({
                "bomFormat": "CycloneDX", "specVersion": "1.6", "version": 1,
                "metadata": {"timestamp": a.date, "tools": {"components": [tool()]}, "component": root},
                "components": rows, "dependencies": deps
            }))
        }
    }
}
