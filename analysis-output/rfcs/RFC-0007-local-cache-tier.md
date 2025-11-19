# RFC-0007: Local SSD Cache Tier

**Status:** Draft
**Author:** Codebase Analysis
**Created:** 2025-11-19
**Commit Reference:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`

## Summary

Add a local SSD cache tier between the in-memory buffer and object storage to reduce query latency for frequently accessed data that has been evicted from memory.

## Motivation

### Problem

Current storage architecture has a performance cliff:

```
┌─────────────┐     ┌─────────────┐
│  In-Memory  │     │   Object    │
│   Buffer    │ --> │   Storage   │
│  (Fast)     │     │  (Slow)     │
└─────────────┘     └─────────────┘
      μs               10-100ms
```

When data leaves the buffer, queries go directly to object storage with 10-100x latency increase.

### Evidence

From performance analysis:
- Buffer queries: 1-10ms
- Object store queries: 10-500ms
- Cold start queries hit object storage immediately
- No intermediate caching tier

### Impact

- **Cold query latency**: First access to historical data is slow
- **Repeated query penalty**: Same data re-fetched from object storage
- **Cost**: Object storage egress costs add up

## Detailed Design

### Architecture

Add local cache tier:

```
┌─────────────┐     ┌─────────────┐     ┌─────────────┐
│  In-Memory  │     │   Local     │     │   Object    │
│   Buffer    │ --> │   Cache     │ --> │   Storage   │
│   (μs)      │     │   (ms)      │     │  (10-100ms) │
└─────────────┘     └─────────────┘     └─────────────┘
```

### Cache Implementation

```rust
pub struct LocalCacheTier {
    cache_dir: PathBuf,
    max_size_bytes: u64,
    current_size: AtomicU64,
    index: RwLock<CacheIndex>,
    object_store: Arc<dyn ObjectStore>,
}

impl LocalCacheTier {
    pub async fn get(&self, path: &Path) -> Result<Bytes, Error> {
        // Check local cache
        if let Some(cached) = self.get_cached(path).await? {
            return Ok(cached);
        }

        // Fetch from object storage
        let bytes = self.object_store.get(path).await?.bytes().await?;

        // Cache locally (async)
        self.cache_async(path.clone(), bytes.clone());

        Ok(bytes)
    }

    async fn get_cached(&self, path: &Path) -> Result<Option<Bytes>, Error> {
        let index = self.index.read().await;

        if let Some(entry) = index.get(path) {
            let local_path = self.cache_dir.join(&entry.local_file);

            // Update access time for LRU
            entry.update_access_time();

            // Read from local disk
            let bytes = tokio::fs::read(&local_path).await?;
            return Ok(Some(Bytes::from(bytes)));
        }

        Ok(None)
    }

    fn cache_async(&self, path: Path, bytes: Bytes) {
        let this = self.clone();
        tokio::spawn(async move {
            if let Err(e) = this.cache_sync(path, bytes).await {
                warn!("Cache write failed: {}", e);
            }
        });
    }

    async fn cache_sync(&self, path: Path, bytes: Bytes) -> Result<(), Error> {
        // Check if we need to evict
        while self.current_size.load(Ordering::Relaxed) + bytes.len() as u64
            > self.max_size_bytes
        {
            self.evict_lru().await?;
        }

        // Write to local disk
        let local_file = self.generate_local_path(&path);
        tokio::fs::write(&local_file, &bytes).await?;

        // Update index
        let mut index = self.index.write().await;
        index.insert(path.clone(), CacheEntry {
            local_file,
            size: bytes.len() as u64,
            access_time: Instant::now(),
        });

        self.current_size.fetch_add(bytes.len() as u64, Ordering::Relaxed);

        Ok(())
    }
}
```

### Eviction Policy

LRU (Least Recently Used) with size-aware eviction:

```rust
impl LocalCacheTier {
    async fn evict_lru(&self) -> Result<(), Error> {
        let mut index = self.index.write().await;

        // Find LRU entry
        let lru_path = index
            .iter()
            .min_by_key(|(_, e)| e.access_time)
            .map(|(p, _)| p.clone());

        if let Some(path) = lru_path {
            let entry = index.remove(&path).unwrap();

            // Delete local file
            let local_path = self.cache_dir.join(&entry.local_file);
            tokio::fs::remove_file(&local_path).await?;

            self.current_size.fetch_sub(entry.size, Ordering::Relaxed);
        }

        Ok(())
    }
}
```

### Cache Warming

Pre-populate cache for common access patterns:

```rust
impl LocalCacheTier {
    /// Warm cache with recent data
    pub async fn warm(&self, database: &str, duration: Duration) -> Result<(), Error> {
        let cutoff = SystemTime::now() - duration;

        // List Parquet files in time range
        let files = self.list_parquet_files(database, cutoff).await?;

        for file in files {
            if !self.is_cached(&file.path).await {
                let bytes = self.object_store.get(&file.path).await?.bytes().await?;
                self.cache_sync(file.path, bytes).await?;
            }
        }

        Ok(())
    }
}
```

### Configuration

```rust
pub struct LocalCacheConfig {
    /// Enable local cache
    pub enabled: bool,  // default: false

    /// Cache directory
    pub cache_dir: PathBuf,  // default: /var/lib/influxdb3/cache

    /// Maximum cache size
    pub max_size_gb: u64,  // default: 10

    /// Cache warming on startup
    pub warm_duration: Option<Duration>,  // default: None
}
```

CLI flags:
```bash
--local-cache-enabled true
--local-cache-dir /var/lib/influxdb3/cache
--local-cache-size-gb 50
--local-cache-warm-hours 24
```

### Integration Points

#### Query Path

```rust
// In get_parquet_chunks
fn get_parquet_chunk(&self, file: &ParquetFile) -> ParquetChunk {
    ParquetChunk::new(
        file.path.clone(),
        // Use local cache if available
        self.local_cache.clone()
            .unwrap_or_else(|| self.object_store.clone()),
    )
}
```

#### Snapshot Path

Cache newly written Parquet files:

```rust
// After writing Parquet file
self.object_store.put(&path, bytes.clone()).await?;

// Also cache locally
if let Some(cache) = &self.local_cache {
    cache.cache_async(path, bytes);
}
```

### Metrics

```rust
// Counters
local_cache_hits_total
local_cache_misses_total
local_cache_evictions_total

// Histograms
local_cache_read_latency_seconds
local_cache_write_latency_seconds

// Gauges
local_cache_size_bytes
local_cache_files_count
local_cache_hit_ratio
```

## Performance Impact

### Expected Improvements

| Scenario | Without Cache | With Cache | Improvement |
|----------|--------------|------------|-------------|
| Cold query | 50-500ms | 50-500ms | 0% |
| Repeated query | 50-500ms | 1-10ms | 90-99% |
| Warm startup | N/A | Minutes | New capability |

### Trade-offs

| Benefit | Cost |
|---------|------|
| Lower repeated query latency | Disk space usage |
| Reduced object store costs | Additional complexity |
| Better cold start | Cache invalidation |

## Implementation Plan

### Week 1-2
- [ ] Design cache index structure
- [ ] Implement basic get/put
- [ ] Add LRU eviction

### Week 3
- [ ] Integrate with query path
- [ ] Add configuration
- [ ] Implement cache warming

### Week 4
- [ ] Add metrics
- [ ] Performance testing
- [ ] Documentation

## Backwards Compatibility

No breaking changes. Feature is opt-in.

### Migration

1. Deploy with cache disabled
2. Configure cache directory and size
3. Enable cache
4. Monitor hit ratio

## Alternatives Considered

### 1. RAM-based Cache (existing)

**Limitation:** Memory is expensive, can't cache much data.

### 2. Redis/Memcached

**Rejected:** Additional infrastructure, network latency.

### 3. Object Store Caching (CloudFront, etc.)

**Rejected:** Still network latency, less control.

## Open Questions

1. **Cache invalidation**: How do we handle deleted data?
   - Recommendation: Check object store existence periodically

2. **Multi-node**: How do caches stay in sync?
   - Recommendation: Independent caches per node, eventual consistency

3. **SSD wear**: High write volumes wear out SSDs?
   - Recommendation: Monitor and document write amplification

## Success Criteria

- [ ] Cache hit ratio >80% for repeated queries
- [ ] P99 cached query latency <10ms
- [ ] Configurable via CLI flags
- [ ] Graceful degradation if disk full
- [ ] Metrics for monitoring

## Effort Estimation

**Total: 15-25 dev-days**

| Task | Days |
|------|------|
| Cache design | 2 |
| Core implementation | 5 |
| Eviction policy | 3 |
| Query integration | 3 |
| Cache warming | 2 |
| Testing | 3 |
| Documentation | 2 |

## Required Approvals

- [ ] Engineering Lead
- [ ] Storage Team
- [ ] Operations Team

## References

- [LRU Cache](https://en.wikipedia.org/wiki/Cache_replacement_policies#Least_recently_used_(LRU))
- [Local Caching Strategies](https://docs.aws.amazon.com/AmazonElastiCache/latest/mem-ug/Strategies.html)
- [SSD Wear Leveling](https://en.wikipedia.org/wiki/Wear_leveling)
