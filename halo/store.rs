//! A revision, its path index and any new file bodies commit together.
//! Identical bodies share storage even across renames and failed builds.

use redb::backends::FileBackend;
use redb::{Database, ReadableTable, StorageBackend, TableDefinition};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::error::Error;
use std::fs::OpenOptions;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub type Files = BTreeMap<String, Vec<u8>>;
pub const MAX_FILES: usize = 50_000;
pub const MAX_BYTES: usize = 128 * 1024 * 1024;

type Hash = [u8; 32];
const VERSION: u32 = 1;
const PAGE_BYTES: u64 = 4096;
const PROJECT: TableDefinition<&str, (u32, u128)> = TableDefinition::new("halo.project");
const REVISIONS: TableDefinition<u64, (u64, &str, Hash)> = TableDefinition::new("halo.revisions");
const PATHS: TableDefinition<(u64, &str), &Hash> = TableDefinition::new("halo.paths");
const BLOBS: TableDefinition<&Hash, &[u8]> = TableDefinition::new("halo.blobs");

pub struct Store {
    db: Database,
    id: String,
}

fn checked<T>(operation: impl FnOnce() -> Result<T, Box<dyn Error>>) -> Result<T, String> {
    operation().map_err(|e| format!("Halo store: {e}"))
}

fn state_label(state: &str) -> Result<&str, &'static str> {
    match state {
        "launched" | "failed" => Ok(state),
        _ => Err("invalid revision state"),
    }
}

// Halo v1 uses redb 2.6's 4 KiB pages. Check the extent before opening a copy:
// a short header can stall Windows reads, and a missing whole page can trip
// redb's layout assertion. The backend already holds the document lock.
fn check_extent(file: &FileBackend) -> Result<(), Box<dyn Error>> {
    const INCOMPLETE: &str = "incomplete .halo document. Copy it again after closing Halo";
    let length = file.len()?;
    if length < PAGE_BYTES || length % PAGE_BYTES != 0 {
        return Err(INCOMPLETE.into());
    }
    // See redb 2.6.3, tree_store/page_store/{header,layout}.rs. Read only
    // the five little-endian layout fields. Widen before multiplying.
    let header = file.read(0, 32)?;
    let field = |start: usize| {
        u128::from(u32::from_le_bytes(
            header[start..start + 4].try_into().unwrap(),
        ))
    };
    let (page_size, overhead, capacity, full, tail) =
        (field(12), field(16), field(20), field(24), field(28));
    if page_size != u128::from(PAGE_BYTES) || capacity == 0 || full + tail == 0 || tail > capacity {
        return Err("invalid project store header".into());
    }
    let pages = 1 + full * (overhead + capacity) + if tail == 0 { 0 } else { overhead + tail };
    // A longer file may be recoverable after an interrupted resize.
    if pages > u128::from(length / PAGE_BYTES) {
        return Err(INCOMPLETE.into());
    }
    Ok(())
}

fn check_file(path: &str, size: usize, remaining: &mut usize) -> Result<(), &'static str> {
    if path.len() > 4096
        || path.contains(['\\', ':', '\0'])
        || path.split('/').any(|p| matches!(p, "" | "." | ".."))
    {
        return Err("invalid relative project path");
    }
    *remaining = remaining
        .checked_sub(size)
        .ok_or("revision exceeds 128 MiB")?;
    Ok(())
}

// Both BTreeMap and redb enumerate paths in byte order. A length prefix
// makes each path unambiguous, even when it contains a newline.
fn record(tree: &mut Sha256, name: &str, hash: &Hash) {
    tree.update((name.len() as u64).to_le_bytes());
    tree.update(name.as_bytes());
    tree.update(hash);
}

impl Store {
    pub fn create(path: &Path) -> Result<Self, String> {
        checked(|| {
            let mut bytes = [0; 16];
            getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
            let id = u128::from_be_bytes(bytes);
            let mut options = OpenOptions::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let file = options.read(true).write(true).create_new(true).open(path)?;
            let db = Database::builder()
                .set_cache_size(16 << 20)
                .create_file(file)?;
            let tx = db.begin_write()?;
            tx.open_table(PROJECT)?.insert("identity", (VERSION, id))?;
            tx.open_table(REVISIONS)?;
            tx.open_table(PATHS)?;
            tx.open_table(BLOBS)?;
            tx.commit()?;
            Ok(Self {
                db,
                id: format!("{id:032x}"),
            })
        })
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        checked(|| {
            // Check the actual handle passed to redb. Its create_file would
            // otherwise initialize an empty file that belongs to someone else.
            let mut options = OpenOptions::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.custom_flags(libc::O_NOFOLLOW);
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
            }
            let file = options.read(true).write(true).open(path)?;
            let meta = file.metadata()?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if meta.file_attributes() & 0x400 != 0 {
                    return Err("project store cannot be a reparse point".into());
                }
            }
            if !meta.is_file() {
                return Err("expected an existing project store".into());
            }
            let backend = FileBackend::new(file)?;
            check_extent(&backend)?;
            let db = Database::builder()
                .set_cache_size(16 << 20)
                .create_with_backend(backend)?;
            let tx = db.begin_read()?;
            let (version, id) = tx
                .open_table(PROJECT)?
                .get("identity")?
                .ok_or("missing project identity")?
                .value();
            if version != VERSION {
                return Err(format!("unsupported project format {version}").into());
            }
            tx.open_table(REVISIONS)?;
            tx.open_table(PATHS)?;
            tx.open_table(BLOBS)?;
            Ok(Self {
                db,
                id: format!("{id:032x}"),
            })
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn save(&self, files: &Files, state: &str) -> Result<u64, String> {
        checked(|| {
            state_label(state)?;
            if files.len() > MAX_FILES {
                return Err("revision exceeds 50,000 files".into());
            }
            let mut remaining = MAX_BYTES;
            let mut tree = Sha256::new();
            let mut entries = Vec::with_capacity(files.len());
            for (name, bytes) in files {
                check_file(name, bytes.len(), &mut remaining)?;
                let hash: Hash = Sha256::digest(bytes).into();
                record(&mut tree, name, &hash);
                entries.push((name.as_str(), hash, bytes.as_slice()));
            }
            let digest: Hash = tree.finalize().into();
            let tx = self.db.begin_write()?;
            let revision;
            {
                let mut revisions = tx.open_table(REVISIONS)?;
                revision = if let Some((key, row)) = revisions.last()? {
                    let (_, previous, hash) = row.value();
                    if previous == state && hash == digest {
                        return Ok(key.value());
                    }
                    key.value()
                        .checked_add(1)
                        .ok_or("revision number overflow")?
                } else {
                    1
                };
                let mut paths = tx.open_table(PATHS)?;
                let mut blobs = tx.open_table(BLOBS)?;
                for (name, hash, bytes) in entries {
                    if blobs.get(&hash)?.is_none() {
                        blobs.insert(&hash, bytes)?;
                    }
                    paths.insert((revision, name), &hash)?;
                }
                let ms = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
                revisions.insert(revision, (ms.try_into()?, state, digest))?;
            }
            tx.commit()?;
            Ok(revision)
        })
    }

    pub fn load(&self, revision: Option<u64>) -> Result<Files, String> {
        checked(|| {
            let tx = self.db.begin_read()?;
            let revisions = tx.open_table(REVISIONS)?;
            let number = match revision {
                Some(0) => return Err("revisions start at 1".into()),
                Some(n) => n,
                None => revisions.last()?.ok_or("no saved revisions")?.0.value(),
            };
            let row = revisions
                .get(number)?
                .ok_or_else(|| format!("unknown revision {number}"))?;
            let (_, state, expected) = row.value();
            state_label(state)?;
            let paths = tx.open_table(PATHS)?;
            let blobs = tx.open_table(BLOBS)?;
            let mut files = Files::new();
            let mut remaining = MAX_BYTES;
            let mut tree = Sha256::new();
            for entry in paths.range((number, "")..)? {
                let (key, hash) = entry?;
                let (n, name) = key.value();
                if n != number {
                    break;
                }
                if files.len() == MAX_FILES {
                    return Err("revision exceeds 50,000 files".into());
                }
                let blob = blobs.get(hash.value())?.ok_or("missing file content")?;
                let bytes = blob.value();
                check_file(name, bytes.len(), &mut remaining)?;
                if Sha256::digest(bytes)[..] != hash.value()[..] {
                    return Err("file content hash mismatch".into());
                }
                record(&mut tree, name, hash.value());
                files.insert(name.to_owned(), bytes.to_vec());
            }
            if tree.finalize()[..] != expected {
                return Err("revision hash mismatch".into());
            }
            Ok(files)
        })
    }

    pub fn history(&self) -> Result<Vec<(u64, u64, String)>, String> {
        checked(|| {
            let tx = self.db.begin_read()?;
            let mut history = Vec::new();
            for entry in tx.open_table(REVISIONS)?.iter()? {
                let (number, row) = entry?;
                let (time, state, _) = row.value();
                history.push((number.value(), time, state_label(state)?.to_owned()));
            }
            Ok(history)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use redb::ReadableTableMetadata;
    use std::fs;

    fn temporary() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("halo-{:016x}.halo", getrandom::u64().unwrap()))
    }

    #[test]
    fn reopen_preserves_identity_history_and_shared_bodies() {
        let path = temporary();
        let initial = Files::from([("src/a".into(), vec![0, 255])]);
        let renamed = Files::from([("src/b".into(), vec![0, 255]), ("empty".into(), vec![])]);
        let store = Store::create(&path).unwrap();
        let id = store.id().to_owned();
        assert_eq!(id.len(), 32);
        assert!(store.load(None).is_err());
        assert_eq!(store.save(&initial, "launched").unwrap(), 1);
        drop(store);
        assert!(Store::create(&path).is_err());
        let store = Store::open(&path).unwrap();
        assert_eq!(store.id(), id);
        assert_eq!(store.save(&initial, "launched").unwrap(), 1);
        assert_eq!(store.save(&initial, "failed").unwrap(), 2);
        assert!(store.save(&initial, "unrecognized").is_err());
        assert_eq!(store.save(&renamed, "launched").unwrap(), 3);
        assert_eq!(store.load(Some(1)).unwrap(), initial);
        assert_eq!(store.load(None).unwrap(), renamed);
        assert!(store.load(Some(0)).is_err());
        assert!(store.load(Some(4)).is_err());
        let history = store.history().unwrap();
        assert_eq!(history.len(), 3);
        assert_eq!(history[1].0, 2);
        assert!(history[1].1 > 0);
        assert_eq!(history[1].2, "failed");
        let tx = store.db.begin_read().unwrap();
        assert_eq!(tx.open_table(BLOBS).unwrap().len().unwrap(), 2);
        drop(tx);
        drop(store);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn rejects_corrupt_bodies_and_future_versions() {
        let path = temporary();
        let store = Store::create(&path).unwrap();
        let files = Files::from([("main".into(), vec![42])]);
        store.save(&files, "launched").unwrap();
        let hash: Hash = Sha256::digest([42]).into();
        let tx = store.db.begin_write().unwrap();
        tx.open_table(BLOBS)
            .unwrap()
            .insert(&hash, &[0][..])
            .unwrap();
        tx.open_table(PROJECT)
            .unwrap()
            .insert("identity", (VERSION + 1, 0))
            .unwrap();
        tx.commit().unwrap();
        assert!(store.load(None).unwrap_err().contains("hash mismatch"));
        drop(store);
        assert!(Store::open(&path).is_err());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn opening_a_foreign_file_never_initializes_it() {
        let path = temporary();
        for contents in ["", "other data"] {
            fs::write(&path, contents).unwrap();
            assert!(Store::open(&path).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), contents);
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn partial_copies_are_rejected_without_changing_the_source_or_copy() {
        let original = temporary();
        let copy = temporary();
        let store = Store::create(&original).unwrap();
        let files = Files::from([("main.py".into(), b"print(2)".to_vec())]);
        store.save(&files, "launched").unwrap();
        drop(store);
        let bytes = fs::read(&original).unwrap();
        let page = PAGE_BYTES as usize;
        for size in [12, page - 1, page, bytes.len() - page, bytes.len() - 1] {
            fs::write(&copy, &bytes[..size]).unwrap();
            assert!(matches!(Store::open(&copy), Err(e) if e.contains("incomplete")));
            assert_eq!(fs::read(&copy).unwrap(), bytes[..size]);
        }
        assert_eq!(fs::read(&original).unwrap(), bytes);
        fs::copy(&original, &copy).unwrap();
        assert_eq!(Store::open(&copy).unwrap().load(None).unwrap(), files);
        fs::remove_file(copy).unwrap();
        fs::remove_file(original).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn private_store_cannot_be_opened_through_a_link() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let path = temporary();
        let link = temporary();
        drop(Store::create(&path).unwrap());
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        symlink(&path, &link).unwrap();
        assert!(Store::open(&link).is_err());
        fs::remove_file(link).unwrap();
        fs::remove_file(path).unwrap();
    }
}
