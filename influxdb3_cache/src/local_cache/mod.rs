//! Local SSD cache tier for Parquet files
//!
//! This module implements a local disk-based cache that sits between the in-memory
//! cache and the remote object storage. It provides faster access to frequently
//! accessed data that has been evicted from memory.

use std::{
    collections::BinaryHeap,
    ops::Range,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use bytes::Bytes;
use dashmap::DashMap;
use futures::{StreamExt, stream::BoxStream};
use iox_time::TimeProvider;
use metric::Registry;
use object_store::{
    Error, GetOptions, GetRange, GetResult, GetResultPayload, ListResult, MultipartUpload,
    ObjectMeta, ObjectStore, PutMultipartOptions, PutOptions, PutPayload, PutResult, path::Path,
};
use observability_deps::tracing::{debug, error, info, trace, warn};
use tokio::sync::RwLock;

mod metrics;

use metrics::{AccessMetrics, SizeMetrics};

/// Configuration for the local SSD cache
#[derive(Debug, Clone)]
pub struct LocalCacheConfig {
    /// Enable local cache
    pub enabled: bool,
    /// Directory to store cached files
    pub cache_dir: PathBuf,
    /// Maximum cache size in bytes
    pub max_size_bytes: u64,
    /// Percentage of entries to prune when cache is full (0.0 - 1.0)
    pub prune_percent: f64,
    /// Interval for background pruning
    pub prune_interval: Duration,
}

impl Default for LocalCacheConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            cache_dir: PathBuf::from("/var/lib/influxdb3/cache"),
            max_size_bytes: 10 * 1024 * 1024 * 1024, // 10 GB
            prune_percent: 0.1,
            prune_interval: Duration::from_secs(60),
        }
    }
}

/// Index entry for a cached file
#[derive(Debug, Clone)]
struct CacheEntry {
    /// Local file path relative to cache directory
    local_file: PathBuf,
    /// Size of the cached file in bytes
    size: u64,
    /// Timestamp of last access (nanoseconds)
    access_time: i64,
    /// Object metadata from the original file
    meta: ObjectMeta,
}

/// Placeholder name for formatting errors
const STORE_NAME: &str = "local_ssd_cache";

/// Local SSD cache implementation that wraps an ObjectStore
#[derive(Debug)]
pub struct LocalSsdCachedObjectStore {
    /// The inner object store being cached
    inner: Arc<dyn ObjectStore>,
    /// Directory to store cached files
    cache_dir: PathBuf,
    /// Maximum cache size in bytes
    max_size_bytes: u64,
    /// Current cache size in bytes
    current_size: AtomicU64,
    /// Cache index mapping object paths to cache entries
    index: Arc<RwLock<DashMap<Path, CacheEntry>>>,
    /// What percentage of entries to prune during a pruning operation
    prune_percent: f64,
    /// Time provider for timestamps
    time_provider: Arc<dyn TimeProvider>,
    /// Access metrics
    access_metrics: AccessMetrics,
    /// Size metrics
    size_metrics: SizeMetrics,
}

/// Arguments for creating a LocalSsdCachedObjectStore
#[derive(Debug)]
pub struct LocalSsdCachedObjectStoreArgs {
    pub inner: Arc<dyn ObjectStore>,
    pub cache_dir: PathBuf,
    pub max_size_bytes: u64,
    pub prune_percent: f64,
    pub prune_interval: Duration,
    pub time_provider: Arc<dyn TimeProvider>,
    pub metric_registry: Arc<Registry>,
}

impl LocalSsdCachedObjectStore {
    /// Create a new LocalSsdCachedObjectStore
    pub fn new(args: LocalSsdCachedObjectStoreArgs) -> std::io::Result<Self> {
        let LocalSsdCachedObjectStoreArgs {
            inner,
            cache_dir,
            max_size_bytes,
            prune_percent,
            prune_interval: _,
            time_provider,
            metric_registry,
        } = args;

        // Ensure cache directory exists
        std::fs::create_dir_all(&cache_dir)?;

        let store = Self {
            inner,
            cache_dir,
            max_size_bytes,
            current_size: AtomicU64::new(0),
            index: Arc::new(RwLock::new(DashMap::new())),
            prune_percent,
            time_provider,
            access_metrics: AccessMetrics::new(&metric_registry),
            size_metrics: SizeMetrics::new(&metric_registry),
        };

        Ok(store)
    }

    /// Load existing cache entries from disk
    pub async fn load_from_disk(&self) -> std::io::Result<()> {
        let mut total_size = 0u64;
        let mut entries_loaded = 0usize;

        if !self.cache_dir.exists() {
            return Ok(());
        }

        // Walk the cache directory and load index
        let mut stack = vec![self.cache_dir.clone()];
        let index = self.index.write().await;

        while let Some(dir) = stack.pop() {
            let mut read_dir = match tokio::fs::read_dir(&dir).await {
                Ok(rd) => rd,
                Err(e) => {
                    warn!("Failed to read cache directory {:?}: {}", dir, e);
                    continue;
                }
            };

            while let Some(entry) = read_dir.next_entry().await? {
                let path = entry.path();
                let metadata = entry.metadata().await?;

                if metadata.is_dir() {
                    stack.push(path);
                } else if metadata.is_file() {
                    // Reconstruct the object path from the file path
                    if let Ok(relative) = path.strip_prefix(&self.cache_dir) {
                        let object_path = Path::from(relative.to_string_lossy().as_ref());
                        let size = metadata.len();

                        let cache_entry = CacheEntry {
                            local_file: relative.to_path_buf(),
                            size,
                            access_time: self.time_provider.now().timestamp_nanos(),
                            meta: ObjectMeta {
                                location: object_path.clone(),
                                last_modified: metadata
                                    .modified()
                                    .ok()
                                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                    .map(|d| {
                                        chrono::DateTime::from_timestamp(
                                            d.as_secs() as i64,
                                            d.subsec_nanos(),
                                        )
                                        .unwrap_or_default()
                                    })
                                    .unwrap_or_default(),
                                size,
                                e_tag: None,
                                version: None,
                            },
                        };

                        index.insert(object_path, cache_entry);
                        total_size += size;
                        entries_loaded += 1;
                    }
                }
            }
        }

        drop(index);
        self.current_size.store(total_size, Ordering::SeqCst);
        self.size_metrics
            .set_size(total_size, entries_loaded as u64);

        info!(
            entries = entries_loaded,
            size_bytes = total_size,
            "Loaded local cache from disk"
        );

        Ok(())
    }

    /// Get file path for caching an object
    fn get_local_path(&self, path: &Path) -> PathBuf {
        self.cache_dir.join(path.as_ref())
    }

    /// Check if an object is in the cache
    pub async fn is_cached(&self, path: &Path) -> bool {
        let index = self.index.read().await;
        index.contains_key(path)
    }

    /// Get an object from the cache if it exists
    async fn get_from_cache(&self, path: &Path) -> Option<(Bytes, ObjectMeta)> {
        let index = self.index.read().await;

        let entry = index.get(path)?;
        let local_path = self.cache_dir.join(&entry.local_file);

        // Update access time
        let mut entry_mut = entry.clone();
        entry_mut.access_time = self.time_provider.now().timestamp_nanos();
        drop(entry);

        // Read from local disk
        match tokio::fs::read(&local_path).await {
            Ok(data) => {
                // Update the entry with new access time
                let index = self.index.read().await;
                if let Some(mut e) = index.get_mut(path) {
                    e.access_time = entry_mut.access_time;
                }
                drop(index);

                self.access_metrics.record_cache_hit();
                Some((Bytes::from(data), entry_mut.meta))
            }
            Err(e) => {
                warn!("Failed to read cached file {:?}: {}", local_path, e);
                // Remove corrupted entry from index
                drop(index);
                self.remove_from_cache(path).await;
                self.access_metrics.record_cache_miss();
                None
            }
        }
    }

    /// Add data to the cache
    async fn add_to_cache(&self, path: &Path, bytes: &Bytes, meta: ObjectMeta) {
        let size = bytes.len() as u64;

        // Check if we need to evict
        while self.current_size.load(Ordering::Relaxed) + size > self.max_size_bytes {
            if let Err(e) = self.evict_lru().await {
                warn!("Failed to evict from cache: {}", e);
                return;
            }
        }

        let local_path = self.get_local_path(path);

        // Ensure parent directory exists
        if let Some(parent) = local_path.parent() {
            if let Err(e) = tokio::fs::create_dir_all(parent).await {
                warn!("Failed to create cache directory {:?}: {}", parent, e);
                return;
            }
        }

        // Write to local disk
        if let Err(e) = tokio::fs::write(&local_path, bytes).await {
            warn!("Failed to write to cache {:?}: {}", local_path, e);
            return;
        }

        // Update index
        let relative_path = local_path
            .strip_prefix(&self.cache_dir)
            .unwrap_or(&local_path)
            .to_path_buf();

        let entry = CacheEntry {
            local_file: relative_path,
            size,
            access_time: self.time_provider.now().timestamp_nanos(),
            meta,
        };

        let index = self.index.read().await;
        index.insert(path.clone(), entry);
        drop(index);

        self.current_size.fetch_add(size, Ordering::SeqCst);
        self.size_metrics.record_file_addition(size);

        trace!(?path, size, "Added file to local cache");
    }

    /// Add data to the cache asynchronously (fire and forget)
    pub fn add_to_cache_async(&self, path: Path, bytes: Bytes, meta: ObjectMeta) {
        let cache_dir = self.cache_dir.clone();
        let max_size = self.max_size_bytes;
        let current_size = self.current_size.clone();
        let index = Arc::clone(&self.index);
        let time_provider = Arc::clone(&self.time_provider);
        let size_metrics = self.size_metrics.clone();

        tokio::spawn(async move {
            let size = bytes.len() as u64;

            // Simple size check - skip if would exceed limit
            // Full eviction is handled by background pruner
            if current_size.load(Ordering::Relaxed) + size > max_size {
                trace!(?path, "Skipping cache write - would exceed size limit");
                return;
            }

            let local_path = cache_dir.join(path.as_ref());

            // Ensure parent directory exists
            if let Some(parent) = local_path.parent() {
                if let Err(e) = tokio::fs::create_dir_all(parent).await {
                    warn!("Failed to create cache directory {:?}: {}", parent, e);
                    return;
                }
            }

            // Write to local disk
            if let Err(e) = tokio::fs::write(&local_path, &bytes).await {
                warn!("Failed to write to cache {:?}: {}", local_path, e);
                return;
            }

            // Update index
            let relative_path = local_path
                .strip_prefix(&cache_dir)
                .unwrap_or(&local_path)
                .to_path_buf();

            let entry = CacheEntry {
                local_file: relative_path,
                size,
                access_time: time_provider.now().timestamp_nanos(),
                meta,
            };

            let idx = index.read().await;
            idx.insert(path.clone(), entry);
            drop(idx);

            current_size.fetch_add(size, Ordering::SeqCst);
            size_metrics.record_file_addition(size);

            trace!(?path, size, "Added file to local cache (async)");
        });
    }

    /// Remove an entry from the cache
    async fn remove_from_cache(&self, path: &Path) {
        let index = self.index.read().await;

        if let Some((_, entry)) = index.remove(path) {
            let local_path = self.cache_dir.join(&entry.local_file);
            drop(index);

            // Delete the file
            if let Err(e) = tokio::fs::remove_file(&local_path).await {
                // File might already be deleted
                if e.kind() != std::io::ErrorKind::NotFound {
                    warn!("Failed to delete cached file {:?}: {}", local_path, e);
                }
            }

            self.current_size.fetch_sub(entry.size, Ordering::SeqCst);
            self.size_metrics.record_file_deletion(entry.size);

            trace!(?path, "Removed file from local cache");
        }
    }

    /// Evict the least recently used entry
    async fn evict_lru(&self) -> Result<(), Error> {
        let index = self.index.read().await;

        // Find LRU entry
        let lru_path = index
            .iter()
            .min_by_key(|e| e.access_time)
            .map(|e| e.key().clone());

        if let Some(path) = lru_path {
            if let Some((_, entry)) = index.remove(&path) {
                let local_path = self.cache_dir.join(&entry.local_file);
                drop(index);

                // Delete the file
                tokio::fs::remove_file(&local_path)
                    .await
                    .map_err(|e| Error::Generic {
                        store: STORE_NAME,
                        source: Box::new(e),
                    })?;

                self.current_size.fetch_sub(entry.size, Ordering::SeqCst);
                self.size_metrics.record_file_deletion(entry.size);
                self.size_metrics.record_eviction();

                debug!(?path, size = entry.size, "Evicted file from local cache");
            }
        }

        Ok(())
    }

    /// Prune the cache to free up space
    pub async fn prune(&self) -> Option<usize> {
        let current_size = self.current_size.load(Ordering::SeqCst);
        let index = self.index.read().await;
        let n_to_prune = (index.len() as f64 * self.prune_percent).floor() as usize;

        if current_size < self.max_size_bytes || n_to_prune == 0 {
            return None;
        }

        // Use a BinaryHeap to find entries to prune
        let mut prune_heap = BinaryHeap::with_capacity(n_to_prune);

        for entry_ref in index.iter() {
            let entry = entry_ref.value();
            let path = entry_ref.key().clone();

            if prune_heap.len() < n_to_prune {
                prune_heap.push(PruneHeapItem {
                    path,
                    access_time: entry.access_time,
                    size: entry.size,
                });
            } else if entry.access_time < prune_heap.peek().map(|i| i.access_time).unwrap() {
                prune_heap.pop();
                prune_heap.push(PruneHeapItem {
                    path,
                    access_time: entry.access_time,
                    size: entry.size,
                });
            }
        }

        // Collect paths to remove
        let to_remove: Vec<_> = prune_heap.into_iter().collect();
        drop(index);

        let mut freed = 0u64;
        for item in to_remove {
            let index = self.index.read().await;
            if let Some((_, entry)) = index.remove(&item.path) {
                let local_path = self.cache_dir.join(&entry.local_file);
                drop(index);

                if let Err(e) = tokio::fs::remove_file(&local_path).await {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        warn!(
                            "Failed to delete cached file during prune {:?}: {}",
                            local_path, e
                        );
                    }
                }

                freed += entry.size;
                self.size_metrics.record_file_deletion(entry.size);
                self.size_metrics.record_eviction();
            }
        }

        self.current_size.fetch_sub(freed, Ordering::SeqCst);

        info!(freed_bytes = freed, "Pruned local cache");

        Some(freed as usize)
    }

    /// Get the current cache size in bytes
    pub fn current_size(&self) -> u64 {
        self.current_size.load(Ordering::SeqCst)
    }

    /// Get the maximum cache size in bytes
    pub fn max_size(&self) -> u64 {
        self.max_size_bytes
    }

    /// Get the cache hit ratio
    pub fn hit_ratio(&self) -> f64 {
        self.access_metrics.hit_ratio()
    }

    /// Warm the cache by pre-loading files from object storage
    ///
    /// This method lists files in the object store and caches them locally.
    /// It's useful for reducing cold start latency.
    pub async fn warm(
        &self,
        prefix: Option<&Path>,
        max_files: Option<usize>,
    ) -> Result<usize, Error> {
        let mut files_cached = 0;
        let max = max_files.unwrap_or(usize::MAX);

        // List files from object store
        let mut stream = self.inner.list(prefix);

        while let Some(result) = stream.next().await {
            if files_cached >= max {
                break;
            }

            match result {
                Ok(meta) => {
                    // Skip if already cached
                    if self.is_cached(&meta.location).await {
                        continue;
                    }

                    // Check if we have space
                    if self.current_size.load(Ordering::Relaxed) + meta.size > self.max_size_bytes {
                        info!(
                            files_cached,
                            "Cache warming stopped - would exceed size limit"
                        );
                        break;
                    }

                    // Fetch and cache the file
                    match self.inner.get(&meta.location).await {
                        Ok(result) => {
                            let bytes = match result.bytes().await {
                                Ok(b) => b,
                                Err(e) => {
                                    warn!("Failed to read file during cache warming: {}", e);
                                    continue;
                                }
                            };

                            self.add_to_cache(&meta.location, &bytes, meta).await;
                            files_cached += 1;

                            if files_cached % 100 == 0 {
                                info!(files_cached, "Cache warming progress");
                            }
                        }
                        Err(e) => {
                            warn!("Failed to fetch file during cache warming: {}", e);
                        }
                    }
                }
                Err(e) => {
                    warn!("Error listing files during cache warming: {}", e);
                }
            }
        }

        info!(files_cached, "Cache warming completed");
        Ok(files_cached)
    }

    /// Warm the cache with files matching a specific pattern
    pub async fn warm_with_prefix(
        &self,
        database: &str,
        max_files: Option<usize>,
    ) -> Result<usize, Error> {
        let prefix = Path::from(database);
        self.warm(Some(&prefix), max_files).await
    }
}

impl std::fmt::Display for LocalSsdCachedObjectStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LocalSsdCachedObjectStore({})", self.inner)
    }
}

/// Check that the given range is valid with respect to a given object size
fn check_range(range: Range<u64>, object_size: u64) -> object_store::Result<Range<u64>> {
    let Range { start, end } = range;
    if end > object_size {
        return Err(Error::Generic {
            store: STORE_NAME,
            source: format!("Range end ({end}) out of bounds, object size is {object_size}").into(),
        });
    }
    if start >= object_size {
        return Err(Error::Generic {
            store: STORE_NAME,
            source: format!("Range start ({start}) out of bounds, object size is {object_size}")
                .into(),
        });
    }
    if start > end {
        return Err(Error::Generic {
            store: STORE_NAME,
            source: format!("Range end ({end}) is before range start ({start})").into(),
        });
    }
    Ok(range)
}

#[async_trait]
impl ObjectStore for LocalSsdCachedObjectStore {
    async fn put(&self, location: &Path, bytes: PutPayload) -> object_store::Result<PutResult> {
        self.inner.put(location, bytes).await
    }

    async fn put_opts(
        &self,
        location: &Path,
        bytes: PutPayload,
        opts: PutOptions,
    ) -> object_store::Result<PutResult> {
        self.inner.put_opts(location, bytes, opts).await
    }

    async fn put_multipart(
        &self,
        location: &Path,
    ) -> object_store::Result<Box<dyn MultipartUpload>> {
        self.inner.put_multipart(location).await
    }

    async fn put_multipart_opts(
        &self,
        location: &Path,
        opts: PutMultipartOptions,
    ) -> object_store::Result<Box<dyn MultipartUpload>> {
        self.inner.put_multipart_opts(location, opts).await
    }

    async fn get(&self, location: &Path) -> object_store::Result<GetResult> {
        self.get_opts(location, Default::default()).await
    }

    async fn get_opts(
        &self,
        location: &Path,
        options: GetOptions,
    ) -> object_store::Result<GetResult> {
        // Check local cache first
        if let Some((data, meta)) = self.get_from_cache(location).await {
            let GetOptions { range, .. } = options;
            let bytes = range
                .map(|r| match r {
                    GetRange::Bounded(range) => range,
                    GetRange::Offset(start) => start..data.len() as u64,
                    GetRange::Suffix(end) => 0..end,
                })
                .map(|r| check_range(r, data.len() as u64))
                .transpose()?
                .map_or_else(
                    || data.clone(),
                    |r| {
                        let r_usize = (r.start as usize)..(r.end as usize);
                        data.slice(r_usize)
                    },
                );

            return Ok(GetResult {
                payload: GetResultPayload::Stream(futures::stream::iter([Ok(bytes)]).boxed()),
                meta,
                range: 0..data.len() as u64,
                attributes: Default::default(),
            });
        }

        // Cache miss - fetch from inner store
        self.access_metrics.record_cache_miss();
        let result = self.inner.get_opts(location, options).await?;

        // Cache the result asynchronously
        let meta = result.meta.clone();
        let bytes = result.bytes().await?;
        self.add_to_cache_async(location.clone(), bytes.clone(), meta.clone());

        Ok(GetResult {
            payload: GetResultPayload::Stream(futures::stream::iter([Ok(bytes.clone())]).boxed()),
            meta,
            range: 0..bytes.len() as u64,
            attributes: Default::default(),
        })
    }

    async fn get_range(&self, location: &Path, range: Range<u64>) -> object_store::Result<Bytes> {
        Ok(self
            .get_ranges(location, &[range])
            .await?
            .into_iter()
            .next()
            .expect("requested one range"))
    }

    async fn get_ranges(
        &self,
        location: &Path,
        ranges: &[Range<u64>],
    ) -> object_store::Result<Vec<Bytes>> {
        // Check local cache first
        if let Some((data, _meta)) = self.get_from_cache(location).await {
            return ranges
                .iter()
                .map(|range| {
                    let checked_range = check_range(range.clone(), data.len() as u64)?;
                    let r_usize = (checked_range.start as usize)..(checked_range.end as usize);
                    Ok(data.slice(r_usize))
                })
                .collect();
        }

        // Cache miss - fetch from inner store
        self.access_metrics.record_cache_miss();
        self.inner.get_ranges(location, ranges).await
    }

    async fn head(&self, location: &Path) -> object_store::Result<ObjectMeta> {
        // Check cache for metadata
        let index = self.index.read().await;
        if let Some(entry) = index.get(location) {
            return Ok(entry.meta.clone());
        }
        drop(index);

        self.inner.head(location).await
    }

    async fn delete(&self, location: &Path) -> object_store::Result<()> {
        // Delete from cache
        self.remove_from_cache(location).await;
        // Delete from inner store
        self.inner.delete(location).await
    }

    fn delete_stream<'a>(
        &'a self,
        locations: BoxStream<'a, object_store::Result<Path>>,
    ) -> BoxStream<'a, object_store::Result<Path>> {
        self.inner.delete_stream(locations)
    }

    fn list(&self, prefix: Option<&Path>) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        self.inner.list(prefix)
    }

    fn list_with_offset(
        &self,
        prefix: Option<&Path>,
        offset: &Path,
    ) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        self.inner.list_with_offset(prefix, offset)
    }

    async fn list_with_delimiter(&self, prefix: Option<&Path>) -> object_store::Result<ListResult> {
        self.inner.list_with_delimiter(prefix).await
    }

    async fn copy(&self, from: &Path, to: &Path) -> object_store::Result<()> {
        self.inner.copy(from, to).await
    }

    async fn rename(&self, from: &Path, to: &Path) -> object_store::Result<()> {
        self.inner.rename(from, to).await
    }

    async fn copy_if_not_exists(&self, from: &Path, to: &Path) -> object_store::Result<()> {
        self.inner.copy_if_not_exists(from, to).await
    }

    async fn rename_if_not_exists(&self, from: &Path, to: &Path) -> object_store::Result<()> {
        self.inner.rename_if_not_exists(from, to).await
    }
}

/// Item for the prune heap
#[derive(Debug, Eq)]
struct PruneHeapItem {
    path: Path,
    access_time: i64,
    size: u64,
}

impl PartialEq for PruneHeapItem {
    fn eq(&self, other: &Self) -> bool {
        self.access_time.eq(&other.access_time)
    }
}

impl PartialOrd for PruneHeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for PruneHeapItem {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.access_time.cmp(&other.access_time)
    }
}

/// Helper function to create a local SSD cached object store
pub fn create_local_cached_obj_store(
    object_store: Arc<dyn ObjectStore>,
    time_provider: Arc<dyn TimeProvider>,
    metric_registry: Arc<Registry>,
    cache_dir: PathBuf,
    max_size_bytes: u64,
    prune_percent: f64,
    prune_interval: Duration,
) -> std::io::Result<Arc<dyn ObjectStore>> {
    let store = LocalSsdCachedObjectStore::new(LocalSsdCachedObjectStoreArgs {
        inner: object_store,
        cache_dir,
        max_size_bytes,
        prune_percent,
        prune_interval,
        time_provider,
        metric_registry,
    })?;

    let store = Arc::new(store);

    // Start background pruner
    let store_clone = Arc::clone(&store);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(prune_interval);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            store_clone.prune().await;
        }
    });

    Ok(store)
}

/// Create local cache and optionally load existing entries from disk
pub async fn create_and_load_local_cached_obj_store(
    object_store: Arc<dyn ObjectStore>,
    time_provider: Arc<dyn TimeProvider>,
    metric_registry: Arc<Registry>,
    cache_dir: PathBuf,
    max_size_bytes: u64,
    prune_percent: f64,
    prune_interval: Duration,
) -> std::io::Result<Arc<dyn ObjectStore>> {
    let store = LocalSsdCachedObjectStore::new(LocalSsdCachedObjectStoreArgs {
        inner: object_store,
        cache_dir,
        max_size_bytes,
        prune_percent,
        prune_interval,
        time_provider,
        metric_registry,
    })?;

    // Load existing cache entries
    store.load_from_disk().await?;

    let store = Arc::new(store);

    // Start background pruner
    let prune_interval_clone = prune_interval;
    let store_clone = Arc::clone(&store);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(prune_interval_clone);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            store_clone.prune().await;
        }
    });

    Ok(store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iox_time::{MockProvider, Time};
    use object_store::{PutPayload, memory::InMemory};
    use tempfile::TempDir;

    async fn create_test_store(
        temp_dir: &TempDir,
    ) -> (Arc<LocalSsdCachedObjectStore>, Arc<InMemory>) {
        let inner = Arc::new(InMemory::new());
        let time_provider = Arc::new(MockProvider::new(Time::from_timestamp_nanos(0)));
        let metric_registry = Arc::new(Registry::new());

        let store = LocalSsdCachedObjectStore::new(LocalSsdCachedObjectStoreArgs {
            inner: Arc::clone(&inner) as _,
            cache_dir: temp_dir.path().to_path_buf(),
            max_size_bytes: 1024 * 1024, // 1 MB
            prune_percent: 0.1,
            prune_interval: Duration::from_secs(60),
            time_provider,
            metric_registry,
        })
        .unwrap();

        (Arc::new(store), inner)
    }

    #[tokio::test]
    async fn test_cache_miss_then_hit() {
        let temp_dir = TempDir::new().unwrap();
        let (store, inner) = create_test_store(&temp_dir).await;

        // Put data in inner store
        let path = Path::from("test.parquet");
        let data = b"test data";
        inner
            .put(&path, PutPayload::from_static(data))
            .await
            .unwrap();

        // First get - cache miss, should fetch from inner
        let result = store.get(&path).await.unwrap();
        let bytes = result.bytes().await.unwrap();
        assert_eq!(bytes.as_ref(), data);

        // Give async cache write time to complete
        tokio::time::sleep(Duration::from_millis(100)).await;

        // Verify file is in cache
        assert!(store.is_cached(&path).await);

        // Second get - should hit cache
        let result = store.get(&path).await.unwrap();
        let bytes = result.bytes().await.unwrap();
        assert_eq!(bytes.as_ref(), data);
    }

    #[tokio::test]
    async fn test_delete_removes_from_cache() {
        let temp_dir = TempDir::new().unwrap();
        let (store, inner) = create_test_store(&temp_dir).await;

        // Put data in inner store
        let path = Path::from("test.parquet");
        let data = b"test data";
        inner
            .put(&path, PutPayload::from_static(data))
            .await
            .unwrap();

        // Fetch to cache it
        let _ = store.get(&path).await.unwrap().bytes().await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(store.is_cached(&path).await);

        // Delete
        store.delete(&path).await.unwrap();

        // Should no longer be in cache
        assert!(!store.is_cached(&path).await);
    }

    #[tokio::test]
    async fn test_range_requests() {
        let temp_dir = TempDir::new().unwrap();
        let (store, inner) = create_test_store(&temp_dir).await;

        // Put data in inner store
        let path = Path::from("test.parquet");
        let data = b"hello world test data";
        inner
            .put(&path, PutPayload::from_static(data))
            .await
            .unwrap();

        // Fetch to cache it
        let _ = store.get(&path).await.unwrap().bytes().await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;

        // Request a range
        let ranges = vec![0..5, 6..11];
        let results = store.get_ranges(&path, &ranges).await.unwrap();

        assert_eq!(results[0].as_ref(), b"hello");
        assert_eq!(results[1].as_ref(), b"world");
    }

    #[tokio::test]
    async fn test_load_from_disk() {
        let temp_dir = TempDir::new().unwrap();

        // Create a file in the cache directory
        let cache_path = temp_dir.path().join("test.parquet");
        std::fs::write(&cache_path, b"cached data").unwrap();

        let inner = Arc::new(InMemory::new());
        let time_provider = Arc::new(MockProvider::new(Time::from_timestamp_nanos(0)));
        let metric_registry = Arc::new(Registry::new());

        let store = LocalSsdCachedObjectStore::new(LocalSsdCachedObjectStoreArgs {
            inner: inner as _,
            cache_dir: temp_dir.path().to_path_buf(),
            max_size_bytes: 1024 * 1024,
            prune_percent: 0.1,
            prune_interval: Duration::from_secs(60),
            time_provider,
            metric_registry,
        })
        .unwrap();

        // Load from disk
        store.load_from_disk().await.unwrap();

        // Verify file is in cache
        let path = Path::from("test.parquet");
        assert!(store.is_cached(&path).await);
        assert_eq!(store.current_size(), 11); // "cached data" = 11 bytes
    }
}
