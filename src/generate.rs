use super::*;
use render::{Graph, Package, hash, normalize, purl};
mod node;
mod other;
const LOCKS: &[&str] = &[
    "package-lock.json",
    "npm-shrinkwrap.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "Cargo.lock",
    "go.sum",
    "go.mod",
    "poetry.lock",
    "uv.lock",
    "requirements.txt",
];
fn manifest(lock: &str) -> &'static str {
    match lock {
        "Cargo.lock" | "Cargo.toml" => "Cargo.toml",
        "go.mod" | "go.sum" => "go.mod",
        "poetry.lock" | "uv.lock" | "requirements.txt" | "pyproject.toml" => "pyproject.toml",
        _ => "package.json",
    }
}
fn discover(dir: &Path, depth: u8, left: &mut usize, paths: &mut Vec<PathBuf>) -> Result<()> {
    if depth > 32 {
        return Err("directory depth exceeds 32".into());
    }
    for entry in fs::read_dir(dir).map_err(err)? {
        *left = left.checked_sub(1).ok_or("too many directory entries")?;
        let e = entry.map_err(err)?;
        let ty = e.file_type().map_err(err)?;
        let name = e.file_name();
        let n = name.to_str().unwrap_or("");
        if ty.is_dir()
            && !matches!(
                n,
                ".git"
                    | ".github"
                    | ".svn"
                    | ".hg"
                    | "node_modules"
                    | ".venv"
                    | ".yarn"
                    | "target"
                    | "vendor"
            )
        {
            discover(&e.path(), depth + 1, left, paths)?
        }
        if ty.is_file() && LOCKS.contains(&n) {
            if paths.len() >= 256 {
                return Err("too many inputs".into());
            }
            paths.push(e.path())
        }
    }
    Ok(())
}
fn data(path: &Path, left: &mut usize) -> Result<String> {
    let s = read(path, MAX.min(*left))?;
    *left -= s.len();
    Ok(s)
}
fn toml_doc(s: &str) -> Result<Value> {
    toml::from_str(s).map_err(|_| "invalid TOML".into())
}
fn choose<'a>(items: &[&'a Value]) -> &'a str {
    items
        .iter()
        .map(|x| text(x))
        .find(|x| !x.is_empty())
        .unwrap_or("")
}
fn meta(p: &mut Package, v: &Value) {
    if let Some(raw) = [&v["license"], &v["license"]["type"], &v["license"]["text"]]
        .into_iter()
        .filter_map(Value::as_str)
        .find(|s| !s.trim().is_empty())
    {
        p.license = raw.into()
    }
    let s = choose(&[&v["supplier"]["name"], &v["supplier"]]);
    if !s.is_empty() {
        p.supplier = s.into()
    }
}
fn validate(x: &str) -> Result<()> {
    if x.len() > 512 || x.chars().any(|c| c.is_control()) {
        return Err("invalid or oversized identity".into());
    }
    Ok(())
}
pub fn generate(a: &Args) -> Result<Value> {
    let mut files = vec![];
    let dir = a.path.symlink_metadata().map_err(err)?.is_dir();
    if dir {
        discover(&a.path, 0, &mut 100_000, &mut files)?
    } else {
        let name = a
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("expected file name")?;
        if LOCKS.contains(&name) {
            files.push(a.path.clone())
        } else {
            for lock in LOCKS {
                if manifest(lock) == name && a.path.with_file_name(lock).is_file() {
                    files.push(a.path.with_file_name(lock))
                }
            }
        }
    }
    // Without a lock, accept only literal pins in the selected project's manifest.
    if files.is_empty() {
        for name in ["package.json", "Cargo.toml", "pyproject.toml"] {
            let path = if dir {
                a.path.join(name)
            } else {
                a.path.clone()
            };
            if path.file_name().and_then(|n| n.to_str()) == Some(name) && path.is_file() {
                files.push(path)
            }
        }
    }
    files.sort_by_key(|p| (p.components().count(), p.clone()));
    let mut remaining = MAX * 2;
    let mut g = Graph::default();
    for path in &files {
        let lock = path
            .file_name()
            .and_then(|x| x.to_str())
            .ok_or("invalid path")?;
        if lock == "go.sum" && files.contains(&path.with_file_name("go.mod")) {
            continue;
        }
        let mut s = data(path, &mut remaining)?;
        let mpath = path.with_file_name(manifest(lock));
        let m = if mpath.try_exists().map_err(err)? {
            let ms = if mpath == *path {
                s.clone()
            } else {
                data(&mpath, &mut remaining)?
            };
            match manifest(lock) {
                "package.json" => parse(&ms)?,
                "go.mod" => json!({"module":ms}),
                _ => toml_doc(&ms)?,
            }
        } else {
            Value::Null
        };
        if lock == "go.mod" {
            let sum = path.with_file_name("go.sum");
            s = if sum.try_exists().map_err(err)? {
                data(&sum, &mut remaining)?
            } else {
                String::new()
            }
        }
        let mut project = Project::default();
        match lock {
            "package.json" => node::manifest_only(&mut project, &m)?,
            "Cargo.toml" | "pyproject.toml" => other::manifest_only(&mut project, &m, lock)?,
            "package-lock.json" | "npm-shrinkwrap.json" => node::npm(&mut project, &parse(&s)?)?,
            "pnpm-lock.yaml" => node::pnpm(&mut project, &s)?,
            "yarn.lock" => node::yarn(&mut project, &s)?,
            "Cargo.lock" => other::cargo(&mut project, &toml_doc(&s)?, &m)?,
            "go.mod" | "go.sum" => other::go(&mut project, &s, text(&m["module"]))?,
            "requirements.txt" => other::requirements(&mut project, &s)?,
            _ => other::python(&mut project, &toml_doc(&s)?, &m)?,
        }
        let root = match manifest(lock) {
            "package.json" => {
                node::groups(&mut project, "", &m)?;
                &m
            }
            "Cargo.toml" => &m["package"],
            "pyproject.toml" if m["project"].is_object() => &m["project"],
            "pyproject.toml" => &m["tool"]["poetry"],
            _ => &Value::Null,
        };
        if !text(&root["name"]).is_empty() {
            project.root.name = text(&root["name"]).into()
        }
        if !text(&root["version"]).is_empty() {
            project.root.version = text(&root["version"]).into()
        }
        meta(&mut project.root, root);
        project.finish(&mut g)?;
    }
    if !a.name.is_empty() {
        g.root.name = a.name.clone()
    }
    if g.root.name.is_empty() {
        g.root.name = "project".into()
    }
    if !a.version.is_empty() {
        g.root.version = a.version.clone()
    }
    validate(&g.root.name)?;
    validate(&g.root.version)?;
    g.output(a)
}

// Resolve lock-specific selectors within each project before combining inventories.
// Ambiguous selectors have no target. Never guess which locked version is in use.
#[derive(Default)]
struct Project {
    root: Package,
    pkgs: BTreeMap<String, Package>,
    selectors: BTreeMap<String, Option<String>>,
    pending: Vec<(String, String, String, bool)>,
    bytes: usize,
}
impl Project {
    fn charge(&mut self, n: usize) -> Result<()> {
        self.bytes += n;
        if self.bytes > 64 * 1024 * 1024 || self.pkgs.len() > LIMIT || self.pending.len() > 200_000
        {
            return Err("inventory or graph limit exceeded".into());
        }
        Ok(())
    }
    fn alias(&mut self, key: &str, url: &str) -> Result<()> {
        self.charge(key.len() + url.len())?;
        self.selectors
            .entry(key.to_string())
            .and_modify(|v| {
                if v.as_deref() != Some(url) {
                    *v = None
                }
            })
            .or_insert_with(|| Some(url.into()));
        Ok(())
    }
    fn add(&mut self, eco: &str, n: &str, v: &str, e: &Value) -> Result<String> {
        validate(n)?;
        validate(v)?;
        if n.is_empty() || n.contains("://") || n.contains(['\\', '?', '#']) {
            return Err("invalid package name".into());
        }
        let n = normalize(eco, n);
        let url = purl(eco, &n, v);
        self.alias(&n, &url)?;
        self.alias(&format!("{n}@{v}"), &url)?;
        let p = self.pkgs.entry(url.clone()).or_default();
        p.name = n;
        p.version = v.into();
        meta(p, e);
        for digest in
            choose(&[&e["integrity"], &e["resolution"]["integrity"]]).split_ascii_whitespace()
        {
            if let Some(x) = hash(digest) {
                p.hashes.insert(x);
            }
        }
        Ok(url)
    }
    fn dep(&mut self, from: &str, name: &str, key: &str, dev: bool) -> Result<()> {
        validate(name)?;
        self.charge(from.len() + key.len() + name.len())?;
        self.pending
            .push((from.into(), name.into(), key.into(), dev));
        Ok(())
    }
    fn finish(self, g: &mut Graph) -> Result<()> {
        if g.root.name.is_empty() {
            g.root = self.root
        }
        g.work += self.bytes;
        let mut adj: BTreeMap<&str, Vec<(&str, bool)>> = BTreeMap::new();
        let mut skipped = 0;
        for (src, name, key, dev) in &self.pending {
            let target = self
                .selectors
                .get(key)
                .or_else(|| self.selectors.get(name))
                .and_then(|v| v.as_deref());
            if let Some(dst) = target {
                if dst == src {
                    continue;
                }
                g.work += dst.len() + src.len();
                if g.work > 96 * 1024 * 1024 || g.edges.len() >= 200_000 {
                    return Err("graph too large".into());
                }
                g.edges.insert((src.clone(), dst.to_string()));
                adj.entry(src).or_default().push((dst, *dev));
            } else {
                skipped += 1
            }
        }
        if skipped > 0 {
            eprintln!("bomloom: {skipped} unresolved dependency declarations omitted")
        }
        // Walk iteratively twice to distinguish development-only transitive dependencies.
        let reachable = |all: bool| {
            let mut visited = BTreeSet::new();
            let mut queue = vec![""];
            while let Some(k) = queue.pop() {
                if visited.insert(k) {
                    for &(to, dev) in adj.get(k).into_iter().flatten() {
                        if all || !dev {
                            queue.push(to)
                        }
                    }
                }
            }
            visited
        };
        let prod = reachable(false);
        let all = reachable(true);
        for (key, mut pkg) in self.pkgs {
            pkg.dev |= all.contains(key.as_str()) && !prod.contains(key.as_str());
            if let Some(old) = g.packages.get_mut(&key) {
                old.dev &= pkg.dev;
                old.hashes.extend(pkg.hashes);
                if old.license.is_empty() {
                    old.license = pkg.license
                }
            } else {
                g.packages.insert(key, pkg);
            }
        }
        if g.packages.len() > LIMIT {
            return Err("component limit exceeded".into());
        }
        Ok(())
    }
}
