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
        enrich(&mut d, false, &args, &mut changes, &mut |url, _body| {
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
    let result = doctor::repair_with(input, &args, &mut |url, _body| {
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

#[test]
fn batch_matches_echoed_keys_across_pages_and_continues_registries() {
    use crate::*;
    let rows: Vec<_> = (0..205)
        .map(|i| json!({"name":format!("n{i}"),"version":"1","purl":format!("pkg:npm/n{i}@1")}))
        .collect();
    let mut doc = json!({"bomFormat":"CycloneDX","components":rows});
    let args = Args {
        yes: true,
        online: true,
        dry: true,
        exclude: vec!["n42".into()],
        date: "2026-12-23T00:00:00Z".into(),
        ..Default::default()
    };
    let mut registry = BTreeSet::new();
    for _ in 0..2 {
        let mut pages = 0;
        let mut seen = BTreeSet::new();
        let mut previous = Value::Null;
        doc=doctor::repair_with(doc,&args,&mut |url,body|{
            if let Some(body)=body {
                assert_eq!(url,"https://api.deps.dev/v3alpha/versionbatch");
                let requests=list(&body["requests"]);
                assert!(!requests.is_empty() && requests.len()<=100);
                if pages==1 {
                    assert_eq!(body,&json!({"requests":previous,"pageToken":"more"}));
                }else{
                    assert_eq!(body,&json!({"requests":requests}));
                    previous=body["requests"].clone();
                }
                let mut responses=vec![];
                for (i,r) in requests.iter().enumerate().rev(){
                    let name=text(&r["versionKey"]["name"]);
                    assert_eq!(r,&json!({"versionKey":{"name":name,"version":"1","system":"NPM"}}));
                    assert_ne!(name,"n42");
                    if pages==0 && i==0 || pages==1 && i!=0 {continue}
                    assert!(seen.insert(name.to_owned()));
                    responses.push(json!({"request":r,"version":{"licenses":["MIT License"],"isDeprecated":name=="n204","supplier":"invented"}}));
                }
                pages+=1;
                return Ok(if pages==1 {json!({"responses":responses,"nextPageToken":"more"})} else {json!({"responses":responses})});
            }
            assert!(url.starts_with("https://registry.npmjs.org/") && !url.contains("/n42/"));
            assert!(registry.insert(url.to_owned()),"registry page repeated");
            Ok(json!({"version":"2","author":"A","license":"ISC"}))
        }).unwrap();
        assert_eq!(seen.len(), 204);
        assert!(pages >= 4);
        assert!(doc["components"][42]["licenses"].is_null());
        assert_eq!(doc["components"][204]["licenses"][0]["expression"], "MIT");
        assert!(check::prop(&doc["components"][204], "bomloom:deprecated"));
        assert!(!check::prop(&doc["components"][203], "bomloom:deprecated"));
        assert!(doc["components"][204]["supplier"].is_null());
        assert!(check::report(&doc).unwrap().schema_valid);
    }
    assert!(!registry.is_empty() && registry.len() < 204);
}

#[test]
fn batch_outage_uses_disclosed_fallback() {
    use crate::*;
    let mut d = json!({"components":[{"purl":"pkg:npm/%40acme/one@1"},{"purl":"pkg:cargo/two@2"}]});
    let mut log = vec![];
    let mut posted = false;
    online::enrich(&mut d,false,&Args{yes:true,..Default::default()},&mut log,&mut |url,body|{
        if let Some(body)=body {
            assert_eq!(url,"https://api.deps.dev/v3alpha/versionbatch");
            assert_eq!(body,&json!({"requests":[{"versionKey":{"system":"NPM","name":"@acme/one","version":"1"}},{"versionKey":{"system":"CARGO","name":"two","version":"2"}}]}));
            posted=true;
        } else if url.starts_with("https://api.deps.dev/v3/") {
            return Ok(json!({"licenses":["MIT"]}));
        }
        Err("outage".into())
    }).unwrap();
    assert!(posted);
    assert_eq!(d["components"][1]["licenses"][0]["expression"], "MIT");
}
