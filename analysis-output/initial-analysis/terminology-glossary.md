# InfluxDB 3 Core - Terminology Glossary

> **Analysis Commit:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`

## Core Concepts

### Data Model

| Term | Definition |
|------|------------|
| **Measurement** | A logical grouping of related time series data, similar to a table in SQL |
| **Tag** | A key-value pair that identifies a specific series, indexed for fast lookups |
| **Field** | A key-value pair containing the actual data values, not indexed |
| **Point** | A single data record with timestamp, tags, and fields |
| **Series** | A unique combination of measurement + tag set |
| **Timestamp** | The time associated with a point, stored as nanoseconds since Unix epoch |

### Storage Terms

| Term | Definition |
|------|------------|
| **WAL (Write-Ahead Log)** | Append-only log for durability; data written here before being queryable |
| **Buffer** | In-memory storage for recent writes, enabling fast queries on hot data |
| **Chunk** | A unit of data organization, either in-memory (BufferChunk) or on disk (ParquetChunk) |
| **Parquet** | Columnar file format used for persistent storage, optimized for analytical queries |
| **Snapshot** | Periodic persistence of buffered data to Parquet files |
| **Gen1 Duration** | Time window for grouping data into chunks (default: 10 minutes) |
| **Retention Period** | How long data is kept before automatic deletion |

### Query Terms

| Term | Definition |
|------|------------|
| **DataFusion** | Apache query engine used for SQL execution |
| **Logical Plan** | Abstract query representation before optimization |
| **Physical Plan** | Concrete execution plan with specific operators |
| **ChunkFilter** | Predicate analysis for time-based chunk pruning |
| **Query File Limit** | Maximum Parquet files scanned per query (default: 432) |
| **Flight SQL** | Arrow-based protocol for efficient query result streaming |

### Architecture Terms

| Term | Definition |
|------|------------|
| **Object Store** | Abstract storage backend (S3, GCS, Azure, local filesystem) |
| **Catalog** | Metadata store containing database schemas, table definitions, and tokens |
| **Node ID** | Unique identifier for an InfluxDB instance |
| **Workspace** | Rust term for the multi-crate project structure |
| **Crate** | Rust term for a compilation unit (library or binary) |

## API Terms

### Write API

| Term | Definition |
|------|------------|
| **Line Protocol** | Text format for writing time series data: `measurement[,tag=v]* field=v[,field=v]* [timestamp]` |
| **Precision** | Timestamp unit: `ns` (nanoseconds), `us` (microseconds), `ms` (milliseconds), `s` (seconds) |
| **WriteBatch** | Internal structure grouping multiple writes for WAL persistence |
| **TableChunks** | Collection of rows grouped by table and time window |

### Query API

| Term | Definition |
|------|------------|
| **SQL** | Standard Structured Query Language supported by InfluxDB 3 |
| **InfluxQL** | InfluxDB-specific query language with time-series extensions |
| **Flux** | Functional data scripting language (limited support in v3) |
| **Response Format** | Output encoding: JSON, JSONL, CSV, Parquet, Pretty |

### Authentication

| Term | Definition |
|------|------------|
| **Token** | Authentication credential, hashed with SHA-512 |
| **Admin Token** | Privileged token for management operations |
| **Bearer Auth** | HTTP Authorization header format: `Bearer <token>` |

## Crate-Specific Terms

### influxdb3_write

| Term | Definition |
|------|------------|
| **WriteBuffer** | Core trait defining write operations interface |
| **Bufferer** | Trait for buffering and persistence operations |
| **QueryableBuffer** | Buffer implementation that supports queries |
| **TableBuffer** | Per-table in-memory storage structure |
| **MutableTableChunk** | In-memory chunk that can receive new rows |
| **PersistedFiles** | Tracking structure for saved Parquet files |
| **Persister** | Component that serializes data to Parquet |

### influxdb3_catalog

| Term | Definition |
|------|------------|
| **DatabaseSchema** | Schema definition for a single database |
| **TableDefinition** | Schema for a single table including columns and indexes |
| **ColumnDefinition** | Single column with name and data type |
| **CatalogSequence** | Monotonic version number for catalog changes |
| **Catalog Snapshot** | Complete serialized catalog state |
| **Catalog Log** | Incremental catalog changes since last snapshot |

### influxdb3_wal

| Term | Definition |
|------|------------|
| **WalFileSequenceNumber** | Monotonic identifier for WAL files |
| **WalObjectStore** | WAL implementation using object storage |
| **SnapshotTracker** | Coordinates snapshot creation and WAL cleanup |
| **WalFileNotifier** | Callback interface for WAL file events |

### influxdb3_cache

| Term | Definition |
|------|------------|
| **Last Cache** | Stores last N values for specific tag combinations |
| **Distinct Cache** | Caches unique tag values for fast lookups |
| **Parquet Cache** | Caches Parquet file metadata and data |
| **Cache Provider** | Interface for cache access |

### influxdb3_processing_engine

| Term | Definition |
|------|------------|
| **Plugin** | User-defined Python code for data processing |
| **Trigger** | Event-based plugin activation |
| **Virtual Environment** | Isolated Python environment for plugin dependencies |
| **Schedule** | Time-based plugin execution configuration |
| **System Event** | Internal event that can trigger plugins |

### influxdb3_query_executor

| Term | Definition |
|------|------------|
| **QueryExecutor** | Main interface for running queries |
| **SqlQueryPlanner** | Converts SQL to DataFusion logical plans |
| **InfluxQLQueryPlanner** | Converts InfluxQL to logical plans |
| **IOxSessionContext** | DataFusion session with InfluxDB extensions |
| **Query Log** | Record of executed queries with timing |

## Configuration Terms

| Term | Definition |
|------|------------|
| **Object Store Type** | Storage backend: `file`, `memory`, `s3`, `gcs`, `azure` |
| **Data Directory** | Local path for file-based object store |
| **Bucket** | Cloud storage container (S3 bucket, GCS bucket, Azure container) |
| **Gen1 Duration** | Time partition size: `1m`, `5m`, `10m` |
| **Flush Interval** | Maximum time between WAL flushes |
| **Snapshot Size** | WAL files per snapshot |

## Protocol Terms

| Term | Definition |
|------|------------|
| **HTTP/2** | Protocol used by gRPC and Flight |
| **TLS** | Transport Layer Security for encryption |
| **Arrow Flight** | Protocol for streaming Arrow data |
| **Protobuf** | Protocol Buffers serialization for gRPC |

## Testing Terms

| Term | Definition |
|------|------------|
| **TestServer** | Integration test harness that spawns real server |
| **TestConfig** | Builder for test server configuration |
| **MockObjectStore** | Fake object store for unit testing |
| **ErrorConfig** | Configuration for injecting test failures |

## Observability Terms

| Term | Definition |
|------|------------|
| **Tracing** | Structured logging with spans and events |
| **Span** | A unit of work in distributed tracing |
| **Metrics** | Numerical measurements (counters, gauges, histograms) |
| **OpenTelemetry** | Standard for distributed tracing |
| **Jaeger** | Distributed tracing backend |

## Rust-Specific Terms

| Term | Definition |
|------|------------|
| **Trait** | Rust interface definition (similar to interface in other languages) |
| **Arc** | Atomically reference-counted smart pointer |
| **async/await** | Rust syntax for asynchronous programming |
| **Send + Sync** | Thread-safety marker traits |
| **'static** | Lifetime that lives for the entire program |

## Abbreviations

| Abbreviation | Full Form |
|--------------|-----------|
| **API** | Application Programming Interface |
| **CLI** | Command Line Interface |
| **CPU** | Central Processing Unit |
| **CSV** | Comma-Separated Values |
| **gRPC** | Google Remote Procedure Call |
| **HTTP** | Hypertext Transfer Protocol |
| **I/O** | Input/Output |
| **JSON** | JavaScript Object Notation |
| **JSONL** | JSON Lines (newline-delimited JSON) |
| **LOC** | Lines of Code |
| **LTO** | Link-Time Optimization |
| **OOM** | Out of Memory |
| **RFC** | Request for Comments |
| **SDK** | Software Development Kit |
| **SQL** | Structured Query Language |
| **TLS** | Transport Layer Security |
| **UDF** | User-Defined Function |
| **UDTF** | User-Defined Table Function |
| **UUID** | Universally Unique Identifier |
| **WAL** | Write-Ahead Log |

## InfluxDB Version Comparison

| Feature | v1.x | v2.x | v3.x |
|---------|------|------|------|
| Storage Engine | TSM | TSM | Parquet/Arrow |
| Query Language | InfluxQL | Flux | SQL + InfluxQL |
| API Style | REST | REST + Flux | REST + gRPC |
| Auth Model | Users | Tokens | Tokens |
| Clustering | Enterprise | OSS Clustering | Single Node (Core) |
