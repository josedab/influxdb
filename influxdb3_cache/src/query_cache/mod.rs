//! Query result caching module
//!
//! Provides caching for query results to serve repeated identical queries from cache,
//! dramatically reducing latency and compute usage for dashboard and monitoring workloads.

mod cache;
mod metrics;

pub use cache::{
    CacheEntry, CachedResponse, QueryCache, QueryCacheConfig, QueryCacheKey, QueryCacheProvider,
};
pub use metrics::QueryCacheMetrics;

use thiserror::Error;

/// Errors that can occur when working with the query cache
#[derive(Debug, Error)]
pub enum Error {
    #[error("Cache operation failed: {0}")]
    CacheOperationFailed(String),
}
