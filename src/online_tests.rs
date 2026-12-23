#[cfg(test)]
mod tests {
    use crate::{
        online::{enrich, plan},
        *,
    };
    #[test]
    fn recorded() {
        let mut d = json!({"bomFormat":"CycloneDX","specVersion":"1.6","components":[{"type":"library","name":"one","version":"1.0.0","purl":"pkg:npm/one@1.0.0","bom-ref":"a","licenses":[{"license":{"id":"MIT"}}]}]});
        let before = check::report(&d).unwrap().score;
        let stamp = "2026-12-23T00:00:00Z";
        let mut changes = vec![];
        let args = Args {
            yes: true,
            date: stamp.into(),
            ..Default::default()
        };
        enrich(&mut d, false, &args, &mut changes, &mut |url| {
            if url.starts_with("https://registry.npmjs.org/") {
                Ok(json!({
                    "name":"one", "version":"1.0.0", "license":"ISC", "author":{"name":"Maker"},
                    "dist":{"integrity":"sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="},
                    "homepage":"https://example.org"
                }))
            } else {
                Err("outage".into())
            }
        })
        .unwrap();
        assert!(changes.iter().any(|s| s.contains("registry.npmjs.org")));
        let after = check::report(&d).unwrap();
        assert!(after.schema_valid);
        assert!(after.score > before);
        assert_eq!(d["components"][0]["licenses"][0]["license"]["id"], "MIT");
        assert!(plan("pkg:npm/../bad@1").is_none());
        assert!(plan("pkg:npm/one@1?repository_url=private").is_none());
    }
}
#[test]
fn doctor_registry_round_trip() {
    use crate::{Args, check, doctor, parse};
    use serde_json::json;
    let input=parse(r#"{"bomFormat":"CycloneDX","components":[{"name":"first","version":"1.0.0"},{"name":"second","version":"1.2.0"}]}"#).unwrap();
    let args = Args {
        eco: "npm".into(),
        online: true,
        yes: true,
        date: "2026-12-23T00:00:00Z".into(),
        ..Default::default()
    };
    let result = doctor::repair_with(input, &args, &mut |url| {
        if url.ends_with("/latest") {
            Ok(json!({"version":"2.0.0"}))
        } else if url.contains("registry.npmjs.org/first/") {
            Ok(json!({
                "name":"first", "version":"1.0.0", "supplier":{"name":"Example"}, "author":"One",
                "repository":{"url":"git+https://example.org/repo.git"}, "deprecated":"archive"
            }))
        } else if url.contains("api.deps.dev") && url.contains("first") {
            Ok(json!({"licenses":["MIT"]}))
        } else if url.contains("clearlydefined.io") {
            Ok(json!({"licensed":{"declared":"ISC"}}))
        } else {
            Err("offline".into())
        }
    })
    .unwrap();
    let r = check::report(&result).unwrap();
    assert!(r.gain.unwrap() > 0);
    assert!(r.schema_valid);
    assert!(result["components"][0].get("supplier").is_none());
    assert_eq!(result["components"][0]["authors"][0]["name"], "One");
    assert_eq!(result["components"][1]["licenses"][0]["expression"], "ISC");
    let output = result.to_string();
    for value in [
        "api.clearlydefined.io",
        "api.deps.dev",
        "registry.npmjs.org",
        "bomloom:latest",
        "bomloom:deprecated",
        "https://example.org/repo",
    ] {
        assert!(output.contains(value))
    }
}
