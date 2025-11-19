//! Metrics for the local SSD cache

use metric::{Registry, U64Counter, U64Gauge};
use std::sync::atomic::{AtomicU64, Ordering};

/// Metrics for tracking cache access patterns
#[derive(Debug)]
pub struct AccessMetrics {
    cache_hits: U64Counter,
    cache_misses: U64Counter,
    // Track totals for hit ratio calculation
    total_hits: AtomicU64,
    total_misses: AtomicU64,
}

pub(super) const LOCAL_CACHE_ACCESS_NAME: &str = "influxdb3_local_cache_access";

impl AccessMetrics {
    pub(super) fn new(metric_registry: &Registry) -> Self {
        let m_access = metric_registry.register_metric::<U64Counter>(
            LOCAL_CACHE_ACCESS_NAME,
            "track accesses to the local SSD parquet cache",
        );
        let cache_hits = m_access.recorder(&[("status", "hit")]);
        let cache_misses = m_access.recorder(&[("status", "miss")]);
        Self {
            cache_hits,
            cache_misses,
            total_hits: AtomicU64::new(0),
            total_misses: AtomicU64::new(0),
        }
    }

    pub(super) fn record_cache_hit(&self) {
        self.cache_hits.inc(1);
        self.total_hits.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn record_cache_miss(&self) {
        self.cache_misses.inc(1);
        self.total_misses.fetch_add(1, Ordering::Relaxed);
    }

    /// Calculate the cache hit ratio
    pub fn hit_ratio(&self) -> f64 {
        let hits = self.total_hits.load(Ordering::Relaxed);
        let misses = self.total_misses.load(Ordering::Relaxed);
        let total = hits + misses;
        if total == 0 {
            0.0
        } else {
            hits as f64 / total as f64
        }
    }
}

/// Metrics for tracking cache size
#[derive(Debug, Clone)]
pub struct SizeMetrics {
    cache_size_bytes: U64Gauge,
    cache_size_n_files: U64Gauge,
    cache_evictions: U64Counter,
}

pub(super) const LOCAL_CACHE_SIZE_BYTES_NAME: &str = "influxdb3_local_cache_size_bytes";
pub(super) const LOCAL_CACHE_SIZE_N_FILES_NAME: &str = "influxdb3_local_cache_size_number_of_files";
pub(super) const LOCAL_CACHE_EVICTIONS_NAME: &str = "influxdb3_local_cache_evictions_total";

impl SizeMetrics {
    pub(super) fn new(metric_registry: &Registry) -> Self {
        let cache_size_bytes = metric_registry
            .register_metric::<U64Gauge>(
                LOCAL_CACHE_SIZE_BYTES_NAME,
                "track size of local SSD parquet cache in bytes",
            )
            .recorder(&[]);
        let cache_size_n_files = metric_registry
            .register_metric::<U64Gauge>(
                LOCAL_CACHE_SIZE_N_FILES_NAME,
                "track number of files in the local SSD parquet cache",
            )
            .recorder(&[]);
        let cache_evictions = metric_registry
            .register_metric::<U64Counter>(
                LOCAL_CACHE_EVICTIONS_NAME,
                "track total number of evictions from the local SSD cache",
            )
            .recorder(&[]);
        Self {
            cache_size_bytes,
            cache_size_n_files,
            cache_evictions,
        }
    }

    pub(super) fn record_file_addition(&self, size_bytes: u64) {
        self.cache_size_bytes.inc(size_bytes);
        self.cache_size_n_files.inc(1);
    }

    pub(super) fn record_file_deletion(&self, size_bytes: u64) {
        self.cache_size_bytes.dec(size_bytes);
        self.cache_size_n_files.dec(1);
    }

    pub(super) fn record_eviction(&self) {
        self.cache_evictions.inc(1);
    }

    /// Set the cache size directly (used when loading from disk)
    pub(super) fn set_size(&self, size_bytes: u64, n_files: u64) {
        self.cache_size_bytes.set(size_bytes);
        self.cache_size_n_files.set(n_files);
    }
}
