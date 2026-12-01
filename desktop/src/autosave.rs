//! Crash-recovery snapshots for open documents.
//!
//! Periodically writes a self-contained `.sumi` snapshot plus a `.origin` metadata sidecar into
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

/// Generates a non-zero session ID unique across process launches so a new launch's tabs never
/// collide with, hide, or overwrite an earlier crashed run's recovery snapshots.
pub fn next_session_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = u64::from(std::process::id());
    // SplitMix64 mixing so rapid calls and different PIDs/launches stay collision-free.
    let mut z = nanos.wrapping_add(pid.rotate_left(21)).wrapping_add(seq.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)).max(1)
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

/// Writes `bytes` and metadata into `dir` using temp files and `.bak` rollback.
#[cfg(test)]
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
    let result = commit_staged_pair(dir, identity, tmp_data);
    if result.is_err() {
        let _ = fs::remove_file(tmp_data);
        let _ = fs::remove_file(dir.join(format!(".sumi-rec-{:016x}.origin.tmp", identity.session_id)));
    }
    result
}

fn lock_recoveries(dir: &Path) -> std::io::Result<fs::File> {
    // A second instance may list or dismiss recoveries while the first is publishing one.
    let file = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(dir.join(".lock"))?;
    file.lock()?;
    Ok(file)
}

fn commit_staged_pair(dir: &Path, identity: &RecoveryIdentity, tmp_data: &Path) -> std::io::Result<PathBuf> {
    let _lock = lock_recoveries(dir)?;
    let target = dir.join(base_name(identity.session_id, &identity.name));
    let origin = origin_path(&target);
    let tmp_origin = dir.join(format!(".sumi-rec-{:016x}.origin.tmp", identity.session_id));
    {
        let mut f = fs::File::create(&tmp_origin)?;
        f.write_all(&serialize_identity(identity))?;
        f.sync_all()?;
    }

    restore_interrupted_pair(&target)?;
    let (data_bak, origin_bak) = backup_paths(&target, &origin);
    let _ = fs::remove_file(&data_bak);
    let _ = fs::remove_file(&origin_bak);

    let commit = (|| {
        if target.is_file() {
            fs::rename(&target, &data_bak)?;
        }
        if origin.is_file() {
            fs::rename(&origin, &origin_bak)?;
        }
        fs::rename(tmp_data, &target)?;
        if let Err(err) = fs::rename(&tmp_origin, &origin) {
            let _ = fs::remove_file(&target);
            return Err(err);
        }
        Ok(())
    })();
    if let Err(err) = commit {
        restore_interrupted_pair(&target)?;
        return Err(err);
    }

    let _ = fs::remove_file(&data_bak);
    let _ = fs::remove_file(&origin_bak);
    // Only remove older stems for this session_id after the new pair is safely committed.
    remove_session_files(dir, identity.session_id, Some(&target));
    Ok(target)
}

fn snapshot_name(name: &str) -> Option<(&str, u64)> {
    if name.starts_with('.') {
        return None;
    }
    let (stem, _) = name.split_once(".sumi")?;
    let (_, id) = stem.rsplit_once('-')?;
    (id.len() == 16).then_some(())?;
    let id = u64::from_str_radix(id, 16).ok()?;
    let live_name = name.get(..stem.len() + ".sumi".len())?;
    matches!(name.get(live_name.len()..)?, "" | ".origin" | ".bak" | ".origin.bak").then_some((live_name, id))
}

fn remove_session_files(dir: &Path, session_id: u64, keep: Option<&Path>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let keep = keep.and_then(Path::file_name);
    for entry in entries.flatten() {
        let name = entry.file_name();
        if let Some((live_name, id)) = name.to_str().and_then(snapshot_name)
            && id == session_id
            && keep != Some(std::ffi::OsStr::new(live_name))
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn restore_interrupted_pair(target: &Path) -> std::io::Result<()> {
    let origin = origin_path(target);
    let (data_bak, origin_bak) = backup_paths(target, &origin);
    if target.is_file() && origin.is_file() {
        return Ok(());
    }
    // Publish the sidecar last in both directions. Its absence means the new pair is incomplete.
    if data_bak.is_file() {
        fs::rename(&data_bak, target)?;
    }
    if target.is_file() && !origin.is_file() && origin_bak.is_file() {
        fs::rename(&origin_bak, &origin)?;
    }
    Ok(())
}

/// Lists recoverable snapshots in `dir`, excluding any active `session_id`s, newest first.
pub fn list_recoveries_in(dir: &Path, exclude_sessions: &[u64]) -> Vec<RecoveryEntry> {
    let lock = lock_recoveries(dir).ok();
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut found = Vec::new();
    let mut snapshots = std::collections::BTreeSet::new();
    for name in entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()) {
        if let Some((live_name, id)) = snapshot_name(&name)
            && !exclude_sessions.contains(&id)
        {
            snapshots.insert((dir.join(live_name), id));
        }
    }
    for (path, id) in snapshots {
        if (lock.is_some() && restore_interrupted_pair(&path).is_err()) || !path.is_file() {
            continue;
        }
        let sidecar = origin_path(&path);
        let Ok(raw) = fs::read(&sidecar) else { continue };
        let Some(identity) = parse_identity(&raw) else { continue };
        if identity.session_id != id {
            continue;
        }
        found.push(RecoveryEntry { path, identity });
    }
    found.sort_by_key(|a| std::cmp::Reverse(a.identity.saved_unix));
    found
}

pub fn list_recoveries(exclude_sessions: &[u64]) -> Vec<RecoveryEntry> {
    list_recoveries_in(&recovery_dir(), exclude_sessions)
}

/// Removes any snapshot and `.origin` sidecar matching `session_id` in `dir`.
pub fn remove_recovery_in(dir: &Path, session_id: u64) {
    let Ok(_lock) = lock_recoveries(dir) else { return };
    remove_session_files(dir, session_id, None);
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

    #[test]
    fn next_session_id_is_unique_and_orphaned_bak_is_recovered() {
        let a = next_session_id();
        let b = next_session_id();
        assert_ne!(a, 0);
        assert_ne!(b, 0);
        assert_ne!(a, b);

        let dir = std::env::temp_dir().join(format!("sumi-recovery-bak-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let id = RecoveryIdentity {
            session_id: a,
            name: "Recovered From Bak".to_owned(),
            original: None,
            artwork_dir: Some("art-bak".to_owned()),
            generation: 3,
            saved_unix: 999,
        };
        let rec = dir.join(base_name(id.session_id, &id.name));
        let orig = origin_path(&rec);
        let (rec_bak, orig_bak) = backup_paths(&rec, &orig);
        fs::write(&rec_bak, b"PK\x03\x04bak").unwrap();
        fs::write(&orig_bak, serialize_identity(&id)).unwrap();

        let listed = list_recoveries_in(&dir, &[]);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].identity.session_id, a);
        assert_eq!(fs::read(&listed[0].path).unwrap(), b"PK\x03\x04bak");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recovery_survives_every_interrupted_rename() {
        let id = RecoveryIdentity {
            session_id: next_session_id(),
            name: "Interrupted Sketch".to_owned(),
            original: None,
            artwork_dir: None,
            generation: 1,
            saved_unix: 100,
        };
        let newer = RecoveryIdentity { generation: 2, saved_unix: 200, ..id.clone() };
        let dir = std::env::temp_dir().join(format!("sumi-recovery-{:016x}", id.session_id));
        for steps in 1..=4 {
            let case = dir.join(steps.to_string());
            let path = write_recovery_in(&case, &id, b"old package").unwrap();
            let origin = origin_path(&path);
            let (data_bak, origin_bak) = backup_paths(&path, &origin);
            fs::rename(&path, &data_bak).unwrap();
            if steps >= 2 {
                fs::rename(&origin, &origin_bak).unwrap();
            }
            if steps >= 3 {
                fs::write(&path, b"new package").unwrap();
            }
            if steps == 4 {
                fs::write(&origin, serialize_identity(&newer)).unwrap();
            }

            assert!(list_recoveries_in(&case, &[id.session_id]).is_empty());
            assert!(data_bak.is_file(), "an active session's backup must stay untouched");
            let entries = list_recoveries_in(&case, &[]);
            assert_eq!(entries.len(), 1, "interrupted after rename {steps}");
            let expected = if steps == 4 { &newer } else { &id };
            assert_eq!(&entries[0].identity, expected, "interrupted after rename {steps}");
            let bytes: &[u8] = if steps == 4 { b"new package" } else { b"old package" };
            assert_eq!(fs::read(&entries[0].path).unwrap(), bytes);

            remove_recovery_in(&case, id.session_id);
            assert!(list_recoveries_in(&case, &[]).is_empty());
            assert!(!data_bak.exists() && !origin_bak.exists());
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
