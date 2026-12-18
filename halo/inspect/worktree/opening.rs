//! A name seen in a directory can reach the explorer long before a cold
//! file opens. Keep a queue of Core IDs, reusing the watcher's path table.
use super::*;
use halo_core::Kind;

#[derive(Default)]
pub(super) struct Opening {
    immediate: usize,
    pending: VecDeque<u32>,
}

impl Opening {
    pub(super) fn discover(
        &mut self,
        tree: &mut Tree<'_>,
        path: &Path,
        name: &str,
        meta: &Metadata,
    ) -> Result<bool, String> {
        let mut stamp = Stamp::from(meta);
        if !meta.is_file() || stamp.link || stamp.len > FILE_LIMIT || tree.seen.contains_key(path) {
            return Ok(false);
        }
        // Give the first page of quick-open results actual contents. A
        // small project needs no queue or intermediate observations at all.
        if self.immediate < 8 {
            self.immediate += 1;
            return Ok(false);
        }
        let mut pool = tree.feed.pool.write().unwrap();
        let entry = pool
            .add(Kind::Data, name, ENTRY, None, Evidence::Observed)
            .map_err(|e| e.to_string())?;
        pool.publish_ready();
        drop(pool);
        self.pending.push_back(entry.number());
        // Pass zero is never an active scan. The first actual read, or an
        // earlier notification, replaces this stamp with a verified one.
        stamp.len = u64::MAX;
        tree.seen.insert(
            path.to_owned(),
            Seen {
                stamp,
                pass: 0,
                deferred: false,
            },
        );
        Ok(true)
    }

    pub(super) fn read(mut self, tree: &mut Tree<'_>, next: &mut Instant) -> Result<(), String> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let requested = tree.feed.priority.as_ref().unwrap();
        tree.feed.flush();
        while !self.pending.is_empty() && !tree.feed.stopping() {
            tree.service(next, true)?;
            let selected = requested.swap(0, Ordering::Relaxed);
            // IDs are in publication order. A request merely borrows a
            // future turn. The original turn sees an updated pass and skips.
            let number = if selected != 0 && self.pending.binary_search(&selected).is_ok() {
                selected
            } else {
                self.pending.pop_front().unwrap()
            };
            let path: PathBuf = {
                let pool = tree.feed.pool.read().unwrap();
                let row = pool.get(pool.id(number).unwrap()).unwrap();
                row.name.split('/').collect()
            };
            let Some(seen) = tree.seen.get_mut(&path).filter(|s| s.pass == 0) else {
                continue;
            };
            let full = tree.root.join(&path);
            // A queued parent may have been replaced since enumeration.
            // Do not follow it out of the project or reuse old metadata.
            let parent = full.parent().unwrap();
            if !parent.canonicalize().is_ok_and(|p| p == parent) {
                seen.pass = tree.pass;
                tree.publish(&path, |p, name| p.missing(name, "parent-changed"))?;
                tree.rescan = true;
                continue;
            }
            match full.symlink_metadata() {
                Ok(meta) => {
                    tree.rescan |= meta.is_dir();
                    tree.sample(&path, &meta, Visit::Baseline)?;
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    tree.seen.remove(&path);
                    tree.publish(&path, Pool::remove)?;
                }
                Err(_) => {
                    seen.pass = tree.pass;
                    tree.publish(&path, |p, name| p.missing(name, "read-incomplete"))?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    #[test]
    fn a_reader_can_choose_a_name_and_edits_win_over_the_queue() {
        let temp =
            std::env::temp_dir().join(format!("halo directory {:016x}", getrandom::u64().unwrap()));
        fs::create_dir(&temp).unwrap();
        let root = temp.canonicalize().unwrap();
        let (mut feed, mut reader) = Feed::pair(halo_core::Limits::default()).unwrap();
        feed.priority = Some(AtomicU32::new(0));
        let mut tree = Tree::new(&root, &feed, true);
        tree.pass = 1;
        let mut opening = Opening {
            immediate: 8,
            ..Opening::default()
        };
        for name in ["first", "changed", "gone", "saved", "selected"] {
            let file = root.join(name);
            fs::write(&file, name).unwrap();
            assert!(
                opening
                    .discover(&mut tree, Path::new(name), name, &file.metadata().unwrap())
                    .unwrap()
            );
        }
        feed.flush();
        reader.advance(usize::MAX);
        let p = reader.pool();
        let request = *opening.pending.back().unwrap();
        let id = p.id(request).unwrap();
        assert_eq!(p.get(id).unwrap().name, "selected");
        assert!(p.bytes(id).is_none());
        assert!(p.head("selected").is_none());
        assert_eq!(p.stats().files, 0);
        feed.priority
            .as_ref()
            .unwrap()
            .store(request, Ordering::Relaxed);
        fs::write(root.join("changed"), b"larger than before").unwrap();
        fs::remove_file(root.join("gone")).unwrap();
        fs::write(root.join("saved"), b"first save").unwrap();
        tree.reconcile(BTreeSet::from([root.join("saved")]))
            .unwrap();
        let saved = feed.pool.read().unwrap().head("saved").unwrap();
        opening.read(&mut tree, &mut Instant::now()).unwrap();
        feed.flush();
        reader.advance(usize::MAX);
        let p = reader.pool();
        let first = p.head("first").unwrap();
        let selected = p.head("selected").unwrap();
        assert!(selected.number() < first.number());
        assert_eq!(p.head("saved"), Some(saved));
        assert_eq!(p.get(p.head("gone").unwrap()).unwrap().kind, Kind::Removed);
        assert_eq!(
            p.bytes(p.head("changed").unwrap()).unwrap().to_vec(),
            b"larger than before"
        );
        assert_eq!(p.stats().files, 4);
        assert_eq!(p.stats().path_gaps, 0);
        fs::remove_dir_all(temp).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn replacing_a_waiting_parent_with_a_link_never_reads_the_target() {
        let temp = std::env::temp_dir().join(format!(
            "halo pending parent {:016x}",
            getrandom::u64().unwrap()
        ));
        fs::create_dir(&temp).unwrap();
        let root = temp.canonicalize().unwrap();
        let mut feed = Feed::new().unwrap();
        feed.priority = Some(AtomicU32::new(0));
        let mut tree = Tree::new(&root, &feed, true);
        tree.pass = 1;
        let mut opening = Opening {
            immediate: 8,
            ..Opening::default()
        };
        let name = "dir/item";
        let file = root.join(name);
        fs::create_dir(root.join("dir")).unwrap();
        fs::write(&file, "first version").unwrap();
        assert!(
            opening
                .discover(&mut tree, Path::new(name), name, &file.metadata().unwrap())
                .unwrap()
        );
        fs::rename(root.join("dir"), root.join("other")).unwrap();
        std::os::unix::fs::symlink(root.join("other"), root.join("dir")).unwrap();
        opening.read(&mut tree, &mut Instant::now()).unwrap();
        let p = feed.pool.read().unwrap();
        assert_eq!(p.stats().files, 0);
        assert_eq!(p.get(p.head(name).unwrap()).unwrap().ty, "parent-changed");
        assert!(tree.rescan);
        fs::remove_dir_all(temp).unwrap();
    }
}
