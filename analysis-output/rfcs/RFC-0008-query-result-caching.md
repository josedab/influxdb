# RFC-0008: Query Result Caching

**Status:** Draft
**Author:** Codebase Analysis
**Created:** 2025-11-19
**Commit Reference:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`

## Summary

Implement query result caching to serve repeated identical queries from cache, dramatically reducing latency and compute usage for dashboard and monitoring workloads.

## Motivation

### Problem

Every query is fully executed, even if the same query was just run:

```rust
// Current behavior
pub async fn query_sql(&self, db: &str, sql: &str) -> Result<Stream> {
    // Always: parse, plan, execute
    let plan = self.planner.query(db, sql).await?;
    let stream = self.executor.execute(plan).await?;
    Ok(stream)
}
```

### Evidence

Common workloads involve repeated queries:
- Dashboard refreshes (every 5-30 seconds)
- Monitoring alerts (every minute)
- Multiple users viewing same data
- API aggregations

### Impact

- **Wasted compute**: Same work repeated
- **Higher latency**: Every request pays full cost
- **Poor UX**: Dashboards feel slow
- **Higher costs**: More compute time

## Detailed Design

### Cache Architecture

```
┌─────────────────────────────────────────┐
│              Query Request               │
└────────────────┬────────────────────────┘
                 │
         ┌───────┴───────┐
         │  Cache Key    │
         │  Generation   │
         └───────┬───────┘
                 │
    ┌────────────┴────────────┐
    │     Cache Lookup        │
    │                         │
    │  ┌─────┐    ┌─────┐     │
    │  │ Hit │    │Miss │     │
    │  └──┬──┘    └──┬──┘     │
    │     │          │        │
    │     │    ┌─────┴─────┐  │
    │     │    │  Execute  │  │
    │     │    │  Query    │  │
    │     │    └─────┬─────┘  │
    │     │          │        │
    │     │    ┌─────┴─────┐  │
    │     │    │  Cache    │  │
    │     │    │  Result   │  │
    │     │    └─────┬─────┘  │
    └─────┴──────────┴────────┘
                 │
         ┌───────┴───────┐
         │    Return     │
         │    Results    │
         └───────────────┘
```

### Cache Key Generation

```rust
#[derive(Hash, Eq, PartialEq)]
pub struct QueryCacheKey {
    database: String,
    query_hash: u64,
    params_hash: u64,
}

impl QueryCacheKey {
    pub fn from_query(database: &str, sql: &str, params: &StatementParams) -> Self {
        let mut hasher = XxHash64::default();

        // Normalize query (remove whitespace variations)
        let normalized = normalize_sql(sql);
        normalized.hash(&mut hasher);
        let query_hash = hasher.finish();

        // Hash parameters
        hasher = XxHash64::default();
        for (key, value) in params.iter() {
            key.hash(&mut hasher);
            value.hash(&mut hasher);
        }
        let params_hash = hasher.finish();

        Self {
            database: database.to_string(),
            query_hash,
            params_hash,
        }
    }
}
```

### Cache Entry

```rust
pub struct CacheEntry {
    /// Cached record batches
    pub batches: Vec<RecordBatch>,

    /// Cache metadata
    pub created_at: Instant,
    pub access_count: AtomicU64,
    pub byte_size: usize,

    /// Invalidation info
    pub tables: Vec<TableId>,
    pub max_time: i64,
}
```

### Cache Implementation

```rust
pub struct QueryCache {
    entries: RwLock<HashMap<QueryCacheKey, Arc<CacheEntry>>>,
    max_entries: usize,
    max_bytes: usize,
    ttl: Duration,
}

impl QueryCache {
    pub async fn get_or_execute<F, Fut>(
        &self,
        key: QueryCacheKey,
        execute_fn: F,
    ) -> Result<CachedResponse, Error>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Vec<RecordBatch>, Error>>,
    {
        // Check cache
        if let Some(entry) = self.get(&key).await {
            if !entry.is_expired(self.ttl) {
                entry.access_count.fetch_add(1, Ordering::Relaxed);
                return Ok(CachedResponse::Hit(entry));
            }
        }

        // Execute query
        let batches = execute_fn().await?;

        // Cache result
        let entry = Arc::new(CacheEntry {
            batches: batches.clone(),
            created_at: Instant::now(),
            access_count: AtomicU64::new(1),
            byte_size: calculate_size(&batches),
            tables: extract_tables(&key),
            max_time: extract_max_time(&batches),
        });

        self.put(key, entry.clone()).await;

        Ok(CachedResponse::Miss(batches))
    }

    async fn put(&self, key: QueryCacheKey, entry: Arc<CacheEntry>) {
        let mut entries = self.entries.write().await;

        // Evict if necessary
        while entries.len() >= self.max_entries
            || self.current_bytes() + entry.byte_size > self.max_bytes
        {
            self.evict_lfu(&mut entries);
        }

        entries.insert(key, entry);
    }

    fn evict_lfu(&self, entries: &mut HashMap<QueryCacheKey, Arc<CacheEntry>>) {
        // Find least frequently used
        let lfu_key = entries
            .iter()
            .min_by_key(|(_, e)| e.access_count.load(Ordering::Relaxed))
            .map(|(k, _)| k.clone());

        if let Some(key) = lfu_key {
            entries.remove(&key);
        }
    }
}
```

### Cache Invalidation

Invalidate cache when data changes:

```rust
impl QueryCache {
    /// Invalidate entries for modified tables
    pub async fn invalidate_table(&self, table_id: TableId) {
        let mut entries = self.entries.write().await;

        entries.retain(|_, entry| {
            !entry.tables.contains(&table_id)
        });
    }

    /// Invalidate entries with data newer than timestamp
    pub async fn invalidate_after(&self, table_id: TableId, timestamp: i64) {
        let mut entries = self.entries.write().await;

        entries.retain(|_, entry| {
            !entry.tables.contains(&table_id) || entry.max_time < timestamp
        });
    }
}

// In write path
pub async fn write_lp(&self, ...) -> Result<WriteResult> {
    // ... write data ...

    // Invalidate affected caches
    for table_id in affected_tables {
        self.query_cache.invalidate_table(table_id).await;
    }

    Ok(result)
}
```

### Time-Relative Query Handling

Queries with `now()` need special handling:

```rust
impl QueryCache {
    fn should_cache(sql: &str) -> bool {
        // Don't cache queries with time-relative functions
        !sql.contains("now()") && !sql.contains("current_timestamp")
    }

    fn adjust_cache_key(sql: &str) -> Option<(String, Duration)> {
        // For time-bounded queries, round to cache window
        // SELECT * FROM cpu WHERE time > now() - '5m'
        // becomes
        // SELECT * FROM cpu WHERE time > '2025-01-15T10:00:00Z'
        // with TTL = 1 minute
    }
}
```

### Integration

```rust
// In query executor
pub async fn query_sql(
    &self,
    database: &str,
    sql: &str,
    params: StatementParams,
) -> Result<Stream, Error> {
    // Check if cacheable
    if !self.cache.should_cache(sql) {
        return self.execute_uncached(database, sql, params).await;
    }

    let key = QueryCacheKey::from_query(database, sql, &params);

    let result = self.cache.get_or_execute(key, || async {
        self.execute_query(database, sql, params).await
    }).await?;

    match result {
        CachedResponse::Hit(entry) => {
            metrics::cache_hit();
            Ok(stream_from_batches(entry.batches.clone()))
        }
        CachedResponse::Miss(batches) => {
            metrics::cache_miss();
            Ok(stream_from_batches(batches))
        }
    }
}
```

### Configuration

```rust
pub struct QueryCacheConfig {
    /// Enable query result caching
    pub enabled: bool,  // default: false

    /// Maximum cache entries
    pub max_entries: usize,  // default: 1000

    /// Maximum cache size in bytes
    pub max_bytes: usize,  // default: 100MB

    /// Cache entry TTL
    pub ttl_seconds: u64,  // default: 60
}
```

CLI flags:
```bash
--query-cache-enabled true
--query-cache-max-entries 1000
--query-cache-max-mb 100
--query-cache-ttl-seconds 60
```

### Metrics

```rust
// Counters
query_cache_hits_total
query_cache_misses_total
query_cache_invalidations_total

// Histograms
query_cache_hit_latency_seconds
query_cache_miss_latency_seconds

// Gauges
query_cache_entries
query_cache_bytes
query_cache_hit_ratio
```

## Performance Impact

### Expected Improvements

| Scenario | Without Cache | With Cache | Improvement |
|----------|--------------|------------|-------------|
| Dashboard refresh | 50-200ms | 1-5ms | 95-99% |
| Repeated aggregation | 100-500ms | 1-5ms | 98-99% |
| Unique queries | 50-200ms | 50-200ms | 0% |

### Trade-offs

| Benefit | Cost |
|---------|------|
| Much lower latency | Memory usage |
| Reduced compute | Staleness risk |
| Better UX | Invalidation complexity |

## Implementation Plan

### Week 1-2
- [ ] Design cache key and entry
- [ ] Implement basic cache
- [ ] Add eviction policy

### Week 3
- [ ] Implement invalidation
- [ ] Handle time-relative queries
- [ ] Integration with executor

### Week 4
- [ ] Add configuration
- [ ] Testing
- [ ] Documentation

## Backwards Compatibility

No breaking changes. Feature is opt-in.

### Migration

1. Deploy with cache disabled
2. Enable for read-heavy databases
3. Monitor hit ratio and latency
4. Tune TTL and size

## Alternatives Considered

### 1. External Cache (Redis)

**Rejected:** Additional infrastructure, serialization overhead.

### 2. HTTP Cache Headers

**Rejected:** Client-side, doesn't help server load.

### 3. Materialized Views

**Deferred:** More complex, different use case.

## Open Questions

1. **TTL strategy**: Fixed TTL or adaptive based on query type?
   - Recommendation: Start with fixed, add adaptive later

2. **Cache warming**: Pre-populate with common queries?
   - Recommendation: Not initially, add if needed

3. **Distributed cache**: Share cache across nodes?
   - Recommendation: Node-local first, distribute later

## Success Criteria

- [ ] Cache hit ratio >50% for dashboard workloads
- [ ] Cached query latency <5ms
- [ ] Proper invalidation on writes
- [ ] Configurable via CLI flags
- [ ] Metrics for monitoring

## Effort Estimation

**Total: 20-30 dev-days**

| Task | Days |
|------|------|
| Cache design | 3 |
| Core implementation | 5 |
| Invalidation | 5 |
| Time handling | 3 |
| Integration | 3 |
| Testing | 3 |
| Documentation | 2 |

## Required Approvals

- [ ] Engineering Lead
- [ ] Query Team

## References

- [HTTP Caching](https://developer.mozilla.org/en-US/docs/Web/HTTP/Caching)
- [Cache Invalidation Strategies](https://blog.the-pans.com/different-ways-of-caching-in-distributed-system/)
- [LFU vs LRU](https://en.wikipedia.org/wiki/Least_frequently_used)
