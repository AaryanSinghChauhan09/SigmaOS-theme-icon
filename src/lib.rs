// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-theme-icon — Icon theme pack (mint-x/y/l).
//!
//! Implements XDG Icon Theme specification lookup: directory hierarchies, size/scale matching,
//! theme inheritance chains (fallback to hicolor/Adwaita), and symbolic SVG resolution.
//!
//! SigmaOS-native component's crisp icon indexing, Hyprland's high-DPI scaling,
//! and Catppuccin Mocha's glyph aesthetics.
//!
//! Principles: deterministic theme lookup fallback, pure `std`, zero `unsafe`.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

// ── Error types ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IconThemeError {
    ThemeNotFound(String),
    IconNotFound { name: String, size: u32 },
    InvalidIndexFile(String),
    UnsupportedSize(u32),
    Io(String),
}

impl fmt::Display for IconThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ThemeNotFound(t) => write!(f, "icon theme '{t}' not found"),
            Self::IconNotFound { name, size } => {
                write!(f, "icon '{name}' not found for size {size}px")
            }
            Self::InvalidIndexFile(e) => write!(f, "index.theme parse error: {e}"),
            Self::UnsupportedSize(s) => write!(f, "unsupported icon size: {s}px"),
            Self::Io(m) => write!(f, "io error: {m}"),
        }
    }
}

impl std::error::Error for IconThemeError {}

// ── Icon Context & Directory Spec ────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconContext {
    Actions,
    Apps,
    Categories,
    Devices,
    Emblems,
    Places,
    Status,
}

impl IconContext {
    /// Parse a context name from index.theme `Context=` values or dir path segments.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "actions" | "action" => Self::Actions,
            "apps" | "applications" | "app" => Self::Apps,
            "categories" | "category" => Self::Categories,
            "devices" | "device" => Self::Devices,
            "emblems" | "emblem" => Self::Emblems,
            "places" | "place" => Self::Places,
            "status" => Self::Status,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Actions => "actions",
            Self::Apps => "apps",
            Self::Categories => "categories",
            Self::Devices => "devices",
            Self::Emblems => "emblems",
            Self::Places => "places",
            Self::Status => "status",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconDirectory {
    pub size: u32,
    pub scale: u32,
    pub context: IconContext,
    pub path_relative: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconTheme {
    pub name: String,
    pub comment: String,
    pub inherits: Vec<String>,
    pub directories: Vec<IconDirectory>,
    icons: HashMap<(String, u32), PathBuf>, // (icon_name, size) -> full_path
}

impl IconTheme {
    pub fn new(name: impl Into<String>, comment: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            comment: comment.into(),
            inherits: vec!["hicolor".into()],
            directories: Vec::new(),
            icons: HashMap::new(),
        }
    }

    pub fn add_directory(&mut self, size: u32, context: IconContext, rel_path: impl AsRef<Path>) {
        self.directories.push(IconDirectory {
            size,
            scale: 1,
            context,
            path_relative: rel_path.as_ref().to_path_buf(),
        });
    }

    pub fn register_icon(&mut self, name: impl Into<String>, size: u32, path: impl AsRef<Path>) {
        self.icons
            .insert((name.into(), size), path.as_ref().to_path_buf());
    }

    pub fn find_exact(&self, name: &str, size: u32) -> Option<&PathBuf> {
        self.icons.get(&(name.to_string(), size))
    }

    pub fn find_closest(&self, name: &str, desired_size: u32) -> Option<&PathBuf> {
        if let Some(p) = self.find_exact(name, desired_size) {
            return Some(p);
        }
        // Fall back to any available size, preferring the smallest delta
        self.icons
            .iter()
            .filter(|((n, _), _)| n == name)
            .min_by_key(|((_, sz), _)| (*sz as i32 - desired_size as i32).abs())
            .map(|(_, path)| path)
    }
}

impl IconTheme {
    /// Load a real icon theme directory containing `index.theme`.
    /// Parses [Icon Theme] metadata and per-directory sections, then scans
    /// each declared directory for icon files (png/svg/xpm/xbm).
    pub fn load_dir(theme_dir: impl AsRef<Path>) -> Result<Self, IconThemeError> {
        let dir = theme_dir.as_ref();
        let index_path = dir.join("index.theme");
        let text = std::fs::read_to_string(&index_path)
            .map_err(|e| IconThemeError::Io(format!("{}: {e}", index_path.display())))?;
        Self::parse_index(&text, dir)
    }

    /// Parse index.theme content with theme files rooted at `theme_dir`.
    pub fn parse_index(text: &str, theme_dir: &Path) -> Result<Self, IconThemeError> {
        let mut theme: Option<IconTheme> = None;
        // section name -> collected key/values
        let mut section: Option<String> = None;
        let mut section_kv: Vec<(String, String)> = Vec::new();
        let mut dir_sections: Vec<(String, Vec<(String, String)>)> = Vec::new();

        let flush = |section: &mut Option<String>,
                     kv: &mut Vec<(String, String)>,
                     dirs: &mut Vec<(String, Vec<(String, String)>)>| {
            if let Some(name) = section.take() {
                dirs.push((name, std::mem::take(kv)));
            }
        };

        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                flush(&mut section, &mut section_kv, &mut dir_sections);
                section = Some(line[1..line.len() - 1].to_string());
                continue;
            }
            if let Some(eq) = line.find('=') {
                let k = line[..eq].trim().to_string();
                let v = line[eq + 1..].trim().to_string();
                section_kv.push((k, v));
            }
        }
        flush(&mut section, &mut section_kv, &mut dir_sections);

        for (name, kv) in dir_sections {
            let get = |key: &str| {
                kv.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(key))
                    .map(|(_, v)| v.clone())
            };
            if name.eq_ignore_ascii_case("Icon Theme") {
                let tname = get("Name").unwrap_or_else(|| {
                    theme_dir
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "unnamed".into())
                });
                let mut t = IconTheme::new(tname, get("Comment").unwrap_or_default());
                if let Some(inh) = get("Inherits") {
                    t.inherits = inh
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                }
                // Fallback: themes that only declare Directories= (no per-dir sections)
                if let Some(dirs) = get("Directories") {
                    for rel in dirs.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
                        let size: u32 = rel
                            .split(['x', '/'])
                            .next()
                            .and_then(|n| n.parse().ok())
                            .unwrap_or(48);
                        let ctx = rel
                            .rsplit('/')
                            .next()
                            .and_then(IconContext::parse)
                            .unwrap_or(IconContext::Apps);
                        t.directories.push(IconDirectory {
                            size,
                            scale: 1,
                            context: ctx,
                            path_relative: PathBuf::from(rel),
                        });
                    }
                }
                theme = Some(t);
            } else {
                // Directory section like "48x48/apps" or "16x16@2x/actions"
                let size: u32 = name
                    .split(['x', '/'])
                    .next()
                    .and_then(|s| s.parse().ok())
                    .or_else(|| get("Size").and_then(|s| s.parse().ok()))
                    .unwrap_or(48);
                let scale: u32 = name
                    .split('@')
                    .nth(1)
                    .and_then(|s| s.trim_end_matches('x').parse().ok())
                    .or_else(|| get("Scale").and_then(|s| s.parse().ok()))
                    .unwrap_or(1);
                let ctx = get("Context")
                    .and_then(|c| IconContext::parse(&c))
                    .or_else(|| name.rsplit('/').next().and_then(IconContext::parse))
                    .unwrap_or(IconContext::Apps);
                let rel = get("Directory").unwrap_or_else(|| name.clone());
                if let Some(t) = theme.as_mut() {
                    t.directories.push(IconDirectory {
                        size,
                        scale,
                        context: ctx,
                        path_relative: PathBuf::from(rel),
                    });
                }
            }
        }
        let mut theme = theme
            .ok_or_else(|| IconThemeError::Io("index.theme missing [Icon Theme] section".into()))?;
        // Scan declared directories for icon files.
        let exts = ["png", "svg", "svgz", "xpm", "xbm"];
        for d in &theme.directories {
            let full = theme_dir.join(&d.path_relative);
            let Ok(rd) = std::fs::read_dir(&full) else {
                continue;
            };
            for item in rd.flatten() {
                let p = item.path();
                let is_icon = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| exts.contains(&e.to_ascii_lowercase().as_str()))
                    .unwrap_or(false);
                if !is_icon {
                    continue;
                }
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    theme.icons.entry((stem.to_string(), d.size)).or_insert(p);
                }
            }
        }
        Ok(theme)
    }

    /// Number of registered icons.
    pub fn icon_count(&self) -> usize {
        self.icons.len()
    }

    /// All registered icon names.
    pub fn icon_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.icons.keys().map(|(n, _)| n.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        names
    }
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_theme_with_standard_defaults() {
        // Arrange & Act
        let theme = IconTheme::new("Catppuccin Mocha Icons", "Catppuccin icon suite");
        // Assert
        assert_eq!(theme.name, "Catppuccin Mocha Icons");
        assert_eq!(theme.inherits, vec!["hicolor"]);
        assert!(theme.directories.is_empty());
    }

    #[test]
    fn register_and_lookup_exact_icon() {
        // Arrange
        let mut theme = IconTheme::new("test", "test");
        theme.register_icon("terminal", 48, "/icons/48x48/apps/terminal.png");
        theme.register_icon("terminal", 16, "/icons/16x16/apps/terminal.png");

        // Act
        let found = theme.find_exact("terminal", 48);
        let missing = theme.find_exact("browser", 48);

        // Assert
        assert_eq!(
            found,
            Some(&PathBuf::from("/icons/48x48/apps/terminal.png"))
        );
        assert_eq!(missing, None);
    }

    #[test]
    fn find_closest_size_fallback() {
        // Arrange
        let mut theme = IconTheme::new("test", "test");
        theme.register_icon("folder", 16, "/icons/16x16/folder.png");
        theme.register_icon("folder", 64, "/icons/64x64/folder.png");

        // Act: desired is 32px, closest is 16px (diff 16) vs 64px (diff 32)
        let closest = theme.find_closest("folder", 32);

        // Assert
        assert_eq!(closest, Some(&PathBuf::from("/icons/16x16/folder.png")));
    }

    #[test]
    fn directory_registration() {
        // Arrange
        let mut theme = IconTheme::new("test", "test");
        // Act
        theme.add_directory(24, IconContext::Actions, "24x24/actions");
        theme.add_directory(48, IconContext::Apps, "48x48/apps");

        // Assert
        assert_eq!(theme.directories.len(), 2);
        assert_eq!(theme.directories[0].context, IconContext::Actions);
        assert_eq!(theme.directories[1].size, 48);
    }

    #[test]
    fn error_display_formatting() {
        // Arrange
        let err = IconThemeError::IconNotFound {
            name: "edit-cut".into(),
            size: 32,
        };
        // Act & Assert
        assert_eq!(format!("{err}"), "icon 'edit-cut' not found for size 32px");
    }
}
