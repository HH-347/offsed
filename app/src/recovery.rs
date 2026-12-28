//! Copies of unsaved work, kept in the program's own folder until the work is
//! saved. Each running offsed keeps at most one: `<id>.bin` is the file,
//! `<id>.json` says what it is. It also holds a lock on `<id>.lock`, which the
//! system lets go however the program ends; that tells which copies are left over.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Meta {
    #[serde(default)]
    pub id: String,
    /// the name of the file it is a copy of
    pub name: String,
    /// and where that is, unless it was never saved
    pub path: Option<String>,
    /// when it was made, in milliseconds since 1970
    #[serde(default)]
    pub time: u64,
}

#[derive(Default)]
pub struct Recovery {
    own: Mutex<Option<(String, File)>>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// An id is used as a file name: nothing else may be in it.
fn checked(id: &str) -> Result<&str, String> {
    if !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        Ok(id)
    } else {
        Err("no such copy".into())
    }
}

fn at(dir: &Path, id: &str, end: &str) -> PathBuf {
    dir.join(format!("{id}.{end}"))
}

/// Writes a file completely or not at all.
fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, data)
        .and_then(|()| fs::rename(&tmp, path))
        .map_err(|e| e.to_string())
}

fn remove(dir: &Path, id: &str) {
    for end in ["json", "bin", "tmp", "lock"] {
        let _ = fs::remove_file(at(dir, id, end));
    }
}

impl Recovery {
    pub fn keep(&self, dir: &Path, mut meta: Meta, data: &[u8]) -> Result<(), String> {
        let mut own = self.own.lock().unwrap();
        if own.is_none() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            let id = format!("{}-{}", now(), std::process::id());
            let lock = File::create(at(dir, &id, "lock")).map_err(|e| e.to_string())?;
            lock.try_lock().map_err(|e| e.to_string())?;
            *own = Some((id, lock));
        }
        let id = &own.as_ref().unwrap().0;
        meta.id = id.clone();
        meta.time = now();
        let text = serde_json::to_vec(&meta).map_err(|e| e.to_string())?;
        write(&at(dir, id, "bin"), data)?;
        write(&at(dir, id, "json"), &text)
    }

    /// The work is saved: its copy goes.
    pub fn clear(&self, dir: &Path) {
        if let Some((id, _)) = &*self.own.lock().unwrap() {
            for end in ["json", "bin"] {
                let _ = fs::remove_file(at(dir, id, end));
            }
        }
    }

    /// Lets the copy go without deleting it, as if the program had ended. Tells its id.
    pub fn leave_behind(&self) -> Option<String> {
        self.own.lock().unwrap().take().map(|own| own.0)
    }

    /// At the end of the program.
    pub fn close(&self, dir: &Path) {
        if let Some((id, lock)) = self.own.lock().unwrap().take() {
            drop(lock);
            remove(dir, &id);
        }
    }

    /// The copies whose program is gone.
    pub fn list(&self, dir: &Path) -> Vec<Meta> {
        let own = self.own.lock().unwrap().as_ref().map(|o| o.0.clone());
        let Ok(files) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for lock in files
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| e == "lock"))
        {
            let Some(id) = lock.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if own.as_deref() == Some(id) || checked(id).is_err() {
                continue;
            }
            match File::options().write(true).open(&lock) {
                Ok(f) if f.try_lock().is_ok() => {}
                _ => continue,
            }
            let meta = fs::read(at(dir, id, "json"))
                .ok()
                .and_then(|t| serde_json::from_slice::<Meta>(&t).ok());
            match meta {
                Some(m) if at(dir, id, "bin").is_file() => found.push(Meta {
                    id: id.to_string(),
                    ..m
                }),
                // the program stopped without unsaved work
                _ => remove(dir, id),
            }
        }
        found
    }

    pub fn read(&self, dir: &Path, id: &str) -> Result<(Meta, Vec<u8>), String> {
        let id = checked(id)?;
        let meta = fs::read(at(dir, id, "json")).map_err(|e| e.to_string())?;
        let data = fs::read(at(dir, id, "bin")).map_err(|e| e.to_string())?;
        Ok((
            serde_json::from_slice(&meta).map_err(|e| e.to_string())?,
            data,
        ))
    }

    pub fn drop_copy(&self, dir: &Path, id: &str) -> Result<(), String> {
        remove(dir, checked(id)?);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(name: &str) -> Meta {
        Meta {
            id: String::new(),
            name: name.into(),
            path: Some(format!("/x/{name}")),
            time: 0,
        }
    }

    #[test]
    fn a_copy_outlives_its_program() {
        let dir = std::env::temp_dir().join(format!("offsed-test-{}", now()));
        let (a, b) = (Recovery::default(), Recovery::default());
        a.keep(&dir, meta("a.docx"), b"one").unwrap();
        a.keep(&dir, meta("a.docx"), b"two").unwrap();
        // still running: not left over
        assert_eq!(b.list(&dir), []);
        // it stops without saving
        drop(a.own.lock().unwrap().take());
        let left = b.list(&dir);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].name, "a.docx");
        assert_eq!(b.read(&dir, &left[0].id).unwrap().1, b"two");
        assert!(b.read(&dir, "../../etc/passwd").is_err());
        b.drop_copy(&dir, &left[0].id).unwrap();
        assert_eq!(b.list(&dir), []);

        // one that saved its work leaves nothing
        let c = Recovery::default();
        c.keep(&dir, meta("c.docx"), b"x").unwrap();
        c.clear(&dir);
        drop(c.own.lock().unwrap().take());
        assert_eq!(b.list(&dir), []);
        b.keep(&dir, meta("b.docx"), b"x").unwrap();
        b.close(&dir);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir_all(&dir).unwrap();
    }
}
