//! A .halo document stays beside the editable files. It has no machine paths
//! or stored shell commands. Moving just the document can recreate that tree.
use crate::store::{Files, MAX_BYTES, MAX_FILES, Store};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub struct Document {
    path: PathBuf,
    store: Option<Store>,
}

pub fn is_document(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("halo"))
}

impl Document {
    pub fn select(path: &Path, record: bool) -> Result<(PathBuf, Option<Self>), String> {
        let selected = std::path::absolute(path).map_err(|e| e.to_string())?;
        let direct = !selected.is_dir() && is_document(&selected);
        let root = if direct {
            selected
                .parent()
                .ok_or("Missing project folder")?
                .to_owned()
        } else {
            selected.clone()
        };
        if !root.is_dir() {
            return Err(format!("Cannot open {}", root.display()));
        }
        if !direct && !record {
            return Ok((root, None));
        }
        let path = if direct {
            selected
        } else {
            Self::locate(&root)?
        };
        let store = if direct || path.symlink_metadata().is_ok() {
            let store =
                Store::open(&path).map_err(|e| format!("Cannot open {} ({e})", path.display()))?;
            if vacant(&root, &path)? {
                let saved = store.load(None)?;
                extract(&saved, &root)?;
                eprintln!(
                    "halo | restored {} files in {}",
                    saved.len(),
                    root.display()
                );
            } else if direct
                && !store
                    .load(None)?
                    .keys()
                    .any(|name| root.join(name).is_file())
            {
                return Err("Open this .halo in an empty folder or use --restore to choose a new directory.".into());
            }
            Some(store)
        } else {
            None
        };
        Ok((root, Some(Self { path, store })))
    }

    fn locate(root: &Path) -> Result<PathBuf, String> {
        let mut existing = None;
        for item in fs::read_dir(root).map_err(|e| e.to_string())? {
            let path = item.map_err(|e| e.to_string())?.path();
            if is_document(&path) && !path.is_dir() && existing.replace(path).is_some() {
                return Err("More than one .halo file here. Open one by name.".into());
            }
        }
        if let Some(path) = existing {
            return Ok(path);
        }
        let mut name = root
            .file_name()
            .ok_or("Choose a project folder below the filesystem root")?
            .to_owned();
        name.push(".halo");
        Ok(root.join(name))
    }

    pub fn record(&mut self, files: &Files, launched: bool) -> Result<(), String> {
        if self.store.is_none() {
            if !launched {
                return Ok(());
            }
            self.store = Some(Store::create(&self.path)?);
        }
        let state = if launched { "launched" } else { "failed" };
        let revision = self.store.as_ref().unwrap().save(files, state)?;
        eprintln!("halo | {}   saved revision {revision}", self.path.display());
        Ok(())
    }
}

// The portable launcher and the native supervisor can live in different
// folders. Neither belongs in a project's source history.
fn app_path() -> Option<PathBuf> {
    std::env::var_os("HALO_LAUNCHER")
        .and_then(|p| fs::canonicalize(p).ok())
        .or_else(|| std::env::current_exe().and_then(fs::canonicalize).ok())
}

fn vacant(root: &Path, document: &Path) -> Result<bool, String> {
    let app = app_path();
    for entry in fs::read_dir(root).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path != document
            && !app
                .as_ref()
                .is_some_and(|app| path.canonicalize().as_ref().ok() == Some(app))
            && !matches!(
                path.file_name().and_then(|s| s.to_str()),
                Some(".DS_Store" | "Thumbs.db")
            )
        {
            return Ok(false);
        }
    }
    Ok(true)
}

// Use the same portable relative names on capture and extraction. Reject
// volume names, parent traversal, alternate streams and reserved device names.
fn safe(name: &str) -> bool {
    name.len() <= 4096
        && name.split('/').all(|part| {
            let stem = part
                .split('.')
                .next()
                .unwrap_or("")
                .trim_end()
                .to_ascii_uppercase();
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !part.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
                && !part.chars().any(char::is_control)
                && !matches!(
                    stem.as_str(),
                    "CON" | "AUX" | "PRN" | "NUL" | "CONIN$" | "CONOUT$"
                )
                && !(stem.len() == 4
                    && stem.ends_with(|c: char| c.is_ascii_digit())
                    && (stem.starts_with("COM") || stem.starts_with("LPT")))
        })
}

pub(crate) const ATTACHMENTS: &str = ".codex-attachments";

fn reserved(part: &str) -> bool {
    matches!(
        part,
        ".git"
            | ".ssh"
            | ".aws"
            | ".gnupg"
            | ".npmrc"
            | ".netrc"
            | ".pypirc"
            | "credentials"
            | "id_rsa"
            | "id_ed25519"
            | ".halo"
    ) || part.starts_with(".env")
        || [".pem", ".key", ".pfx", ".p12", ".halo"]
            .iter()
            .any(|ext| part.ends_with(ext))
}

pub(crate) fn private(name: &str) -> bool {
    name.to_ascii_lowercase()
        .split('/')
        .any(|part| part == ATTACHMENTS || reserved(part))
}

// Older snapshots can contain attachments. Keep those revisions recoverable
// under the original path restrictions, even as we narrow new captures.
fn restorable(name: &str) -> bool {
    safe(name) && !name.to_ascii_lowercase().split('/').any(reserved)
}

pub fn capture<'a>(root: &Path, paths: impl Iterator<Item = &'a PathBuf>) -> Result<Files, String> {
    let mut files = Files::new();
    let mut remaining = MAX_BYTES as u64;
    let app = app_path();
    for path in paths {
        let name = path.to_str().ok_or("Non-UTF8 filename in this project")?;
        let name = name.replace(std::path::MAIN_SEPARATOR, "/");
        if private(&name) {
            continue;
        }
        if !safe(&name) {
            return Err(format!(
                "Filename cannot travel safely between platforms ({name})"
            ));
        }
        let full = root.join(path);
        if let Some(ref app) = app {
            if app.file_name() == full.file_name() && full.canonicalize().as_ref().ok() == Some(app)
            {
                continue;
            }
        }
        if !full
            .symlink_metadata()
            .map_err(|e| e.to_string())?
            .is_file()
        {
            return Err(format!("File changed while reading {name}"));
        }
        let mut bytes = Vec::new();
        File::open(&full)
            .and_then(|f| f.take(remaining + 1).read_to_end(&mut bytes))
            .map_err(|e| format!("Cannot record {name} ({e})"))?;
        if bytes.len() as u64 > remaining || files.len() >= MAX_FILES {
            return Err("Source snapshot exceeds 128 MiB or 50,000 files".into());
        }
        remaining -= bytes.len() as u64;
        files.insert(name, bytes);
    }
    Ok(files)
}

pub fn restore(store: &Store, target: &Path, revision: Option<u64>) -> Result<(), String> {
    let files = store.load(revision)?;
    fs::create_dir(target)
        .map_err(|e| format!("Use a new folder for the recovered files ({e})"))?;
    extract(&files, target)
}

fn extract(files: &Files, root: &Path) -> Result<(), String> {
    if files.keys().any(|name| !restorable(name)) {
        return Err("Invalid path in .halo document".into());
    }
    for (name, data) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap())
            .and_then(|_| File::create_new(&path))
            .and_then(|mut file| file.write_all(data))
            .map_err(|e| format!("Cannot restore {name} ({e})"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn prior_attachments_are_recoverable_but_never_recaptured() {
        let old = "nested/.CoDeX-AtTaChMeNtS/message.txt";
        assert!(super::restorable(old));
        assert!(super::private(old));
        assert!(!super::private(".codex-attachments-guide.md"));
        for invalid in [
            ".codex-attachments/../x",
            ".codex-attachments/.env",
            ".ssh/key",
        ] {
            assert!(!super::restorable(invalid));
        }
    }

    #[test]
    fn portable_paths() {
        for bad in [
            "",
            "src/../main.c",
            "src//a",
            "./a",
            "/home",
            "D:/a",
            "src\\x",
            "nUL.txt",
            "a:stream",
        ] {
            assert!(!super::safe(bad), "{bad}");
        }
        assert!(super::safe("src/two words 🥕.c"));
    }
}
