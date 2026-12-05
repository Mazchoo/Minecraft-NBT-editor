//! One-file copies of the cache directories.
//!
//! The model and texture caches are thousands of small files. Opening each
//! one costs far more than reading it: on a removable or freshly mounted
//! drive, reading them all for the first time takes over a minute. A bundle
//! holds the bytes of every file of one cache directory in a single file,
//! which is read in one go.
//!
//! A bundle is only a copy. It is stamped with the size and modification
//! time of the cache's manifest, and is rebuilt from the files whenever the
//! manifest has changed since or the bundle is missing or damaged. Deleting
//! a bundle is always safe.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// First bytes of a bundle file. The digit is the format version.
const MAGIC: &[u8; 8] = b"NBTEDBN1";

/// The bytes of one cached file, under its library key.
pub type Entry = (String, Vec<u8>);

/// Identifies the manifest a bundle was built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    modified_nanos: u128,
    len: u64,
}

impl Stamp {
    /// `None` when the manifest cannot be read.
    fn of(manifest: &Path) -> Option<Self> {
        let metadata = fs::metadata(manifest).ok()?;
        let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(Self {
            modified_nanos: modified.as_nanos(),
            len: metadata.len(),
        })
    }
}

/// Hands `deliver` the bytes of every file in `files`, `batch` at a time:
/// from `bundle` when it was built for the manifest as it is now, and
/// otherwise from the files themselves, after which the bundle is written
/// for next time. A file that cannot be read is left out.
///
/// Stops early, without writing a bundle, when `deliver` returns `false`.
/// Meant for a worker thread.
pub fn read_all(
    bundle: &Path,
    manifest: &Path,
    files: &[(String, PathBuf)],
    batch: usize,
    mut deliver: impl FnMut(&[Entry]) -> bool,
) {
    let stamp = Stamp::of(manifest);
    if let Some(stamp) = stamp
        && let Some(entries) = load(bundle, stamp)
    {
        for entries in entries.chunks(batch.max(1)) {
            if !deliver(entries) {
                return;
            }
        }
        return;
    }

    let mut all = Vec::with_capacity(files.len());
    for files in files.chunks(batch.max(1)) {
        let first = all.len();
        all.extend(
            files
                .iter()
                .filter_map(|(key, path)| Some((key.clone(), fs::read(path).ok()?))),
        );
        if !deliver(&all[first..]) {
            return;
        }
    }
    // A manifest that changed while the files were read may not describe
    // them: leave the bundle for the next run to build.
    if let Some(stamp) = stamp
        && Stamp::of(manifest) == Some(stamp)
        && let Err(err) = save(bundle, stamp, &all)
    {
        log::warn!("could not write cache bundle {}: {err}", bundle.display());
    }
}

/// The entries of the bundle at `path`, or `None` when it is missing,
/// damaged or was built for another manifest.
fn load(path: &Path, stamp: Stamp) -> Option<Vec<Entry>> {
    let bytes = fs::read(path).ok()?;
    let mut rest = bytes.as_slice();
    let mut take = |len: usize| -> Option<&[u8]> {
        let (head, tail) = rest.split_at_checked(len)?;
        rest = tail;
        Some(head)
    };
    if take(MAGIC.len())? != MAGIC {
        return None;
    }
    let found = Stamp {
        modified_nanos: u128::from_le_bytes(take(16)?.try_into().ok()?),
        len: u64::from_le_bytes(take(8)?.try_into().ok()?),
    };
    if found != stamp {
        return None;
    }
    let count = u32::from_le_bytes(take(4)?.try_into().ok()?);
    let mut entries = Vec::new();
    for _ in 0..count {
        let key_len = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
        let key = String::from_utf8(take(key_len)?.to_vec()).ok()?;
        let data_len = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
        entries.push((key, take(data_len)?.to_vec()));
    }
    Some(entries)
}

/// Writes the bundle to a temporary file beside `path`, then moves it into
/// place, so a bundle is never seen half written.
fn save(path: &Path, stamp: Stamp, entries: &[Entry]) -> io::Result<()> {
    let too_long = || io::Error::new(io::ErrorKind::InvalidInput, "entry over 4 GiB");
    let mut bytes = Vec::new();
    bytes.write_all(MAGIC)?;
    bytes.write_all(&stamp.modified_nanos.to_le_bytes())?;
    bytes.write_all(&stamp.len.to_le_bytes())?;
    bytes.write_all(
        &u32::try_from(entries.len())
            .map_err(|_| too_long())?
            .to_le_bytes(),
    )?;
    for (key, data) in entries {
        bytes.write_all(
            &u32::try_from(key.len())
                .map_err(|_| too_long())?
                .to_le_bytes(),
        )?;
        bytes.write_all(key.as_bytes())?;
        bytes.write_all(
            &u32::try_from(data.len())
                .map_err(|_| too_long())?
                .to_le_bytes(),
        )?;
        bytes.write_all(data)?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    fs::File::create(&temporary)?.write_all(&bytes)?;
    fs::rename(&temporary, path)
}

/// The whole of `path`, for tests that check what a bundle holds.
#[cfg(test)]
fn read_file(path: &Path) -> Vec<u8> {
    use std::io::Read;
    let mut bytes = Vec::new();
    fs::File::open(path)
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "minecraft-nbt-editor-bundle-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Everything `read_all` delivers, and the size of each batch.
    fn collect(
        bundle: &Path,
        manifest: &Path,
        files: &[(String, PathBuf)],
    ) -> (Vec<Entry>, Vec<usize>) {
        let mut entries = Vec::new();
        let mut batches = Vec::new();
        read_all(bundle, manifest, files, 2, |batch| {
            batches.push(batch.len());
            entries.extend_from_slice(batch);
            true
        });
        (entries, batches)
    }

    /// A cache of three files `a`, `b` and `c` holding their own names.
    fn cache(dir: &Path) -> (PathBuf, PathBuf, Vec<(String, PathBuf)>) {
        let manifest = dir.join("manifest.json");
        fs::write(&manifest, "{}").unwrap();
        let files: Vec<(String, PathBuf)> = ["a", "b", "c"]
            .into_iter()
            .map(|key| {
                let path = dir.join(format!("{key}.bin"));
                fs::write(&path, key).unwrap();
                (key.to_owned(), path)
            })
            .collect();
        (dir.join("bundle"), manifest, files)
    }

    #[test]
    fn the_first_read_builds_a_bundle_the_second_is_served_from() {
        let dir = temp_dir("round-trip");
        let (bundle, manifest, files) = cache(&dir);
        let (first, batches) = collect(&bundle, &manifest, &files);
        assert_eq!(batches, [2, 1]);
        assert_eq!(first.len(), 3);
        assert_eq!(first[1], ("b".to_owned(), b"b".to_vec()));
        assert!(read_file(&bundle).starts_with(MAGIC));

        // With the files gone, only the bundle can answer.
        for (_, path) in &files {
            fs::remove_file(path).unwrap();
        }
        assert_eq!(collect(&bundle, &manifest, &files), (first, vec![2, 1]));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_changed_manifest_rebuilds_the_bundle_from_the_files() {
        let dir = temp_dir("stale");
        let (bundle, manifest, files) = cache(&dir);
        collect(&bundle, &manifest, &files);
        fs::write(&files[0].1, "changed").unwrap();
        fs::write(&manifest, "{ }").unwrap();
        let (entries, _) = collect(&bundle, &manifest, &files);
        assert_eq!(entries[0].1, b"changed");
        // And the rebuilt bundle is the one served next.
        fs::remove_file(&files[0].1).unwrap();
        assert_eq!(collect(&bundle, &manifest, &files).0[0].1, b"changed");
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_damaged_bundle_is_ignored_and_replaced() {
        let dir = temp_dir("damaged");
        let (bundle, manifest, files) = cache(&dir);
        collect(&bundle, &manifest, &files);
        let whole = read_file(&bundle);
        fs::write(&bundle, &whole[..whole.len() - 1]).unwrap();
        assert_eq!(collect(&bundle, &manifest, &files).0.len(), 3);
        assert_eq!(read_file(&bundle), whole);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_unreadable_file_is_left_out() {
        let dir = temp_dir("missing");
        let (bundle, manifest, mut files) = cache(&dir);
        files.push(("gone".to_owned(), dir.join("gone.bin")));
        let (entries, _) = collect(&bundle, &manifest, &files);
        assert_eq!(entries.len(), 3);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn stopping_early_writes_no_bundle() {
        let dir = temp_dir("stopped");
        let (bundle, manifest, files) = cache(&dir);
        let mut batches = 0;
        read_all(&bundle, &manifest, &files, 2, |_| {
            batches += 1;
            false
        });
        assert_eq!(batches, 1);
        assert!(!bundle.exists());
        fs::remove_dir_all(dir).ok();
    }
}
