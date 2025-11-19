# Performance Analysis and Optimization in InfluxDB 3 Core

> **Analysis Commit:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`
> **Reading Time:** ~10 minutes

## What You'll Learn

- Current performance characteristics of InfluxDB 3 Core
- Identified bottlenecks and their causes
- Configuration tuning for different workloads
- Scaling strategies and limitations
- Monitoring for performance issues

## Introduction

Understanding InfluxDB 3's performance characteristics helps you deploy it effectively and troubleshoot issues. This post analyzes the performance profile based on the architecture we've explored in previous posts, identifies bottlenecks, and provides tuning guidance.

## Performance Architecture

InfluxDB 3's performance is determined by three factors:

```
┌─────────────────┐     ┌─────────────────┐     ┌─────────────────┐
│   CPU           │     │   Memory        │     │   Network       │
│   - Parsing     │     │   - Buffers     │     │   - Object Store│
│   - Query exec  │     │   - Caches      │     │   - Client I/O  │
│   - Compression │     │   - DataFusion  │     │   - Flight      │
└─────────────────┘     └─────────────────┘     └─────────────────┘
```

## Write Performance

### Throughput Factors

| Factor | Impact | Optimization |
|--------|--------|--------------|
| Batch size | High | Batch writes (1000+ lines) |
| Object store latency | High | Use regional storage |
| Cardinality | Medium | Avoid high-cardinality tags |
| Schema changes | Medium | Pre-create tables |
| Compression | Low | Gzip large batches |

### Bottleneck: Object Store I/O

The primary write bottleneck is WAL persistence to object storage:

```
Write → Parse → Validate → WAL Write → Buffer → Response
                              ↑
                          Bottleneck
                         (1-20ms)
```

**Evidence:** In [`influxdb3_wal/src/object_store.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_wal/src/object_store.rs), every write hits object storage:

```rust
pub async fn write_ops(&self, ops: Vec<WalOp>) -> Result<(), Error> {
    // This is the critical path
    self.object_store.put(&path, bytes).await?;
    Ok(())
}
```

### Write Optimization

**1. Increase batch size:**

```bash
# More operations before WAL flush
--wal-max-write-buffer-size 500
```

**2. Increase flush interval:**

```bash
# Longer delay between flushes
--wal-flush-interval-ms 100
```

**Trade-off:** Higher values increase latency but improve throughput.

**3. Use regional object storage:**

Deploy in the same region as your S3/GCS/Azure bucket to minimize network latency.

**4. Pre-create schemas:**

Schema changes require catalog updates. Pre-create tables to avoid this overhead:

```bash
influxdb3 create table --database mydb --table cpu \
  --tags host,region \
  --fields value:float
```

### Write Benchmarks (Estimated)

| Scenario | Throughput | Latency (P50) | Latency (P99) |
|----------|------------|---------------|---------------|
| Single writes | 1K lines/sec | 5ms | 20ms |
| Batched (1000 lines) | 100K lines/sec | 10ms | 50ms |
| Batched + high flush | 500K lines/sec | 50ms | 200ms |

## Query Performance

### Throughput Factors

| Factor | Impact | Optimization |
|--------|--------|--------------|
| Time range | Very High | Add time predicates |
| File count | High | Tune Gen1 duration |
| Column selection | Medium | Project needed columns |
| Aggregation | Medium | Push down to storage |
| Concurrency | Medium | Tune execution semaphore |

### Bottleneck: Parquet I/O

For queries on historical data, Parquet reads dominate:

```
Query → Plan → Collect Chunks → Execute
                    ↓                ↓
               Metadata         Parquet I/O
               (fast)           (10-500ms)
```

**Evidence:** In [`influxdb3_write/src/write_buffer/queryable_buffer.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_write/src/write_buffer/queryable_buffer.rs):

```rust
// Parquet files are lazy-loaded
fn get_parquet_chunks(&self, ...) -> Vec<ParquetChunk> {
    // Only metadata collected here
    // Actual I/O happens during execution
}
```

### Bottleneck: File Count

The query file limit exists to prevent runaway queries:

```rust
// Default: 432 files
if chunks.len() > self.query_file_limit {
    return Err(Error::TooManyFiles { ... });
}
```

With 10-minute Gen1 duration: 432 files = 72 hours of data.

### Query Optimization

**1. Always include time bounds:**

```sql
-- Good: scans only recent data
SELECT * FROM cpu WHERE time > now() - INTERVAL '1 hour'

-- Bad: scans everything (hits file limit)
SELECT * FROM cpu
```

**2. Tune Gen1 duration for workload:**

```bash
# Smaller files, more parallelism (high-frequency queries)
--gen1-duration 1m

# Larger files, less metadata (infrequent queries)
--gen1-duration 10m
```

**3. Increase file limit carefully:**

```bash
# Only for specific workloads
--query-file-limit 1000
```

**4. Use caches:**

```bash
# Create last cache for recent values
influxdb3 create last_cache \
  --database mydb \
  --table cpu \
  --key-columns host \
  --value-columns value \
  --count 10

# Create distinct cache for tag lookups
influxdb3 create distinct_cache \
  --database mydb \
  --table cpu \
  --columns host,region
```

### Query Benchmarks (Estimated)

| Query Type | Data Size | Latency (P50) | Notes |
|------------|-----------|---------------|-------|
| Buffer only | 1 hour | 5-20ms | In-memory |
| Parquet (10 files) | 2 hours | 50-100ms | Parallel I/O |
| Parquet (100 files) | 1 day | 200-500ms | More parallelism |
| Aggregation | 1 week | 500ms-2s | Pushdown helps |
| Last cache | N/A | <5ms | Cache hit |

## Memory Performance

### Memory Consumers

| Component | Size Estimate | Configuration |
|-----------|---------------|---------------|
| Write buffer | 100MB - 2GB | Flush frequency |
| Parquet cache | Configurable | `--parquet-mem-cache-size` |
| Query execution | Per-query | DataFusion config |
| Catalog | 10-100MB | Based on schema size |

### Memory Optimization

**1. Control buffer size:**

```bash
# Flush more frequently to reduce buffer
--wal-flush-interval-ms 10
--wal-snapshot-size 1
```

**2. Configure Parquet cache:**

```bash
# Percentage of available memory
--parquet-mem-cache-size-percent 10

# Or absolute size
--parquet-mem-cache-size-mb 1024
```

**3. Limit concurrent queries:**

The execution semaphore controls memory:

```rust
// From query_executor/src/lib.rs
let semaphore = Arc::new(Semaphore::new(num_cpus));
```

## CPU Performance

### CPU Consumers

| Task | CPU Impact | Optimization |
|------|------------|--------------|
| Line protocol parsing | High | Batch writes |
| Parquet encoding | Medium | Background task |
| Query execution | High | Limit concurrency |
| Compression | Medium | Choose level wisely |

### CPU Optimization

**1. Use jemalloc (default):**

```bash
# Already default, but ensure it's enabled
cargo build --features jemalloc_replacing_malloc
```

**2. Increase parallelism for queries:**

DataFusion automatically parallelizes across CPUs. More CPUs = faster queries.

**3. Batch parsing work:**

Larger batches amortize per-line parsing overhead.

## Network Performance

### Network Consumers

| Path | Impact | Optimization |
|------|--------|--------------|
| Client → InfluxDB | Medium | Batch, compress |
| InfluxDB → Object Store | High | Regional deployment |
| Flight SQL streams | Medium | Arrow efficiency |

### Network Optimization

**1. Enable gzip compression:**

```bash
curl -X POST "http://localhost:8181/api/v3/write_lp?db=mydb" \
  -H "Content-Encoding: gzip" \
  --data-binary @data.gz
```

**2. Use Flight for large results:**

Flight SQL streams Arrow data more efficiently than JSON.

**3. Co-locate with object storage:**

Same region for InfluxDB and S3/GCS/Azure reduces latency by 50-80%.

## Monitoring Performance

### Key Metrics

**Write performance:**
```promql
# Write latency
histogram_quantile(0.99, rate(http_request_duration_seconds_bucket{path="/api/v3/write_lp"}[5m]))

# Write throughput
rate(write_lines_total[5m])
```

**Query performance:**
```promql
# Query latency
histogram_quantile(0.99, rate(http_request_duration_seconds_bucket{path="/api/v3/query_sql"}[5m]))

# Query file count
query_parquet_files_scanned
```

**Memory:**
```promql
# Buffer size
write_buffer_size_bytes

# Cache hit rate
parquet_cache_hit_total / (parquet_cache_hit_total + parquet_cache_miss_total)
```

### System Tables

```sql
-- Recent query performance
SELECT
  query_text,
  duration_ms,
  rows_returned
FROM system.queries
WHERE duration_ms > 1000
ORDER BY start_time DESC
LIMIT 10;

-- Parquet file sizes
SELECT
  table_name,
  COUNT(*) as file_count,
  SUM(size_bytes) as total_bytes,
  AVG(row_count) as avg_rows
FROM system.parquet_files
WHERE database = 'mydb'
GROUP BY table_name;
```

## Scaling Strategies

### Vertical Scaling

InfluxDB 3 Core scales vertically:

| Resource | Effect |
|----------|--------|
| More CPU | Faster queries, more concurrency |
| More RAM | Larger buffer, better caching |
| Faster network | Lower object store latency |

### Horizontal Scaling Limitations

InfluxDB 3 Core is single-node. For horizontal scaling:

- **InfluxDB 3 Enterprise** provides clustering
- **Federation** with multiple Core instances
- **Pre-aggregation** to reduce query load

### Workload Isolation

For mixed workloads, consider:

1. **Separate instances** for write-heavy vs. query-heavy
2. **Different Gen1 durations** for different retention needs
3. **Query-specific caches** for common patterns

## Performance Tuning Checklist

### For Write-Heavy Workloads

- [ ] Batch writes (1000+ lines per request)
- [ ] Increase `--wal-max-write-buffer-size`
- [ ] Co-locate with object storage
- [ ] Pre-create schemas
- [ ] Use gzip compression for large batches

### For Query-Heavy Workloads

- [ ] Always include time bounds
- [ ] Create appropriate caches (last, distinct)
- [ ] Tune `--gen1-duration` for query patterns
- [ ] Increase CPU allocation
- [ ] Configure Parquet cache size

### For Memory-Constrained Deployments

- [ ] Decrease flush interval
- [ ] Reduce Parquet cache
- [ ] Limit query concurrency
- [ ] Monitor buffer size

## Known Performance Issues

### 1. High-Cardinality Tags

**Issue:** Tags with many unique values (e.g., UUIDs) cause:
- Large catalog size
- Inefficient queries
- Cache misses

**Solution:** Use fields for high-cardinality data, tags only for grouping.

### 2. Unbounded Queries

**Issue:** Queries without time bounds hit the file limit.

**Solution:** Always add `WHERE time > ...`.

### 3. Cold Start

**Issue:** First query to old data requires object store I/O.

**Solution:** Pre-warm with scheduled queries, enable Parquet cache.

### 4. Schema Changes During High Load

**Issue:** New columns require catalog updates.

**Solution:** Pre-create schemas before high-load periods.

## Configuration Reference

```bash
influxdb3 serve \
  # Storage
  --object-store s3 \
  --bucket my-bucket \

  # WAL tuning
  --wal-flush-interval-ms 10 \
  --wal-max-write-buffer-size 100 \
  --wal-snapshot-size 1 \

  # Data organization
  --gen1-duration 10m \

  # Query limits
  --query-file-limit 432 \

  # Caching
  --parquet-mem-cache-size-percent 10 \

  # Compute
  --datafusion-num-threads 8
```

## Key Takeaways

1. **Object store I/O dominates** both write and query latency
2. **Time bounds are critical** for query performance
3. **Batching improves** write throughput significantly
4. **Caches accelerate** common query patterns
5. **Vertical scaling** is the primary scaling strategy
6. **Monitor metrics** to identify bottlenecks early

## Performance Improvement Opportunities

Based on this analysis, several improvements could help:

1. **Write batching at WAL level** - Reduce object store operations
2. **Smarter chunk pruning** - Skip more files based on statistics
3. **Async catalog updates** - Don't block writes on schema changes
4. **Tiered caching** - Local SSD cache before object store
5. **Query result caching** - Cache common query results

These opportunities are detailed in the RFC documents accompanying this analysis.

---

**Further Reading:**
- [Apache Parquet Performance](https://parquet.apache.org/docs/file-format/data-pages/)
- [DataFusion Configuration](https://datafusion.apache.org/user-guide/configs.html)
- [Object Store Best Practices](https://docs.aws.amazon.com/AmazonS3/latest/userguide/optimizing-performance.html)
