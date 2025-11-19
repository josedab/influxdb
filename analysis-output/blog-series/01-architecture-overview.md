# Understanding InfluxDB 3 Core: Architecture and Design

> **Analysis Commit:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`
> **Reading Time:** ~10 minutes

## What You'll Learn

- Why InfluxDB 3 represents a complete architectural rewrite
- The hybrid storage model combining in-memory buffers with cloud object storage
- Key design decisions and their trade-offs
- How the major components interact to handle time series data

## Introduction

InfluxDB 3 Core represents a fundamental reimagining of how a time series database should work in the cloud era. Unlike its predecessors (v1.x and v2.x) which relied on custom storage engines (TSM - Time Structured Merge Tree), InfluxDB 3 embraces the Apache Arrow ecosystem wholesale, betting that columnar data processing and cloud-native storage will deliver better performance and operational simplicity.

Let's explore why this matters and how the architecture achieves these goals.

## The Architectural Vision

The core insight driving InfluxDB 3's design is that modern cloud infrastructure has changed the optimal trade-offs for database design:

1. **Object storage is cheap and reliable** - S3, GCS, and Azure Blob offer effectively unlimited storage with built-in redundancy
2. **Compute is elastic** - We can scale processing independently of storage
3. **Columnar formats enable efficient analytics** - Parquet and Arrow are industry standards with excellent tooling

This led to three key architectural decisions:

### Decision 1: Diskless Architecture

InfluxDB 3 has no local disk requirements for data persistence. Everything goes to object storage:

```
┌─────────────────────────────────────────┐
│         InfluxDB 3 Core Process         │
│  ┌─────────────┐  ┌─────────────────┐   │
│  │ In-Memory   │  │ Query Executor  │   │
│  │ Buffer      │  │ (DataFusion)    │   │
│  └─────────────┘  └─────────────────┘   │
└────────────────┬────────────────────────┘
                 │
        ┌────────┴────────┐
        │  Object Store   │
        │  (S3/GCS/Azure) │
        └─────────────────┘
```

**Trade-off:** This simplifies operations (no disk management, easy horizontal scaling) but adds network latency for cold queries. The in-memory buffer mitigates this for recent data.

### Decision 2: Arrow-Native Processing

Rather than building custom data structures, InfluxDB 3 uses Apache Arrow's `RecordBatch` as its internal data format and DataFusion as its query engine:

```rust
// From influxdb3_write/src/write_buffer/table_buffer.rs
// Data is stored as Arrow RecordBatches
pub struct MutableTableChunk {
    pub rows: Vec<Row>,
    // Converts to Arrow RecordBatch when queried
}
```

**Trade-off:** This means InfluxDB 3 benefits from the entire Arrow ecosystem's optimizations and tooling, but it's constrained by Arrow's design decisions. The team accepts this because Arrow's active development outpaces what a single company could achieve.

### Decision 3: Write-Ahead Log + Periodic Snapshots

Writes go through a WAL for durability, then buffer in memory until a periodic snapshot persists them to Parquet:

```rust
// From influxdb3_wal/src/lib.rs
pub struct WalConfig {
    pub gen1_duration: Gen1Duration,      // Time partition (default: 10m)
    pub max_write_buffer_size: usize,     // Ops before flush
    pub flush_interval: Duration,         // Max time between flushes
    pub snapshot_size: usize,             // WAL files per snapshot
}
```

**Trade-off:** This batching improves write throughput (fewer object store operations) at the cost of higher memory usage and potential data loss window (though WAL ensures durability).

## Component Overview

Let's walk through the major components and how they interact.

### The Server Layer

The entry point is [`influxdb3_server`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_server/src/lib.rs), which handles:

- HTTP API endpoints (write, query, management)
- gRPC Flight SQL service
- TLS termination
- Request routing and authentication

```rust
// Simplified from influxdb3_server/src/lib.rs
pub struct Server<W, Q, T> {
    common_state: CommonServerState,
    http: HttpApi<W, Q, T>,
    grpc: FlightService,
}
```

The server maintains shared state (`CommonServerState`) that includes references to the write buffer, query executor, and catalog.

### The Write Buffer

[`influxdb3_write`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_write/src/lib.rs) implements the core `WriteBuffer` trait:

```rust
// From influxdb3_write/src/lib.rs
pub trait WriteBuffer: Bufferer + ChunkContainer + ... {
    // Combines multiple capabilities into one interface
}

pub trait Bufferer: Send + Sync + 'static {
    fn write_lp(
        &self,
        database: NamespaceName<'static>,
        lp: &str,
        ingest_time: Time,
        accept_partial: bool,
        precision: Precision,
    ) -> Result<BufferedWriteRequest>;
}
```

This abstraction allows the write path to be:
- Mocked for testing
- Swapped for different implementations
- Extended without breaking existing code

### The Catalog

[`influxdb3_catalog`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_catalog/src/lib.rs) manages all metadata:

- Database schemas
- Table definitions
- Column types and indexes
- Authentication tokens

```rust
// Catalog provides schema information
pub struct Catalog {
    inner: RwLock<InnerCatalog>,
    // Includes databases, tables, tokens, sequence numbers
}
```

The catalog is versioned (currently v3) with backward compatibility for migrations. It persists to object storage as JSON snapshots plus incremental log files.

### The Query Executor

[`influxdb3_query_executor`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_query_executor/src/lib.rs) orchestrates query processing:

```rust
// From influxdb3_query_executor/src/lib.rs
pub struct QueryExecutorImpl {
    catalog: Arc<Catalog>,
    write_buffer: Arc<dyn WriteBuffer>,
    exec: Arc<Executor>,
    datafusion_config: Arc<HashMap<String, String>>,
    query_log: Arc<QueryLog>,
    // ...
}
```

It supports both SQL and InfluxQL, converting both to DataFusion logical plans for execution.

## Data Flow Architecture

Understanding how data moves through the system is crucial. Here's the complete picture:

### Write Flow

```mermaid
sequenceDiagram
    participant Client
    participant Server
    participant Validator
    participant Catalog
    participant WAL
    participant Buffer
    participant ObjectStore

    Client->>Server: POST /write (Line Protocol)
    Server->>Validator: Parse and validate
    Validator->>Catalog: Check/update schema
    Catalog-->>Validator: Schema confirmed
    Validator->>WAL: Create WriteBatch
    WAL->>ObjectStore: Persist WAL file
    ObjectStore-->>WAL: Confirmed
    WAL->>Buffer: Notify (WalFileNotifier)
    Buffer->>Buffer: Store in memory
    Buffer-->>Server: Success response
    Server-->>Client: 200 OK + stats

    Note over Buffer,ObjectStore: Later (async)
    Buffer->>ObjectStore: Snapshot to Parquet
    ObjectStore-->>Buffer: Confirmed
    Buffer->>WAL: Cleanup old files
```

### Query Flow

```mermaid
sequenceDiagram
    participant Client
    participant Server
    participant Executor
    participant Planner
    participant Buffer
    participant ObjectStore

    Client->>Server: GET /query?sql=...
    Server->>Executor: Execute query
    Executor->>Executor: Acquire semaphore
    Executor->>Planner: Parse & plan
    Planner->>Planner: Analyze time bounds

    par Get chunks
        Planner->>Buffer: Get in-memory chunks
        Planner->>ObjectStore: Get Parquet metadata
    end

    Planner->>Planner: Build physical plan
    Executor->>Executor: Execute (DataFusion)
    Executor->>Server: Stream RecordBatches
    Server->>Client: JSON/CSV/Arrow response
```

## Key Abstractions

InfluxDB 3 uses several powerful abstractions that are worth understanding:

### The Chunk Abstraction

Both in-memory data and Parquet files are accessed through the `QueryChunk` trait:

```rust
// A chunk can be either in-memory or persisted
enum ChunkSource {
    Buffer(BufferChunk),    // In-memory RecordBatches
    Parquet(ParquetChunk),  // Lazy-loaded from object store
}
```

This allows the query engine to treat all data uniformly, regardless of where it lives.

### Time-Based Partitioning

Data is partitioned by time using `Gen1Duration`:

```rust
// From influxdb3_wal/src/lib.rs
pub enum Gen1Duration {
    Minute,      // 1-minute chunks
    FiveMinute,  // 5-minute chunks
    TenMinute,   // 10-minute chunks (default)
}
```

This creates a natural hierarchy for organizing Parquet files:
```
{node_id}/dbs/{db_id}/{table_id}/{YYYY-MM-DD/HH-MM}/{sequence}.parquet
```

### The Internal API Pattern

To avoid circular dependencies between crates, shared traits live in [`influxdb3_internal_api`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_internal_api/src/lib.rs):

```rust
// This breaks the cycle: write <-> query
// Instead: write -> internal_api <- query
pub trait SomeSharedTrait: Send + Sync + 'static {
    // Shared interface
}
```

## Design Patterns

Several patterns recur throughout the codebase:

### 1. Trait-Based Design

Nearly every major component is defined as a trait first:

```rust
pub trait WriteBuffer: Bufferer + ChunkContainer + DistinctCacheManager + LastCacheManager { }
pub trait Wal: Send + Sync + 'static { }
pub trait AuthProvider: Send + Sync + 'static { }
```

This enables:
- Easy mocking for tests
- Multiple implementations
- Clear interface contracts

### 2. Arc Sharing

Expensive-to-clone data structures are wrapped in `Arc`:

```rust
pub struct QueryExecutorImpl {
    catalog: Arc<Catalog>,
    write_buffer: Arc<dyn WriteBuffer>,
    // ...
}
```

### 3. Async Everywhere

All I/O is async using Tokio:

```rust
#[async_trait]
pub trait Wal: Send + Sync + 'static {
    async fn write_ops(&self, ops: Vec<WalOp>) -> Result<(), Error>;
}
```

## How It Compares

| Aspect | InfluxDB 1.x/2.x | InfluxDB 3 |
|--------|------------------|------------|
| Storage Engine | TSM (custom) | Parquet (standard) |
| Query Engine | Custom | DataFusion (Apache) |
| Storage Location | Local disk | Object storage |
| Query Language | InfluxQL/Flux | SQL + InfluxQL |
| Memory Format | Custom | Arrow |
| Clustering | Enterprise/Complex | Single node (Core) |

## What This Means For You

If you're considering InfluxDB 3 Core, here's what the architecture implies:

**Strengths:**
- **Operational simplicity** - No disk management, easy backups (it's just object storage)
- **Cost efficiency** - Cheap storage, pay only for compute when querying
- **Ecosystem compatibility** - Arrow/Parquet work with countless tools
- **Performance for analytics** - Columnar format excels at aggregations

**Considerations:**
- **Single node** - Core edition doesn't cluster (Enterprise does)
- **Cold query latency** - First query to old data hits object storage
- **Memory requirements** - Buffer lives in RAM

## Key Takeaways

1. **InfluxDB 3 is a complete rewrite** that bets on the Arrow ecosystem
2. **The architecture separates compute from storage** using object stores
3. **Trait-based design enables testability** and flexibility
4. **Data flows through WAL → Buffer → Parquet** for durability and performance
5. **Time-based partitioning** enables efficient pruning and organization

## Next Steps

In the next post, we'll dive deep into the write path, exploring:
- Line protocol parsing
- Schema validation
- WAL mechanics
- Snapshot triggers

---

**Further Reading:**
- [Apache Arrow](https://arrow.apache.org/)
- [Apache DataFusion](https://datafusion.apache.org/)
- [Parquet Format](https://parquet.apache.org/)
- [Object Storage Design Patterns](https://docs.aws.amazon.com/whitepapers/latest/building-data-lakes/data-lake-storage.html)
