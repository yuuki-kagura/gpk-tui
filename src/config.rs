use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::i18n::Lang;

/// What to do when a pull cannot proceed normally (dirty tree, diverged
/// history, missing upstream). Configured in the Settings tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PullBlocked {
    #[default]
    Ask,
    Skip,
    Rebase,
}

impl PullBlocked {
    pub fn next(self) -> PullBlocked {
        match self {
            PullBlocked::Ask => PullBlocked::Skip,
            PullBlocked::Skip => PullBlocked::Rebase,
            PullBlocked::Rebase => PullBlocked::Ask,
        }
    }

    pub fn prev(self) -> PullBlocked {
        match self {
            PullBlocked::Ask => PullBlocked::Rebase,
            PullBlocked::Skip => PullBlocked::Ask,
            PullBlocked::Rebase => PullBlocked::Skip,
        }
    }
}

/// Icon set used across the UI. `Unicode` (the default) uses plain
/// monochrome text symbols and needs no special font; `Emoji` is the
/// colourful set; `Ascii` is pure 7-bit text; `NerdFont` uses Nerd Font
/// private-use glyphs and requires a Nerd Font in the terminal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IconStyle {
    #[default]
    Unicode,
    Emoji,
    Ascii,
    NerdFont,
}

impl IconStyle {
    pub fn next(self) -> IconStyle {
        match self {
            IconStyle::Unicode => IconStyle::Emoji,
            IconStyle::Emoji => IconStyle::Ascii,
            IconStyle::Ascii => IconStyle::NerdFont,
            IconStyle::NerdFont => IconStyle::Unicode,
        }
    }

    pub fn prev(self) -> IconStyle {
        match self {
            IconStyle::Unicode => IconStyle::NerdFont,
            IconStyle::Emoji => IconStyle::Unicode,
            IconStyle::Ascii => IconStyle::Emoji,
            IconStyle::NerdFont => IconStyle::Ascii,
        }
    }
}

/// How the Log tab behaves: `Follow` keeps every line and sticks to the
/// bottom like a terminal; `Clear` starts a fresh log on each execution.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogMode {
    #[default]
    Follow,
    Clear,
}

impl LogMode {
    pub fn next(self) -> LogMode {
        match self {
            LogMode::Follow => LogMode::Clear,
            LogMode::Clear => LogMode::Follow,
        }
    }

    pub fn prev(self) -> LogMode {
        self.next()
    }
}

fn default_true() -> bool {
    true
}

/// Options remembered per project. Stored in `.git/gpk-tui/config.toml`
/// so the working tree stays clean and nothing is committed by accident.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectConfig {
    #[serde(default)]
    pub language: Lang,
    #[serde(default)]
    pub source_branch: Option<String>,
    #[serde(default)]
    pub base_branch: Option<String>,
    #[serde(default)]
    pub last_new_branch: Option<String>,
    #[serde(default = "default_true")]
    pub show_remote_branches: bool,
    #[serde(default = "default_true")]
    pub ask_before_push: bool,
    #[serde(default)]
    pub pull_blocked: PullBlocked,
    #[serde(default)]
    pub icon_style: IconStyle,
    /// Branch -> `remote/branch` used to update it, when the user picked a
    /// remote while no upstream was configured.
    #[serde(default)]
    pub upstream_mappings: HashMap<String, String>,
    /// New branch -> `remote/branch` destination chosen when pushing.
    #[serde(default)]
    pub push_mappings: HashMap<String, String>,
    #[serde(default)]
    pub log_mode: LogMode,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            language: Lang::En,
            source_branch: None,
            base_branch: None,
            last_new_branch: None,
            show_remote_branches: true,
            ask_before_push: true,
            pull_blocked: PullBlocked::Ask,
            icon_style: IconStyle::Unicode,
            upstream_mappings: HashMap::new(),
            push_mappings: HashMap::new(),
            log_mode: LogMode::Follow,
        }
    }
}

/// Drop `.` components so paths like `repo/./.git/...` print cleanly.
fn normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Walk up from `start` looking for a `.git` directory (or file, as used
/// by worktrees/submodules, which contains a `gitdir:` line).
pub fn find_git_dir(start: &Path) -> Option<PathBuf> {
    let mut dir = normalize(
        &(if start.is_absolute() {
            start.to_path_buf()
        } else {
            std::env::current_dir().ok()?.join(start)
        }),
    );
    loop {
        let candidate = dir.join(".git");
        if candidate.is_dir() {
            return Some(candidate);
        }
        if candidate.is_file() {
            if let Ok(content) = fs::read_to_string(&candidate)
                && let Some(target) = content.trim().strip_prefix("gitdir:").map(str::trim)
            {
                let path = Path::new(target);
                let resolved = if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    dir.join(path)
                };
                return Some(resolved);
            }
            return None;
        }
        if !dir.pop() {
            return None;
        }
    }
}

pub fn config_path_for(git_dir: &Path) -> PathBuf {
    git_dir.join("gpk-tui").join("config.toml")
}

/// Load the per-project config from `path`.
///
/// Returns `(config, existed)`. A missing file yields defaults with
/// `existed == false`; a corrupt file yields an error so the caller can
/// log it and fall back to defaults in memory.
pub fn load(path: &Path) -> io::Result<(ProjectConfig, bool)> {
    match fs::read_to_string(path) {
        Ok(text) => {
            let config: ProjectConfig =
                toml::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            Ok((config, true))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((ProjectConfig::default(), false)),
        Err(e) => Err(e),
    }
}

pub fn save(path: &Path, config: &ProjectConfig) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = toml::to_string_pretty(config)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gpk-tui-test-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn roundtrip_save_and_load() {
        let dir = temp_dir("roundtrip");
        let path = config_path_for(&dir.join(".git"));
        let mut config = ProjectConfig {
            language: Lang::Ja,
            source_branch: Some("test".to_string()),
            base_branch: Some("staging".to_string()),
            show_remote_branches: false,
            pull_blocked: PullBlocked::Rebase,
            log_mode: LogMode::Clear,
            ..Default::default()
        };
        config
            .upstream_mappings
            .insert("staging".to_string(), "origin/staging".to_string());
        config
            .push_mappings
            .insert("feature/x".to_string(), "origin/feature/x".to_string());

        save(&path, &config).expect("save config");
        let (loaded, existed) = load(&path).expect("load config");
        assert!(existed);
        assert_eq!(loaded, config);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_yields_defaults() {
        let dir = temp_dir("missing");
        let path = config_path_for(&dir.join(".git"));
        let (loaded, existed) = load(&path).expect("load missing config");
        assert!(!existed);
        assert_eq!(loaded, ProjectConfig::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_file_is_an_error() {
        let dir = temp_dir("corrupt");
        let path = config_path_for(&dir.join(".git"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "this is [not valid toml").unwrap();
        assert!(load(&path).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_git_dir_walks_up() {
        let dir = temp_dir("find");
        fs::create_dir_all(dir.join(".git")).unwrap();
        let nested = dir.join("a/b/c");
        fs::create_dir_all(&nested).unwrap();
        assert_eq!(find_git_dir(&nested), Some(dir.join(".git")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn partial_toml_uses_defaults_for_missing_fields() {
        let parsed: ProjectConfig =
            toml::from_str("language = \"vi\"\nsource_branch = \"test\"\n").unwrap();
        assert_eq!(parsed.language, Lang::Vi);
        assert_eq!(parsed.source_branch.as_deref(), Some("test"));
        assert!(parsed.show_remote_branches);
        assert!(parsed.ask_before_push);
        assert_eq!(parsed.pull_blocked, PullBlocked::Ask);
        assert_eq!(parsed.icon_style, IconStyle::Unicode);
        assert_eq!(parsed.log_mode, LogMode::Follow);
    }
}
