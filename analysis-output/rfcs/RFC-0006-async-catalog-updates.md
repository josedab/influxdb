# RFC-0006: Async Catalog Updates

**Status:** Draft
**Author:** Codebase Analysis
**Created:** 2025-11-19
**Commit Reference:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`

## Summary

Make catalog schema updates asynchronous to remove them from the write critical path, improving write latency for workloads with schema evolution.

## Motivation

### Problem

Currently, schema changes block writes:

```rust
// Current behavior in write_buffer
pub async fn write_lp(&self, db: &str, lp: &str) -> Result<WriteResult> {
    let validator = WriteValidator::initialize(...)?;
    let ops = validator.parse(lp)?;

    // This blocks the write!
    if !ops.catalog_updates.is_empty() {
        self.catalog.commit(ops.catalog_updates).await?;  // ← Blocking
    }

    self.wal.write_ops(...).await?;
    Ok(result)
}
```

When a write introduces new columns or tables:
1. Catalog must be updated
2. Update must be persisted to object storage
3. Write waits for persistence

### Evidence

From codebase analysis:
- Schema changes hit object storage on the write path
- New columns trigger catalog updates
- High-cardinality writes frequently add columns

### Impact

- **Write spikes**: Schema changes cause latency spikes
- **Unpredictable latency**: Same write may be fast or slow
- **IoT issues**: Device onboarding causes delays

## Detailed Design

### Approach: Optimistic Schema Updates

Accept writes immediately, persist schema updates asynchronously:

```rust
pub async fn write_lp(&self, db: &str, lp: &str) -> Result<WriteResult> {
    let validator = WriteValidator::initialize(...)?;
    let ops = validator.parse(lp)?;

    // Apply schema changes in-memory immediately
    if !ops.catalog_updates.is_empty() {
        self.catalog.apply_pending(ops.catalog_updates.clone());

        // Queue async persistence
        self.schema_update_queue.send(ops.catalog_updates).await?;
    }

    // Write to WAL (includes schema changes for recovery)
    self.wal.write_ops(vec![
        WalOp::Write(ops.write_batch),
        WalOp::SchemaUpdate(ops.catalog_updates),
    ]).await?;

    Ok(result)
}
```

### Schema Update Queue

Background worker persists schema changes:

```rust
pub struct SchemaUpdateWorker {
    catalog: Arc<Catalog>,
    receiver: mpsc::Receiver<Vec<CatalogUpdate>>,
    batch_interval: Duration,
}

impl SchemaUpdateWorker {
    pub async fn run(mut self) {
        let mut pending = Vec::new();

        loop {
            tokio::select! {
                update = self.receiver.recv() => {
                    if let Some(updates) = update {
                        pending.extend(updates);
                    }
                }
                _ = tokio::time::sleep(self.batch_interval) => {
                    if !pending.is_empty() {
                        let updates = std::mem::take(&mut pending);
                        self.persist(updates).await;
                    }
                }
            }
        }
    }

    async fn persist(&self, updates: Vec<CatalogUpdate>) {
        // Batch multiple updates into single persistence
        match self.catalog.persist(updates).await {
            Ok(_) => {
                info!("Schema updates persisted");
            }
            Err(e) => {
                error!("Schema persistence failed: {}", e);
                // Updates are in WAL, will be recovered on restart
            }
        }
    }
}
```

### Consistency Model

**In-memory**: Always reflects latest schema
**On-disk**: Eventually consistent (within batch interval)

Recovery process:
1. Load persisted catalog
2. Replay WAL
3. Apply schema updates from WAL
4. In-memory catalog is consistent

```rust
// During recovery
pub async fn recover(&self) -> Result<()> {
    // Load persisted catalog
    let catalog = self.load_catalog().await?;

    // Replay WAL
    for wal_file in self.wal.files() {
        for op in wal_file.ops() {
            match op {
                WalOp::Write(batch) => self.apply_write(batch)?,
                WalOp::SchemaUpdate(updates) => {
                    // Apply schema changes from WAL
                    catalog.apply(updates)?;
                }
            }
        }
    }

    Ok(())
}
```

### Catalog State Machine

```
                    ┌─────────────┐
                    │  Pending    │
                    │  (in-memory)│
                    └──────┬──────┘
                           │
              ┌────────────┼────────────┐
              │            │            │
              ▼            ▼            ▼
        ┌─────────┐  ┌─────────┐  ┌─────────┐
        │ In WAL  │  │ In WAL  │  │ In WAL  │
        └────┬────┘  └────┬────┘  └────┬────┘
             │            │            │
             └────────────┼────────────┘
                          │
                          ▼
                    ┌─────────────┐
                    │  Persisted  │
                    │  (on-disk)  │
                    └─────────────┘
```

### Conflict Resolution

Multiple concurrent schema updates need ordering:

```rust
impl Catalog {
    pub fn apply_pending(&self, updates: Vec<CatalogUpdate>) {
        let mut inner = self.inner.write();

        for update in updates {
            match update {
                CatalogUpdate::AddColumn { table, column, data_type } => {
                    // Check for conflict
                    if let Some(existing) = inner.get_column(&table, &column) {
                        if existing.data_type != data_type {
                            // Type conflict - use first writer wins
                            continue;
                        }
                    }
                    inner.add_column(table, column, data_type);
                }
                CatalogUpdate::CreateTable { .. } => {
                    // Tables are idempotent
                }
            }
        }

        inner.sequence += 1;
    }
}
```

### Configuration

```rust
pub struct AsyncCatalogConfig {
    /// Batch interval for schema persistence
    pub persist_interval: Duration,  // default: 100ms

    /// Maximum pending updates before force persist
    pub max_pending_updates: usize,  // default: 100

    /// Enable async mode (false = sync mode)
    pub enabled: bool,  // default: true
}
```

CLI flags:
```bash
--catalog-async-enabled true
--catalog-persist-interval-ms 100
--catalog-max-pending-updates 100
```

### Metrics

```rust
// Counters
catalog_updates_applied_total
catalog_updates_persisted_total
catalog_updates_recovered_total

// Histograms
catalog_update_latency_seconds
catalog_persist_batch_size

// Gauges
catalog_pending_updates
catalog_sequence_number
```

## Performance Impact

### Expected Improvements

| Scenario | Before | After | Improvement |
|----------|--------|-------|-------------|
| Write with new column | 15-30ms | 2-5ms | 80% |
| Write with new table | 20-40ms | 3-6ms | 80% |
| Write without changes | 2-5ms | 2-5ms | 0% |

### Trade-offs

| Benefit | Cost |
|---------|------|
| Lower write latency | Recovery complexity |
| Better throughput | Eventual consistency |
| Smoother latency | More WAL data |

## Implementation Plan

### Week 1
- [ ] Design state machine
- [ ] Implement pending catalog state
- [ ] Add WAL schema ops

### Week 2
- [ ] Implement background worker
- [ ] Add conflict resolution
- [ ] Update recovery process

### Week 3
- [ ] Add configuration
- [ ] Integration testing
- [ ] Documentation

## Backwards Compatibility

### Breaking Changes

None. Behavior change is transparent to clients.

### Migration

1. Deploy with async disabled
2. Enable async with monitoring
3. Verify recovery process
4. Tune batch interval

### Rollback

Set `--catalog-async-enabled false` to revert to synchronous mode.

## Alternatives Considered

### 1. Pre-created Schemas

Require schemas to be created before writes.

**Rejected:** Breaks schema-on-write model, bad UX.

### 2. Schema Cache

Cache schema in memory, lazy persist.

**Rejected:** Risk of data loss without WAL integration.

### 3. Two-Phase Commit

WAL and catalog update atomically.

**Rejected:** Over-engineered for this use case.

## Open Questions

1. **Conflict resolution**: First-writer-wins or last-writer-wins?
   - Recommendation: First-writer-wins (consistent with current behavior)

2. **Recovery performance**: How much does WAL replay slow down?
   - Recommendation: Benchmark before finalizing

3. **Disable per-database**: Allow sync mode for specific databases?
   - Recommendation: Not initially, keep it simple

## Success Criteria

- [ ] Schema change latency reduced by 70%+
- [ ] No data loss during recovery
- [ ] Recovery time not significantly increased
- [ ] Configurable via CLI flags
- [ ] Backward compatible behavior available

## Effort Estimation

**Total: 6-10 dev-days**

| Task | Days |
|------|------|
| State machine design | 1 |
| WAL integration | 2 |
| Background worker | 2 |
| Recovery updates | 2 |
| Testing | 2 |
| Documentation | 1 |

## Required Approvals

- [ ] Engineering Lead
- [ ] Database Team

## References

- [Eventual Consistency](https://en.wikipedia.org/wiki/Eventual_consistency)
- [Write-Ahead Logging and Recovery](https://www.postgresql.org/docs/current/wal-intro.html)
- [Schema Evolution in Data Systems](https://martin.kleppmann.com/2012/12/05/schema-evolution-in-avro-protocol-buffers-thrift.html)
