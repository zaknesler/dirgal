use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const PROJECT_DIR: &str = "dirgal";
const ROOT_CACHE_FILE_NAME: &str = ".dirgal-cache";
const BOOKMARKS_FILE_NAME: &str = "bookmarks";

// Use separate versions for the cache and bookmarks files
const CACHE_VERSION: u32 = 1;
const BOOKMARKS_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct CachedImage {
    pub size: u64,
    pub modified: Option<u64>,
    pub created: Option<u64>,
    pub hash: u64,
    pub dimensions: Option<(u32, u32)>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct RootCacheFile {
    version: u32,
    entries: HashMap<String, CachedImage>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct BookmarksFile {
    version: u32,
    bookmarks: Vec<u64>,
}

#[derive(Debug, Default)]
pub struct Store {
    roots: Vec<PathBuf>,
    caches: HashMap<PathBuf, HashMap<String, CachedImage>>,
    pub bookmarks: Vec<u64>,
}

impl Store {
    /// Load the cache file for each root and the bookmarks file
    pub fn load(roots: &[PathBuf]) -> Self {
        let caches = roots
            .iter()
            .filter_map(|root| Some((root.clone(), Self::load_root_cache(root)?)))
            .collect::<HashMap<_, _>>();
        tracing::debug!(
            roots = roots.len(),
            cached_roots = caches.len(),
            images = caches.values().map(HashMap::len).sum::<usize>(),
            "loaded cache"
        );

        Self {
            roots: roots.to_vec(),
            caches,
            bookmarks: Self::load_bookmarks(),
        }
    }

    /// Look up a cached entry for the given path, valid only if the size and mtime still match
    pub fn get(
        &self,
        path: &Path,
        size: u64,
        modified: Option<SystemTime>,
    ) -> Option<&CachedImage> {
        let mtime = to_epoch_secs(modified?)?;
        let entry = self
            .caches
            .iter()
            .find_map(|(root, cache)| cache.get(&to_key(root, path)?))?;

        (entry.size == size && entry.modified == Some(mtime)).then_some(entry)
    }

    /// Maybe load the cached images for every requested root, or `None` if any root has no cache
    pub fn cached_images(&self, roots: &[PathBuf]) -> Option<Vec<(PathBuf, CachedImage)>> {
        let mut seen = HashSet::new();
        let mut images = Vec::new();

        for root in roots {
            let cache = self.caches.get(root)?;
            for (key, entry) in cache {
                let path = from_key(root, key);
                if seen.insert(path.clone()) {
                    images.push((path, *entry));
                }
            }
        }

        Some(images)
    }

    /// Replace a root's cache with the given entries for its complete listing
    pub fn replace_root_entries(
        &mut self,
        root: &Path,
        image_paths: &[PathBuf],
        entries: &HashMap<PathBuf, CachedImage>,
    ) {
        let cache = image_paths
            .iter()
            .filter_map(|path| Some((to_key(root, path)?, *entries.get(path)?)))
            .collect();
        self.caches.insert(root.to_path_buf(), cache);
    }

    /// Merge the given entries into a root's cache, keeping any existing entries
    pub fn merge_root_entries(&mut self, root: &Path, entries: &HashMap<PathBuf, CachedImage>) {
        let cache = self.caches.entry(root.to_path_buf()).or_default();
        cache.extend(
            entries
                .iter()
                .filter_map(|(path, entry)| Some((to_key(root, path)?, *entry))),
        );
    }

    /// Write each root's cache file
    pub fn save(&self) {
        for (root, cache) in &self.caches {
            Self::save_root_cache(root, cache.clone());
        }
    }

    /// Write each root's cache file plus the given entries, skipping roots with none
    pub fn save_with_entries(&self, new_entries: &HashMap<PathBuf, CachedImage>) {
        for root in &self.roots {
            let mut new_for_root = new_entries
                .iter()
                .filter_map(|(path, entry)| Some((to_key(root, path)?, *entry)))
                .peekable();
            if new_for_root.peek().is_none() {
                continue;
            }

            let mut cache = self.caches.get(root).cloned().unwrap_or_default();
            cache.extend(new_for_root);
            Self::save_root_cache(root, cache);
        }
    }

    /// Overwrite the bookmarks file with the given bookmarks
    pub fn save_bookmarks(bookmarks: &[u64]) -> AppResult<()> {
        let file = BookmarksFile {
            version: BOOKMARKS_VERSION,
            bookmarks: bookmarks.to_vec(),
        };

        write_file(Self::bookmarks_path()?, &file)
    }

    /// Delete the cache file in each root, leaving bookmarks untouched
    pub fn clear_cache(roots: &[PathBuf]) -> AppResult<()> {
        for root in roots {
            match std::fs::remove_file(root.join(ROOT_CACHE_FILE_NAME)) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err.into()),
                _ => {}
            }
        }

        Ok(())
    }

    /// Maybe load a root's cache file, unless it's missing
    fn load_root_cache(root: &Path) -> Option<HashMap<String, CachedImage>> {
        let path = root.join(ROOT_CACHE_FILE_NAME);
        let bytes = std::fs::read(&path).ok()?;

        let Ok(file) = postcard::from_bytes::<RootCacheFile>(&bytes) else {
            tracing::warn!(path = %path.display(), "failed to decode cache file, ignoring");
            return None;
        };

        (file.version == CACHE_VERSION).then_some(file.entries)
    }

    fn save_root_cache(root: &Path, entries: HashMap<String, CachedImage>) {
        let path = root.join(ROOT_CACHE_FILE_NAME);
        let file = RootCacheFile {
            version: CACHE_VERSION,
            entries,
        };

        if let Err(err) = write_file(path.clone(), &file) {
            tracing::warn!(path = %path.display(), error = %err, "failed to write cache file");
        }
    }

    fn load_bookmarks() -> Vec<u64> {
        let Ok(path) = Self::bookmarks_path() else {
            return Vec::new();
        };

        let Ok(bytes) = std::fs::read(&path) else {
            return Vec::new();
        };

        let Ok(file) = postcard::from_bytes::<BookmarksFile>(&bytes) else {
            tracing::warn!(path = %path.display(), "failed to decode bookmarks file, ignoring");
            return Vec::new();
        };

        if file.version != BOOKMARKS_VERSION {
            return Vec::new();
        }

        file.bookmarks
    }

    fn bookmarks_path() -> AppResult<PathBuf> {
        Ok(Self::data_dir()?.join(BOOKMARKS_FILE_NAME))
    }

    fn data_dir() -> AppResult<PathBuf> {
        directories::ProjectDirs::from("", "", PROJECT_DIR)
            .map(|dirs| dirs.data_dir().to_path_buf())
            .ok_or(AppError::ConfigDirNotFound)
    }
}

impl CachedImage {
    pub fn modified_time(self) -> Option<SystemTime> {
        from_epoch_secs(self.modified)
    }

    pub fn created_time(self) -> Option<SystemTime> {
        from_epoch_secs(self.created)
    }
}

fn write_file<T: Serialize>(path: PathBuf, value: &T) -> AppResult<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }

    // Write to temp file first to prevent corruption
    let bytes = postcard::to_allocvec(value)?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, &path)?;

    Ok(())
}

/// Maybe convert a path under the root to a slash-separated key
fn to_key(root: &Path, path: &Path) -> Option<String> {
    let parts = path
        .strip_prefix(root)
        .ok()?
        .components()
        .map(|c| c.as_os_str().to_str())
        .collect::<Option<Vec<_>>>()?;

    Some(parts.join("/"))
}

fn from_key(root: &Path, key: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    path.extend(key.split('/'));
    path
}

fn to_epoch_secs(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
}

fn from_epoch_secs(seconds: Option<u64>) -> Option<SystemTime> {
    UNIX_EPOCH.checked_add(Duration::from_secs(seconds?))
}
