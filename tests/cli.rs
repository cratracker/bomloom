use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};
struct Project(PathBuf);
impl Project {
    fn new(case: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("bomloom-{}-{case}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn save(&self, name: &str, s: &str) {
        fs::write(self.0.join(name), s).unwrap()
    }
    fn run(&self, args: &[&str], code: i32) -> Output {
        let out = Command::new(env!("CARGO_BIN_EXE_bomloom"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(code),
            "{args:?} {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }
    fn json(&self, args: &[&str], code: i32) -> Value {
        let o = self.run(args, code);
        serde_json::from_slice(&o.stdout).unwrap()
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
const DATE: &str = "2026-12-23T00:00:00Z";
#[test]
fn ecosystems() {
    let cases = [
        (
            "package.json",
            r#"{"name":"loom","version":"1","dependencies":{"one":"^2"}}"#,
            "pnpm-lock.yaml",
            "lockfileVersion: '9.0'\nimporters:\n  .:\n    dependencies:\n      one: {version: 2.0.0}\npackages:\n  one@2.0.0: {}\nsnapshots:\n  one@2.0.0: {}",
            "pkg:npm/one@2.0.0",
        ),
        (
            "package.json",
            r#"{"name":"loom","version":"1","dependencies":{"one":"^2"}}"#,
            "yarn.lock",
            "# yarn lockfile v1\n\none@^2:\n  version \"2.0.0\"",
            "pkg:npm/one@2.0.0",
        ),
        (
            "package.json",
            r#"{"name":"loom","version":"1","dependencies":{"one":"^2"}}"#,
            "yarn.lock",
            // with the project entry every Berry file has
            "__metadata:\n  version: 8\n\"one@npm:^2\":\n  resolution: \"one@npm:2.0.0\"\n  version: 2.0.0\n\"loom@workspace:.\":\n  resolution: \"loom@workspace:.\"\n  version: 0.0.0-use.local\n  dependencies:\n    one: \"npm:^2\"",
            "pkg:npm/one@2.0.0",
        ),
        (
            "Cargo.toml",
            "[package]\nname='loom'\nversion='1'\n[dependencies]\none='2'",
            "Cargo.lock",
            "[[package]]\nname='loom'\nversion='1'\ndependencies=['one']\n[[package]]\nname='one'\nversion='2.0.0'\nsource='registry+https://github.com/rust-lang/crates.io-index'",
            "pkg:cargo/one@2.0.0",
        ),
        (
            "go.mod",
            "module loom\nrequire (\n example.net/one v2.0.0\n)",
            "go.sum",
            "example.net/one v2.0.0 h1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
            "pkg:golang/example.net/one@v2.0.0",
        ),
        (
            "pyproject.toml",
            "[tool.poetry]\nname='loom'\nversion='1'\n[tool.poetry.dependencies]\nOne_Lib='^2'",
            "poetry.lock",
            "[[package]]\nname='one-lib'\nversion='2.0.0'",
            "pkg:pypi/one-lib@2.0.0",
        ),
        (
            "pyproject.toml",
            "[project]\nname='loom'\nversion='1'",
            "uv.lock",
            "[[package]]\nname='loom'\nversion='1'\nsource={editable='.'}\ndependencies=[{name='one'}]\n[[package]]\nname='one'\nversion='2.0.0'",
            "pkg:pypi/one@2.0.0",
        ),
        (
            "pyproject.toml",
            "[project]\nname='loom'\nversion='1'",
            "requirements.txt",
            "One_Lib==2.0.0\n",
            "pkg:pypi/one-lib@2.0.0",
        ),
    ];
    for (i, (manifest, m, lock, s, purl)) in cases.iter().enumerate() {
        let p = Project::new(&format!("eco{i}"));
        p.save(manifest, m);
        p.save(lock, s);
        let v = p.json(&["generate", ".", "--timestamp", DATE], 0);
        assert_eq!(v["metadata"]["component"]["name"], "loom", "{lock}");
        assert_eq!(v["components"][0]["purl"], *purl, "{lock}");
        assert_eq!(
            v["dependencies"][0]["dependsOn"].as_array().unwrap().len(),
            1,
            "{lock}"
        );
    }
}
#[test]
fn golden_and_roundtrip() {
    let p = Project::new("npm");
    p.save("package-lock.json",r#"{"name":"loom","version":"1","lockfileVersion":3,"packages":{"":{"devDependencies":{"@ex/a":"*"}},"lib":{"name":"@ex/a","version":"2","license":"MIT","dev":true,"integrity":"sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="},"node_modules/@ex/a":{"link":true,"resolved":"lib"}}}"#);
    for fmt in ["cyclonedx", "spdx"] {
        let args = ["generate", ".", "--timestamp", DATE, "--format", fmt];
        let out = p.run(&args, 0);
        assert_eq!(out.stdout, p.run(&args, 0).stdout);
        let s = String::from_utf8(out.stdout).unwrap();
        p.save("bom.json", &s);
        let v = p.json(
            &[
                "check",
                "bom.json",
                "--format",
                "json",
                "--fail-below",
                "85",
            ],
            0,
        );
        assert_eq!(v["components"], 1);
        assert_eq!(v["coverage"]["hash"], 100);
        assert_eq!(v["coverage"]["licence"], 100);
        assert_eq!(v["graph"], true);
        assert_eq!(v["schema_valid"], true);
        assert!(!s.contains("pkg:npm/"));
        assert!(s.contains("bomloom:local") && s.contains("non-registry"));
        assert!(s.contains("dev"));
        assert_eq!(
            s,
            fs::read_to_string(format!("tests/fixtures/{fmt}.golden")).unwrap()
        );
    }
}
#[test]
fn repairs() {
    let p = Project::new("poor");
    p.save("bad.json",r#"{"bomFormat":"CycloneDX","components":[{"name":"one","version":"1","bom-ref":"a","licenses":[{"license":{"name":"mit"}}]},{"name":"one","version":"1","bom-ref":"b"}],"dependencies":[{"ref":"a","dependsOn":["missing"]}]}"#);
    let before = p.json(
        &[
            "check",
            "bad.json",
            "--format",
            "json",
            "--fail-below",
            "80",
        ],
        1,
    );
    assert_eq!(before["schema_valid"], false);
    let args = [
        "doctor",
        "bad.json",
        "--ecosystem",
        "npm",
        "--timestamp",
        DATE,
        "-o",
        "out.json",
    ];
    p.run(&[&args[..], &["--dry-run"]].concat(), 0);
    assert!(!p.0.join("out.json").exists());
    p.run(&args, 0);
    let after = p.json(&["check", "out.json", "--format", "json"], 0);
    assert_eq!(after["schema_valid"], true);
    assert_eq!(after["components"], 1);
    assert!(after["score"].as_u64() > before["score"].as_u64());
    assert!(after["gain"].as_i64().unwrap() > 0);
    let s = fs::read_to_string(p.0.join("out.json")).unwrap();
    for needle in ["pkg:npm/one@1", "MIT", "bomloom:", "2026-12-23"] {
        assert!(s.contains(needle))
    }
    assert!(!s.contains("missing"));
    let text = String::from_utf8(
        p.run(&["check", "out.json", "--format", "markdown"], 0)
            .stdout,
    )
    .unwrap();
    assert!(text.contains("?ref=bomloom"));
}
#[test]
fn limits() {
    let p = Project::new("limits");
    for s in [
        "{".into(),
        "[".repeat(5000),
        "x".repeat(16 * 1024 * 1024 + 1),
    ] {
        p.save("x", &s);
        p.run(&["check", "x"], 2);
    }
    p.save("requirements.txt", "foo>=1");
    p.run(&["generate", "."], 2);
    p.save("x",&json!({"bomFormat":"CycloneDX","specVersion":"1.6","dependencies":(0..10001).map(|i|json!({"ref":i.to_string(),"dependsOn":[(i+1).to_string()]})).collect::<Vec<_>>()} ).to_string());
    p.run(&["check", "x", "--fail-below", "50"], 1);
}
#[test]
fn spdx_doctor() {
    let p = Project::new("repair-spdx");
    p.save("a.json",r#"{"spdxVersion":"SPDX-2.3","name":"Root","packages":[{"name":"foo","SPDXID":"SPDXRef-foo","versionInfo":"1","licenseDeclared":"mit"},{"name":"bar","SPDXID":"SPDXRef-foo","versionInfo":"2"}]}"#);
    p.run(
        &["doctor", "a.json", "--ecosystem", "pypi", "-o", "b.json"],
        0,
    );
    let r = p.json(&["check", "b.json", "--format", "json"], 0);
    assert_eq!(r["schema_valid"], true);
    assert_eq!(r["unique_ids"], true);
    assert_eq!(r["components"], 2);
    assert_eq!(r["coverage"]["purl"], 100);
    assert!(r["gain"].as_i64().unwrap() > 0);
    p.run(&["doctor", "a.json", "-o", "b.json"], 2);
}
#[test]
fn nested_graph_override_and_silent_output() {
    let p = Project::new("graph");
    p.save("package-lock.json",r#"{"lockfileVersion":3,"packages":{"":{"dependencies":{"a":"^1"},"devDependencies":{"c":"*"}},"node_modules/a":{"version":"1","dependencies":{"b":"1"}},"node_modules/b":{"version":"1","dependencies":{"a":"1"}},"node_modules/c":{"version":"2"}}}"#);
    let out = p.run(
        &[
            "generate",
            "package-lock.json",
            "--name",
            "Override",
            "--version",
            "4.1",
            "--timestamp",
            DATE,
        ],
        0,
    );
    assert!(out.stderr.is_empty());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["metadata"]["component"]["name"], "Override");
    assert_eq!(v["metadata"]["component"]["version"], "4.1");
    assert_eq!(v["dependencies"].as_array().unwrap().len(), 3);
    assert_eq!(v["components"][2]["properties"][0]["value"], "dev");
    p.save("bom", &v.to_string());
    let r = p.json(&["check", "bom", "--format", "json"], 0);
    let score = r["score"].as_u64().unwrap();
    p.run(&["check", "bom", "--fail-below", &score.to_string()], 0);
    p.run(
        &["check", "bom", "--fail-below", &(score + 1).to_string()],
        1,
    );
    p.run(&["check", "bom", "--fail-below", "101"], 2);
}
#[test]
fn reject_bad_shapes_and_no_overwrite() {
    let p = Project::new("hostile");
    p.save("orig", "keep");
    for s in [
        r#"{"bomFormat":"CycloneDX","metadata":1,"components":[]}"#,
        r#"{"spdxVersion":"SPDX-2.3","packages":[45]}"#,
        r#"{"bomFormat":"CycloneDX","components":[{"name":"a","licenses":[33]}]}"#,
    ] {
        p.save("data", s);
        p.run(&["doctor", "data", "-o", "out"], 2);
        assert!(!p.0.join("out").exists());
    }
    p.save("requirements.txt", "Demo==2");
    p.run(&["generate", ".", "-o", "orig"], 2);
    assert_eq!(fs::read_to_string(p.0.join("orig")).unwrap(), "keep");
}
#[test]
fn manifest_only() {
    let p = Project::new("manifest");
    p.save(
        "package.json",
        r#"{"name":"atlas","version":"1.0","dependencies":{"component":"1.2.3"}}"#,
    );
    let v = p.json(&["generate", "."], 0);
    assert_eq!(v["components"][0]["version"], "1.2.3");
    p.save(
        "package.json",
        r#"{"name":"atlas","dependencies":{"component":"^1.2.3"}}"#,
    );
    p.run(&["generate", "."], 2);
}
#[test]
fn doctor_merges_references_without_duplicating_edges() {
    let p = Project::new("refs");
    p.save("bom", r#"{"bomFormat":"CycloneDX","specVersion":"1.6","metadata":{"component":{"name":"root","type":"application","bom-ref":"r"}},"components":[{"name":"a","version":"2","type":"library","bom-ref":"a","licenses":[{"expression":"mit"}]},{"name":"a","version":"2","type":"library","bom-ref":"b"}],"dependencies":[{"ref":"r","dependsOn":["a","b","gone"]}]}"#);
    p.run(&["doctor", "bom", "-o", "out"], 0);
    let doc: Value = serde_json::from_slice(&fs::read(p.0.join("out")).unwrap()).unwrap();
    assert_eq!(doc["dependencies"][0]["dependsOn"], json!(["a"]));
    assert_eq!(doc["components"][0]["licenses"][0]["expression"], "MIT");
}
#[test]
fn never_send_without_consent() {
    let p = Project::new("consent");
    p.save("bom",r#"{"bomFormat":"CycloneDX","components":[{"name":"one","version":"1","purl":"pkg:npm/one@1"}]}"#);
    let output = p.run(&["doctor", "bom", "--online", "-o", "out"], 2);
    let stderr = String::from_utf8(output.stderr).unwrap();
    for needle in [
        "pkg:npm/one@1",
        "registry.npmjs.org",
        "api.clearlydefined.io",
        "api.deps.dev",
        "cancelled",
    ] {
        assert!(stderr.contains(needle))
    }
    assert!(!p.0.join("out").exists());
}

#[test]
fn ambiguous_licences_remain_verbatim_in_both_formats() {
    let p = Project::new("licences");
    for name in ["GPL", "LGPL", "BSD", "Apache", "GPLv2", "MIT/Apache-2.0"] {
        p.save("package-lock.json", &json!({"name":"loom","version":"1","lockfileVersion":3,"packages":{"":{},"node_modules/pkg":{"version":"2","license":name}}}).to_string());
        let c = p.json(&["generate", "."], 0);
        assert_eq!(
            c["components"][0]["licenses"],
            json!([{"license":{"name":name}}])
        );
        let s = p.json(&["generate", ".", "--format", "spdx"], 0);
        assert_eq!(s["packages"][1]["licenseDeclared"], "NOASSERTION");
        assert_eq!(s["packages"][1]["licenseComments"], name);
    }
}

#[test]
fn doctor_never_guesses_licence_versions() {
    let p = Project::new("licence-repair");
    let names = [
        "GPL", "LGPL", "BSD", "Apache", "GPLv2", "GPL-2.0", "GPL-2.0+", "Apache 2",
    ];
    let rows: Vec<_> = names
        .iter()
        .map(|name| json!({"name":name, "licenses":[{"license":{"name":name}}]}))
        .collect();
    p.save(
        "input.json",
        &json!({"bomFormat":"CycloneDX","components":rows}).to_string(),
    );
    p.run(&["doctor", "input.json", "-o", "out.json"], 0);
    let doc: Value = serde_json::from_slice(&fs::read(p.0.join("out.json")).unwrap()).unwrap();
    let rows = &doc["components"];
    for (i, name) in names[..5].iter().enumerate() {
        assert_eq!(rows[i]["licenses"][0]["license"], json!({"name":name}));
    }
    for (i, id) in ["GPL-2.0-only", "GPL-2.0-or-later", "Apache-2.0"]
        .iter()
        .enumerate()
    {
        assert_eq!(rows[5 + i]["licenses"][0]["license"]["id"], *id);
        assert!(
            rows[5 + i]["properties"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["value"] == names[5 + i])
        );
    }
}

#[test]
fn preview_escapes_control_and_directionality_in_changed_values() {
    let p = Project::new("preview-bidi");
    let attack = "\u{9b}2J\u{85}\u{61c}\u{200e}\u{200f}\u{202a}\u{202e}\u{2066}\u{2069}FAKE";
    p.save("in.json",&json!({"bomFormat":"CycloneDX","components":[{"name":"a","version":"1"},{"name":"a","version":"1","description":attack}]}).to_string());
    let out = p.run(&["doctor", "in.json", "--dry-run"], 0);
    let s = String::from_utf8(out.stdout).unwrap();
    assert!(s.contains("FAKE") && s.is_ascii(), "{s:?}");
}

#[test]
fn exclude_before_disclosure_and_consent() {
    let p = Project::new("exclusions");
    let private = [
        "pkg:golang/git.acme.internal/team/secret@v1",
        "pkg:golang/host.net/org2/secret@v1",
        "pkg:npm/%40acme-private/billing@1",
        "pkg:cargo/secret-crate@2",
    ];
    let rows: Vec<_> = private
        .iter()
        .enumerate()
        .map(|(i, u)| json!({"name":format!("x{i}"),"version":"1","purl":u}))
        .collect();
    p.save(
        "in.json",
        &json!({"bomFormat":"CycloneDX","components":rows}).to_string(),
    );
    let run = |flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_bomloom"))
            .current_dir(&p.0)
            .env("HOME", &p.0)
            .env("USERPROFILE", &p.0)
            .env("GOPRIVATE", "other,*.acme.internal/")
            .env("GONOPROXY", "host.net/org[1-3]")
            .args(["doctor", "in.json", "--online", "--dry-run"])
            .args(flags)
            .output()
            .unwrap()
    };
    let out = run(&[]);
    let s = String::from_utf8(out.stderr).unwrap();
    assert!(
        s.contains("billing") && !s.contains("secret@v1") && s.contains("Excluded 2"),
        "{s}"
    );
    let out = run(&[
        "--exclude",
        "@acme-private/*",
        "--exclude",
        "secret-?rate",
        "--yes",
    ]);
    let s = String::from_utf8(out.stderr).unwrap();
    assert!(
        out.status.success()
            && s.contains("Excluded 4")
            && !s.contains(" -> ")
            && !s.contains("billing")
            && !s.contains("secret"),
        "{s}"
    );
    assert!(!p.0.join(".bomloom-cache").exists());
    let invalid = run(&["--exclude", "[broken"]);
    assert!(
        !invalid.status.success() && !String::from_utf8_lossy(&invalid.stderr).contains(" -> ")
    );
}

#[cfg(unix)]
#[test]
fn cache_hits_identify_the_cache_in_history() {
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new("cache-hit");
    let cache = p.0.join(".bomloom-cache");
    fs::create_dir(&cache).unwrap();
    fs::set_permissions(&cache, fs::Permissions::from_mode(0o700)).unwrap();
    for url in [
        "https://registry.npmjs.org/demo/1",
        "https://registry.npmjs.org/demo/latest",
        "https://api.deps.dev/v3/systems/npm/packages/demo/versions/1",
        "https://api.clearlydefined.io/definitions/npm/npmjs/-/demo/1",
    ] {
        fs::write(
            cache.join(format!("{:x}.json", Sha256::digest(url))),
            r#"{"license":"MIT","version":"1"}"#,
        )
        .unwrap();
    }
    p.save("in.json",r#"{"bomFormat":"CycloneDX","components":[{"name":"demo","version":"1","purl":"pkg:npm/demo@1"}]}"#);
    let out = Command::new(env!("CARGO_BIN_EXE_bomloom"))
        .current_dir(&p.0)
        .env("HOME", &p.0)
        .args(["doctor", "in.json", "--online", "--yes", "-o", "out.json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let result = fs::read_to_string(p.0.join("out.json")).unwrap();
    assert!(
        result.contains("source=cache:registry.npmjs.org")
            && !result.contains("source=registry.npmjs.org")
    );
}

#[test]
fn pnpm_boot_document_only() {
    let p = Project::new("pnpm-boot");
    let boot = "---\nlockfileVersion: '9.0'\nimporters:\n  .:\n    configDependencies: {}\n    packageManagerDependencies:\n      pnpm: {specifier: 12, version: 12}\npackages:\n  pnpm@12: {}\nsnapshots:\n  pnpm@12: {}\n";
    let project = "---\nlockfileVersion: '9.0'\nimporters:\n  .:\n    dependencies:\n      app: {specifier: 1, version: 1}\npackages:\n  app@1: {}\nsnapshots:\n  app@1: {}\n";
    p.save("pnpm-lock.yaml", &format!("{boot}{project}"));
    let out = p.run(&["generate", "."], 0);
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["components"].as_array().unwrap().len(), 1);
    assert_eq!(doc["components"][0]["name"], "app");
    let warn = String::from_utf8(out.stderr).unwrap();
    assert!(warn.contains("boot") && warn.contains("package manager") && warn.contains("config"));
    for bad in [
        format!("{project}{project}"),
        format!("{project}{boot}"),
        format!("{boot}{boot}"),
        format!("{boot}{project}{project}"),
        format!("{boot}---\njunk: 1"),
        format!("{boot}{}", project.replace("9.0", "9.1")),
        format!(
            "{}{project}",
            boot.replace("configDependencies: {}", "dependencies: {keep: 1}")
        ),
        format!(
            "{}{project}",
            boot.replace("configDependencies: {}", "configDependencies: &a {}")
        ),
    ] {
        p.save("pnpm-lock.yaml", &bad);
        p.run(&["generate", "."], 2);
    }
}

#[test]
fn exact_spdx_titles_retain_source() {
    let p = Project::new("titles");
    for (raw, id) in [
        ("  mIT LiCEnse  ", "MIT"),
        ("ISC License", "ISC"),
        ("Apache License 2.0", "Apache-2.0"),
        ("GNU General Public License v2.0 only", "GPL-2.0-only"),
    ] {
        p.save("package-lock.json",&json!({"lockfileVersion":3,"name":"root","packages":{"":{},"node_modules/pkg":{"version":"1","license":raw}}}).to_string());
        let generated = p.json(&["generate", "."], 0);
        let c = &generated["components"][0];
        assert_eq!(c["licenses"][0]["expression"], id);
        assert!(
            c["properties"]
                .as_array()
                .unwrap()
                .iter()
                .any(|prop| prop["value"] == raw)
        );
        let sp = p.json(&["generate", ".", "--format", "spdx"], 0);
        assert_eq!(sp["packages"][1]["licenseDeclared"], id);
        assert_eq!(sp["packages"][1]["licenseComments"], raw);
    }
    p.save("doc",r#"{"bomFormat":"CycloneDX","components":[{"name":"a","licenses":[{"license":{"name":"MIT License"}}]},{"name":"b","licenses":[{"license":{"name":"MIT License extra"}}]}]}"#);
    p.run(&["doctor", "doc", "-o", "out"], 0);
    let d: Value = serde_json::from_slice(&fs::read(p.0.join("out")).unwrap()).unwrap();
    assert_eq!(d["components"][0]["licenses"][0]["license"]["id"], "MIT");
    assert_eq!(
        d["components"][1]["licenses"][0]["license"]["name"],
        "MIT License extra"
    );
}

#[test]
fn disclose_entire_batch_before_consent() {
    let p = Project::new("batch-consent");
    let rows: Vec<_> = (0..205)
        .map(|i| json!({"name":format!("n{i}"),"purl":format!("pkg:npm/n{i}@1")}))
        .collect();
    p.save(
        "bom",
        &json!({"bomFormat":"CycloneDX","components":rows}).to_string(),
    );
    let out = p.run(
        &["doctor", "bom", "--online", "--exclude", "n42", "-o", "out"],
        2,
    );
    let s = String::from_utf8(out.stderr).unwrap();
    assert!(
        s.contains("POST https://api.deps.dev/v3alpha/versionbatch")
            && s.contains("pkg:npm/n204@1")
    );
    assert!(!s.contains("n42@1") && s.contains("Excluded 1") && s.contains("cancelled"));
}

fn source_inventory(p: &Project, lock: &str, count: usize, non_registry: usize, evidence: &[&str]) {
    for fmt in ["cyclonedx", "spdx"] {
        let out = p.run(&["generate", lock, "--format", fmt], 0);
        let s = String::from_utf8(out.stdout).unwrap();
        let err = String::from_utf8(out.stderr).unwrap();
        for secret in [
            "secret-user",
            "secret-pass",
            "token=",
            "secret-query",
            "secret-fragment",
        ] {
            assert!(
                !s.contains(secret) && !err.contains(secret),
                "leaked {secret}"
            );
        }
        assert!(
            err.contains(&format!("{non_registry} non-registry")),
            "{err}"
        );
        for expected in evidence {
            assert!(s.contains(expected), "missing {expected} in {s}")
        }
        let doc: Value = serde_json::from_str(&s).unwrap();
        let sp = fmt == "spdx";
        let components = doc[if sp { "packages" } else { "components" }]
            .as_array()
            .unwrap();
        assert_eq!(components.len(), count + usize::from(sp));
        let purls: Vec<_> = components
            .iter()
            .filter(|c| c.to_string().contains("pkg:npm/"))
            .collect();
        assert_eq!(purls.len(), count - non_registry);
        assert!(purls.iter().all(|c| c["name"] == "public"));
        p.save("source.json", &s);
        let report = p.json(&["check", "source.json", "--format", "json"], 0);
        assert_eq!(report["schema_valid"], true, "{report}");
        // No consent supplied. The presence of a public row forces a prompt.
        let preview = p.run(
            &[
                "doctor",
                "source.json",
                "--ecosystem",
                "npm",
                "--online",
                "--dry-run",
            ],
            2,
        );
        let disclosure = String::from_utf8(preview.stderr).unwrap();
        assert!(disclosure.contains("pkg:npm/public@2.0.0"));
        for c in components
            .iter()
            .skip(usize::from(sp))
            .filter(|c| c["name"] != "public")
        {
            assert!(
                !disclosure.contains(&format!("pkg:npm/{}@", c["name"].as_str().unwrap())),
                "{disclosure}"
            );
        }
    }
}

#[test]
fn npm_non_registry_sources_and_credentials() {
    let p = Project::new("npm-sources");
    let entries = json!({
        "public":{"version":"2.0.0","resolved":"https://registry.npmjs.org/public/-/public-2.0.0.tgz"},
        "internal":{"version":"1.0.0","resolved":"https://secret-user:secret-pass@private.example/p.tgz?token=secret-query#secret-fragment"},
        "git-dep":{"version":"1.2.3","resolved":"git+https://secret-user:secret-pass@code.example/team/repo.git?token=secret-query#0123abc"},
        "local":{"version":"0.9.0","resolved":"file:../folder"},
        "direct":{"version":"https://secret-user:secret-pass@files.example/direct.tgz?token=secret-query"}
    });
    let mut installed = json!({"":{}});
    for (n, v) in entries.as_object().unwrap() {
        installed[format!("node_modules/{n}")] = v.clone();
    }
    for input in [
        json!({"lockfileVersion":1,"dependencies":entries}),
        json!({"lockfileVersion":3,"packages":installed}),
    ] {
        p.save("package-lock.json", &input.to_string());
        source_inventory(
            &p,
            "package-lock.json",
            5,
            4,
            &[
                "https://private.example",
                "https://code.example",
                "bomloom:path-withheld",
                "bomloom:local",
                "https://files.example",
            ],
        );
        reject_evidence(
            &p,
            "package-lock.json",
            &[
                "/p.tgz",
                "/team/repo.git",
                "0123abc",
                "../folder",
                "/direct.tgz",
            ],
        );
    }
}

#[test]
fn pnpm_non_registry_sources_and_credentials() {
    let p = Project::new("pnpm-sources");
    p.save("pnpm-lock.yaml",r#"lockfileVersion: '9.0'
importers:
  .:
    dependencies:
      public: {version: 2.0.0}
      from-file: {specifier: 'file:./lib', version: 0.9.0}
      from-git: {specifier: 'github:org/repo', version: 1.2.3}
      named: {version: 'file:./other'}
packages:
  public@2.0.0: {}
  file:./lib:
    resolution: {type: directory, directory: ./lib}
  github.com/org/repo/0123abc:
    resolution: {tarball: 'https://secret-user:secret-pass@codeload.github.com/org/repo/tar.gz/0123abc?token=secret-query'}
  named@file:./other:
    resolution: {type: directory, directory: ./other}
  private@3.2.1:
    resolution: {tarball: 'https://secret-user:secret-pass@mirror.example/private.tgz?token=secret-query#secret-fragment'}
  'extra@git+ssh://secret-user:secret-pass@code.example/team/repo.git?token=secret-query#abcdef9':
    version: 4.0.0
  unexpected: {name: kept, version: 8.0.0}
snapshots:
  public@2.0.0: {}
"#); // with the snapshots every pnpm 9 file with packages has
    source_inventory(
        &p,
        "pnpm-lock.yaml",
        7,
        6,
        &[
            "https://github.com/org/repo",
            "bomloom:path-withheld",
            "./lib",
            "./other",
            "https://mirror.example",
            "https://codeload.github.com",
            "ssh://code.example",
            "kept",
            "8.0.0",
        ],
    );
    reject_evidence(
        &p,
        "pnpm-lock.yaml",
        &[
            "/private.tgz",
            "/tar.gz/",
            "0123abc",
            "/team/repo.git",
            "abcdef9",
        ],
    );
    let out = p.run(&["generate", "pnpm-lock.yaml"], 0);
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("unknown locator")
    );
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    let rows = doc["components"].as_array().unwrap();
    for (n, v) in [
        ("from-file", "0.9.0"),
        ("from-git", "1.2.3"),
        ("extra", "4.0.0"),
    ] {
        assert!(
            rows.iter().any(|c| c["name"] == n && c["version"] == v),
            "{n}"
        );
    }
    assert!(
        rows.iter()
            .any(|c| c["name"] == "named" && c.get("version").is_none())
    );
    assert_eq!(
        doc["dependencies"][0]["dependsOn"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
}

#[test]
fn pnpm_invalid_package_shape_is_rejected() {
    let p = Project::new("pnpm-malformed");
    p.save(
        "pnpm-lock.yaml",
        "lockfileVersion: '9.0'\npackages:\n  normal@1: 42\n",
    );
    p.run(&["generate", "pnpm-lock.yaml"], 2);
}

fn reject_evidence(p: &Project, lock: &str, forbidden: &[&str]) {
    for fmt in ["cyclonedx", "spdx"] {
        let doc = p.json(&["generate", lock, "--format", fmt], 0).to_string();
        for token in forbidden {
            assert!(!doc.contains(token), "{token}");
        }
    }
}

fn clean_output(out: Output) -> String {
    let both = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    assert!(!both.contains("FAKE"), "credential in output");
    both
}

#[test]
fn source_privacy_across_readers() {
    let cases = [
        (
            "package-lock.json",
            r#"{"lockfileVersion":1,"dependencies":{"one":{"version":"1","resolved":"https://npm.fury.io/FAKE/one.tgz"}}}"#,
        ),
        (
            "npm-shrinkwrap.json",
            r#"{"lockfileVersion":2,"packages":{"":{},"node_modules/one":{"version":"1","resolved":"file:/Users/FAKE/src"}}}"#,
        ),
        (
            "package-lock.json",
            r#"{"lockfileVersion":3,"packages":{"":{},"node_modules/a":{"version":"1","resolved":"git+https://private.example/FAKE/git.git#abc1234"},"node_modules/b":{"version":"1","resolved":"file:C:\\Users\\FAKE"},"node_modules/c":{"version":"1","resolved":"file:./src/../FAKE"}}}"#,
        ),
        (
            "pnpm-lock.yaml",
            "lockfileVersion: '9.0'\npackages:\n  'https://npm.fury.io/FAKE': {}\n  'two@file:../../FAKE': {}",
        ),
        (
            "yarn.lock",
            "one@^1:\n  version \"1\"\n  resolved \"https://host.example/token;FAKE/a.tgz\"",
        ),
        (
            "yarn.lock",
            "__metadata: {version: 8}\none@^1:\n  version: '1'\n  resolution: 'one@https://host.example/FAKE/a.tgz'\nx@workspace:.:\n  resolution: 'x@workspace:.'",
        ),
        ("Cargo.lock", "[[package]]\nname='u:FAKE@host'\nversion='1'"),
        (
            "go.sum",
            "host.example/one v1.2.3?token=FAKE h1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        ),
        (
            "go.mod",
            "module example.org/mod\nrequire host.example/one v1.2.3?token=FAKE",
        ),
        (
            "poetry.lock",
            "[[package]]\nname='one'\nversion='https://user:FAKE@host.example/x'",
        ),
        (
            "uv.lock",
            "[[package]]\nname='one'\nversion='https://host.example/FAKE'",
        ),
        ("requirements.txt", "one==1?token=FAKE"),
    ];
    for (i, (lock, data)) in cases.iter().enumerate() {
        for fmt in ["cyclonedx", "spdx"] {
            let p = Project::new(&format!("source-{i}-{fmt}"));
            p.save(lock, data);
            let generated = p.run(&["generate", lock, "--format", fmt], 0);
            p.save("bom", std::str::from_utf8(&generated.stdout).unwrap());
            clean_output(generated);
            for style in ["terminal", "markdown", "json"] {
                clean_output(p.run(&["check", "bom", "--format", style], 0));
            }
            clean_output(p.run(&["doctor", "bom", "--dry-run"], 0));
            clean_output(p.run(&["doctor", "bom", "-o", "out"], 0));
            assert!(
                !fs::read_to_string(p.0.join("out"))
                    .unwrap()
                    .contains("FAKE")
            );
        }
    }
}
#[test]
fn strict_git_and_malformed_sources() {
    let p = Project::new("strict");
    for host in ["github.com", "gitlab.com", "codeberg.org", "bitbucket.org"] {
        let hash = "1234567890abcdef1234567890abcdef12345678";
        let d = json!({"lockfileVersion":1,"dependencies":{
            "good":{"version":format!("git+ssh://FAKE@{host}/team/repo.git?token=FAKE#{hash}")},
            "bad":{"version":"https://u:FAKE/pass@host.example/x.tgz"},
            "also-bad":{"version":"https://host.example:99999/FAKE"},
            "other":{"version":"git+https://private.example/team/FAKE.git#abc1234"}
        }});
        p.save("package-lock.json", &d.to_string());
        for fmt in ["cyclonedx", "spdx"] {
            let out = p.run(&["generate", "package-lock.json", "--format", fmt], 0);
            assert!(String::from_utf8_lossy(&out.stderr).contains("2 invalid"));
            let s = clean_output(out);
            assert!(s.contains(&format!("https://{host}/team/repo")) && s.contains(hash));
            assert!(!s.contains("repo.git") && !s.contains("abc1234") && !s.contains("99999"));
        }
    }
}
#[test]
fn ambiguous_pnpm_names() {
    let p = Project::new("anonymous");
    p.save("pnpm-lock.yaml","lockfileVersion: '9.0'\npackages:\n  'FAKEnoschema@x@gitlab.com:org/repo': {}\n  'ghp_FAKE@codeload.github.com/org/repo/tar.gz/a': {}\n  'alien:FAKE': {}");
    for fmt in ["cyclonedx", "spdx"] {
        let out = p.run(&["generate", "pnpm-lock.yaml", "--format", fmt], 0);
        assert!(String::from_utf8_lossy(&out.stderr).contains("3 invalid"));
        let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
        clean_output(out);
        let rows = doc[if fmt == "spdx" {
            "packages"
        } else {
            "components"
        }]
        .as_array()
        .unwrap();
        assert_eq!(rows.iter().filter(|x| x["name"] == "redacted").count(), 3);
    }
}
#[test]
fn berry_private_resolutions() {
    let p = Project::new("berry-private");
    let mut lock = String::from(
        "__metadata: {version: 8}\npublic@2:\n  resolution: 'public@npm:2.0.0'\n  version: 2.0.0\nx@workspace:.:\n  resolution: 'x@workspace:.'\n",
    );
    for (i, loc) in [
        "git+https://github.com/acme/repo.git#commit=1234567890abcdef1234567890abcdef12345678",
        "https://private.example/secret-query",
        "file:./safe::locator=secret-query",
        "link:../secret-query",
        "portal:/Users/secret-query",
    ]
    .iter()
    .enumerate()
    {
        lock.push_str(&format!(
            "private{i}@1:\n  resolution: 'private{i}@{loc}'\n  version: 1.0.0\n"
        ));
    }
    p.save("yarn.lock", &lock);
    source_inventory(
        &p,
        "yarn.lock",
        6,
        5,
        &[
            "./safe",
            "https://private.example",
            "1234567890abcdef1234567890abcdef12345678",
            "bomloom:local",
        ],
    );
}

#[test]
fn legacy_credentials_never_echo() {
    for fmt in ["cyclonedx", "spdx"] {
        let p = Project::new(&format!("legacy-{fmt}"));
        p.save(
            "package-lock.json",
            r#"{"lockfileVersion":1,"dependencies":{"one":{"version":"1"}}}"#,
        );
        let mut d = p.json(&["generate", "package-lock.json", "--format", fmt], 0);
        let encoded = "pkg:npm/one@git%2Bhttps%3A%2F%2Fuser%3AFAKE%40host.example%2Ffile";
        if fmt == "spdx" {
            let r = &mut d["packages"][1];
            r["versionInfo"] = json!("https://host.example/FAKE");
            r["externalRefs"][0]["referenceLocator"] = json!(encoded);
            r["sourceInfo"] = json!("repository=https://u:FAKE@host.example/file");
            r["downloadLocation"] = json!("https://host.example/file?access_token=FAKE");
            r["name"] = json!("git+https://host.example/FAKE");
        } else {
            let r = &mut d["components"][0];
            r["version"] = json!("https://host.example/FAKE");
            r["purl"] = json!(encoded);
            r["name"] = json!("https://host.example/FAKE");
            r["externalReferences"] = json!([{"type":"distribution","url":"https://u:FAKE@host.example/file"},{"type":"website","url":"https://host.example/?token=FAKE"}]);
        }
        p.save("old", &d.to_string());
        for style in ["json", "terminal", "markdown"] {
            let s = clean_output(p.run(&["check", "old", "--format", style], 0));
            assert!(s.to_lowercase().contains("rotate"));
        }
        for args in [
            vec!["doctor", "old", "--dry-run"],
            vec!["doctor", "old", "-o", "out"],
        ] {
            let s = clean_output(p.run(&args, 0));
            assert!(s.to_lowercase().contains("rotate") && s.contains("version"));
        }
        assert!(
            !fs::read_to_string(p.0.join("out"))
                .unwrap()
                .contains("FAKE")
        );
        let r = p.json(&["check", "out", "--format", "json"], 0);
        assert_eq!(r["schema_valid"], true);
        assert!(!r["hints"].to_string().to_lowercase().contains("rotate"));
    }
}

#[test]
fn legacy_spdx_url_in_purl_alone() {
    let p = Project::new("legacy-purl");
    p.save(
        "package-lock.json",
        r#"{"lockfileVersion":1,"dependencies":{"one":{"version":"1"}}}"#,
    );
    let mut doc = p.json(&["generate", "package-lock.json", "--format", "spdx"], 0);
    doc["packages"][1]["externalRefs"][0]["referenceLocator"] = json!("https://host.example/FAKE");
    p.save("old", &doc.to_string());
    let report = clean_output(p.run(&["check", "old", "--format", "json"], 0));
    assert!(!report.to_lowercase().contains("rotate") && report.contains("referenceLocator"));
    clean_output(p.run(&["doctor", "old", "--ecosystem", "npm", "-o", "out"], 0));
    let out = fs::read_to_string(p.0.join("out")).unwrap();
    assert!(!out.contains("FAKE") && !out.contains("pkg:npm/one"));
    assert!(out.contains("https://host.example"));
    doc["packages"][1]["externalRefs"][0]["referenceLocator"] =
        json!("https://user:FAKE@host.example/file");
    p.save("password", &doc.to_string());
    for args in [
        vec!["check", "password"],
        vec!["doctor", "password", "--dry-run"],
    ] {
        assert!(
            clean_output(p.run(&args, 0))
                .to_lowercase()
                .contains("rotate")
        );
    }
}

#[test]
fn boot_exclusion_travels_with_inventory() {
    let p = Project::new("boot-evidence");
    p.save(
        "pnpm-lock.yaml",
        r#"lockfileVersion: '9.0'
importers: {'.': {configDependencies: {helper: '1'}}}
packages: {'helper@1': {}}
snapshots: {}
---
lockfileVersion: '9.0'
importers: {'.': {}}
packages: {'app@1': {}}
snapshots: {}
"#,
    );
    for fmt in ["cyclonedx", "spdx"] {
        let doc = p.json(&["generate", ".", "--format", fmt], 0);
        let s = doc.to_string();
        assert!(
            s.contains("bomloom:skipped") && s.contains("pnpm-boot:1") && !s.contains("helper")
        );
    }
}

fn baseline(p: &Project, fmt: &str) -> Value {
    p.save(
        "package-lock.json",
        r#"{"lockfileVersion":1,"dependencies":{"one":{"version":"1.0.0"}}}"#,
    );
    p.json(&["generate", "package-lock.json", "--format", fmt], 0)
}
fn dependency<'a>(doc: &'a mut Value, fmt: &str) -> &'a mut Value {
    if fmt == "spdx" {
        &mut doc["packages"][1]
    } else {
        &mut doc["components"][0]
    }
}
#[test]
fn honest_urls_round_trip() {
    for fmt in ["cyclonedx", "spdx"] {
        let p = Project::new(&format!("honest-{fmt}"));
        let mut d = baseline(&p, fmt);
        let mut rows = vec![];
        for (i, purl) in [
            "pkg:maven/org.x/c3@1.0.0?repository_url=https://repo.corp.example/maven2",
            "pkg:npm/c4@1.0.0?vcs_url=git%2Bhttps%3A%2F%2Fgithub.com%2Fo%2Fr.git",
            "pkg:npm/c5@1.0.0?download_url=http://localhost:4873/@scope/c6/-/c6-1.0.0.tgz",
        ]
        .iter()
        .enumerate()
        {
            let mut r = dependency(&mut d, fmt).clone();
            r["description"] = json!("Mail maintainer: https://user@example.org");
            if fmt == "spdx" {
                r["SPDXID"] = json!(format!("SPDXRef-{}", i + 1));
                r["downloadLocation"] = json!("git+ssh://git@github.com/o/a.git");
                r["externalRefs"][0]["referenceLocator"] = json!(purl);
                r["licenseComments"] = json!("SEE LICENSE IN https://example.org/l");
                r["homepage"] = json!("https://example.org/repo");
            } else {
                r["bom-ref"] = json!(format!("SPDXRef-{}", i + 1));
                r["purl"] = json!(purl);
                r["licenses"] =
                    json!([{"license":{"name":"SEE LICENSE IN https://example.org/l"}}]);
                r["externalReferences"] = json!([{"type":"distribution","url":"http://localhost:4873/@scope/c6/-/c6-1.0.0.tgz"},{"type":"vcs","url":"ssh://git@github.com/org/repo.git"}]);
            }
            rows.push(r)
        }
        let field = if fmt == "spdx" {
            "packages"
        } else {
            "components"
        };
        d[field].as_array_mut().unwrap().pop();
        d[field].as_array_mut().unwrap().extend(rows);
        p.save("in", &d.to_string());
        let report = p.json(&["check", "in", "--format", "json"], 0);
        assert!(
            report["schema_valid"] == true && !report["hints"].to_string().contains("Security"),
            "{report}"
        );
        let preview = p.run(&["doctor", "in", "--dry-run"], 0);
        assert!(preview.stderr.is_empty() && preview.stdout.is_empty());
        p.run(&["doctor", "in", "-o", "out"], 0);
        let out: Value = serde_json::from_slice(&fs::read(p.0.join("out")).unwrap()).unwrap();
        assert_eq!(out, d);
    }
}
#[test]
fn credential_repairs_keep_url_context() {
    for fmt in ["cyclonedx", "spdx"] {
        for (i, (bad, clean)) in [
            (
                "https://u:FAKE@host.example/a?color=blue&access_token=FAKE&n=2#part",
                "https://host.example/a?color=blue&n=2#part",
            ),
            (
                "https://FAKE@host.example/a?api_key=FAKE",
                "https://host.example/a",
            ),
            (
                "ssh://git:FAKE@host.example/a?client_secret=FAKE&ok=1",
                "ssh://git@host.example/a?ok=1",
            ),
            (
                "https://host.example/a?auth=FAKE&password=FAKE&signature=FAKE",
                "https://host.example/a",
            ),
        ]
        .iter()
        .enumerate()
        {
            let p = Project::new(&format!("certain-{fmt}-{i}"));
            let mut d = baseline(&p, fmt);
            let r = dependency(&mut d, fmt);
            let field = if fmt == "spdx" {
                r["downloadLocation"] = json!(bad);
                "downloadLocation"
            } else {
                r["externalReferences"] = json!([{"type":"vcs","url":bad}]);
                "url"
            };
            p.save("in", &d.to_string());
            let check = clean_output(p.run(&["check", "in"], 0));
            assert!(check.contains(field) && check.to_lowercase().contains("rotate"));
            let diff = clean_output(p.run(&["doctor", "in", "--dry-run"], 0));
            assert!(
                diff.contains(field)
                    && diff.contains("***")
                    && diff.contains("host.example/a")
                    && diff.to_lowercase().contains("rotate"),
                "{diff}"
            );
            clean_output(p.run(&["doctor", "in", "-o", "out"], 0));
            let out = fs::read_to_string(p.0.join("out")).unwrap();
            assert!(out.contains(clean) && !out.contains("FAKE"), "{out}");
        }
    }
}
#[test]
fn possible_random_urls_review_only() {
    for (i, link) in [
        "https://a87f41b36c8f49cb877917f9.example.org/a",
        "https://example.org/x/vPr2M4Z9pLaE16kJ5YwD9fAz/x",
    ]
    .iter()
    .enumerate()
    {
        let p = Project::new(&format!("review-{i}"));
        let mut d = baseline(&p, "spdx");
        d["packages"][1]["downloadLocation"] = json!(link);
        p.save("in", &d.to_string());
        for cmd in [vec!["check", "in"], vec!["doctor", "in", "-o", "out"]] {
            let s = clean_output(p.run(&cmd, 0)).to_ascii_lowercase();
            assert!(
                s.contains("review")
                    && s.contains("downloadlocation")
                    && !s.contains("rotate")
                    && !s.contains("credential")
                    && !s.contains(link)
            );
        }
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(p.0.join("out")).unwrap()).unwrap(),
            d
        );
    }
}
#[test]
fn private_origins_are_not_disclosed() {
    let cases = [
        (
            "package-lock.json",
            r#"{"lockfileVersion":3,"packages":{"":{},"packages/priv":{"name":"priv","version":"1"},"node_modules/public":{"version":"1"}}}"#,
            "npm",
            1,
        ),
        (
            "Cargo.lock",
            "[[package]]\nname='priv'\nversion='1'\nsource='git+https://gitlab.com/group/priv.git'\n[[package]]\nname='alt'\nversion='2'\nsource='sparse+https://example.org/index/'\n[[package]]\nname='local'\nversion='3'\n[[package]]\nname='public'\nversion='1'\nsource='sparse+https://index.crates.io/'",
            "cargo",
            3,
        ),
        (
            "uv.lock",
            "[[package]]\nname='priv'\nversion='1'\nsource={git='https://gitlab.com/group/priv.git'}\n[[package]]\nname='alt'\nversion='2'\nsource={registry='https://private.example/simple'}\n[[package]]\nname='local'\nversion='3'\nsource={url='https://example.org/x'}\n[[package]]\nname='public'\nversion='1'\nsource={registry='https://pypi.org/simple'}",
            "pypi",
            3,
        ),
        (
            "poetry.lock",
            "[[package]]\nname='priv'\nversion='1'\n[package.source]\ntype='legacy'\nurl='https://private.example/simple'\n[[package]]\nname='alt'\nversion='2'\n[package.source]\ntype='git'\nurl='https://gitlab.com/team/alt.git'\n[[package]]\nname='public'\nversion='1'",
            "pypi",
            2,
        ),
        (
            "go.mod",
            "module app\nrequire (\n example.org/priv v1.0.0\n example.org/alt v1.0.0\n example.org/public v1.0.0\n)\nreplace example.org/priv => ../priv\nreplace (\n example.org/alt v1.0.0 => git.corp.example/alt v1.1.0\n)",
            "golang",
            2,
        ),
    ];
    for (i, (lock, data, eco, n)) in cases.iter().enumerate() {
        for fmt in ["cyclonedx", "spdx"] {
            let p = Project::new(&format!("private-{i}-{fmt}"));
            p.save(lock, data);
            let d = p.json(&["generate", lock, "--format", fmt], 0);
            let s = d.to_string();
            assert_eq!(s.matches("non-registry").count(), *n, "{lock}");
            assert_eq!(s.matches("pkg:").count(), 1);
            p.save("bom", &s);
            let disclosure = clean_output(p.run(
                &["doctor", "bom", "--dry-run", "--online", "--ecosystem", eco],
                2,
            ));
            assert!(
                disclosure.contains("public@")
                    && !disclosure.contains("priv@")
                    && !disclosure.contains("alt@")
                    && !disclosure.contains("local@")
            );
        }
    }
}
#[test]
fn gitlab_subgroups_and_random_labels() {
    let p = Project::new("gitlab");
    let hash = "1234567890abcdef1234567890abcdef12345678";
    p.save(
        "package-lock.json",
        &json!({"lockfileVersion":1,"dependencies":{
            "one":{"version":format!("git+https://gitlab.com/group/sub/nested/repo.git#{hash}")},
            "two":{"version":"git+https://gitlab.com/group/vPr2M4Z9pLaE16kJ5YwD9fAz/repo.git"},
            "three":{"version":"https://a87f41b36c8f49cb877917f9.npm.example/a"},
            "four":{"version":"git+https://github.com/group/repo/extra.git"},
        }})
        .to_string(),
    );
    for fmt in ["cyclonedx", "spdx"] {
        let d = p.json(&["generate", ".", "--format", fmt], 0).to_string();
        assert!(d.contains("https://gitlab.com/group/sub/nested/repo") && d.contains(hash));
        assert!(d.contains("https://npm.example") && !d.contains("a87f41b36c8f49cb877917f9"));
        assert!(d.contains("https://github.com/group/repo") && !d.contains("extra.git"));
        assert!(!d.contains("vPr2M4Z9pLaE16kJ5YwD9fAz"));
    }
}
#[test]
fn berry_patches_require_exact_registry_identity() {
    let p = Project::new("patches");
    let mut lock =
        String::from("__metadata: {version: 8}\nx@workspace:.:\n  resolution: 'x@workspace:.'\n");
    for (i, inner) in [
        "p0@npm%3A1.2.3",
        "other@npm%3A1.2.3",
        "p2@file:./x",
        "p3@patch:p3@npm%3A1.2.3",
        "p4@git+https://example.org/repo",
        "p5@npm%3A1.2.4",
    ]
    .iter()
    .enumerate()
    {
        lock.push_str(&format!("p{i}@1:\n  version: 1.2.3\n  resolution: 'p{i}@patch:{inner}#./FAKE.patch::hash=FAKE'\n"));
    }
    p.save("yarn.lock", &lock);
    for fmt in ["cyclonedx", "spdx"] {
        let doc = p.json(&["generate", ".", "--format", fmt], 0).to_string();
        assert!(doc.contains("pkg:npm/p0@1.2.3") && doc.contains("bomloom:patched"));
        assert_eq!(doc.matches("pkg:npm/").count(), 1);
        assert!(!doc.contains("FAKE"));
    }
}

#[test]
fn keep_purl_subpath_and_safe_signed_url_parameters() {
    let p = Project::new("signed");
    let mut d = baseline(&p, "cyclonedx");
    let row = dependency(&mut d, "cyclonedx");
    row["purl"] =
        json!("pkg:npm/one@1?repository_url=https%3A%2F%2Fexample.org%2Fpub&secret=FAKE#src/main");
    row["externalReferences"] = json!([{"type":"distribution","url":"https://host.example/path?X-Amz-Algorithm=AWS4&X-Amz-Credential=FAKE&X-Amz-Signature=FAKE&X-Amz-Security-Token=FAKE#part"}]);
    p.save("in", &d.to_string());
    clean_output(p.run(&["doctor", "in", "--dry-run"], 0));
    clean_output(p.run(&["doctor", "in", "-o", "out"], 0));
    let out = fs::read_to_string(p.0.join("out")).unwrap();
    assert!(out.contains("pkg:npm/one@1?repository_url=https%3A%2F%2Fexample.org%2Fpub#src/main"));
    assert!(out.contains("https://host.example/path?X-Amz-Algorithm=AWS4#part"));
    assert!(!out.contains("FAKE"));
}

#[test]
fn ecosystem_hint_must_not_publish_spdx_workspace_root() {
    let p = Project::new("workspace-root");
    p.save("package-lock.json",r#"{"name":"private-root","version":"1.0.0","lockfileVersion":3,"packages":{"packages/abc":{"name":"private-member","version":"1.0.0"}}}"#);
    let doc = p.json(&["generate", ".", "--format", "spdx"], 0);
    p.save("bom", &doc.to_string());
    let out = p.run(
        &[
            "doctor",
            "bom",
            "--ecosystem",
            "npm",
            "--online",
            "--dry-run",
        ],
        0,
    );
    let s = clean_output(out);
    assert!(!s.contains("pkg:npm/") && s.contains("No eligible packages"));
}

#[test]
fn npm_v1_alias_is_the_real_package() {
    // npm 11 `--lockfile-version 1` output for "strw": "npm:string-width@4.2.3"
    let p = Project::new("v1-alias");
    p.save("package-lock.json", r#"{"name":"app","version":"1.0.0","lockfileVersion":1,"requires":true,"dependencies":{"strw":{"version":"npm:string-width@4.2.3","resolved":"https://registry.npmjs.org/string-width/-/string-width-4.2.3.tgz","integrity":"sha512-wKyQRQpjJ0sIp62ErSZdGsjMJWsap5oRNihHhu6G7JVO/9jIB6UyevL+tXuOqrng8j/cxKTWyWUwvSTriiZz/g=="}}}"#);
    let out = p.run(&["generate", "package-lock.json", "--timestamp", DATE], 0);
    assert!(
        out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let d: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(d["components"][0]["purl"], "pkg:npm/string-width@4.2.3");
    assert_eq!(d["components"].as_array().unwrap().len(), 1);
    assert_eq!(
        d["dependencies"][0]["dependsOn"][0],
        d["components"][0]["bom-ref"]
    );
}
#[test]
fn berry_archive_url_keeps_private_registries_out_of_purls() {
    let lock = |host: &str| {
        format!(
            "__metadata:\n  version: 8\n\"left-pad@npm:1.3.0\":\n  version: 1.3.0\n  resolution: \"left-pad@npm:1.3.0::__archiveUrl=https%3A%2F%2F{host}%2Fleft-pad%2F-%2Fleft-pad-1.3.0.tgz\"\n\"x@workspace:.\":\n  resolution: \"x@workspace:.\"\n"
        )
    };
    let p = Project::new("berry-archive-private");
    p.save("yarn.lock", &lock("npm.example.com"));
    let d = p
        .json(&["generate", "yarn.lock", "--timestamp", DATE], 0)
        .to_string();
    assert!(
        !d.contains("pkg:npm/left-pad") && d.contains("non-registry"),
        "{d}"
    );
    let p = Project::new("berry-archive-public");
    p.save("yarn.lock", &lock("registry.npmjs.org"));
    let d = p
        .json(&["generate", "yarn.lock", "--timestamp", DATE], 0)
        .to_string();
    assert!(
        d.contains("pkg:npm/left-pad@1.3.0") && !d.contains("non-registry"),
        "{d}"
    );
}
#[test]
fn older_pnpm_lockfiles_name_the_pnpm_to_use() {
    for v in ["5.4", "'6.0'"] {
        let p = Project::new(&format!("pnpm-{}", v.trim_matches('\'')));
        p.save(
            "pnpm-lock.yaml",
            &format!("lockfileVersion: {v}\npackages:\n  /minimatch/3.0.4: {{}}\n"),
        );
        let err =
            String::from_utf8_lossy(&p.run(&["generate", "pnpm-lock.yaml"], 2).stderr).into_owned();
        assert!(err.contains("pnpm 9 or later"), "{err}");
    }
}
#[test]
fn pnpm_registry_field_keeps_a_private_package_out_of_purls() {
    let p = Project::new("pnpm-registry-field");
    p.save("pnpm-lock.yaml", "lockfileVersion: '9.0'\npackages:\n  secret@1.0.0:\n    resolution: {integrity: sha512-AA, registry: 'https://npm.acme.example/'}\n  left-pad@1.3.0:\n    resolution: {integrity: sha512-AA, registry: 'https://registry.npmjs.org/'}\n");
    let d = p
        .json(&["generate", "pnpm-lock.yaml", "--timestamp", DATE], 0)
        .to_string();
    assert!(
        !d.contains("pkg:npm/secret") && d.contains("pkg:npm/left-pad@1.3.0"),
        "{d}"
    );
}
#[test]
fn cut_lockfiles_are_refused() {
    for (file, text, missing) in [
        (
            "pnpm-lock.yaml",
            "lockfileVersion: '9.0'\nimporters:\n  .:\n    dependencies:\n      left-pad: {specifier: 1.3.0, version: 1.3.0}\n      lodash: {specifier: 4.17.20, version: 4.17.20}\npackages:\n  left-pad@1.3.0: {}\nsnapshots:\n  left-pad@1.3.0: {}\n",
            "lodash 4.17.20",
        ),
        (
            "yarn.lock",
            "__metadata:\n  version: 8\n\"app@workspace:.\":\n  version: 0.0.0-use.local\n  resolution: \"app@workspace:.\"\n  dependencies:\n    lodash: \"npm:4.17.20\"\n",
            "lodash",
        ),
        (
            "yarn.lock",
            "# yarn lockfile v1\n\nbrace-expansion@^1.1.7:\n  version \"1.1.11\"\n  dependencies:\n    balanced-match \"^1.0.0\"\n",
            "balanced-match",
        ),
    ] {
        let p = Project::new(&format!("cut-{}", missing.split(' ').next().unwrap()));
        p.save(file, text);
        let err = String::from_utf8_lossy(&p.run(&["generate", file], 2).stderr).into_owned();
        assert!(err.contains(missing) && err.contains("cut short"), "{err}");
    }
}
#[test]
fn cut_lockfiles_without_their_mark_or_entries_are_refused() {
    // an SBOM claims to be complete, so bomloom refuses a cut file and names what is missing
    for (file, text, needle) in [
        (
            "Cargo.lock",
            "version = 4\n[[package]]\nname = 'app'\nversion = '0.1.0'\ndependencies = ['serde']\n",
            "serde",
        ),
        (
            "Cargo.lock",
            "version = 4\n[[package]]\nname = 'serde'\nversion = '1.0.0'\nsource = 'registry+https://github.com/rust-lang/crates.io-index'\n",
            "own crates",
        ),
        (
            "yarn.lock",
            "__metadata:\n  version: 6\n\"a@npm:^1.0.0\":\n  version: 1.0.0\n  resolution: \"a@npm:1.0.0\"\n\"x@workspace:.\":\n  version: 0.0.0-use.local\n  resolution: \"x@workspace:.\"\n  dependencies:\n    a: ^1.0.0\n    lodash: 4.17.20\n",
            "lodash",
        ),
        (
            "yarn.lock",
            "__metadata:\n  version: 8\n\"a@npm:^1.0.0\":\n  version: 1.0.0\n  resolution: \"a@npm:1.0.0\"\n",
            "workspace",
        ),
        (
            "pnpm-lock.yaml",
            "lockfileVersion: '9.0'\nimporters:\n  .:\n    dependencies:\n      a: {specifier: ^1.0.0, version: 1.0.0}\npackages:\n  a@1.0.0: {}\n",
            "snapshots",
        ),
        (
            "pnpm-lock.yaml",
            "lockfileVersion: '9.0'\nimporters:\n  .:\n    dependencies:\n      a: {specifier: ^1.0.0, version: 1.0.0}\npackages:\n  a@1.0.0: {}\nsnapshots:\n  a@1.0.0:\n    dependencies:\n      lodash: 4.17.20\n",
            "lodash 4.17.20",
        ),
    ] {
        let p = Project::new(&format!("cut-{}-{needle}", file.replace('.', "-")).replace(' ', "-"));
        p.save(file, text);
        let err = String::from_utf8_lossy(&p.run(&["generate", file], 2).stderr).into_owned();
        assert!(err.contains(needle) && err.contains("cut short"), "{err}");
    }
}
#[test]
fn online_doctor_reads_addresses_as_real_tools_write_them() {
    // Syft writes the crates.io index and the package.json repository as the download
    // address; they prove no private registry. npm.pkg.github.com and a second private address do.
    let p = Project::new("doctor-addresses");
    let row = |name: &str, purl: &str, urls: &[&str]| json!({"type":"library","bom-ref":name,"name":name,"version":"1.0.0","purl":purl,"externalReferences":urls.iter().map(|u| json!({"type":"distribution","url":u})).collect::<Vec<_>>()});
    let doc = json!({"bomFormat":"CycloneDX","specVersion":"1.6","version":1,"components":[
        row("crate", "pkg:cargo/crate@1.0.0", &["https://github.com/rust-lang/crates.io-index"]),
        row("installed", "pkg:npm/installed@1.0.0", &["git@github.com:o/installed.git"]),
        row("ghpkg", "pkg:npm/ghpkg@1.0.0", &["https://npm.pkg.github.com/download/ghpkg/1.0.0/abc"]),
        row("second", "pkg:npm/second@1.0.0", &["https://registry.npmjs.org/second/-/second-1.0.0.tgz", "https://npm.acme.example/second.tgz"]),
        json!({"type":"library","bom-ref":"stdlib","name":"stdlib","version":"go1.27.5","purl":"pkg:golang/stdlib@1.27.5"}),
    ]});
    p.save("bom.json", &doc.to_string());
    // a dry run that has packages to offer asks first and ends with 2
    let s = clean_output(p.run(&["doctor", "bom.json", "--dry-run", "--online"], 2));
    assert!(
        s.contains("pkg:cargo/crate@1.0.0 ->")
            && s.contains("pkg:npm/installed@1.0.0 ->")
            && s.contains("pkg:golang/stdlib@1.27.5 ->")
            && !s.contains("ghpkg@1.0.0")
            && !s.contains("second@1.0.0"),
        "{s}"
    );
}
#[test]
fn online_doctor_skips_registries_on_source_hosts() {
    // GitLab and Codeberg serve package registries on the same host
    let p = Project::new("doctor-source-hosts");
    let row = |name: &str, url: &str| json!({"type":"library","bom-ref":name,"name":name,"version":"1.0.0","purl":format!("pkg:npm/{name}@1.0.0"),"externalReferences":[{"type":"distribution","url":url}]});
    let doc = json!({"bomFormat":"CycloneDX","specVersion":"1.6","version":1,"components":[
        row("repo", "https://gitlab.com/acme/repo.git"),
        row("glproj", "https://gitlab.com/api/v4/projects/42/packages/npm/glproj/-/glproj-1.0.0.tgz"),
        row("cbpkg", "https://codeberg.org/api/packages/acme/npm/cbpkg/-/1.0.0/cbpkg-1.0.0.tgz"),
    ]});
    p.save("bom.json", &doc.to_string());
    let s = clean_output(p.run(&["doctor", "bom.json", "--dry-run", "--online"], 2));
    assert!(
        s.contains("pkg:npm/repo@1.0.0 ->")
            && !s.contains("glproj@1.0.0")
            && !s.contains("cbpkg@1.0.0"),
        "{s}"
    );
}
#[test]
fn package_lock_without_an_entry_is_refused() {
    // as the other lockfiles, since an SBOM claims to be complete
    for (text, needle) in [
        (
            r#"{"lockfileVersion":3,"packages":{"":{"dependencies":{"lodash":"4.17.20"}}}}"#,
            "lodash",
        ),
        (
            r#"{"lockfileVersion":1,"dependencies":{"a":{"version":"1.0.0","requires":{"b":"1"}}}}"#,
            "requires b",
        ),
        (
            r#"{"lockfileVersion":3,"packages":{"node_modules/a":{"version":"1.0.0"}}}"#,
            "project itself",
        ),
    ] {
        let p = Project::new(&format!("npm-cut-{}", needle.replace(' ', "-")));
        p.save("package-lock.json", text);
        let err = String::from_utf8_lossy(&p.run(&["generate", "package-lock.json"], 2).stderr)
            .into_owned();
        assert!(err.contains(needle), "{err}");
    }
}
#[test]
fn private_addresses_hold_everywhere() {
    // a package-lock name with a private address in one place has no public purl where it has none
    let p = Project::new("npm-private-everywhere");
    p.save("package-lock.json", r#"{"name":"x","version":"1.0.0","lockfileVersion":3,"packages":{"":{},"node_modules/@acme/s":{"version":"1.0.0","resolved":"https://npm.acme.example/s-1.0.0.tgz"},"node_modules/a/node_modules/@acme/s":{"version":"1.0.0"},"node_modules/a":{"version":"1.0.0"}}}"#);
    let d = p
        .json(&["generate", "package-lock.json", "--timestamp", DATE], 0)
        .to_string();
    assert!(!d.contains("pkg:npm/%40acme/s"), "{d}");
    // an empty archive address is still an address
    let p = Project::new("berry-empty-archive");
    p.save("yarn.lock", "__metadata:\n  version: 8\n\"s@npm:1.0.0\":\n  version: 1.0.0\n  resolution: \"s@npm:1.0.0::__archiveUrl=\"\n\"x@workspace:.\":\n  resolution: \"x@workspace:.\"\n");
    let d = p
        .json(&["generate", "yarn.lock", "--timestamp", DATE], 0)
        .to_string();
    assert!(!d.contains("pkg:npm/s@"), "{d}");
    // doctor --online does not offer an SBOM component whose download address is private
    let p = Project::new("sbom-private-download");
    p.save("bom.json", r#"{"bomFormat":"CycloneDX","specVersion":"1.6","version":1,"components":[{"type":"library","bom-ref":"a","name":"@acme/secret","version":"1.0.0","purl":"pkg:npm/%40acme/secret@1.0.0","externalReferences":[{"type":"distribution","url":"https://npm.acme.example/s.tgz"}]}]}"#);
    let s = clean_output(p.run(
        &[
            "doctor",
            "bom.json",
            "--dry-run",
            "--online",
            "--ecosystem",
            "npm",
        ],
        0,
    ));
    assert!(
        s.contains("No eligible packages") && !s.contains("secret@1.0.0"),
        "{s}"
    );
}
#[test]
fn online_doctor_skips_a_version_that_disagrees_with_its_purl() {
    let p = Project::new("version-mismatch");
    p.save("bom.json", r#"{"bomFormat":"CycloneDX","specVersion":"1.6","version":1,"components":[{"type":"library","bom-ref":"a","name":"lodash","version":"4.17.20","purl":"pkg:npm/lodash@4.17.21"}]}"#);
    let s = clean_output(p.run(
        &[
            "doctor",
            "bom.json",
            "--dry-run",
            "--online",
            "--ecosystem",
            "npm",
        ],
        0,
    ));
    assert!(
        s.contains("No eligible packages") && !s.contains("lodash@4.17.21"),
        "{s}"
    );
}
#[test]
fn wrapped_patch_does_not_inherit_lock_integrity() {
    let p = Project::new("patch-integrity");
    p.save("yarn.lock","__metadata: {version: 8}\none@^1:\n  version: 1.0.0\n  resolution: 'one@patch:one@npm%3A1.0.0#./ABC.patch'\n  integrity: 'sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA='\nx@workspace:.:\n  resolution: 'x@workspace:.'");
    for fmt in ["cyclonedx", "spdx"] {
        let doc = p.json(&["generate", ".", "--format", fmt], 0).to_string();
        assert!(
            doc.contains("bomloom:patched")
                && !doc.contains("hashes")
                && !doc.contains("checksums")
        );
    }
}
