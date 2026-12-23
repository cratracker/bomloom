//! Compile privacy filters once, before disclosing or requesting any packages.
use super::*;
use regex::RegexSet;

pub struct Filters {
    names: RegexSet,
    go: RegexSet,
}

impl Filters {
    pub fn new(names: &[String]) -> Result<Self> {
        let mut go = vec![];
        for key in ["GOPRIVATE", "GONOPROXY"] {
            if let Some(raw) = std::env::var_os(key) {
                let raw = raw.to_str().ok_or("invalid Go privacy setting")?;
                for pat in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    go.push(glob(pat.trim_end_matches('/'), true)?);
                }
            }
        }
        let names = names
            .iter()
            .map(|p| glob(p, false))
            .collect::<Result<Vec<_>>>()?;
        let compile =
            |v| RegexSet::new(v).map_err(|_| "invalid or oversized exclusion pattern set");
        Ok(Self {
            names: compile(names)?,
            go: compile(go)?,
        })
    }

    pub fn excludes(&self, u: &str) -> bool {
        let Some((kind, name)) = u.rsplit_once('@').and_then(|(p, _)| p.split_once('/')) else {
            return false;
        };
        let name = name.replace("%40", "@");
        self.names.is_match(&name) || kind == "pkg:golang" && self.go.is_match(&name)
    }
}

// Go path.Match applies a pattern to a module prefix, with * and ? confined
// to one path segment. --exclude instead matches a complete package name.
fn glob(pattern: &str, go: bool) -> Result<String> {
    const BAD: &str = "invalid exclusion pattern";
    if pattern.is_empty() || pattern.len() > 1024 {
        return Err(BAD.into());
    }
    let mut re = String::from("^");
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '*' => re.push_str(if go { "[^/]*" } else { ".*" }),
            '?' => re.push_str(if go { "[^/]" } else { "." }),
            '\\' => re.push_str(&regex::escape(&chars.next().ok_or(BAD)?.to_string())),
            '[' => {
                re.push('[');
                if chars.next_if_eq(&'^').is_some() {
                    re.push('^');
                }
                let mut first = true;
                while first || chars.next_if_eq(&']').is_none() {
                    first = false;
                    class_char(&mut chars, &mut re)?;
                    if chars.next_if_eq(&'-').is_some() {
                        re.push('-');
                        class_char(&mut chars, &mut re)?;
                    }
                }
                re.push(']');
            }
            _ => re.push_str(&regex::escape(&c.to_string())),
        }
    }
    re.push_str(if go { "(/|$)" } else { "$" });
    Ok(re)
}

// Hex escapes keep class literals separate from regex set operators.
fn class_char(chars: &mut impl Iterator<Item = char>, re: &mut String) -> Result<()> {
    let c = match chars.next() {
        Some('\\') => chars.next().ok_or("unfinished character escape")?,
        Some('-' | ']') | None => return Err("invalid exclusion range".into()),
        Some(c) => c,
    };
    re.push_str(&format!("\\x{{{:x}}}", c as u32));
    Ok(())
}
