# Deep Dive: The Write Path in InfluxDB 3 Core

> **Analysis Commit:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`
> **Reading Time:** ~12 minutes

## What You'll Learn

- How data flows from HTTP request to durable storage
- The Write-Ahead Log's role in ensuring durability
- In-memory buffering strategies and their trade-offs
- How periodic snapshots persist data to Parquet files
- Performance characteristics of each stage

## Introduction

When you send a write request to InfluxDB 3 Core, your data embarks on a carefully orchestrated journey through multiple stages before it's safely stored and queryable. Understanding this journey is essential for both operating InfluxDB effectively and contributing to its codebase.

Let's trace a single write from HTTP request to Parquet file.

## The Write Path Overview

Here's the complete write path at a glance:

```
HTTP Request → Parse → Validate → WAL → Buffer → [Query] → Snapshot → Parquet
     │           │         │        │       │               │          │
   10µs       100µs      50µs    1-10ms   50µs          Async      Async
```

Each stage adds latency but provides specific guarantees. Let's examine each one.

## Stage 1: HTTP Ingestion

Writes enter through the HTTP API in [`influxdb3_server/src/http.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_server/src/http.rs):

```rust
// Simplified from http.rs
async fn write_lp(
    &self,
    req: Request<Body>,
) -> Result<Response<Body>, Error> {
    // Extract database name and parameters
    let db_name = extract_db_name(&req)?;
    let precision = extract_precision(&req)?;
    let accept_partial = extract_accept_partial(&req)?;

    // Read body (with decompression if needed)
    let body = read_body(req).await?;
    let lp = String::from_utf8(body)?;

    // Delegate to write buffer
    let result = self.write_buffer
        .write_lp(db_name, &lp, ingest_time, accept_partial, precision)
        .await?;

    // Return stats
    Ok(Response::new(json!({
        "lines": result.line_count,
        "fields": result.field_count,
    })))
}
```

InfluxDB 3 supports three write API versions:
- `/write` - InfluxDB 1.x compatibility
- `/api/v2/write` - InfluxDB 2.x compatibility
- `/api/v3/write_lp` - Native v3 API

All three ultimately call the same `write_lp()` method on the write buffer.

## Stage 2: Line Protocol Parsing

The line protocol is parsed using the `influxdb-line-protocol` crate from `influxdb3_core`. In [`influxdb3_write/src/write_buffer/validator.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_write/src/write_buffer/validator.rs):

```rust
// Line protocol format:
// measurement[,tag=value]* field=value[,field=value]* [timestamp]
//
// Example:
// cpu,host=server01,region=us-west usage=0.64,idle=0.36 1465839830100400200

pub fn parse_lines(lp: &str) -> Result<Vec<ParsedLine>, Error> {
    let mut lines = Vec::new();
    for line in influxdb_line_protocol::parse_lines(lp) {
        let line = line?;
        lines.push(ParsedLine {
            series: line.series,
            fields: line.field_set,
            timestamp: line.timestamp,
        });
    }
    Ok(lines)
}
```

**Performance consideration:** Parsing is CPU-bound and happens synchronously. For very high throughput, consider batching writes to amortize parsing overhead.

## Stage 3: Schema Validation

After parsing, each line is validated against the catalog schema. This happens in the `WriteValidator`:

```rust
// From validator.rs
impl WriteValidator {
    pub fn initialize(
        catalog: Arc<Catalog>,
        db_name: &str,
    ) -> Result<Self, Error> {
        // Look up or create database
        let db_schema = catalog.db_schema_or_create(db_name)?;

        Ok(Self {
            catalog,
            db_schema,
            catalog_updates: Vec::new(),
        })
    }

    pub fn validate_line(&mut self, line: &ParsedLine) -> Result<Row, Error> {
        // Check if table exists, create if not
        let table = self.db_schema.table_or_create(&line.series.measurement)?;

        // Validate field types match existing schema
        for field in &line.fields {
            let existing_type = table.column_type(&field.key);
            if let Some(t) = existing_type {
                if t != field.value.data_type() {
                    return Err(Error::TypeMismatch { ... });
                }
            } else {
                // New column - add to catalog updates
                self.catalog_updates.push(AddColumn { ... });
            }
        }

        Ok(Row::from_line(line))
    }
}
```

**Key behavior:** InfluxDB 3 uses schema-on-write. New tables and columns are created automatically, but types are enforced once established.

## Stage 4: Write-Ahead Log

Once validated, data is written to the WAL for durability. The WAL implementation lives in [`influxdb3_wal/src/object_store.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_wal/src/object_store.rs):

```rust
// From object_store.rs
impl WalObjectStore {
    pub async fn write_ops(&self, ops: Vec<WalOp>) -> Result<(), Error> {
        // Create WriteBatch with all operations
        let batch = WriteBatch {
            catalog_sequence: self.catalog.sequence_number(),
            database_id: ops[0].database_id,
            database_name: ops[0].database_name.clone(),
            table_chunks: group_by_table_and_time(&ops),
            min_time_ns: find_min_time(&ops),
            max_time_ns: find_max_time(&ops),
        };

        // Serialize using bitcode (binary format)
        let bytes = bitcode::serialize(&batch)?;

        // Write to object storage
        let path = format!("{}/wal/{:020}.wal",
            self.node_id,
            self.next_sequence_number()
        );

        self.object_store.put(&path.into(), bytes.into()).await?;

        // Notify listeners
        self.notifier.notify(WalFile { sequence, batch });

        Ok(())
    }
}
```

**WAL File Structure:**
```
{node_id}/wal/
├── 00000000000000000001.wal
├── 00000000000000000002.wal
├── 00000000000000000003.wal
└── ...
```

**Durability guarantee:** Once `write_ops()` returns, data is durable in object storage. Even if the process crashes, replay will recover it.

## Stage 5: In-Memory Buffering

After WAL persistence, the `WalFileNotifier` callback buffers data in memory for immediate queryability. This happens in [`influxdb3_write/src/write_buffer/queryable_buffer.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_write/src/write_buffer/queryable_buffer.rs):

```rust
// From queryable_buffer.rs
impl WalFileNotifier for QueryableBuffer {
    fn notify(&self, wal_file: WalFile) {
        let mut state = self.state.write();

        for (table_id, table_chunks) in wal_file.batch.table_chunks {
            // Get or create table buffer
            let table_buffer = state
                .db_to_table
                .entry(wal_file.batch.database_id)
                .or_default()
                .entry(table_id)
                .or_insert_with(TableBuffer::new);

            // Add chunks to buffer
            for (chunk_time, chunk) in table_chunks.chunk_time_to_chunk {
                table_buffer.buffer_chunk(chunk_time, chunk.rows);
            }
        }
    }
}
```

**Buffer organization:**

```rust
// Hierarchical structure
BufferState {
    db_to_table: HashMap<DbId, HashMap<TableId, TableBuffer>>
}

TableBuffer {
    // BTreeMap for ordered time access
    chunks: BTreeMap<i64, MutableTableChunk>  // key = chunk_time
}

MutableTableChunk {
    rows: Vec<Row>
}
```

The `chunk_time` key is calculated from the timestamp using `Gen1Duration`:

```rust
fn chunk_time(timestamp: i64, gen1_duration: Gen1Duration) -> i64 {
    let duration_ns = gen1_duration.as_nanos();
    (timestamp / duration_ns) * duration_ns
}

// Example: Gen1Duration::TenMinute (600_000_000_000 ns)
// Timestamp 1640000000000000000 → ChunkTime 1639999800000000000
```

## Stage 6: Snapshot to Parquet

Periodically, the buffer is snapshotted to Parquet files. This is triggered by the WAL based on configuration:

```rust
// From influxdb3_wal/src/lib.rs
pub struct WalConfig {
    pub snapshot_size: usize,  // WAL files per snapshot (default: 1)
    // When snapshot_size WAL files accumulate, trigger snapshot
}
```

The snapshot process in [`influxdb3_write/src/persister.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_write/src/persister.rs):

```rust
// Simplified from persister.rs
impl Persister {
    pub async fn persist_snapshot(&self, buffer: &QueryableBuffer) -> Result<()> {
        let mut parquet_files = Vec::new();

        for (db_id, tables) in buffer.state.read().db_to_table.iter() {
            for (table_id, table_buffer) in tables {
                // Convert to Arrow RecordBatch
                let record_batches = table_buffer.to_record_batches()?;

                for batch in record_batches {
                    // Serialize to Parquet
                    let parquet_bytes = parquet::write(&batch)?;

                    // Generate path
                    let path = format!(
                        "{}/dbs/{}/{}/{}/{:010}.parquet",
                        self.node_id,
                        db_id,
                        table_id,
                        time_partition(&batch),
                        self.next_sequence()
                    );

                    // Write to object storage
                    self.object_store.put(&path.into(), parquet_bytes).await?;

                    parquet_files.push(ParquetFileInfo {
                        path,
                        size_bytes: parquet_bytes.len(),
                        row_count: batch.num_rows(),
                        // ...
                    });
                }
            }
        }

        // Write snapshot metadata
        let snapshot = PersistedSnapshot {
            snapshot_sequence_number: self.next_snapshot_sequence(),
            wal_file_sequence_number: buffer.last_wal_sequence(),
            parquet_files,
            // ...
        };

        let snapshot_path = format!(
            "{}/snapshots/{:020}.json",
            self.node_id,
            snapshot.snapshot_sequence_number
        );

        self.object_store.put(
            &snapshot_path.into(),
            serde_json::to_vec(&snapshot)?.into()
        ).await?;

        Ok(())
    }
}
```

**Parquet file organization:**
```
{node_id}/dbs/{db_id}/{table_id}/
├── 2025-01-15/
│   ├── 14-00/
│   │   └── 0000000042.parquet
│   └── 14-10/
│       └── 0000000043.parquet
└── 2025-01-16/
    └── 00-00/
        └── 0000000044.parquet
```

## Stage 7: WAL Cleanup

After a successful snapshot, old WAL files are cleaned up:

```rust
// From object_store.rs
impl WalObjectStore {
    pub async fn cleanup_after_snapshot(&self, snapshot: &PersistedSnapshot) -> Result<()> {
        // Keep some files for replay (configurable)
        let keep_count = self.config.snapshotted_wal_files_to_keep;

        let files_to_delete = self.wal_files
            .iter()
            .filter(|f| f.sequence <= snapshot.wal_file_sequence_number)
            .skip(keep_count as usize);

        for file in files_to_delete {
            self.object_store.delete(&file.path).await?;
        }

        Ok(())
    }
}
```

## Performance Characteristics

Let's analyze the performance of each stage:

### Latency Breakdown

| Stage | Typical Latency | Bottleneck |
|-------|----------------|------------|
| HTTP parsing | 10-50 µs | CPU |
| Line protocol parse | 50-200 µs | CPU |
| Schema validation | 10-50 µs | Lock contention |
| WAL write | 1-20 ms | Object store network |
| Buffer update | 10-50 µs | Lock contention |
| **Total (P50)** | **2-5 ms** | Object store |
| **Total (P99)** | **10-50 ms** | Object store tail latency |

### Throughput Factors

1. **Batch size**: Larger batches amortize WAL write overhead
2. **Network latency**: Object store round-trip is the critical path
3. **Concurrent writes**: Multiple writers contend for locks

### Memory Usage

The buffer consumes memory proportional to:
- Number of tables
- Time range in buffer (before snapshot)
- Cardinality (unique tag combinations)

```rust
// Approximate memory per row
struct Row {
    time: i64,           // 8 bytes
    fields: Vec<Field>,  // ~40 bytes per field
}
// Plus Vec overhead and hash map overhead
```

## Configuration Tuning

Key parameters for write performance:

```bash
# WAL flush interval (default: 10ms)
--wal-flush-interval-ms 10

# WAL files per snapshot (default: 1)
--wal-snapshot-size 1

# Time partition size (default: 10m)
--gen1-duration 10m

# Maximum buffered operations before flush (default: 100)
--wal-max-write-buffer-size 100
```

**Trade-offs:**

| Parameter | Higher Value | Lower Value |
|-----------|-------------|-------------|
| flush-interval | Higher latency, better batching | Lower latency, more I/O |
| snapshot-size | More memory, less object store ops | Less memory, more ops |
| gen1-duration | Larger files, fewer chunks | Smaller files, more chunks |

## Error Handling

The write path has several failure modes:

### 1. Parse Errors
```rust
// Returns 400 Bad Request
Error::LineProtocolError { line: 5, message: "invalid field value" }
```

### 2. Type Mismatches
```rust
// Returns 400 Bad Request
Error::TypeMismatch {
    column: "temperature",
    expected: Float64,
    got: String
}
```

### 3. Object Store Failures
```rust
// Retried with exponential backoff
// Eventually returns 503 Service Unavailable
Error::ObjectStoreError { source: ... }
```

### 4. Memory Pressure
```rust
// Returns 503 Service Unavailable
Error::BufferFull { current_size: ..., max_size: ... }
```

## Partial Writes

The `accept_partial` parameter controls behavior when some lines fail:

```rust
// accept_partial=true (default for v1/v2 APIs)
// Write succeeds, failed lines reported in response

// accept_partial=false (default for v3 API)
// Entire write fails if any line fails
```

## Code Walkthrough

Let's trace a specific write through the code:

```rust
// 1. HTTP Handler (influxdb3_server/src/http.rs)
async fn write_lp_v3(&self, req: Request<Body>) -> Result<Response<Body>> {
    let params = extract_params(&req)?;
    let body = read_body(req).await?;

    // 2. WriteBuffer (influxdb3_write/src/write_buffer/mod.rs)
    let result = self.write_buffer.write_lp(
        params.db,
        &body,
        SystemTime::now(),
        params.accept_partial,
        params.precision,
    ).await?;

    Ok(json_response(result))
}

// 3. Inside write_lp (influxdb3_write/src/write_buffer/mod.rs)
async fn write_lp(&self, db: &str, lp: &str, ...) -> Result<WriteResult> {
    // Parse and validate
    let validator = WriteValidator::initialize(self.catalog.clone(), db)?;
    let ops = validator.v1_parse_lines_and_catalog_updates(lp, precision)?;

    // Commit catalog changes
    if !ops.catalog_updates.is_empty() {
        self.catalog.commit(ops.catalog_updates).await?;
    }

    // Write to WAL (influxdb3_wal/src/object_store.rs)
    self.wal.write_ops(vec![WalOp::Write(ops.write_batch)]).await?;
    // ↑ This triggers WalFileNotifier → QueryableBuffer

    Ok(WriteResult { ... })
}
```

## Key Takeaways

1. **Durability before availability**: Data hits the WAL before becoming queryable
2. **Schema-on-write**: Types are inferred and then enforced
3. **Time-based organization**: Data is partitioned by `Gen1Duration` windows
4. **Async snapshot**: Parquet persistence doesn't block writes
5. **Object store is the bottleneck**: Network latency dominates write latency

## Next Steps

In the next post, we'll explore the query path:
- How SQL and InfluxQL are planned
- Time-based chunk pruning
- Buffer vs. Parquet query paths
- DataFusion integration

---

**Further Reading:**
- [Write-Ahead Logging](https://en.wikipedia.org/wiki/Write-ahead_logging)
- [Parquet Format Specification](https://parquet.apache.org/docs/file-format/)
- [InfluxDB Line Protocol](https://docs.influxdata.com/influxdb/latest/reference/syntax/line-protocol/)
