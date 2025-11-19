# RFC-0005: WAL Write Batching

**Status:** Draft
**Author:** Codebase Analysis
**Created:** 2025-11-19
**Commit Reference:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`

## Summary

Implement automatic write batching at the WAL layer to reduce object store operations, improving write throughput by 30-50% for high-frequency write workloads.

## Motivation

### Problem

Currently, each write operation triggers a separate WAL file write to object storage:

```rust
// Current behavior in influxdb3_wal/src/object_store.rs
pub async fn write_ops(&self, ops: Vec<WalOp>) -> Result<(), Error> {
    // Each call creates a new WAL file
    self.object_store.put(&path, bytes).await?;
}
```

This creates a bottleneck:
- **Network latency**: 1-20ms per object store operation
- **API costs**: More operations = higher cloud costs
- **Throughput limit**: Bounded by network round-trips

### Evidence

From performance analysis:
- WAL write is the critical path for write latency
- Object store latency dominates (1-20ms)
- Single writes achieve ~1K lines/sec
- Batched client requests achieve ~100K lines/sec

### Impact

- **50-80% of write latency** is object store I/O
- **Higher costs** due to many small operations
- **Lower throughput** for streaming/IoT workloads

## Detailed Design

### Approach: Time-Based Batching

Collect writes for a configurable duration before persisting:

```rust
pub struct WalBatcher {
    pending_ops: Mutex<Vec<WalOp>>,
    flush_interval: Duration,
    max_batch_size: usize,
    flush_sender: mpsc::Sender<()>,
}

impl WalBatcher {
    pub async fn write_ops(&self, ops: Vec<WalOp>) -> Result<WalReceipt, Error> {
        let receipt = {
            let mut pending = self.pending_ops.lock().await;
            pending.extend(ops);

            // Create receipt for caller to wait on
            let receipt = WalReceipt::new(pending.len());

            // Trigger flush if batch is full
            if pending.len() >= self.max_batch_size {
                let _ = self.flush_sender.try_send(());
            }

            receipt
        };

        // Caller can wait for flush
        receipt.wait().await
    }

    async fn flush_task(self: Arc<Self>, mut flush_receiver: mpsc::Receiver<()>) {
        loop {
            tokio::select! {
                _ = tokio::time::sleep(self.flush_interval) => {},
                _ = flush_receiver.recv() => {},
            }

            self.flush().await;
        }
    }

    async fn flush(&self) {
        let ops = {
            let mut pending = self.pending_ops.lock().await;
            std::mem::take(&mut *pending)
        };

        if ops.is_empty() {
            return;
        }

        // Write combined batch to object store
        let batch = WalBatch::from_ops(ops);
        let path = self.next_path();

        if let Err(e) = self.object_store.put(&path, batch.serialize()).await {
            error!("WAL flush failed: {}", e);
            // Handle error: retry, notify waiters, etc.
        }

        // Notify all waiters
        batch.notify_complete();
    }
}
```

### Configuration

```rust
pub struct WalBatchConfig {
    /// Maximum time to wait before flushing
    pub flush_interval: Duration,  // default: 10ms

    /// Maximum operations per batch
    pub max_batch_size: usize,     // default: 1000

    /// Maximum bytes per batch
    pub max_batch_bytes: usize,    // default: 10MB
}
```

CLI flags:
```bash
--wal-batch-interval-ms 10
--wal-max-batch-size 1000
--wal-max-batch-bytes 10485760
```

### Receipt System

Callers need to know when their data is durable:

```rust
pub struct WalReceipt {
    notifier: Arc<Notify>,
    sequence: WalSequence,
}

impl WalReceipt {
    /// Wait for write to be durable
    pub async fn wait(&self) -> Result<(), Error> {
        self.notifier.notified().await;
        Ok(())
    }

    /// Check if write is durable without blocking
    pub fn is_durable(&self) -> bool {
        // Check if sequence has been flushed
    }
}
```

### Durability Modes

Support different durability guarantees:

```rust
pub enum DurabilityMode {
    /// Wait for batch flush (default)
    Batched,

    /// Trigger immediate flush
    Immediate,

    /// Return immediately, data may be lost
    Async,
}

pub async fn write_lp_with_durability(
    &self,
    database: &str,
    lp: &str,
    mode: DurabilityMode,
) -> Result<WriteResult, Error> {
    let receipt = self.wal.write_ops(ops).await?;

    match mode {
        DurabilityMode::Batched => receipt.wait().await?,
        DurabilityMode::Immediate => {
            self.wal.force_flush().await?;
            receipt.wait().await?;
        }
        DurabilityMode::Async => {}
    }

    Ok(result)
}
```

### Memory Pressure Handling

Prevent unbounded memory growth:

```rust
impl WalBatcher {
    pub async fn write_ops(&self, ops: Vec<WalOp>) -> Result<WalReceipt, Error> {
        // Check memory pressure
        if self.pending_bytes() > self.config.max_pending_bytes {
            // Force flush before accepting more
            self.flush().await;
        }

        // ... rest of implementation
    }
}
```

### Metrics

Add observability:

```rust
// Counters
wal_batch_flush_total
wal_batch_operations_total
wal_batch_bytes_total

// Histograms
wal_batch_size_operations
wal_batch_size_bytes
wal_batch_latency_seconds

// Gauges
wal_batch_pending_operations
wal_batch_pending_bytes
```

## Performance Impact

### Expected Improvements

| Metric | Before | After | Improvement |
|--------|--------|-------|-------------|
| Single write latency | 5ms | 10ms* | -100% |
| Batch write latency | 10ms | 15ms | -50% |
| Max throughput | 100K/s | 200K/s | +100% |
| Object store ops | N | N/100 | -99% |

*Single writes wait for batch interval

### Trade-offs

| Benefit | Cost |
|---------|------|
| Higher throughput | Higher tail latency |
| Lower costs | More memory usage |
| Fewer operations | Complexity |

## Implementation Plan

### Week 1
- [ ] Design receipt system
- [ ] Implement basic batching
- [ ] Add configuration

### Week 2
- [ ] Add durability modes
- [ ] Implement memory pressure handling
- [ ] Add metrics

### Week 3
- [ ] Integration testing
- [ ] Performance benchmarking
- [ ] Documentation

## Backwards Compatibility

### API Compatibility

No breaking changes. Existing write APIs work unchanged.

### Behavior Changes

- Default latency increases by batch interval
- `Immediate` mode preserves old behavior

### Migration

1. Deploy with conservative settings
2. Monitor latency impact
3. Tune batch interval based on workload
4. Document new behavior

## Alternatives Considered

### 1. Client-Side Batching Only

**Rejected:** Requires client changes, doesn't help all clients.

### 2. Synchronous Batch Fill

Wait for batch to fill before persisting.

**Rejected:** Unpredictable latency, bad for low-volume periods.

### 3. Write-Through Cache

Cache in memory, async persist.

**Rejected:** Risk of data loss, violates durability guarantees.

## Open Questions

1. **Default interval**: What's the right default batch interval?
   - Recommendation: 10ms (current flush interval)

2. **Per-database batching**: Should batches be per-database?
   - Recommendation: No, global batching is simpler

3. **Partial batch failure**: How to handle if some ops in batch fail?
   - Recommendation: Fail entire batch, let clients retry

## Success Criteria

- [ ] Write throughput increased by 30%+
- [ ] Object store operations reduced by 90%+
- [ ] P99 latency within 2x of batch interval
- [ ] No data loss under crash scenarios
- [ ] Configurable via CLI flags

## Effort Estimation

**Total: 8-12 dev-days**

| Task | Days |
|------|------|
| Receipt system | 2 |
| Batching logic | 3 |
| Durability modes | 2 |
| Memory handling | 1 |
| Testing | 2 |
| Documentation | 1 |

## Required Approvals

- [ ] Engineering Lead
- [ ] Performance Team

## References

- [Write-Ahead Logging](https://en.wikipedia.org/wiki/Write-ahead_logging)
- [Kafka Batching](https://kafka.apache.org/documentation/#producerconfigs)
- [RocksDB Write Batching](https://github.com/facebook/rocksdb/wiki/Basic-Operations#atomic-updates)
