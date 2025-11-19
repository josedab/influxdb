//! Async catalog update configuration and worker for batching schema persistence.

use std::sync::Arc;
use std::time::Duration;

use influxdb3_catalog::catalog::Catalog;
use influxdb3_catalog::log::versions::v4::CatalogBatch;
use influxdb3_shutdown::ShutdownToken;
use metric::{Metric, Registry, U64Counter, U64Gauge};
use observability_deps::tracing::{error, info};
use tokio::sync::mpsc;

/// Configuration for asynchronous catalog updates
#[derive(Debug, Clone)]
pub struct AsyncCatalogConfig {
    /// Enable async mode (false = sync mode)
    pub enabled: bool,
    /// Batch interval for schema persistence
    pub persist_interval: Duration,
    /// Maximum pending updates before force persist
    pub max_pending_updates: usize,
}

impl Default for AsyncCatalogConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            persist_interval: Duration::from_millis(100),
            max_pending_updates: 100,
        }
    }
}

impl AsyncCatalogConfig {
    /// Create a new config for testing with shorter intervals
    pub fn test_config() -> Self {
        Self {
            enabled: true,
            persist_interval: Duration::from_millis(10),
            max_pending_updates: 10,
        }
    }
}

/// Metrics for async catalog updates
#[derive(Debug)]
pub struct AsyncCatalogMetrics {
    pub updates_applied: Metric<U64Counter>,
    pub updates_persisted: Metric<U64Counter>,
    pub updates_recovered: Metric<U64Counter>,
    pub persist_batch_size: Metric<U64Gauge>,
    pub pending_updates: Metric<U64Gauge>,
}

const UPDATES_APPLIED_METRIC: &str = "influxdb3_catalog_updates_applied_total";
const UPDATES_PERSISTED_METRIC: &str = "influxdb3_catalog_updates_persisted_total";
const UPDATES_RECOVERED_METRIC: &str = "influxdb3_catalog_updates_recovered_total";
const PERSIST_BATCH_SIZE_METRIC: &str = "influxdb3_catalog_persist_batch_size";
const PENDING_UPDATES_METRIC: &str = "influxdb3_catalog_pending_updates";

impl AsyncCatalogMetrics {
    pub fn new(registry: &Registry) -> Self {
        Self {
            updates_applied: registry.register_metric(
                UPDATES_APPLIED_METRIC,
                "Total number of catalog updates applied to in-memory catalog",
            ),
            updates_persisted: registry.register_metric(
                UPDATES_PERSISTED_METRIC,
                "Total number of catalog updates persisted to object storage",
            ),
            updates_recovered: registry.register_metric(
                UPDATES_RECOVERED_METRIC,
                "Total number of catalog updates recovered from WAL",
            ),
            persist_batch_size: registry.register_metric(
                PERSIST_BATCH_SIZE_METRIC,
                "Size of the last catalog persist batch",
            ),
            pending_updates: registry.register_metric(
                PENDING_UPDATES_METRIC,
                "Number of pending catalog updates awaiting persistence",
            ),
        }
    }

    pub fn record_applied(&self) {
        self.updates_applied.recorder([]).inc(1);
    }

    pub fn record_persisted(&self, count: u64) {
        self.updates_persisted.recorder([]).inc(count);
    }

    pub fn record_recovered(&self, count: u64) {
        self.updates_recovered.recorder([]).inc(count);
    }

    pub fn set_batch_size(&self, size: u64) {
        self.persist_batch_size.recorder([]).set(size);
    }

    pub fn set_pending(&self, count: u64) {
        self.pending_updates.recorder([]).set(count);
    }
}

/// Background worker that batches and persists catalog schema updates
pub struct SchemaUpdateWorker {
    catalog: Arc<Catalog>,
    receiver: mpsc::Receiver<CatalogBatch>,
    config: AsyncCatalogConfig,
    metrics: Arc<AsyncCatalogMetrics>,
}

/// Handle for sending catalog updates to the background worker
#[derive(Clone)]
pub struct SchemaUpdateSender {
    sender: mpsc::Sender<CatalogBatch>,
}

impl SchemaUpdateSender {
    /// Send a catalog batch to the background worker for async persistence
    pub async fn send(&self, batch: CatalogBatch) -> Result<(), mpsc::error::SendError<CatalogBatch>> {
        self.sender.send(batch).await
    }
}

/// Create a schema update worker and sender
pub fn create_schema_update_channel(
    catalog: Arc<Catalog>,
    config: AsyncCatalogConfig,
    metrics: Arc<AsyncCatalogMetrics>,
) -> (SchemaUpdateWorker, SchemaUpdateSender) {
    let (sender, receiver) = mpsc::channel(config.max_pending_updates * 2);

    let worker = SchemaUpdateWorker {
        catalog,
        receiver,
        config,
        metrics,
    };

    let handle = SchemaUpdateSender { sender };

    (worker, handle)
}

impl SchemaUpdateWorker {
    /// Run the background worker that batches and persists catalog updates
    pub async fn run(mut self, shutdown: ShutdownToken) {
        let mut pending: Vec<CatalogBatch> = Vec::new();
        let mut interval = tokio::time::interval(self.config.persist_interval);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                biased;

                _ = shutdown.wait_for_shutdown() => {
                    // Persist any remaining updates before shutdown
                    if !pending.is_empty() {
                        info!(count = pending.len(), "Persisting remaining catalog updates before shutdown");
                        self.persist(std::mem::take(&mut pending)).await;
                    }
                    break;
                }

                update = self.receiver.recv() => {
                    match update {
                        Some(batch) => {
                            pending.push(batch);
                            self.metrics.set_pending(pending.len() as u64);

                            // Force persist if we hit the max pending updates
                            if pending.len() >= self.config.max_pending_updates {
                                self.persist(std::mem::take(&mut pending)).await;
                                self.metrics.set_pending(0);
                            }
                        }
                        None => {
                            // Channel closed, persist remaining and exit
                            if !pending.is_empty() {
                                self.persist(std::mem::take(&mut pending)).await;
                            }
                            break;
                        }
                    }
                }

                _ = interval.tick() => {
                    if !pending.is_empty() {
                        self.persist(std::mem::take(&mut pending)).await;
                        self.metrics.set_pending(0);
                    }
                }
            }
        }
    }

    async fn persist(&self, batches: Vec<CatalogBatch>) {
        if batches.is_empty() {
            return;
        }

        let batch_count = batches.len();
        self.metrics.set_batch_size(batch_count as u64);

        // Persist each batch to the catalog
        // Note: In the async model, these are already applied in-memory and in WAL,
        // so we just need to persist to object storage
        for batch in batches {
            match self.catalog.persist_catalog_batch(batch).await {
                Ok(_) => {
                    self.metrics.record_persisted(1);
                }
                Err(e) => {
                    // Log the error but don't panic - the updates are already in WAL
                    // and will be recovered on restart
                    error!(error = %e, "Failed to persist catalog batch to object storage");
                }
            }
        }

        info!(batch_count, "Persisted catalog updates to object storage");
    }
}

/// Start the schema update background worker
pub fn start_schema_update_worker(
    worker: SchemaUpdateWorker,
    shutdown: ShutdownToken,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        worker.run(shutdown).await;
    })
}
