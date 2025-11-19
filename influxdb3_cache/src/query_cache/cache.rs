//! Core query cache implementation

use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use arrow::array::RecordBatch;
use influxdb3_id::TableId;
use iox_query_params::StatementParams;
use parking_lot::RwLock;
use twox_hash::XxHash64;

use super::metrics::QueryCacheMetrics;

/// Configuration for the query cache
#[derive(Debug, Clone)]
pub struct QueryCacheConfig {
    /// Enable query result caching
    pub enabled: bool,
    /// Maximum number of cache entries
    pub max_entries: usize,
    /// Maximum cache size in bytes
    pub max_bytes: usize,
    /// Cache entry TTL
    pub ttl: Duration,
}

impl Default for QueryCacheConfig {
    fn default() -> Self {
        Self {
            enabled: false, // opt-in by default
            max_entries: 1000,
            max_bytes: 100 * 1024 * 1024, // 100MB
            ttl: Duration::from_secs(60),
        }
    }
}

/// Key for cache lookups
#[derive(Debug, Clone, Eq, PartialEq, Hash)]
pub struct QueryCacheKey {
    /// Database name
    database: String,
    /// Hash of the normalized query
    query_hash: u64,
    /// Hash of the query parameters
    params_hash: u64,
}

impl QueryCacheKey {
    /// Create a new cache key from query components
    pub fn from_query(database: &str, sql: &str, params: &StatementParams) -> Self {
        let mut hasher = XxHash64::default();

        // Normalize query (remove extra whitespace)
        let normalized = normalize_sql(sql);
        normalized.hash(&mut hasher);
        let query_hash = hasher.finish();

        // Hash parameters
        hasher = XxHash64::default();
        // Sort params for consistent hashing
        let mut param_pairs: Vec<_> = params.iter().collect();
        param_pairs.sort_by_key(|(k, _)| *k);
        for (key, value) in param_pairs {
            key.hash(&mut hasher);
            format!("{:?}", value).hash(&mut hasher);
        }
        let params_hash = hasher.finish();

        Self {
            database: database.to_string(),
            query_hash,
            params_hash,
        }
    }

    /// Get the database name for this cache key
    pub fn database(&self) -> &str {
        &self.database
    }
}

/// Normalize SQL query by removing extra whitespace
fn normalize_sql(sql: &str) -> String {
    sql.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A cached query result entry
pub struct CacheEntry {
    /// Cached record batches
    pub batches: Vec<RecordBatch>,
    /// When this entry was created
    pub created_at: Instant,
    /// Number of times this entry has been accessed
    pub access_count: AtomicU64,
    /// Size of this entry in bytes
    pub byte_size: usize,
    /// Tables referenced by this query (for invalidation)
    pub tables: Vec<TableId>,
    /// Maximum timestamp in the result data
    pub max_time: i64,
}

impl std::fmt::Debug for CacheEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CacheEntry")
            .field("batches_count", &self.batches.len())
            .field("created_at", &self.created_at)
            .field("access_count", &self.access_count.load(Ordering::Relaxed))
            .field("byte_size", &self.byte_size)
            .field("tables", &self.tables)
            .field("max_time", &self.max_time)
            .finish()
    }
}

impl CacheEntry {
    /// Check if this entry has expired based on the given TTL
    pub fn is_expired(&self, ttl: Duration) -> bool {
        self.created_at.elapsed() > ttl
    }
}

/// Response from cache lookup
#[derive(Debug)]
pub enum CachedResponse {
    /// Cache hit - contains the cached entry
    Hit(Arc<CacheEntry>),
    /// Cache miss - contains the freshly computed batches
    Miss(Vec<RecordBatch>),
}

/// Calculate the memory size of record batches
fn calculate_size(batches: &[RecordBatch]) -> usize {
    batches
        .iter()
        .map(|batch| {
            batch
                .columns()
                .iter()
                .map(|col| col.get_array_memory_size())
                .sum::<usize>()
        })
        .sum()
}

/// The query result cache
pub struct QueryCache {
    /// Cache entries indexed by key
    entries: RwLock<HashMap<QueryCacheKey, Arc<CacheEntry>>>,
    /// Maximum number of entries
    max_entries: usize,
    /// Maximum size in bytes
    max_bytes: usize,
    /// Time to live for entries
    ttl: Duration,
    /// Current size in bytes
    current_bytes: AtomicU64,
    /// Metrics for the cache
    metrics: Arc<QueryCacheMetrics>,
}

impl std::fmt::Debug for QueryCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QueryCache")
            .field("max_entries", &self.max_entries)
            .field("max_bytes", &self.max_bytes)
            .field("ttl", &self.ttl)
            .field(
                "current_bytes",
                &self.current_bytes.load(Ordering::Relaxed),
            )
            .finish()
    }
}

impl QueryCache {
    /// Create a new query cache with the given configuration
    pub fn new(config: QueryCacheConfig, metrics: Arc<QueryCacheMetrics>) -> Self {
        Self {
            entries: RwLock::new(HashMap::new()),
            max_entries: config.max_entries,
            max_bytes: config.max_bytes,
            ttl: config.ttl,
            current_bytes: AtomicU64::new(0),
            metrics,
        }
    }

    /// Check if a query should be cached
    pub fn should_cache(sql: &str) -> bool {
        let sql_lower = sql.to_lowercase();
        // Don't cache queries with time-relative functions
        !sql_lower.contains("now()")
            && !sql_lower.contains("current_timestamp")
            && !sql_lower.contains("current_date")
            && !sql_lower.contains("current_time")
    }

    /// Get a cached entry if it exists and is not expired
    pub fn get(&self, key: &QueryCacheKey) -> Option<Arc<CacheEntry>> {
        let entries = self.entries.read();
        if let Some(entry) = entries.get(key) {
            if !entry.is_expired(self.ttl) {
                entry.access_count.fetch_add(1, Ordering::Relaxed);
                self.metrics.record_hit(&key.database);
                return Some(Arc::clone(entry));
            } else {
                // Entry is expired, will be cleaned up on next put
                self.metrics.record_miss(&key.database);
                return None;
            }
        }
        self.metrics.record_miss(&key.database);
        None
    }

    /// Store a new entry in the cache
    pub fn put(&self, key: QueryCacheKey, batches: Vec<RecordBatch>, tables: Vec<TableId>) {
        let byte_size = calculate_size(&batches);

        // Don't cache if it exceeds max size
        if byte_size > self.max_bytes {
            return;
        }

        // Extract max time from batches (if time column exists)
        let max_time = extract_max_time(&batches);

        let entry = Arc::new(CacheEntry {
            batches,
            created_at: Instant::now(),
            access_count: AtomicU64::new(1),
            byte_size,
            tables,
            max_time,
        });

        let mut entries = self.entries.write();

        // Evict entries if necessary
        while entries.len() >= self.max_entries
            || self.current_bytes.load(Ordering::Relaxed) + byte_size as u64 > self.max_bytes as u64
        {
            if !self.evict_lfu(&mut entries) {
                // Nothing to evict
                break;
            }
        }

        // Remove expired entries for the same key if exists
        if let Some(old_entry) = entries.remove(&key) {
            self.current_bytes
                .fetch_sub(old_entry.byte_size as u64, Ordering::Relaxed);
        }

        entries.insert(key.clone(), entry);
        self.current_bytes
            .fetch_add(byte_size as u64, Ordering::Relaxed);
        self.metrics.record_entry_count(entries.len());
        self.metrics
            .record_bytes(self.current_bytes.load(Ordering::Relaxed));
    }

    /// Evict the least frequently used entry
    fn evict_lfu(&self, entries: &mut HashMap<QueryCacheKey, Arc<CacheEntry>>) -> bool {
        // Find least frequently used entry
        let lfu_key = entries
            .iter()
            .min_by_key(|(_, e)| e.access_count.load(Ordering::Relaxed))
            .map(|(k, _)| k.clone());

        if let Some(key) = lfu_key {
            if let Some(entry) = entries.remove(&key) {
                self.current_bytes
                    .fetch_sub(entry.byte_size as u64, Ordering::Relaxed);
                self.metrics.record_eviction();
                return true;
            }
        }
        false
    }

    /// Invalidate all cache entries for a specific table
    pub fn invalidate_table(&self, table_id: TableId) {
        let mut entries = self.entries.write();

        let keys_to_remove: Vec<_> = entries
            .iter()
            .filter(|(_, entry)| entry.tables.contains(&table_id))
            .map(|(key, _)| key.clone())
            .collect();

        for key in keys_to_remove {
            if let Some(entry) = entries.remove(&key) {
                self.current_bytes
                    .fetch_sub(entry.byte_size as u64, Ordering::Relaxed);
                self.metrics.record_invalidation();
            }
        }

        self.metrics.record_entry_count(entries.len());
        self.metrics
            .record_bytes(self.current_bytes.load(Ordering::Relaxed));
    }

    /// Invalidate entries for a table with data newer than the given timestamp
    pub fn invalidate_after(&self, table_id: TableId, timestamp: i64) {
        let mut entries = self.entries.write();

        let keys_to_remove: Vec<_> = entries
            .iter()
            .filter(|(_, entry)| {
                entry.tables.contains(&table_id) && entry.max_time >= timestamp
            })
            .map(|(key, _)| key.clone())
            .collect();

        for key in keys_to_remove {
            if let Some(entry) = entries.remove(&key) {
                self.current_bytes
                    .fetch_sub(entry.byte_size as u64, Ordering::Relaxed);
                self.metrics.record_invalidation();
            }
        }

        self.metrics.record_entry_count(entries.len());
        self.metrics
            .record_bytes(self.current_bytes.load(Ordering::Relaxed));
    }

    /// Remove all expired entries from the cache
    pub fn remove_expired(&self) {
        let mut entries = self.entries.write();

        let keys_to_remove: Vec<_> = entries
            .iter()
            .filter(|(_, entry)| entry.is_expired(self.ttl))
            .map(|(key, _)| key.clone())
            .collect();

        for key in keys_to_remove {
            if let Some(entry) = entries.remove(&key) {
                self.current_bytes
                    .fetch_sub(entry.byte_size as u64, Ordering::Relaxed);
            }
        }

        self.metrics.record_entry_count(entries.len());
        self.metrics
            .record_bytes(self.current_bytes.load(Ordering::Relaxed));
    }

    /// Get the current number of entries in the cache
    pub fn len(&self) -> usize {
        self.entries.read().len()
    }

    /// Check if the cache is empty
    pub fn is_empty(&self) -> bool {
        self.entries.read().is_empty()
    }

    /// Get the current size of the cache in bytes
    pub fn size_bytes(&self) -> u64 {
        self.current_bytes.load(Ordering::Relaxed)
    }

    /// Get the TTL for cache entries
    pub fn ttl(&self) -> Duration {
        self.ttl
    }
}

/// Extract the maximum timestamp from record batches
fn extract_max_time(batches: &[RecordBatch]) -> i64 {
    use arrow::array::Array;
    use arrow::datatypes::DataType;

    let mut max_time = i64::MIN;

    for batch in batches {
        for (i, field) in batch.schema().fields().iter().enumerate() {
            // Look for time column (typically named "time" in InfluxDB)
            if field.name() == "time" || field.name().contains("time") {
                let column = batch.column(i);
                match field.data_type() {
                    DataType::Timestamp(_, _) => {
                        if let Some(ts_array) =
                            column.as_any().downcast_ref::<arrow::array::TimestampNanosecondArray>()
                        {
                            for i in 0..ts_array.len() {
                                if !ts_array.is_null(i) {
                                    max_time = max_time.max(ts_array.value(i));
                                }
                            }
                        }
                    }
                    DataType::Int64 => {
                        if let Some(int_array) =
                            column.as_any().downcast_ref::<arrow::array::Int64Array>()
                        {
                            for i in 0..int_array.len() {
                                if !int_array.is_null(i) {
                                    max_time = max_time.max(int_array.value(i));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    if max_time == i64::MIN {
        0 // Default if no time column found
    } else {
        max_time
    }
}

/// Provider for the query cache
#[derive(Debug, Clone)]
pub struct QueryCacheProvider {
    cache: Arc<QueryCache>,
    enabled: bool,
}

impl QueryCacheProvider {
    /// Create a new query cache provider
    pub fn new(config: QueryCacheConfig, metrics: Arc<QueryCacheMetrics>) -> Self {
        let enabled = config.enabled;
        Self {
            cache: Arc::new(QueryCache::new(config, metrics)),
            enabled,
        }
    }

    /// Check if caching is enabled
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Get the underlying cache
    pub fn cache(&self) -> &Arc<QueryCache> {
        &self.cache
    }

    /// Try to get a cached result for a query
    pub fn get(&self, key: &QueryCacheKey) -> Option<Arc<CacheEntry>> {
        if !self.enabled {
            return None;
        }
        self.cache.get(key)
    }

    /// Store a result in the cache
    pub fn put(&self, key: QueryCacheKey, batches: Vec<RecordBatch>, tables: Vec<TableId>) {
        if self.enabled {
            self.cache.put(key, batches, tables);
        }
    }

    /// Invalidate cache entries for a table
    pub fn invalidate_table(&self, table_id: TableId) {
        if self.enabled {
            self.cache.invalidate_table(table_id);
        }
    }

    /// Invalidate cache entries for a table after a timestamp
    pub fn invalidate_after(&self, table_id: TableId, timestamp: i64) {
        if self.enabled {
            self.cache.invalidate_after(table_id, timestamp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow::array::{Int64Array, StringArray, TimestampNanosecondArray};
    use arrow::datatypes::{DataType, Field, Schema, TimeUnit};
    use std::sync::Arc as StdArc;

    fn create_test_batch() -> RecordBatch {
        let schema = StdArc::new(Schema::new(vec![
            Field::new(
                "time",
                DataType::Timestamp(TimeUnit::Nanosecond, None),
                false,
            ),
            Field::new("value", DataType::Int64, false),
            Field::new("tag", DataType::Utf8, true),
        ]));

        let time_array = TimestampNanosecondArray::from(vec![1000, 2000, 3000]);
        let value_array = Int64Array::from(vec![100, 200, 300]);
        let tag_array = StringArray::from(vec![Some("a"), Some("b"), None]);

        RecordBatch::try_new(
            schema,
            vec![
                StdArc::new(time_array),
                StdArc::new(value_array),
                StdArc::new(tag_array),
            ],
        )
        .unwrap()
    }

    fn create_test_metrics() -> Arc<QueryCacheMetrics> {
        let registry = StdArc::new(metric::Registry::new());
        Arc::new(QueryCacheMetrics::new(registry))
    }

    #[test]
    fn test_query_cache_key() {
        let params = StatementParams::default();
        let key1 = QueryCacheKey::from_query("db1", "SELECT * FROM foo", &params);
        let key2 = QueryCacheKey::from_query("db1", "SELECT  *   FROM    foo", &params);

        // Normalized queries should produce the same key
        assert_eq!(key1, key2);

        // Different database should produce different key
        let key3 = QueryCacheKey::from_query("db2", "SELECT * FROM foo", &params);
        assert_ne!(key1, key3);

        // Different query should produce different key
        let key4 = QueryCacheKey::from_query("db1", "SELECT * FROM bar", &params);
        assert_ne!(key1, key4);
    }

    #[test]
    fn test_normalize_sql() {
        assert_eq!(normalize_sql("SELECT  * FROM   foo"), "SELECT * FROM foo");
        assert_eq!(
            normalize_sql("  SELECT\n*\tFROM\r\nfoo  "),
            "SELECT * FROM foo"
        );
    }

    #[test]
    fn test_should_cache() {
        assert!(QueryCache::should_cache("SELECT * FROM foo"));
        assert!(!QueryCache::should_cache("SELECT * FROM foo WHERE time > now() - 1h"));
        assert!(!QueryCache::should_cache("SELECT CURRENT_TIMESTAMP"));
        assert!(!QueryCache::should_cache("SELECT current_date"));
    }

    #[test]
    fn test_cache_put_get() {
        let config = QueryCacheConfig {
            enabled: true,
            max_entries: 100,
            max_bytes: 1024 * 1024,
            ttl: Duration::from_secs(60),
        };
        let metrics = create_test_metrics();
        let cache = QueryCache::new(config, metrics);

        let batch = create_test_batch();
        let params = StatementParams::default();
        let key = QueryCacheKey::from_query("db1", "SELECT * FROM foo", &params);

        // Put entry
        cache.put(key.clone(), vec![batch], vec![TableId::new()]);

        // Get entry
        let entry = cache.get(&key);
        assert!(entry.is_some());
        assert_eq!(entry.unwrap().batches.len(), 1);
    }

    #[test]
    fn test_cache_expiration() {
        let config = QueryCacheConfig {
            enabled: true,
            max_entries: 100,
            max_bytes: 1024 * 1024,
            ttl: Duration::from_millis(50),
        };
        let metrics = create_test_metrics();
        let cache = QueryCache::new(config, metrics);

        let batch = create_test_batch();
        let params = StatementParams::default();
        let key = QueryCacheKey::from_query("db1", "SELECT * FROM foo", &params);

        cache.put(key.clone(), vec![batch], vec![]);

        // Entry should exist
        assert!(cache.get(&key).is_some());

        // Wait for expiration
        std::thread::sleep(Duration::from_millis(60));

        // Entry should be expired
        assert!(cache.get(&key).is_none());
    }

    #[test]
    fn test_cache_invalidation() {
        let config = QueryCacheConfig {
            enabled: true,
            max_entries: 100,
            max_bytes: 1024 * 1024,
            ttl: Duration::from_secs(60),
        };
        let metrics = create_test_metrics();
        let cache = QueryCache::new(config, metrics);

        let batch = create_test_batch();
        let params = StatementParams::default();
        let key = QueryCacheKey::from_query("db1", "SELECT * FROM foo", &params);
        let table_id = TableId::new();

        cache.put(key.clone(), vec![batch], vec![table_id]);

        // Entry should exist
        assert!(cache.get(&key).is_some());

        // Invalidate table
        cache.invalidate_table(table_id);

        // Entry should be gone
        assert!(cache.get(&key).is_none());
    }

    #[test]
    fn test_cache_lfu_eviction() {
        let config = QueryCacheConfig {
            enabled: true,
            max_entries: 2,
            max_bytes: 1024 * 1024,
            ttl: Duration::from_secs(60),
        };
        let metrics = create_test_metrics();
        let cache = QueryCache::new(config, metrics);

        let batch = create_test_batch();
        let params = StatementParams::default();

        let key1 = QueryCacheKey::from_query("db1", "SELECT * FROM foo1", &params);
        let key2 = QueryCacheKey::from_query("db1", "SELECT * FROM foo2", &params);
        let key3 = QueryCacheKey::from_query("db1", "SELECT * FROM foo3", &params);

        // Put two entries
        cache.put(key1.clone(), vec![batch.clone()], vec![]);
        cache.put(key2.clone(), vec![batch.clone()], vec![]);

        // Access key1 to increase its count
        let _ = cache.get(&key1);
        let _ = cache.get(&key1);

        // Put third entry, should evict key2 (lowest access count)
        cache.put(key3.clone(), vec![batch], vec![]);

        // key1 and key3 should exist, key2 should be evicted
        assert!(cache.get(&key1).is_some());
        assert!(cache.get(&key3).is_some());
        // key2 was evicted due to lower access count
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn test_extract_max_time() {
        let batch = create_test_batch();
        let max_time = extract_max_time(&[batch]);
        assert_eq!(max_time, 3000);
    }

    #[test]
    fn test_provider() {
        let config = QueryCacheConfig {
            enabled: true,
            max_entries: 100,
            max_bytes: 1024 * 1024,
            ttl: Duration::from_secs(60),
        };
        let metrics = create_test_metrics();
        let provider = QueryCacheProvider::new(config, metrics);

        assert!(provider.is_enabled());

        let batch = create_test_batch();
        let params = StatementParams::default();
        let key = QueryCacheKey::from_query("db1", "SELECT * FROM foo", &params);

        provider.put(key.clone(), vec![batch], vec![]);
        assert!(provider.get(&key).is_some());
    }

    #[test]
    fn test_provider_disabled() {
        let config = QueryCacheConfig {
            enabled: false,
            ..Default::default()
        };
        let metrics = create_test_metrics();
        let provider = QueryCacheProvider::new(config, metrics);

        assert!(!provider.is_enabled());

        let batch = create_test_batch();
        let params = StatementParams::default();
        let key = QueryCacheKey::from_query("db1", "SELECT * FROM foo", &params);

        provider.put(key.clone(), vec![batch], vec![]);
        // Should return None because caching is disabled
        assert!(provider.get(&key).is_none());
    }
}
