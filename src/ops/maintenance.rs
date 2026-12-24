//! Lightweight, honest local integrity summary used by `kit doctor`.

use git2::{ObjectType, Repository};
use serde::Serialize;

#[derive(Debug, Clone, Default, Serialize)]
pub struct FsckSummary {
    pub ref_count: usize,
    pub broken_refs: Vec<String>,
    pub loose_objects: usize,
    pub packed_objects: usize,
    /// Some(true) when HEAD's commit and tree are readable; Some(false) when
    /// they are not; None when there is no commit yet.
    pub readable_oid: Option<bool>,
    pub note: Option<String>,
}

fn count_loose(repo: &Repository) -> usize {
    let objdir = repo.path().join("objects");
    let mut count = 0usize;
    if let Ok(entries) = std::fs::read_dir(&objdir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.len() == 2 && name.chars().all(|c| c.is_ascii_hexdigit()) {
                if let Ok(inner) = std::fs::read_dir(e.path()) {
                    count += inner
                        .flatten()
                        .filter(|f| {
                            let n = f.file_name().to_string_lossy().to_string();
                            n.len() == 38 && n.chars().all(|c| c.is_ascii_hexdigit())
                        })
                        .count();
                }
            }
        }
    }
    count
}

fn count_packed(repo: &Repository) -> usize {
    let packdir = repo.path().join("objects").join("pack");
    let mut count = 0usize;
    if let Ok(entries) = std::fs::read_dir(&packdir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.ends_with(".idx") {
                // Best-effort: the pack index ends with a 256-entry fanout
                // table of big-endian u32 counts; its final entry is the total
                // object count in the pack.
                if let Ok(bytes) = std::fs::read(e.path()) {
                    if let Some(rest) = bytes.get(bytes.len().saturating_sub(4)..) {
                        if rest.len() == 4 {
                            let n = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]);
                            count += n as usize;
                        }
                    }
                }
            }
        }
    }
    count
}

/// Check that refs peel, HEAD's tree reads, and count loose/packed objects.
/// This is not a substitute for `git fsck --full`.
pub fn fsck_repo_summary(repo: &Repository) -> FsckSummary {
    let mut summary = FsckSummary::default();
    if let Ok(refs) = repo.references() {
        for r in refs.flatten() {
            summary.ref_count += 1;
            let name = r.name().unwrap_or("(unnamed)").to_string();
            // Every reference must resolve to some object in the odb.
            let ok = if let Some(target) = r.target() {
                repo.find_object(target, None).is_ok()
            } else {
                r.resolve().is_ok()
            };
            if !ok {
                summary.broken_refs.push(name);
            }
        }
    }
    summary.readable_oid = match repo.head() {
        Ok(head) => match head.peel_to_commit() {
            Ok(commit) => Some(commit.tree().is_ok()),
            Err(_) => Some(false),
        },
        Err(_) => None, // unborn branch
    };
    summary.loose_objects = count_loose(repo);
    // Only count packed objects when there are pack files; avoid false errors.
    let has_packs = std::fs::read_dir(repo.path().join("objects").join("pack"))
        .map(|mut it| {
            it.any(|e| {
                e.map(|e| e.file_name().to_string_lossy().ends_with(".idx"))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false);
    if has_packs {
        summary.packed_objects = count_packed(repo);
        summary.note = Some(format!(
            "{} packed object(s) counted from pack index files.",
            summary.packed_objects
        ));
    }
    // Touch ObjectType so imports stay meaningful across libgit2 versions.
    let _ = ObjectType::Commit;
    summary
}
