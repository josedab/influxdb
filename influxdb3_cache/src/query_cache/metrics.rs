//! Metrics for the query result cache

use std::{borrow::Cow, sync::Arc};

use metric::{Attributes, Registry, U64Counter, U64Gauge};

const QUERY_CACHE_HITS_METRIC_NAME: &str = "influxdb3_query_cache_hits_total";
const QUERY_CACHE_MISSES_METRIC_NAME: &str = "influxdb3_query_cache_misses_total";
const QUERY_CACHE_INVALIDATIONS_METRIC_NAME: &str = "influxdb3_query_cache_invalidations_total";
const QUERY_CACHE_EVICTIONS_METRIC_NAME: &str = "influxdb3_query_cache_evictions_total";
const QUERY_CACHE_ENTRIES_METRIC_NAME: &str = "influxdb3_query_cache_entries";
const QUERY_CACHE_BYTES_METRIC_NAME: &str = "influxdb3_query_cache_bytes";

/// Metrics for the query cache
#[derive(Debug)]
pub struct QueryCacheMetrics {
    /// Counter for cache hits
    hits: metric::Metric<U64Counter>,
    /// Counter for cache misses
    misses: metric::Metric<U64Counter>,
    /// Counter for cache invalidations
    invalidations: U64Counter,
    /// Counter for cache evictions
    evictions: U64Counter,
    /// Gauge for current number of entries
    entries: U64Gauge,
    /// Gauge for current cache size in bytes
    bytes: U64Gauge,
}

impl QueryCacheMetrics {
    /// Create new query cache metrics
    pub fn new(registry: Arc<Registry>) -> Self {
        let hits = registry.register_metric::<U64Counter>(
            QUERY_CACHE_HITS_METRIC_NAME,
            "Total number of query cache hits",
        );

        let misses = registry.register_metric::<U64Counter>(
            QUERY_CACHE_MISSES_METRIC_NAME,
            "Total number of query cache misses",
        );

        let invalidations = registry
            .register_metric::<U64Counter>(
                QUERY_CACHE_INVALIDATIONS_METRIC_NAME,
                "Total number of query cache invalidations",
            )
            .recorder(&[]);

        let evictions = registry
            .register_metric::<U64Counter>(
                QUERY_CACHE_EVICTIONS_METRIC_NAME,
                "Total number of query cache evictions due to capacity",
            )
            .recorder(&[]);

        let entries = registry
            .register_metric::<U64Gauge>(
                QUERY_CACHE_ENTRIES_METRIC_NAME,
                "Current number of entries in the query cache",
            )
            .recorder(&[]);

        let bytes = registry
            .register_metric::<U64Gauge>(
                QUERY_CACHE_BYTES_METRIC_NAME,
                "Current size of the query cache in bytes",
            )
            .recorder(&[]);

        Self {
            hits,
            misses,
            invalidations,
            evictions,
            entries,
            bytes,
        }
    }

    /// Record a cache hit
    pub fn record_hit(&self, db: impl Into<Cow<'static, str>>) {
        self.hits
            .recorder(Attributes::from([("db", db.into())]))
            .inc(1);
    }

    /// Record a cache miss
    pub fn record_miss(&self, db: impl Into<Cow<'static, str>>) {
        self.misses
            .recorder(Attributes::from([("db", db.into())]))
            .inc(1);
    }

    /// Record a cache invalidation
    pub fn record_invalidation(&self) {
        self.invalidations.inc(1);
    }

    /// Record a cache eviction
    pub fn record_eviction(&self) {
        self.evictions.inc(1);
    }

    /// Record the current number of entries
    pub fn record_entry_count(&self, count: usize) {
        self.entries.set(count as u64);
    }

    /// Record the current cache size in bytes
    pub fn record_bytes(&self, bytes: u64) {
        self.bytes.set(bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_metrics_creation() {
        let registry = Arc::new(Registry::new());
        let metrics = QueryCacheMetrics::new(registry);

        // Record some metrics
        metrics.record_hit("test_db");
        metrics.record_miss("test_db");
        metrics.record_invalidation();
        metrics.record_eviction();
        metrics.record_entry_count(10);
        metrics.record_bytes(1024);
    }
}
