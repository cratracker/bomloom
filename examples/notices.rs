//! Rebuild release notices from Cargo's locked sources for all platforms.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, env, fmt::Write, fs, path::Path, process::Command};

fn load(root: &Path) -> Vec<String> {
    let mut files = vec![];
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        let upper = name.to_ascii_uppercase();
        if path.is_file()
            && (upper.contains("LICENSE")
                || ["NOTICE", "COPYING", "COPYRIGHT", "AUTHORS", "PATENTS"]
                    .iter()
                    .any(|k| upper.starts_with(k)))
        {
            files.push(name.to_owned());
        }
    }
    files.sort();
    files
}

fn revision(root: &Path) -> String {
    let vcs: Value =
        serde_json::from_slice(&fs::read(root.join(".cargo_vcs_info.json")).unwrap()).unwrap();
    vcs["git"]["sha1"].as_str().unwrap().to_owned()
}

fn generate() -> (String, String) {
    let output = Command::new("cargo")
        .args(["metadata", "--locked", "--format-version", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut packages = BTreeMap::new();
    for p in metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| !p["source"].is_null())
    {
        let pair = (p["name"].as_str().unwrap(), p["version"].as_str().unwrap());
        assert!(packages.insert(pair, p).is_none());
    }
    let mut inventory = String::from(
        "# Dependency licences\n\nCargo metadata for all locked targets, including build dependencies.\n\nOptional online service: [Google Open Source Insights](https://docs.deps.dev/api/v3alpha/#getversionbatch), `POST https://api.deps.dev/v3alpha/versionbatch` for package metadata. See [terms and attribution](README.md#optional-enrichment-and-data-sources). No service responses are bundled.\n\n| Crate | Version | Licence |\n|---|---|---|\n",
    );
    let mut groups = BTreeMap::<String, Vec<String>>::new();
    groups.insert(
        include_str!("notices/spdx-spec-2.3-CC-BY.txt").replace("\r\n", "\n").trim_end().to_owned(),
        vec!["SPDX Workgroup, SPDX 2.3 schema (CC-BY-3.0) - https://github.com/spdx/spdx-spec/blob/v2.3/LICENSE".into()],
    );
    for ((name, version), pkg) in &packages {
        let license = pkg["license"]
            .as_str()
            .expect("review licence-file-only dependency");
        writeln!(inventory, "| {name} | {version} | {license} |").unwrap();
        let root = Path::new(pkg["manifest_path"].as_str().unwrap())
            .parent()
            .unwrap();
        let mut files = load(root);
        // Bundled subprojects also carry their own notices.
        let nested: &[&str] = match *name {
            "ring" => &[
                "third_party/fiat/LICENSE",
                "src/polyfill/once_cell/LICENSE-APACHE",
                "src/polyfill/once_cell/LICENSE-MIT",
            ],
            "aws-lc-sys" => &["aws-lc/LICENSE", "aws-lc/third_party/fiat/LICENSE"],
            "regex-syntax" => &["src/unicode_tables/LICENSE-UNICODE"],
            "micromap" => &["LICENSES/MIT.txt"],
            _ => &[],
        };
        files.extend(nested.iter().map(|s| s.to_string()));
        let mut texts: Vec<_> = files
            .into_iter()
            .map(|file| {
                let text = fs::read_to_string(root.join(&file)).unwrap();
                (file, text)
            })
            .collect();
        // These workspace members omit their upstream MIT file from the crate.
        // Fail closed on version changes until the corresponding revision is checked.
        if texts.is_empty() {
            match *name {
                "jsonschema-graph" | "jsonschema-regex" | "jsonschema-value" => {
                    let parent = packages[&("jsonschema", *version)];
                    let other = Path::new(parent["manifest_path"].as_str().unwrap())
                        .parent()
                        .unwrap();
                    assert_eq!(revision(root), revision(other));
                    texts.push((
                        "jsonschema/LICENSE".into(),
                        fs::read_to_string(other.join("LICENSE")).unwrap(),
                    ));
                }
                "vsimd" | "uuid-simd" => {
                    let sha = revision(root);
                    assert_eq!(sha, "d74c030d9dc4f3cae02146d1f497ff62726ef09a");
                    texts.push((
                        format!("https://github.com/Nugine/simd/blob/{sha}/LICENSE"),
                        include_str!("notices/simd-MIT.txt").into(),
                    ));
                }
                _ => panic!("missing notices for {name} {version}"),
            }
        }
        for (path, text) in texts {
            let text = text
                .lines()
                .map(str::trim_end)
                .collect::<Vec<_>>()
                .join("\n");
            let body = text.trim_end();
            assert!(!body.is_empty());
            groups
                .entry(body.to_owned())
                .or_default()
                .push(format!("{name} {version} ({license}) - {path}"));
        }
    }
    let lock = fs::read_to_string("Cargo.lock")
        .unwrap()
        .replace("\r\n", "\n");
    let mut notices = format!(
        "Bomloom third-party notices\nCargo.lock SHA-256: {:x}\n{} locked dependencies across all targets, including build dependencies.\nIdentical texts are grouped under all applicable packages.\n",
        Sha256::digest(lock),
        packages.len()
    );
    let mut sections: Vec<_> = groups.into_iter().collect();
    sections.sort_by(|a, b| a.1.cmp(&b.1));
    for (body, labels) in sections {
        writeln!(
            notices,
            "\n{}\n{}\n\n{body}",
            "=".repeat(72),
            labels.join("\n")
        )
        .unwrap();
    }
    (notices, inventory)
}

fn main() {
    let (notices, inventory) = generate();
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [] => {
            fs::write("THIRD_PARTY_NOTICES.txt", notices).unwrap();
            fs::write("DEPENDENCIES.md", inventory).unwrap();
        }
        [flag, path] if flag == "--check" => {
            for (file, expected) in [(path.as_str(), notices), ("DEPENDENCIES.md", inventory)] {
                if fs::read_to_string(file)
                    .unwrap_or_default()
                    .replace("\r\n", "\n")
                    != expected
                {
                    eprintln!("{file} is stale. Run cargo run --locked --example notices");
                    std::process::exit(1)
                }
            }
        }
        _ => panic!("expected no arguments or --check FILE"),
    }
}
