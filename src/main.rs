#![forbid(unsafe_code)]
mod check;
mod doctor;
mod exclude;
mod generate;
mod online;
mod privacy;
mod render;
mod yaml;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{IsTerminal, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
type Result<T> = std::result::Result<T, String>;
const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX: usize = 16 * 1024 * 1024;
const LIMIT: usize = 50_000;
const HELP: &str =
    "bomloom generate PATH [--format cyclonedx|spdx] [--name NAME] [--version VERSION]
bomloom check FILE [--format terminal|markdown|json] [--fail-below 0..100]
bomloom doctor FILE -o NEW_FILE [--dry-run] [--ecosystem npm|cargo|pypi|golang]
    [--online [--yes] [--exclude GLOB]...] [--overwrite] [--name NAME] [--version VERSION]
Common: --quiet, -o NEW_FILE, --timestamp RFC3339 (generate/doctor)
Offline unless doctor --online is explicitly requested.";
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("").trim()
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn map(v: &Value) -> impl Iterator<Item = (&String, &Value)> {
    v.as_object().into_iter().flatten()
}
fn read(path: &Path, cap: usize) -> Result<String> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000);
    }
    let f = options.open(path).map_err(err)?;
    let meta = f.metadata().map_err(err)?;
    if !meta.is_file() || meta.len() > cap as u64 {
        return Err("expected regular file within size limit".into());
    }
    let mut s = String::new();
    f.take(cap as u64 + 1).read_to_string(&mut s).map_err(err)?;
    if s.len() > cap {
        return Err("input too large".into());
    }
    Ok(s)
}
fn parse(s: &str) -> Result<Value> {
    let v: Value = serde_json::from_str(s.trim_start_matches('\u{feff}')).map_err(err)?;
    fn bound(v: &Value, d: u8, budget: &mut usize) -> Result<()> {
        if d > 48 || *budget == 0 {
            return Err("JSON depth or node limit exceeded".into());
        }
        *budget -= 1;
        for child in list(v).iter().chain(map(v).map(|(_, x)| x)) {
            bound(child, d + 1, budget)?
        }
        Ok(())
    }
    bound(&v, 0, &mut 750_000)?;
    if !v.is_object() {
        return Err("expected JSON object".into());
    }
    Ok(v)
}
fn stamp(value: &str) -> Result<String> {
    let now = if value.is_empty() {
        OffsetDateTime::now_utc()
    } else {
        OffsetDateTime::parse(value, &Rfc3339).map_err(err)?
    };
    now.to_offset(time::UtcOffset::UTC)
        .replace_nanosecond(0)
        .map_err(err)?
        .format(&Rfc3339)
        .map_err(err)
}
fn write_new(path: &Path, s: &str) -> Result<()> {
    let mut o = fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(path).map_err(err)?;
    writeln!(f, "{s}").map_err(err)
}
#[derive(Default)]
struct Args {
    path: PathBuf,
    out: Option<PathBuf>,
    name: String,
    version: String,
    date: String,
    format: String,
    eco: String,
    threshold: u8,
    online: bool,
    yes: bool,
    exclude: Vec<String>,
    overwrite: bool,
    dry: bool,
    quiet: bool,
}
fn main() {
    let timeout = if std::env::args_os().any(|a| a == "--online") {
        300
    } else {
        30
    };
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(timeout));
        eprintln!("bomloom: deadline exceeded");
        std::process::exit(2)
    });
    let code = match run() {
        Ok(n) => n,
        Err(e) => {
            eprintln!(
                "bomloom: {}",
                e.chars().take(350).collect::<String>().escape_default()
            );
            2
        }
    };
    std::process::exit(code)
}
fn run() -> Result<i32> {
    use lexopt::prelude::*;
    let mut parser = lexopt::Parser::from_env();
    let mode = match parser.next().map_err(err)? {
        Some(Value(v)) => v.string().map_err(err)?,
        Some(Long("version")) => {
            println!("bomloom {VERSION}");
            return Ok(0);
        }
        Some(Long("help") | Short('h')) | None => {
            println!("{HELP}");
            return Ok(0);
        }
        _ => return Err(HELP.into()),
    };
    let doc = mode == "doctor";
    let check = mode == "check";
    if !doc && !check && mode != "generate" {
        return Err(HELP.into());
    }
    let mut a = Args::default();
    while let Some(arg) = parser.next().map_err(err)? {
        let val = |parser: &mut lexopt::Parser| parser.value().map_err(err)?.string().map_err(err);
        match arg {
            Short('h') | Long("help") => {
                println!("{HELP}");
                return Ok(0);
            }
            Short('q') | Long("quiet") => a.quiet = true,
            Short('o') | Long("output") => a.out = Some(val(&mut parser)?.into()),
            Long("name") if !check => a.name = val(&mut parser)?,
            Long("version") if !check => a.version = val(&mut parser)?,
            Long("timestamp") if !check => a.date = val(&mut parser)?,
            Long("format") if !doc => a.format = val(&mut parser)?,
            Long("ecosystem") if doc => a.eco = val(&mut parser)?,
            Long("online") if doc => a.online = true,
            Long("exclude") if doc => a.exclude.push(val(&mut parser)?),
            Long("yes") if doc => a.yes = true,
            Long("dry-run") if doc => a.dry = true,
            Long("overwrite") if doc => a.overwrite = true,
            Long("fail-below") if check => a.threshold = val(&mut parser)?.parse().map_err(err)?,
            Value(v) if a.path.as_os_str().is_empty() => a.path = v.into(),
            _ => return Err(arg.unexpected().to_string()),
        }
    }
    if a.path.as_os_str().is_empty()
        || a.threshold > 100
        || doc && !a.dry && a.out.is_none()
        || !matches!(a.eco.as_str(), "" | "npm" | "cargo" | "golang" | "pypi")
        || (a.yes || !a.exclude.is_empty()) && !a.online
    {
        return Err(HELP.into());
    }
    a.date = stamp(&a.date)?;
    let banner = !a.quiet
        && std::io::stderr().is_terminal()
        && std::env::var("CI").as_deref() != Ok("true")
        && std::env::var("NO_BANNER").as_deref() != Ok("1")
        && (doc || a.out.is_some() || check && matches!(a.format.as_str(), "" | "terminal"));
    if banner {
        eprintln!(
            "Bomloom {VERSION} by CRA Tracker\nhttps://cratracker.com/?ref=bomloom\nhttps://cratracker.com/cra/sbom?ref=bomloom"
        )
    }
    let mut code = 0;
    let output = if check {
        let v = parse(&read(&a.path, MAX)?)?;
        let report = check::report(&v)?;
        if report.score < usize::from(a.threshold) {
            code = 1
        }
        report.render(&a.format)?
    } else {
        let v = if doc {
            let input = parse(&read(&a.path, MAX)?)?;
            let old = a.dry.then(|| input.clone());
            let fixed = doctor::repair(input, &a)?;
            if let Some(mut old) = old {
                // A removal in the diff must never print the old secret.
                privacy::scrub(&mut old, true);
                preview(&old, &fixed, "", &mut std::io::stdout().lock())?;
            }
            fixed
        } else {
            generate::generate(&a)?
        };
        let s = serde_json::to_string_pretty(&v).map_err(err)?;
        if s.len() >= MAX {
            return Err("output exceeds 16 MiB".into());
        }
        s
    };
    if !a.dry {
        if let Some(path) = &a.out {
            write_new(path, &output)?
        } else {
            writeln!(std::io::stdout().lock(), "{output}").map_err(err)?
        }
    }
    if banner && (check || doc) {
        eprintln!("Free release check and tracking: https://cratracker.com/?ref=bomloom")
    }
    Ok(code)
}
#[cfg(test)]
mod online_tests;

fn printable(v: &Value) -> String {
    let mut out = String::new();
    for ch in v.to_string().chars() {
        if ch.is_control()
            || matches!(ch, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            out.extend(ch.escape_unicode());
        } else {
            out.push(ch);
        }
    }
    out
}

// Escape paths and values so a preview of an untrusted file cannot control the terminal.
fn preview(old: &Value, new: &Value, path: &str, out: &mut impl Write) -> Result<()> {
    if old == new {
        return Ok(());
    }
    if old.is_object() && new.is_object() {
        for key in map(old)
            .chain(map(new))
            .map(|(k, _)| k)
            .collect::<BTreeSet<_>>()
        {
            let pointer = format!("{path}/{}", key.replace('~', "~0").replace('/', "~1"));
            preview(&old[key], &new[key], &pointer, out)?;
        }
    } else if let (Some(a), Some(b)) = (old.as_array(), new.as_array()) {
        for i in 0..a.len().max(b.len()) {
            preview(&old[i], &new[i], &format!("{path}/{i}"), out)?;
        }
    } else {
        let pointer = path.escape_default().to_string();
        if !old.is_null() {
            writeln!(out, "- {pointer} {}", printable(old)).map_err(err)?;
        }
        if !new.is_null() {
            writeln!(out, "+ {pointer} {}", printable(new)).map_err(err)?;
        }
    }
    Ok(())
}
