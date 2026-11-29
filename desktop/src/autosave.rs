//! Crash-recovery snapshots for open documents.
//!
//! Periodically writes a self-contained `.sumi` snapshot plus a `.origin` JSON sidecar into
//! `app_dir()/recovery/`. Snapshots never overwrite the user's original file, are cleaned up on
//! manual save, tab close, or normal exit, and are surfaced in the Gallery after an unexpected exit.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use sumi_core::CanvasSession;

/// Metadata stored alongside each crash-recovery `.sumi` snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryIdentity {
    pub session_id: u64,
    pub name: String,
    pub original: Option<String>,
    pub artwork_dir: Option<String>,
    pub generation: u64,
    pub saved_unix: u64,
}

/// One recoverable draft discovered in the recovery folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryEntry {
    pub path: PathBuf,
    pub identity: RecoveryIdentity,
}

pub fn recovery_dir() -> PathBuf {
    crate::files::app_dir().join("recovery")
}

pub fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn safe_stem(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' { ch } else { '_' })
        .take(48)
        .collect();
    if cleaned.is_empty() { "untitled".to_owned() } else { cleaned }
}

fn base_name(session_id: u64, title: &str) -> String {
    format!("{}-{session_id:016x}.sumi", safe_stem(title))
}

fn origin_path(recovery: &Path) -> PathBuf {
    let mut name = recovery.file_name().unwrap_or_default().to_os_string();
    name.push(".origin");
    recovery.with_file_name(name)
}

fn backup_paths(recovery: &Path, origin: &Path) -> (PathBuf, PathBuf) {
    let mut r_bak = recovery.file_name().unwrap_or_default().to_os_string();
    r_bak.push(".bak");
    let mut o_bak = origin.file_name().unwrap_or_default().to_os_string();
    o_bak.push(".bak");
    (recovery.with_file_name(r_bak), origin.with_file_name(o_bak))
}

/// Writes `bytes` + sidecar JSON atomically into `dir` using temp files and `.bak` rollback.
pub fn write_recovery_in(dir: &Path, identity: &RecoveryIdentity, bytes: &[u8]) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let tmp_data = dir.join(format!(".sumi-rec-{:016x}.sumi.tmp", identity.session_id));
    let write_res = (|| {
        let mut f = fs::File::create(&tmp_data)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok::<(), std::io::Error>(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_data);
        return Err(err);
    }
    commit_pair(dir, identity, &tmp_data)
}

/// Serializes `session` directly to a temp `.sumi` in `recovery_dir()` and commits atomically.
pub fn write_recovery_from_session(
    identity: &RecoveryIdentity,
    session: &CanvasSession,
    seed: u64,
) -> std::io::Result<PathBuf> {
    let dir = recovery_dir();
    fs::create_dir_all(&dir)?;
    let tmp_data = dir.join(format!(".sumi-rec-{:016x}.sumi.tmp", identity.session_id));
    let _ = fs::remove_file(&tmp_data);
    if let Err(err) = session.export_package(tmp_data.to_string_lossy().into_owned(), seed, None) {
        let _ = fs::remove_file(&tmp_data);
        return Err(std::io::Error::other(err.to_string()));
    }
    commit_pair(&dir, identity, &tmp_data)
}

fn serialize_identity(identity: &RecoveryIdentity) -> Vec<u8> {
    let clean = |s: &str| s.replace(['\r', '\n'], " ");
    let mut lines = vec![
        format!("session_id {}", identity.session_id),
        format!("name {}", clean(&identity.name)),
        format!("generation {}", identity.generation),
        format!("saved_unix {}", identity.saved_unix),
    ];
    if let Some(orig) = &identity.original {
        lines.push(format!("original {}", clean(orig)));
    }
    if let Some(dir) = &identity.artwork_dir {
        lines.push(format!("artwork_dir {}", clean(dir)));
    }
    (lines.join("\n") + "\n").into_bytes()
}

fn parse_identity(raw: &[u8]) -> Option<RecoveryIdentity> {
    let text = std::str::from_utf8(raw).ok()?;
    let mut session_id = None;
    let mut name = None;
    let mut original = None;
    let mut artwork_dir = None;
    let mut generation = None;
    let mut saved_unix = None;
    for line in text.lines() {
        let Some((key, val)) = line.split_once(' ') else { continue };
        match key {
            "session_id" => session_id = val.parse().ok(),
            "name" => name = Some(val.to_owned()),
            "original" => original = (!val.is_empty()).then(|| val.to_owned()),
            "artwork_dir" => artwork_dir = (!val.is_empty()).then(|| val.to_owned()),
            "generation" => generation = val.parse().ok(),
            "saved_unix" => saved_unix = val.parse().ok(),
            _ => {}
        }
    }
    Some(RecoveryIdentity {
        session_id: session_id?,
        name: name.filter(|s| !s.is_empty()).unwrap_or_else(|| "Untitled".to_owned()),
        original,
        artwork_dir,
        generation: generation.unwrap_or(0),
        saved_unix: saved_unix.unwrap_or(0),
    })
}

fn commit_pair(dir: &Path, identity: &RecoveryIdentity, tmp_data: &Path) -> std::io::Result<PathBuf> {
    let target = dir.join(base_name(identity.session_id, &identity.name));
    let origin = origin_path(&target);
    let tmp_origin = dir.join(format!(".sumi-rec-{:016x}.origin.tmp", identity.session_id));
    let sidecar = serialize_identity(identity);
    let write_origin = (|| {
        let mut f = fs::File::create(&tmp_origin)?;
        f.write_all(&sidecar)?;
        f.sync_all()?;
        Ok::<(), std::io::Error>(())
    })();
    if let Err(err) = write_origin {
        let _ = fs::remove_file(tmp_data);
        let _ = fs::remove_file(&tmp_origin);
        return Err(err);
    }

    // Remove any stale snapshots with an older stem for the same `session_id`.
    remove_other_stems_in(dir, identity.session_id, &target);

    let (data_bak, origin_bak) = backup_paths(&target, &origin);
    let _ = fs::remove_file(&data_bak);
    let _ = fs::remove_file(&origin_bak);

    let had_data = target.exists();
    let had_origin = origin.exists();
    if had_data {
        fs::rename(&target, &data_bak)?;
    }
    if had_origin && let Err(err) = fs::rename(&origin, &origin_bak) {
        if had_data {
            let _ = fs::rename(&data_bak, &target);
        }
        let _ = fs::remove_file(tmp_data);
        let _ = fs::remove_file(&tmp_origin);
        return Err(err);
    }

    if let Err(err) = fs::rename(tmp_data, &target).and_then(|()| fs::rename(&tmp_origin, &origin)) {
        let _ = fs::remove_file(tmp_data);
        let _ = fs::remove_file(&tmp_origin);
        if had_data {
            let _ = fs::rename(&data_bak, &target);
        }
        if had_origin {
            let _ = fs::rename(&origin_bak, &origin);
        }
        return Err(err);
    }

    let _ = fs::remove_file(&data_bak);
    let _ = fs::remove_file(&origin_bak);
    Ok(target)
}

fn remove_other_stems_in(dir: &Path, session_id: u64, keep: &Path) {
    let suffix = format!("-{session_id:016x}.sumi");
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == keep {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if name.starts_with('.') {
            continue;
        }
        if name.ends_with(&suffix) {
            let _ = fs::remove_file(&path);
            let _ = fs::remove_file(origin_path(&path));
        }
    }
}

/// Lists recoverable snapshots in `dir`, excluding any active `session_id`s, newest first.
pub fn list_recoveries_in(dir: &Path, exclude_sessions: &[u64]) -> Vec<RecoveryEntry> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if name.starts_with('.') || !name.ends_with(".sumi") {
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let sidecar = origin_path(&path);
        let Ok(raw) = fs::read(&sidecar) else { continue };
        let Some(identity) = parse_identity(&raw) else { continue };
        if exclude_sessions.contains(&identity.session_id) {
            continue;
        }
        found.push(RecoveryEntry { path, identity });
    }
    found.sort_by(|a, b| b.identity.saved_unix.cmp(&a.identity.saved_unix));
    found
}

pub fn list_recoveries(exclude_sessions: &[u64]) -> Vec<RecoveryEntry> {
    list_recoveries_in(&recovery_dir(), exclude_sessions)
}

/// Removes any snapshot and `.origin` sidecar matching `session_id` in `dir`.
pub fn remove_recovery_in(dir: &Path, session_id: u64) {
    let suffix = format!("-{session_id:016x}.sumi");
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if name.ends_with(&suffix) {
            let _ = fs::remove_file(&path);
            let _ = fs::remove_file(origin_path(&path));
        }
    }
}

pub fn remove_recovery(session_id: u64) {
    remove_recovery_in(&recovery_dir(), session_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_recovery_writes_lists_excludes_active_and_removes() {
        let dir = std::env::temp_dir().join(format!("sumi-recovery-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let id1 = RecoveryIdentity {
            session_id: 11,
            name: "Sketch One".to_owned(),
            original: Some("/tmp/one.sumi".to_owned()),
            artwork_dir: Some("art1".to_owned()),
            generation: 5,
            saved_unix: 100,
        };
        let id2 = RecoveryIdentity {
            session_id: 22,
            name: "Manga Page".to_owned(),
            original: None,
            artwork_dir: Some("art2".to_owned()),
            generation: 9,
            saved_unix: 200,
        };
        write_recovery_in(&dir, &id1, b"PK\x03\x04one").expect("write id1");
        write_recovery_in(&dir, &id2, b"PK\x03\x04two").expect("write id2");

        // Overwrite id1 with a newer generation and verify no leftover `.bak`/`.tmp` are listed.
        let id1_v2 = RecoveryIdentity { generation: 8, saved_unix: 250, ..id1.clone() };
        let path1 = write_recovery_in(&dir, &id1_v2, b"PK\x03\x04one-v2").expect("overwrite id1");
        assert_eq!(fs::read(&path1).expect("read"), b"PK\x03\x04one-v2");

        let listed = list_recoveries_in(&dir, &[]);
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].identity.session_id, 11, "newest saved_unix first");
        assert_eq!(listed[0].identity.generation, 8);
        assert_eq!(listed[1].identity.session_id, 22);

        let filtered = list_recoveries_in(&dir, &[11]);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].identity.session_id, 22);

        remove_recovery_in(&dir, 11);
        let after = list_recoveries_in(&dir, &[]);
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].identity.session_id, 22);
        let _ = fs::remove_dir_all(&dir);
    }
}
