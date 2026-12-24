//! `kit config`: kit's TOML settings plus the Git settings people change every
//! day (user.name, user.email, commit signing, editor…).

use crate::ctx::Ctx;
use crate::error::git_error;
use crate::interact::resolve_editor;
use crate::term::Ui;
use git2::Config;
use kit_core::config::{remove_key_from_file, write_key_to_file, KitConfig};
use kit_core::error::{ErrorKind, KitError, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;

/// All settings stored in kit's own TOML configuration.
pub const KIT_KEYS: &[&str] = &[
    "core.editor",
    "core.default_branch",
    "ui.theme",
    "ui.animations",
    "ui.mouse",
    "ui.dashboard_on_start",
    "workflow.default_pull_strategy",
    "workflow.confirm_destructive_actions",
    "workflow.automatic_recovery",
    "workflow.run_hooks",
    "performance.parallel",
];

/// Common Git settings shown by `kit config list` and accepted by
/// `kit config set/get/unset`.
pub const GIT_KEYS: &[&str] = &[
    "user.name",
    "user.email",
    "user.signingkey",
    "commit.gpgsign",
    "core.editor",
    "core.hooksPath",
    "init.defaultBranch",
    "pull.rebase",
];

pub fn is_kit_key(key: &str) -> bool {
    KIT_KEYS.contains(&key)
}

fn is_git_key(key: &str) -> bool {
    GIT_KEYS.contains(&key)
        || key.starts_with("remote.")
        || key.starts_with("branch.")
        || key.starts_with("alias.")
}

fn validate_key(key: &str) -> Result<()> {
    let k = key.trim();
    if k.is_empty()
        || k.starts_with('.')
        || k.ends_with('.')
        || k.contains("..")
        || k.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(KitError::usage(format!(
            "Invalid configuration key {key:?}. Keys look like ui.theme or user.name."
        )));
    }
    Ok(())
}

fn repo_required() -> KitError {
    KitError::not_repository("This configuration change needs a repository (or pass --global).")
        .with_changed("Nothing was changed.")
        .with_hints([
            "Run the command inside a repository for a local setting.",
            "Add --global to change your personal settings for every repository.",
        ])
}

fn global_kit_path() -> Option<PathBuf> {
    std::env::var_os("KIT_CONFIG_FILE")
        .map(PathBuf::from)
        .or_else(KitConfig::global_path)
}

fn target_kit_path(ctx: Option<&Ctx>, global: bool) -> Result<PathBuf> {
    if global {
        global_kit_path()
            .ok_or_else(|| KitError::generic("Could not locate your home configuration directory."))
    } else {
        let ctx = ctx.ok_or_else(repo_required)?;
        Ok(KitConfig::local_path(&ctx.root))
    }
}

fn open_git_config(ctx: Option<&Ctx>, global: bool) -> Result<Config> {
    if global {
        let mut def = Config::open_default().map_err(|e| git_error(e, "open Git configuration"))?;
        def.open_global()
            .map_err(|e| git_error(e, "open global Git configuration"))
    } else {
        let ctx = ctx.ok_or_else(repo_required)?;
        ctx.repo
            .config()
            .map_err(|e| git_error(e, "open repository configuration"))
    }
}

fn effective(ctx: Option<&Ctx>) -> Result<KitConfig> {
    match ctx {
        Some(c) => Ok(c.cfg.clone()),
        None => KitConfig::load(None),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ConfigValue {
    pub key: String,
    pub value: Option<String>,
    pub source: String,
}

fn kit_value(cfg: &KitConfig, key: &str) -> Option<String> {
    // Optional keys are omitted from serialized TOML when unset.
    cfg.get_key(key)
}

pub fn get(ctx: Option<&Ctx>, key: &str, global: bool, git_flag: bool) -> Result<ConfigValue> {
    validate_key(key)?;
    let use_git = if git_flag {
        true
    } else if is_kit_key(key) {
        false
    } else if is_git_key(key) {
        true
    } else {
        return Err(unknown_key(key));
    };
    if use_git {
        let cfg = open_git_config(ctx, global)?;
        let value = cfg.get_string(key).ok();
        Ok(ConfigValue {
            key: key.to_string(),
            value,
            source: if global {
                "git-global".to_string()
            } else {
                "git-local".to_string()
            },
        })
    } else {
        let cfg = effective(ctx)?;
        Ok(ConfigValue {
            key: key.to_string(),
            value: kit_value(&cfg, key),
            source: if global {
                "kit-global".into()
            } else {
                "kit".into()
            },
        })
    }
}

fn unknown_key(key: &str) -> KitError {
    KitError::usage(format!("Unknown setting '{key}'."))
        .with_changed("Nothing was changed.")
        .with_hints([
            "Run `kit config list` to see the supported settings.",
            "kit settings include ui.theme, workflow.default_pull_strategy, core.default_branch, core.editor.",
            "Git settings include user.name, user.email, commit.gpgsign, core.hooksPath.",
        ])
}

pub fn print_value(ui: &Ui, v: &ConfigValue) -> Result<()> {
    if ui.json {
        return ui.print_json(v);
    }
    match &v.value {
        Some(val) => {
            if !ui.quiet {
                println!("{val}");
            }
        }
        None => {
            if !ui.quiet {
                eprintln!("{} is not set.", v.key);
            }
        }
    }
    Ok(())
}

pub fn set(
    ctx: Option<&Ctx>,
    key: &str,
    value: &str,
    global: bool,
    git_flag: bool,
) -> Result<ConfigValue> {
    validate_key(key)?;
    if value.contains('\n') || value.contains('\r') {
        return Err(KitError::usage(
            "Configuration values cannot contain newlines.",
        ));
    }
    let use_git = if git_flag {
        true
    } else if is_kit_key(key) {
        false
    } else {
        is_git_key(key)
    };
    if !use_git && !is_kit_key(key) && !is_git_key(key) {
        return Err(unknown_key(key));
    }
    if use_git {
        let mut cfg = open_git_config(ctx, global)?;
        cfg.set_str(key, value)
            .map_err(|e| friendly_git_write_error(e, key, value))?;
        Ok(ConfigValue {
            key: key.to_string(),
            value: Some(value.to_string()),
            source: if global {
                "git-global".into()
            } else {
                "git-local".into()
            },
        })
    } else {
        // Validate against the currently effective configuration first.
        let mut probe = effective(ctx)?;
        probe.set_key(key, value).map_err(|e| {
            if e.kind == ErrorKind::Usage {
                e.with_changed("Nothing was changed.")
                    .with_hints(["Run `kit config list` to see valid settings and values."])
            } else {
                e
            }
        })?;
        let path = target_kit_path(ctx, global)?;
        write_key_to_file(&path, key, value)?;
        Ok(ConfigValue {
            key: key.to_string(),
            value: Some(value.to_string()),
            source: if global {
                "kit-global".into()
            } else {
                "kit-local".into()
            },
        })
    }
}

fn friendly_git_write_error(e: git2::Error, key: &str, value: &str) -> KitError {
    let mut err = git_error(e, &format!("set '{key}'"));
    err.changed = Some("Nothing was changed.".into());
    if key == "commit.gpgsign" {
        let lower = value.to_ascii_lowercase();
        if !matches!(
            lower.as_str(),
            "true" | "false" | "yes" | "no" | "on" | "off" | "1" | "0"
        ) {
            err.message = format!("commit.gpgsign expects true or false (got {value:?}).");
        }
    }
    err
}

pub fn unset(ctx: Option<&Ctx>, key: &str, global: bool, git_flag: bool) -> Result<ConfigValue> {
    validate_key(key)?;
    let use_git = if git_flag {
        true
    } else if is_kit_key(key) {
        false
    } else {
        is_git_key(key)
    };
    if !use_git && !is_kit_key(key) && !is_git_key(key) {
        return Err(unknown_key(key));
    }
    if use_git {
        let mut cfg = open_git_config(ctx, global)?;
        match cfg.remove(key) {
            Ok(()) => Ok(ConfigValue {
                key: key.to_string(),
                value: None,
                source: if global {
                    "git-global".into()
                } else {
                    "git-local".into()
                },
            }),
            Err(e) => {
                let code = e.code();
                let mut err = git_error(e, &format!("unset '{key}'"));
                if code == git2::ErrorCode::NotFound {
                    err.kind = ErrorKind::NotFound;
                    err.message = format!("Setting '{key}' was not set in this scope.");
                }
                Err(err)
            }
        }
    } else {
        let path = target_kit_path(ctx, global)?;
        if !remove_key_from_file(&path, key)? {
            return Err(KitError::not_found(format!(
                "Setting '{key}' is not set in {}.",
                path.display()
            )));
        }
        Ok(ConfigValue {
            key: key.to_string(),
            value: None,
            source: if global {
                "kit-global".into()
            } else {
                "kit-local".into()
            },
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ConfigListing {
    pub kit: Vec<ConfigValue>,
    pub git: Vec<ConfigValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_kit_file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub global_kit_file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_git_file: Option<String>,
}

pub fn list(ctx: Option<&Ctx>, git_flag: bool) -> Result<ConfigListing> {
    let cfg = effective(ctx)?;
    let mut kit = Vec::new();
    if !git_flag {
        for key in KIT_KEYS {
            kit.push(ConfigValue {
                key: key.to_string(),
                value: kit_value(&cfg, key),
                source: "kit".into(),
            });
        }
    }
    let mut git = Vec::new();
    if let Ok(Some(ctx)) = Ok::<_, ()>(ctx) {
        if let Ok(gcfg) = ctx.repo.config() {
            for key in GIT_KEYS {
                if let Ok(v) = gcfg.get_string(key) {
                    git.push(ConfigValue {
                        key: key.to_string(),
                        value: Some(v),
                        source: "git".into(),
                    });
                }
            }
        }
    }
    if git_flag {
        // Show global values when no repository is available.
        if git.is_empty() {
            if let Ok(g) = open_git_config(ctx, true) {
                for key in GIT_KEYS {
                    if let Ok(v) = g.get_string(key) {
                        git.push(ConfigValue {
                            key: key.to_string(),
                            value: Some(v),
                            source: "git-global".into(),
                        });
                    }
                }
            }
        }
    }
    let local_git_file = ctx.map(|c| c.repo.path().join("config").display().to_string());
    Ok(ConfigListing {
        kit,
        git,
        local_kit_file: ctx.map(|c| KitConfig::local_path(&c.root).display().to_string()),
        global_kit_file: global_kit_path().map(|p| p.display().to_string()),
        local_git_file,
    })
}

pub fn print_listing(ui: &Ui, list: &ConfigListing) -> Result<()> {
    if ui.json {
        return ui.print_json(list);
    }
    if !list.kit.is_empty() {
        ui.say(&ui.sky("kit settings").to_string());
        for v in &list.kit {
            let val = v.value.clone().unwrap_or_else(|| "(auto)".into());
            ui.say(&format!("  {:<40} {}", v.key, ui.bold(&val)));
        }
    }
    if !list.git.is_empty() {
        ui.say("");
        ui.say(&ui.sky("Git settings").to_string());
        for v in &list.git {
            let val = v.value.clone().unwrap_or_default();
            // Never print credentials even if a key somehow maps here.
            let display = if v.key.contains("password") || v.key.contains("token") {
                "(hidden)".to_string()
            } else {
                val
            };
            ui.say(&format!("  {:<40} {}", v.key, ui.bold(&display)));
        }
    }
    if let Some(f) = &list.local_kit_file {
        ui.say("");
        ui.say(&format!("Repository kit settings: {f}"));
    }
    if let Some(f) = &list.global_kit_file {
        ui.say(&format!("Global kit settings:     {f}"));
    }
    ui.say(
        "Change a value with: kit config set <key> <value>   (add --global for all repositories)",
    );
    Ok(())
}

/// `kit config edit`: open the kit TOML file in the user's editor.
pub fn edit(ctx: Option<&Ctx>, global: bool, ui: &Ui) -> Result<()> {
    let path = target_kit_path(ctx, global)?;
    if !path.exists() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                KitError::generic(format!("Could not create {}: {e}", parent.display()))
            })?;
        }
        let initial = match ctx {
            Some(c) if !global => format!(
                "# kit settings for this repository\ncore.default_branch = \"{}\"\n",
                c.cfg.core.default_branch
            ),
            _ => "# kit settings for every repository\n[core]\n# editor = \"nano\"\ndefault_branch = \"main\"\n\n[ui]\ntheme = \"dark\"\n\n[workflow]\ndefault_pull_strategy = \"ff-only\"\n".to_string(),
        };
        std::fs::write(&path, initial)
            .map_err(|e| KitError::generic(format!("Could not write {}: {e}", path.display())))?;
    }
    let mut cmd = match ctx {
        Some(c) => {
            let e = resolve_editor(c)?;
            let mut cmd = Command::new(&e[0]);
            cmd.args(&e[1..]);
            cmd
        }
        None => {
            let ed = std::env::var("VISUAL")
                .or_else(|_| std::env::var("EDITOR"))
                .unwrap_or_else(|_| "vi".into());
            let mut parts = ed.split_whitespace();
            let prog = parts.next().unwrap_or("vi");
            let mut cmd = Command::new(prog);
            cmd.args(parts);
            cmd
        }
    };
    cmd.arg(&path);
    let status = cmd.status().map_err(|e| {
        KitError::generic(format!("Could not start your editor: {e}")).with_hints([
            "Set one with: kit config set core.editor \"nano\"".to_string(),
            "Or edit the file directly: ".to_string() + &path.display().to_string(),
        ])
    })?;
    if !status.success() {
        return Err(KitError::cancelled()
            .with_changed("The configuration file was not changed by your editor."));
    }
    // Validate after editing.
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    if let Err(e) = toml::from_str::<KitConfig>(&text) {
        return Err(KitError::usage(format!(
            "The configuration in {} is not valid: {e}",
            path.display()
        ))
        .with_hints(["Fix the syntax or values, or revert your edit."]));
    }
    if ui.json {
        ui.print_json(&serde_json::json!({"edited": path.display().to_string()}))?;
    } else {
        ui.say(&format!("Configuration saved: {}", path.display()));
    }
    Ok(())
}

/// Convert a Git config key check for callers.
pub fn looks_like_git_key(key: &str) -> bool {
    is_git_key(key)
}

#[allow(dead_code)]
fn _p(_: &Path) {}
