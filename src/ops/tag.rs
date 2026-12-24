//! Tags: lightweight and annotated creation, listing, inspection, deletion.

use crate::ctx::{resolve_commit, short_oid, Ctx};
use crate::error::GitResultExt;
use crate::term::Ui;
use kit_core::error::{KitError, Result};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct TagInfo {
    pub name: String,
    /// Commit the tag ultimately points to.
    pub commit: String,
    pub short_id: String,
    pub annotated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tagger: Option<String>,
}

pub fn list_tags(ctx: &Ctx) -> Result<Vec<TagInfo>> {
    let repo = &ctx.repo;
    let names = repo.tag_names(None).kit("list tags")?;
    let mut out = Vec::new();
    for name in names.iter().flatten() {
        let full = format!("refs/tags/{name}");
        let Ok(reference) = repo.find_reference(&full) else {
            continue;
        };
        let Some(target) = reference.target() else {
            continue;
        };
        let tag_obj = repo.find_tag(target).ok();
        let (annotated, message, tagger) = match &tag_obj {
            Some(t) => (
                true,
                t.message().map(|m| m.to_string()),
                t.tagger()
                    .map(|s| format!("{} <{}>", s.name().unwrap_or(""), s.email().unwrap_or(""))),
            ),
            None => (false, None, None),
        };
        let _ = (&annotated, &tagger);
        let commit = reference
            .peel_to_commit()
            .ok()
            .map(|c| c.id())
            .or_else(|| tag_obj.as_ref().map(|t| t.target_id()));
        let commit_oid = match commit {
            Some(o) => o,
            None => continue,
        };
        out.push(TagInfo {
            name: name.to_string(),
            commit: commit_oid.to_string(),
            short_id: short_oid(&commit_oid),
            annotated,
            message,
            tagger,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

pub fn print_tags(ui: &Ui, tags: &[TagInfo]) -> Result<()> {
    if ui.json {
        return ui.print_json(&serde_json::json!({ "tags": tags }));
    }
    if tags.is_empty() {
        ui.say("No tags yet. Create one with `kit tag create v1.0.0`.");
        return Ok(());
    }
    for t in tags {
        let kind = if t.annotated {
            "annotated"
        } else {
            "lightweight"
        };
        let first_line = t
            .message
            .as_deref()
            .and_then(|m| m.lines().next())
            .unwrap_or("");
        let mut line = format!("{} {} ({kind})", t.name, ui.dim(&t.short_id));
        if !first_line.is_empty() {
            line.push_str(&format!(" {first_line}"));
        }
        ui.say(&line);
    }
    Ok(())
}

pub fn create_tag(
    ctx: &Ctx,
    name: &str,
    rev: &str,
    message: Option<&str>,
    ui: &Ui,
) -> Result<TagInfo> {
    let repo = &ctx.repo;
    if name.trim().is_empty() {
        return Err(KitError::usage("A tag name cannot be empty."));
    }
    if repo.find_reference(&format!("refs/tags/{name}")).is_ok() {
        return Err(KitError::safety(format!("Tag '{name}' already exists."))
            .with_changed("Nothing was changed.")
            .with_hints([
                format!("Delete it first with `kit tag delete {name}`."),
                "Or choose a different tag name.".into(),
            ]));
    }
    let commit = resolve_commit(repo, rev)?;
    let obj = commit.as_object();
    let created = match message {
        Some(msg) if !msg.trim().is_empty() => {
            let sig = ctx.signature()?;
            repo.tag(name, obj, &sig, msg, false).kit_with(
                "create annotated tag",
                "The tag was not created.",
                &["Check that the tag name is valid (`v1.0.0`, for example)."],
            )?
        }
        _ => repo.tag_lightweight(name, obj, false).kit_with(
            "create lightweight tag",
            "The tag was not created.",
            &["Check that the tag name is valid (`v1.0.0`, for example)."],
        )?,
    };
    let info = TagInfo {
        name: name.to_string(),
        commit: created.to_string(),
        short_id: short_oid(&created),
        annotated: message.map(|m| !m.trim().is_empty()).unwrap_or(false),
        message: message.map(|m| m.to_string()),
        tagger: None,
    };
    if ui.json {
        ui.print_json(&info)?;
    } else {
        ui.say(&format!(
            "Created {} tag '{}' at {}",
            if info.annotated {
                "annotated"
            } else {
                "lightweight"
            },
            ui.sky(name),
            info.short_id
        ));
    }
    Ok(info)
}

pub fn delete_tag(ctx: &Ctx, name: &str, ui: &Ui) -> Result<()> {
    let full = format!("refs/tags/{name}");
    if ctx.repo.find_reference(&full).is_err() {
        return Err(KitError::not_found(format!("Tag '{name}' does not exist."))
            .with_hints(["List tags with `kit tag`."]));
    }
    ctx.repo.tag_delete(name).kit_with(
        "delete tag",
        "The tag was not deleted.",
        &["Check repository permissions."],
    )?;
    if ui.json {
        ui.print_json(&serde_json::json!({ "deleted": name }))?;
    } else {
        ui.say(&format!("Deleted tag '{}'.", ui.sky(name)));
    }
    Ok(())
}

pub fn show_tag(ctx: &Ctx, name: &str, ui: &Ui) -> Result<()> {
    let full = format!("refs/tags/{name}");
    let reference = ctx.repo.find_reference(&full).map_err(|_| {
        KitError::not_found(format!("Tag '{name}' does not exist."))
            .with_hints(["List tags with `kit tag`."])
    })?;
    let target = reference
        .target()
        .ok_or_else(|| KitError::integrity("Tag has no target."))?;
    let tag_obj = ctx.repo.find_tag(target).ok();
    let commit_obj = reference.peel_to_commit().ok();
    let commit_id = commit_obj
        .as_ref()
        .map(|c| c.id().to_string())
        .unwrap_or_default();
    if ui.json {
        let value = serde_json::json!({
            "name": name,
            "annotated": tag_obj.is_some(),
            "tag_object": if tag_obj.is_some() { Some(target.to_string()) } else { None },
            "commit": commit_id,
            "message": tag_obj.as_ref().and_then(|t| t.message().map(|m| m.to_string())),
            "tagger": tag_obj.as_ref().and_then(|t| t.tagger()).map(|s| format!("{} <{}>", s.name().unwrap_or(""), s.email().unwrap_or(""))),
        });
        return ui.print_json(&value);
    }
    ui.say(&format!("tag {}", ui.sky(name)));
    if let Some(t) = &tag_obj {
        ui.say("Type:   annotated");
        if let Some(tagger) = t.tagger() {
            ui.say(&format!(
                "Tagger: {} <{}>",
                tagger.name().unwrap_or(""),
                tagger.email().unwrap_or("")
            ));
        }
        ui.say("");
        if let Some(m) = t.message() {
            ui.say(m.trim_end());
            ui.say("");
        }
    } else {
        ui.say("Type:   lightweight");
    }
    ui.say(&format!("Commit: {commit_id}"));
    if let Some(c) = &commit_obj {
        ui.say(&format!("Summary: {}", c.summary().unwrap_or("")));
    }
    Ok(())
}
