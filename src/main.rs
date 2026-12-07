//! SigmaOS-theme-icon — icon theme manager CLI.
//!
//! Scans real icon roots (/usr/share/icons, ~/.local/share/icons, ~/.icons)
//! for index.theme files.
//!
//!   list                              all discovered themes
//!   show <name|path>                  theme metadata + directory stats
//!   find <icon> --size N [--theme T]  resolve an icon path
//!   icons <name|path> [filter]        list icon names in a theme

use sigmaos_theme_icon::IconTheme;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

macro_rules! p {
    ($($a:tt)*) => { let _ = writeln!(std::io::stdout().lock(), $($a)*); };
}
macro_rules! ep {
    ($($a:tt)*) => { let _ = writeln!(std::io::stderr().lock(), $($a)*); };
}

fn icon_roots() -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/usr/share/icons")];
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        roots.push(PathBuf::from(xdg).join("icons"));
    } else if let Ok(home) = std::env::var("HOME") {
        let home = PathBuf::from(home);
        roots.push(home.join(".local/share/icons"));
        roots.push(home.join(".icons"));
    }
    roots
}

/// Find theme dir by name across roots, or treat arg as a direct path.
fn resolve_theme(arg: &str) -> Option<PathBuf> {
    let p = PathBuf::from(arg);
    if p.join("index.theme").exists() {
        return Some(p);
    }
    for root in icon_roots() {
        let cand = root.join(arg);
        if cand.join("index.theme").exists() {
            return Some(cand);
        }
    }
    None
}

fn discover() -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for root in icon_roots() {
        let Ok(rd) = std::fs::read_dir(&root) else {
            continue;
        };
        for item in rd.flatten() {
            let p = item.path();
            if p.is_dir() && p.join("index.theme").exists() {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                out.push((name, p));
            }
        }
    }
    out.sort();
    out.dedup_by(|a, b| a.0 == b.0);
    out
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        ep!("usage: theme-icon list|show|find|icons ...");
        return ExitCode::from(2);
    }
    let fail = |e: String| {
        ep!("error: {e}");
        ExitCode::FAILURE
    };
    match args[0].as_str() {
        "list" => {
            for (name, path) in discover() {
                match IconTheme::load_dir(&path) {
                    Ok(t) => {
                        p!(
                            "{:<28} {} icon(s), {} dir(s), inherits={}",
                            name,
                            t.icon_count(),
                            t.directories.len(),
                            t.inherits.join(",")
                        );
                    }
                    Err(e) => {
                        p!("{:<28} (unreadable: {e})", name);
                    }
                }
            }
            ExitCode::SUCCESS
        }
        "show" => {
            let Some(arg) = args.get(1) else {
                return ExitCode::from(2);
            };
            let Some(dir) = resolve_theme(arg) else {
                return fail(format!("theme '{arg}' not found"));
            };
            match IconTheme::load_dir(&dir) {
                Ok(t) => {
                    p!("name: {}", t.name);
                    p!("comment: {}", t.comment);
                    p!("inherits: {}", t.inherits.join(", "));
                    p!("directories: {}", t.directories.len());
                    p!("icons: {}", t.icon_count());
                    for d in t.directories.iter().take(12) {
                        p!(
                            "  {:>4}px x{} {:<12} {}",
                            d.size,
                            d.scale,
                            d.context.name(),
                            d.path_relative.display()
                        );
                    }
                    if t.directories.len() > 12 {
                        p!("  ... {} more", t.directories.len() - 12);
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e.to_string()),
            }
        }
        "find" => {
            let (Some(icon), Some(size_s)) = (
                args.get(1),
                args.iter()
                    .position(|a| a == "--size")
                    .and_then(|p| args.get(p + 1)),
            ) else {
                return ExitCode::from(2);
            };
            let Ok(size) = size_s.parse::<u32>() else {
                return ExitCode::from(2);
            };
            let theme_arg = args
                .iter()
                .position(|a| a == "--theme")
                .and_then(|p| args.get(p + 1))
                .cloned();
            let theme_dir = theme_arg
                .as_deref()
                .and_then(resolve_theme)
                .or_else(|| discover().first().map(|(_, p)| p.clone()));
            let Some(dir) = theme_dir else {
                return fail("no themes found".into());
            };
            match IconTheme::load_dir(&dir) {
                Ok(t) => match t.find_closest(icon, size) {
                    Some(p) => {
                        p!("{}", p.display());
                        ExitCode::SUCCESS
                    }
                    None => fail(format!("icon '{icon}' not found in {}", t.name)),
                },
                Err(e) => fail(e.to_string()),
            }
        }
        "icons" => {
            let Some(arg) = args.get(1) else {
                return ExitCode::from(2);
            };
            let Some(dir) = resolve_theme(arg) else {
                return fail(format!("theme '{arg}' not found"));
            };
            match IconTheme::load_dir(&dir) {
                Ok(t) => {
                    let filter = args.get(2).map(String::as_str).unwrap_or("");
                    for n in t.icon_names() {
                        if filter.is_empty() || n.contains(filter) {
                            p!("{n}");
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e.to_string()),
            }
        }
        _ => {
            ep!("unknown command: {}", args[0]);
            ExitCode::from(2)
        }
    }
}
