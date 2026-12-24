//! kit's own configuration (TOML), layered global → local.
//!
//! kit keeps its interface settings in TOML:
//!
//! ```toml
//! [core]
//! editor = "code"
//! default_branch = "main"
//!
//! [ui]
//! theme = "dark"
//! animations = true
//! mouse = true
//! dashboard_on_start = true
//!
//! [workflow]
//! default_pull_strategy = "ff-only"
//! confirm_destructive_actions = true
//! automatic_recovery = true
//!
//! [performance]
//! parallel = true
//! ```
//!
//! Git settings such as `user.name`, `user.email`, remotes and branch
//! tracking live in the standard Git configuration and are read/written with
//! libgit2.

use crate::error::{KitError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

fn default_true() -> bool {
    true
}
fn default_branch() -> String {
    "main".into()
}
fn default_theme() -> String {
    "dark".into()
}
fn default_pull_strategy() -> String {
    "ff-only".into()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct KitConfig {
    pub core: CoreConfig,
    pub ui: UiConfig,
    pub workflow: WorkflowConfig,
    pub performance: PerformanceConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct CoreConfig {
    /// Editor for commit messages. `None` auto-detects (config `core.editor`,
    /// `$VISUAL`, `$EDITOR`, then common editors).
    pub editor: Option<String>,
    /// Branch name used when initializing new repositories.
    #[serde(default = "default_branch")]
    pub default_branch: String,
}

impl Default for CoreConfig {
    fn default() -> Self {
        CoreConfig {
            editor: None,
            default_branch: default_branch(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct UiConfig {
    /// `dark`, `light` or `plain`.
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_true")]
    pub animations: bool,
    #[serde(default = "default_true")]
    pub mouse: bool,
    #[serde(default = "default_true")]
    pub dashboard_on_start: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        UiConfig {
            theme: default_theme(),
            animations: true,
            mouse: true,
            dashboard_on_start: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct WorkflowConfig {
    /// `ff-only`, `merge` or `rebase`.
    #[serde(default = "default_pull_strategy")]
    pub default_pull_strategy: String,
    #[serde(default = "default_true")]
    pub confirm_destructive_actions: bool,
    /// Record a recovery point (reflog entry / ORIG_HEAD) before risky changes.
    #[serde(default = "default_true")]
    pub automatic_recovery: bool,
    /// Run repository hooks such as pre-commit and pre-push.
    #[serde(default = "default_true")]
    pub run_hooks: bool,
}

impl Default for WorkflowConfig {
    fn default() -> Self {
        WorkflowConfig {
            default_pull_strategy: default_pull_strategy(),
            confirm_destructive_actions: true,
            automatic_recovery: true,
            run_hooks: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct PerformanceConfig {
    #[serde(default = "default_true")]
    pub parallel: bool,
}

impl Default for PerformanceConfig {
    fn default() -> Self {
        PerformanceConfig { parallel: true }
    }
}

/// Where a setting is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigScope {
    Global,
    Local,
}

impl KitConfig {
    pub fn validate(&self) -> Result<()> {
        let s = self.workflow.default_pull_strategy.as_str();
        if !matches!(s, "ff-only" | "merge" | "rebase") {
            return Err(KitError::usage(format!(
                "Invalid workflow.default_pull_strategy {s:?}; expected \"ff-only\", \"merge\" or \"rebase\""
            )));
        }
        if !matches!(self.ui.theme.as_str(), "dark" | "light" | "plain") {
            return Err(KitError::usage(format!(
                "Invalid ui.theme {:?}; expected \"dark\", \"light\" or \"plain\"",
                self.ui.theme
            )));
        }
        let b = &self.core.default_branch;
        if b.is_empty()
            || b.starts_with('-')
            || b.ends_with('.')
            || b.ends_with(".lock")
            || b.contains("..")
            || b.chars()
                .any(|c| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c))
        {
            return Err(KitError::usage(format!(
                "Invalid core.default_branch {b:?}: not a valid branch name"
            )));
        }
        Ok(())
    }

    pub fn global_path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(dirs::config_dir)?;
        Some(base.join("kit").join("config.toml"))
    }

    pub fn local_path(repo_root: &Path) -> PathBuf {
        repo_root.join(".kit").join("config.toml")
    }

    /// Load default config, overridden by environment variables, the global
    /// TOML file and (when inside a repository) the local TOML file.
    pub fn load(repo_root: Option<&Path>) -> Result<KitConfig> {
        let mut table = toml::Value::try_from(KitConfig::default())
            .map_err(|e| KitError::usage(format!("Could not serialize defaults: {e}")))?;
        // Global file (honours KIT_CONFIG_FILE for tests and portable setups).
        let global_path = std::env::var_os("KIT_CONFIG_FILE")
            .map(PathBuf::from)
            .or_else(KitConfig::global_path);
        let mut sources: Vec<PathBuf> = Vec::new();
        if let Some(p) = global_path {
            if p.is_file() {
                let text = std::fs::read_to_string(&p)
                    .map_err(|e| KitError::usage(format!("Could not read {}: {e}", p.display())))?;
                let v = parse_toml(&text, &p)?;
                deep_merge(&mut table, v);
                sources.push(p);
            }
        }
        if let Some(root) = repo_root {
            let p = KitConfig::local_path(root);
            if p.is_file() {
                let text = std::fs::read_to_string(&p)
                    .map_err(|e| KitError::usage(format!("Could not read {}: {e}", p.display())))?;
                let v = parse_toml(&text, &p)?;
                deep_merge(&mut table, v);
                sources.push(p);
            }
        }
        let mut cfg: KitConfig = table
            .try_into()
            .map_err(|e| KitError::usage(format!("Invalid configuration: {e}")))?;
        cfg.apply_env();
        cfg.validate()?;
        Ok(cfg)
    }

    fn apply_env(&mut self) {
        if let Ok(v) = std::env::var("KIT_EDITOR") {
            if !v.is_empty() {
                self.core.editor = Some(v);
            }
        }
        if let Ok(v) = std::env::var("KIT_DEFAULT_BRANCH") {
            if !v.is_empty() {
                self.core.default_branch = v;
            }
        }
        if let Ok(v) = std::env::var("KIT_THEME") {
            if !v.is_empty() {
                self.ui.theme = v;
            }
        }
        if let Ok(v) = std::env::var("KIT_PULL_STRATEGY") {
            if !v.is_empty() {
                self.workflow.default_pull_strategy = v;
            }
        }
        if let Ok(v) = std::env::var("KIT_MOUSE") {
            self.ui.mouse = !matches!(v.as_str(), "0" | "false" | "no" | "off");
        }
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }

    /// Get a dotted key such as `ui.theme`.
    pub fn get_key(&self, key: &str) -> Option<String> {
        let v = toml::Value::try_from(self).ok()?;
        let mut cur = &v;
        for part in key.split('.') {
            cur = cur.get(part)?;
        }
        Some(match cur {
            toml::Value::String(s) => s.clone(),
            other => other.to_string(),
        })
    }

    /// Set a dotted key, validating the resulting configuration.
    pub fn set_key(&mut self, key: &str, value: &str) -> Result<()> {
        let parts: Vec<&str> = key.split('.').collect();
        if parts.len() != 2 {
            return Err(KitError::usage(format!(
                "Settings use section.key form, for example ui.theme (got {key:?})"
            )));
        }
        let mut table = toml::Value::try_from(self.clone())
            .map_err(|e| KitError::usage(format!("Could not serialize configuration: {e}")))?;
        let section = table
            .get_mut(parts[0])
            .and_then(|v| v.as_table_mut())
            .ok_or_else(|| KitError::usage(format!("Unknown settings section {:?}", parts[0])))?;
        let existing = section.get(parts[1]).cloned();
        let existing = match existing {
            Some(v) => v,
            // Optional keys (serde omits them when unset) are strings.
            None if key == "core.editor" => toml::Value::String(String::new()),
            None => {
                return Err(KitError::usage(format!(
                    "Unknown setting '{key}'. Run `kit config list` to see available settings."
                )))
            }
        };
        let new_val = match existing {
            toml::Value::Boolean(_) => match value.to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" | "1" => toml::Value::Boolean(true),
                "false" | "no" | "off" | "0" => toml::Value::Boolean(false),
                _ => {
                    return Err(KitError::usage(format!(
                        "Setting '{key}' expects true or false (got {value:?})"
                    )))
                }
            },
            toml::Value::String(_) => toml::Value::String(value.to_string()),
            _ => {
                return Err(KitError::usage(format!(
                    "Unsupported setting type for '{key}'"
                )))
            }
        };
        section.insert(parts[1].to_string(), new_val);
        let cfg: KitConfig = table
            .try_into()
            .map_err(|e| KitError::usage(format!("Invalid value for '{key}': {e}")))?;
        cfg.validate()?;
        *self = cfg;
        Ok(())
    }
}

/// Read a TOML settings file into a value, producing a friendly error.
fn parse_toml(text: &str, path: &Path) -> Result<toml::Value> {
    toml::from_str::<toml::Value>(text).map_err(|e| {
        KitError::usage(format!("Invalid TOML in {}: {e}", path.display()))
            .with_changed("Nothing was changed.")
            .with_hints([format!("Fix the syntax in {}", path.display())])
    })
}

/// Deep-merge `overlay` into `base` (overlay wins for scalars).
pub fn deep_merge(base: &mut toml::Value, overlay: toml::Value) {
    match (base, overlay) {
        (toml::Value::Table(b), toml::Value::Table(o)) => {
            for (k, v) in o {
                match b.get_mut(&k) {
                    Some(existing) => deep_merge(existing, v),
                    None => {
                        b.insert(k, v);
                    }
                }
            }
        }
        (b, o) => *b = o,
    }
}

/// Load the existing TOML value at `path` (or an empty table).
pub fn load_raw(path: &Path) -> Result<toml::Value> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse_toml(&text, path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Ok(toml::Value::Table(toml::map::Map::new()))
        }
        Err(e) => Err(KitError::usage(format!(
            "Could not read {}: {e}",
            path.display()
        ))),
    }
}

/// Write a single key into a TOML file, preserving unknown tables/keys.
pub fn write_key_to_file(path: &Path, key: &str, value: &str) -> Result<()> {
    let mut root = load_raw(path)?;
    let parts: Vec<&str> = key.split('.').collect();
    if parts.len() != 2 {
        return Err(KitError::usage(format!(
            "Settings use section.key form (got {key:?})"
        )));
    }
    let table = root
        .as_table_mut()
        .ok_or_else(|| KitError::usage("Configuration root must be a table"))?;
    let section = table
        .entry(parts[0].to_string())
        .or_insert_with(|| toml::Value::Table(toml::map::Map::new()));
    let section = section
        .as_table_mut()
        .ok_or_else(|| KitError::usage(format!("[{}] must be a table", parts[0])))?;
    // Parse value according to the type currently stored, or the schema
    // default when this key has not been written to the file yet. Without the
    // schema fallback, a first write of a boolean setting such as ui.mouse
    // would be stored as the string "false" and fail validation on load.
    let schema_default = toml::Value::try_from(KitConfig::default())
        .ok()
        .and_then(|v| v.get(parts[0]).and_then(|s| s.get(parts[1])).cloned());
    let existing = section.get(parts[1]).cloned().or(schema_default);
    let new_val = match existing {
        Some(toml::Value::Boolean(_)) => match value.to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => toml::Value::Boolean(true),
            "false" | "no" | "off" | "0" => toml::Value::Boolean(false),
            _ => {
                return Err(KitError::usage(format!(
                    "Setting '{key}' expects true or false (got {value:?})"
                )))
            }
        },
        _ => toml::Value::String(value.to_string()),
    };
    section.insert(parts[1].to_string(), new_val);
    let text = toml::to_string_pretty(&root)
        .map_err(|e| KitError::usage(format!("Could not serialize configuration: {e}")))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::fsutil::atomic_write(path, text.as_bytes())
}

/// Remove a key from a TOML file, if present.
pub fn remove_key_from_file(path: &Path, key: &str) -> Result<bool> {
    if !path.is_file() {
        return Ok(false);
    }
    let mut root = load_raw(path)?;
    let parts: Vec<&str> = key.split('.').collect();
    if parts.len() != 2 {
        return Err(KitError::usage(format!(
            "Settings use section.key form (got {key:?})"
        )));
    }
    let removed = root
        .get_mut(parts[0])
        .and_then(|v| v.as_table_mut())
        .and_then(|t| t.remove(parts[1]))
        .is_some();
    if removed {
        let text = toml::to_string_pretty(&root)
            .map_err(|e| KitError::usage(format!("Could not serialize configuration: {e}")))?;
        crate::fsutil::atomic_write(path, text.as_bytes())?;
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_validate() {
        let c = KitConfig::default();
        assert!(c.validate().is_ok());
        assert_eq!(c.workflow.default_pull_strategy, "ff-only");
        assert_eq!(c.ui.theme, "dark");
        assert!(c.workflow.automatic_recovery);
    }

    #[test]
    fn set_and_get_keys() {
        let mut c = KitConfig::default();
        c.set_key("ui.theme", "light").unwrap();
        assert_eq!(c.get_key("ui.theme").as_deref(), Some("light"));
        c.set_key("workflow.default_pull_strategy", "rebase")
            .unwrap();
        assert_eq!(
            c.get_key("workflow.default_pull_strategy").as_deref(),
            Some("rebase")
        );
        assert!(c.set_key("ui.theme", "neon").is_err());
        assert!(c
            .set_key("workflow.confirm_destructive_actions", "maybe")
            .is_err());
        assert!(c.set_key("nope.key", "x").is_err());
    }

    #[test]
    fn merge_and_write_roundtrip() {
        let dir = crate::fsutil::make_temp_dir("kit-cfg-test-").unwrap();
        let p = dir.join("config.toml");
        write_key_to_file(&p, "ui.theme", "light").unwrap();
        write_key_to_file(&p, "workflow.automatic_recovery", "false").unwrap();
        let raw = load_raw(&p).unwrap();
        assert_eq!(raw["ui"]["theme"].as_str(), Some("light"));
        assert_eq!(raw["workflow"]["automatic_recovery"].as_bool(), Some(false));
        assert!(remove_key_from_file(&p, "ui.theme").unwrap());
        let raw = load_raw(&p).unwrap();
        assert!(raw["ui"].get("theme").is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unknown_keys_rejected() {
        let v: std::result::Result<KitConfig, _> = toml::from_str("[ui]\nunknown = 1\n");
        assert!(v.is_err());
    }
}
