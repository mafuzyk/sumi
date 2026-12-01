//! Rollback for an artwork whose files cannot all be renamed at once.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

const LOCK: &str = ".save-lock";
const PREPARING: &str = ".save-preparing";
const ROLLBACK: &str = ".save-rollback";
const MANIFEST: &str = "manifest.json";

#[derive(serde::Deserialize, serde::Serialize)]
struct Entry {
    path: PathBuf,
    temporary: PathBuf,
    existed: bool,
}

pub(super) fn lock(dir: &Path) -> io::Result<File> {
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(dir.join(LOCK))?;
    file.lock()?;
    Ok(file)
}

/// Read-only copies with no interrupted transaction can still be opened.
pub(crate) fn before_open(dir: &Path) -> io::Result<Option<File>> {
    match lock(dir) {
        Ok(lock) => {
            restore(dir)?;
            Ok(Some(lock))
        }
        Err(e) if [ErrorKind::PermissionDenied, ErrorKind::ReadOnlyFilesystem].contains(&e.kind()) => {
            let lock = match File::open(dir.join(LOCK)) {
                Ok(file) => {
                    file.lock_shared()?;
                    Some(file)
                }
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                Err(e) => return Err(e),
            };
            if dir.join(ROLLBACK).exists() { Err(e) } else { Ok(lock) }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn pending(dir: &Path) -> bool {
    dir.join(ROLLBACK).exists()
}

pub(crate) fn is_internal(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|name| [LOCK, PREPARING, ROLLBACK].contains(&name))
}

/// Staged files live beside their destinations. The caller holds the artwork lock.
pub(super) fn commit(dir: &Path, staged: &[(PathBuf, PathBuf)]) -> io::Result<()> {
    if let Err(err) = prepare(dir, staged) {
        let _ = discard(&dir.join(PREPARING));
        return Err(err);
    }
    let published = staged.iter().try_for_each(|(tmp, dest)| fs::rename(tmp, dest)).and_then(|()| finish(dir));
    if let Err(err) = published {
        recover(dir, false)?;
        return Err(err);
    }
    Ok(())
}

fn prepare(dir: &Path, staged: &[(PathBuf, PathBuf)]) -> io::Result<()> {
    let preparing = dir.join(PREPARING);
    discard(&preparing)?;
    fs::create_dir(&preparing)?;
    let mut entries = Vec::with_capacity(staged.len());
    for (i, (temp, dest)) in staged.iter().enumerate() {
        let path = dest.strip_prefix(dir).map_err(io::Error::other)?.to_owned();
        let temporary = temp.strip_prefix(dir).map_err(io::Error::other)?.to_owned();
        validate_paths(&path, &temporary)?;
        let existed = match fs::symlink_metadata(dest) {
            Ok(meta) if meta.is_file() => {
                let backup = preparing.join(i.to_string());
                if fs::hard_link(dest, &backup).is_err() {
                    fs::copy(dest, &backup)?;
                    OpenOptions::new().write(true).open(backup)?.sync_all()?;
                }
                true
            }
            Ok(_) => return Err(io::Error::other(format!("cannot replace {}", dest.display()))),
            Err(e) if e.kind() == ErrorKind::NotFound => false,
            Err(e) => return Err(e),
        };
        entries.push(Entry { path, temporary, existed });
    }
    let file = File::create(preparing.join(MANIFEST))?;
    serde_json::to_writer(&file, &entries)?;
    file.sync_all()?;
    drop(file);
    fs::rename(preparing, dir.join(ROLLBACK))
}

/// Restores the previous files before opening an artwork or starting another save.
pub(super) fn restore(dir: &Path) -> io::Result<()> {
    recover(dir, true)
}

fn recover(dir: &Path, allow_first_commit: bool) -> io::Result<()> {
    let rollback = dir.join(ROLLBACK);
    let manifest = match File::open(rollback.join(MANIFEST)) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound && !rollback.exists() => return Ok(()),
        Err(e) => return Err(e),
    };
    let entries: Vec<Entry> = serde_json::from_reader(io::BufReader::new(manifest))?;
    for entry in &entries {
        validate_paths(&entry.path, &entry.temporary)?;
    }
    // For a first save, keep the only complete version when its document already landed last.
    if allow_first_commit
        && let Some(document) = entries.last()
        && document.path == Path::new("artwork.json")
        && !document.existed
        && dir.join(&document.path).is_file()
        && !dir.join(&document.temporary).try_exists()?
    {
        return finish(dir);
    }
    for (i, entry) in entries.into_iter().enumerate() {
        let dest = dir.join(entry.path);
        if entry.existed {
            let backup = rollback.join(i.to_string());
            // Missing after a previous rollback renamed it back before being interrupted.
            if backup.try_exists()? {
                fs::rename(backup, dest)?;
            }
        } else {
            remove_file(&dest)?;
        }
        remove_file(&dir.join(entry.temporary))?;
    }
    finish(dir)
}

fn validate_paths(target: &Path, temporary: &Path) -> io::Result<()> {
    if target.parent() == temporary.parent()
        && target.extension().is_none_or(|e| e != "tmp")
        && temporary.extension().is_some_and(|e| e == "tmp")
        && [target, temporary].into_iter().all(|path| {
            !path.as_os_str().is_empty()
                && path.components().all(|part| match part {
                    Component::Normal(name) => name.to_str().is_some_and(|name| {
                        !name.starts_with('.') && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                    }),
                    _ => false,
                })
        })
    {
        Ok(())
    } else {
        Err(io::Error::new(ErrorKind::InvalidData, "invalid artwork rollback path"))
    }
}

fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn finish(dir: &Path) -> io::Result<()> {
    // Moving the marker out of the way commits all replacements at once. Debris after this point
    // can be discarded even if the process stops during removal.
    let preparing = dir.join(PREPARING);
    fs::rename(dir.join(ROLLBACK), &preparing)?;
    let _ = discard(&preparing);
    Ok(())
}

fn discard(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gallery_save_rolls_back_after_a_failed_or_interrupted_publish() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("sumi-transaction-{}-{nanos}", std::process::id()));
        fs::create_dir_all(dir.join("layers")).unwrap();
        let layer = dir.join("layers/1.png");
        let added = dir.join("layers/2.png");
        let doc = dir.join("artwork.json");
        fs::write(&layer, b"old pixels").unwrap();
        fs::write(&doc, b"old document").unwrap();
        let staged = [
            (dir.join("layers/first.tmp"), layer.clone()),
            (dir.join("layers/second.tmp"), added.clone()),
            (dir.join("third.tmp"), doc.clone()),
        ];
        let lock = super::lock(&dir).unwrap();
        fs::write(&staged[0].0, b"new pixels").unwrap();
        fs::write(&staged[1].0, b"added pixels").unwrap();
        assert!(commit(&dir, &staged).is_err());
        assert_eq!(fs::read(&layer).unwrap(), b"old pixels");
        assert!(!added.exists());
        assert_eq!(fs::read(&doc).unwrap(), b"old document");

        for (tmp, _) in &staged {
            fs::write(tmp, b"new version").unwrap();
        }
        prepare(&dir, &staged).unwrap();
        for (tmp, dest) in &staged {
            fs::rename(tmp, dest).unwrap();
        }
        drop(lock);
        let lock = before_open(&dir).unwrap();
        assert_eq!(fs::read(&layer).unwrap(), b"old pixels");
        assert!(!added.exists());
        assert_eq!(fs::read(&doc).unwrap(), b"old document");
        assert!(!dir.join(ROLLBACK).exists());

        for (tmp, _) in &staged {
            fs::write(tmp, b"new version").unwrap();
        }
        commit(&dir, &staged).unwrap();
        assert_eq!(fs::read(&layer).unwrap(), b"new version");
        assert_eq!(fs::read(&added).unwrap(), b"new version");
        assert_eq!(fs::read(&doc).unwrap(), b"new version");

        fs::remove_file(&doc).unwrap();
        for (tmp, _) in &staged {
            fs::write(tmp, b"first save").unwrap();
        }
        prepare(&dir, &staged).unwrap();
        for (tmp, dest) in &staged {
            fs::rename(tmp, dest).unwrap();
        }
        restore(&dir).unwrap();
        assert_eq!(fs::read(&doc).unwrap(), b"first save");
        assert_eq!(fs::read(&layer).unwrap(), b"first save");
        drop(lock);
        fs::remove_dir_all(dir).unwrap();
    }
}
