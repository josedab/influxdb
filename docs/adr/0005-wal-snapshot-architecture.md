# ADR-0005: WAL + Periodic Snapshot Architecture

## Status

Accepted

## Context

InfluxDB 3 Core needs to balance several requirements:

- **Durability:** Writes must not be lost after acknowledgment
- **Query performance:** Recent data must be immediately queryable
- **Storage efficiency:** Data should be stored in an optimized format
- **Recovery speed:** System should restart quickly after failures

Traditional approaches either sacrifice durability (in-memory only), query performance (write-through to disk), or storage efficiency (append-only logs).

## Decision

We decided to use a Write-Ahead Log (WAL) combined with periodic snapshots to Parquet files:

1. **Write path:** Data is written to WAL and buffered in memory
2. **Query path:** Queries read from both in-memory buffers and persisted Parquet files
3. **Snapshot:** Periodically, buffered data is written as Parquet files
4. **Cleanup:** After successful snapshot, corresponding WAL files are deleted

**Key implementation details:**

- WAL files are written to object storage for durability
- In-memory buffer holds data in Arrow format for fast queries
- Snapshots convert buffered data to Parquet files organized by time chunks
- Catalog tracks which Parquet files contain which data
- On startup, WAL files are replayed to rebuild the in-memory state

## Consequences

### Positive

- **Durability:** WAL ensures writes survive process crashes
- **Fast writes:** Writing to WAL and memory is fast
- **Fast queries:** In-memory data provides sub-millisecond query performance
- **Efficient storage:** Parquet provides excellent compression and query performance
- **Predictable recovery:** WAL replay is deterministic and bounded by snapshot interval
- **Flexible consistency:** Can tune durability vs. performance via WAL flush interval

### Negative

- **Memory usage:** Recent data is held in memory until snapshot
- **Recovery time:** Must replay WAL files on startup
- **Complexity:** Multiple data paths (memory, WAL, Parquet) add complexity
- **Potential data loss:** Un-flushed WAL data can be lost on crash

### Neutral

- Data exists in multiple forms (WAL format, Arrow in memory, Parquet on disk)
- Queries must merge results from multiple sources
- Snapshot timing affects memory usage and recovery time

## Alternatives Considered

### Alternative 1: Write-Through to Storage

**Description:** Write directly to Parquet files on each write

**Pros:**
- Simple architecture
- No WAL complexity
- Data immediately on disk

**Cons:**
- Poor write performance (Parquet not optimized for small writes)
- High storage churn
- Many small files

**Why rejected:** Write performance would be unacceptable for time series workloads.

### Alternative 2: LSM Tree

**Description:** Use an LSM tree structure like RocksDB

**Pros:**
- Well-understood architecture
- Good write performance
- Automatic compaction

**Cons:**
- Not optimized for analytical queries
- Write amplification
- More complex compaction tuning

**Why rejected:** LSM trees are optimized for point queries, not analytical workloads.

### Alternative 3: Memory-Only with Replication

**Description:** Keep data only in memory, replicate for durability

**Pros:**
- Maximum query performance
- Simple local architecture

**Cons:**
- Limited by memory capacity
- Requires replication infrastructure
- Full data reload on restart

**Why rejected:** Memory limitations and operational complexity of replication.

### Alternative 4: Continuous Streaming to Parquet

**Description:** Stream data continuously into Parquet files

**Pros:**
- Minimal memory usage
- Always up-to-date on disk

**Cons:**
- Complex streaming architecture
- Many small files or buffering needed
- Query complexity during file transitions

**Why rejected:** Added complexity without clear benefits over batch snapshots.

## References

- [Write-Ahead Logging](https://en.wikipedia.org/wiki/Write-ahead_logging)
- [Apache Parquet](https://parquet.apache.org/)
- [InfluxDB 3 Architecture](https://docs.influxdata.com/influxdb3/core/)
- [Time Series Database Requirements](https://docs.influxdata.com/influxdb/)
