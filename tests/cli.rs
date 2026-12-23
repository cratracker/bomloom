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
            "__metadata:\n  version: 8\n\"one@npm:^2\":\n  resolution: \"one@npm:2.0.0\"\n  version: 2.0.0",
            "pkg:npm/one@2.0.0",
        ),
        (
            "Cargo.toml",
            "[package]\nname='loom'\nversion='1'\n[dependencies]\none='2'",
            "Cargo.lock",
            "[[package]]\nname='loom'\nversion='1'\ndependencies=['one']\n[[package]]\nname='one'\nversion='2.0.0'",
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
        assert!(s.contains("pkg:npm/%40ex/a@2"));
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
        p.save("package-lock.json", &json!({"name":"loom","version":"1","lockfileVersion":3,"packages":{"node_modules/pkg":{"version":"2","license":name}}}).to_string());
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
