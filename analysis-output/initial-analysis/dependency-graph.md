# InfluxDB 3 Core - Dependency Graph

> **Analysis Commit:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`

## Internal Crate Dependencies

### Dependency Hierarchy

```
Level 0 (No internal dependencies):
├── influxdb3_id
├── influxdb3_process
└── influxdb3_shutdown

Level 1:
├── influxdb3_types
├── influxdb3_clap_blocks (→ process)
└── influxdb3_sys_events

Level 2:
├── influxdb3_wal (→ id, shutdown)
├── influxdb3_authz (→ id)
└── influxdb3_telemetry (→ process)

Level 3:
├── influxdb3_catalog (→ wal, id)
├── influxdb3_internal_api (→ catalog, wal)
└── influxdb3_client (→ types)

Level 4:
├── influxdb3_cache (→ catalog)
├── influxdb3_py_api (→ catalog, internal_api)
└── influxdb3_system_tables (→ catalog, authz)

Level 5:
├── influxdb3_write (→ catalog, wal, cache, internal_api)
└── influxdb3_processing_engine (→ write, catalog, py_api)

Level 6:
└── influxdb3_query_executor (→ catalog, write, cache)

Level 7:
└── influxdb3_server (→ query_executor, write, authz, processing_engine)

Level 8:
└── influxdb3 (binary) (→ server, client, all command dependencies)
```

### Visual Dependency Graph

```mermaid
graph TB
    subgraph "Binary"
        influxdb3[influxdb3]
    end

    subgraph "Server Layer"
        server[influxdb3_server]
    end

    subgraph "Core Logic"
        query[influxdb3_query_executor]
        write[influxdb3_write]
        engine[influxdb3_processing_engine]
    end

    subgraph "Data Layer"
        catalog[influxdb3_catalog]
        wal[influxdb3_wal]
        cache[influxdb3_cache]
    end

    subgraph "Support"
        authz[influxdb3_authz]
        systables[influxdb3_system_tables]
        pyapi[influxdb3_py_api]
        internal[influxdb3_internal_api]
    end

    subgraph "Foundation"
        id[influxdb3_id]
        types[influxdb3_types]
        shutdown[influxdb3_shutdown]
        process[influxdb3_process]
    end

    influxdb3 --> server
    server --> query
    server --> write
    server --> engine
    server --> authz

    query --> catalog
    query --> write
    query --> cache

    write --> catalog
    write --> wal
    write --> cache
    write --> internal

    engine --> write
    engine --> catalog
    engine --> pyapi

    catalog --> wal
    catalog --> id

    cache --> catalog

    systables --> catalog
    systables --> authz

    pyapi --> catalog
    pyapi --> internal

    internal --> catalog
    internal --> wal

    wal --> id
    wal --> shutdown

    authz --> id
```

## External Dependencies

### Core Technology Stack

```mermaid
graph LR
    subgraph "InfluxDB 3 Core"
        app[Application]
    end

    subgraph "Apache Arrow Ecosystem"
        arrow[Arrow 55]
        parquet[Parquet 55]
        datafusion[DataFusion 49]
    end

    subgraph "Async Runtime"
        tokio[Tokio 1.45]
        futures[Futures]
    end

    subgraph "Networking"
        hyper[Hyper 1.0]
        tonic[Tonic 0.12]
        tower[Tower]
    end

    subgraph "Storage"
        objstore[object_store 0.12]
        s3[AWS S3]
        gcs[Google Cloud]
        azure[Azure Blob]
    end

    app --> arrow
    app --> parquet
    app --> datafusion
    app --> tokio
    app --> hyper
    app --> tonic
    app --> objstore

    datafusion --> arrow
    parquet --> arrow
    objstore --> s3
    objstore --> gcs
    objstore --> azure
```

### Categorized Dependencies

#### Data Processing
| Crate | Version | Purpose |
|-------|---------|---------|
| `arrow` | 55.2.0 | Columnar memory format |
| `parquet` | 55.2.0 | Columnar file format |
| `datafusion` | 49 | SQL query engine |
| `arrow-flight` | 55.2.0 | Flight protocol |
| `arrow-schema` | 55.2.0 | Schema definitions |

#### Async Runtime
| Crate | Version | Purpose |
|-------|---------|---------|
| `tokio` | 1.45 | Async runtime |
| `futures` | 0.3 | Future combinators |
| `async-trait` | 0.1 | Async trait support |
| `tokio-util` | 0.7 | Tokio utilities |

#### Networking
| Crate | Version | Purpose |
|-------|---------|---------|
| `hyper` | 1.0 | HTTP client/server |
| `hyper-util` | 0.1 | Hyper utilities |
| `tonic` | 0.12.3 | gRPC framework |
| `tower` | 0.5 | Service abstractions |
| `reqwest` | 0.12 | HTTP client |

#### Serialization
| Crate | Version | Purpose |
|-------|---------|---------|
| `serde` | 1.0 | Serialization framework |
| `serde_json` | 1.0.127 | JSON serialization |
| `prost` | 0.13 | Protocol Buffers |
| `bitcode` | 0.6 | Binary serialization |

#### Storage
| Crate | Version | Purpose |
|-------|---------|---------|
| `object_store` | 0.12 | Cloud storage abstraction |
| `bytes` | 1.10 | Byte buffer utilities |
| `url` | 2 | URL parsing |

#### Security
| Crate | Version | Purpose |
|-------|---------|---------|
| `rustls` | 0.23 | TLS implementation |
| `sha2` | 0.10 | SHA-2 hashing |
| `ring` | 0.17 | Cryptographic operations |

#### Observability
| Crate | Version | Purpose |
|-------|---------|---------|
| `tracing` | 0.1 | Structured logging |
| `tracing-subscriber` | 0.3 | Log subscribers |
| `opentelemetry` | 0.26 | Distributed tracing |
| `metrics` | 0.23 | Metrics collection |

#### CLI
| Crate | Version | Purpose |
|-------|---------|---------|
| `clap` | 4 | Argument parsing |
| `dotenvy` | 0.15 | Environment loading |

#### Testing
| Crate | Version | Purpose |
|-------|---------|---------|
| `criterion` | 0.5 | Benchmarking |
| `mockall` | 0.13 | Mocking |
| `insta` | 1.39 | Snapshot testing |
| `rstest` | 0.26 | Parameterized tests |

## Dependencies from influxdb3_core

The project depends on foundational crates from the `influxdb3_core` repository:

```toml
# Git source
git = "https://github.com/influxdata/influxdb3_core"
rev = "c3d5e8f08c2a56328cb03afe2c32e7770047a4f1"
```

### Core Crates

| Crate | Purpose |
|-------|---------|
| `datafusion_util` | DataFusion utilities |
| `iox_query` | Query interfaces |
| `iox_query_influxql` | InfluxQL planning |
| `iox_http` | HTTP utilities |
| `iox_http_util` | HTTP response helpers |
| `schema` | Schema definitions |
| `service_grpc_flight` | Flight SQL service |
| `parquet_file` | Parquet operations |
| `influxdb-line-protocol` | Line protocol parsing |
| `influxdb_influxql_parser` | InfluxQL parsing |
| `observability_deps` | Tracing setup |
| `panic_logging` | Panic handling |
| `trace` | Tracing utilities |
| `trace_http` | HTTP tracing |
| `tracker` | Task tracking |
| `wal_inspect` | WAL inspection |
| `test_helpers` | Test utilities |
| `arrow_util` | Arrow utilities |
| `metric` | Metrics utilities |
| `executor` | Query executor |
| `authz` | Authorization |
| `clap_blocks` | CLI blocks |
| `influxdb_influxql_parser` | InfluxQL parser |

## Dependency Flow Analysis

### Write Path Dependencies

```
HTTP Request
    ↓
hyper → tower (middleware)
    ↓
influxdb3_server
    ↓
influxdb-line-protocol (parsing)
    ↓
influxdb3_write
    ↓
influxdb3_wal → bitcode (serialization)
    ↓
object_store → AWS SDK / Azure SDK / GCP SDK
    ↓
parquet (file format)
```

### Query Path Dependencies

```
SQL Query
    ↓
datafusion (parsing, planning)
    ↓
arrow (execution)
    ↓
parquet (file reading)
    ↓
object_store (storage access)
    ↓
arrow-flight (result streaming)
```

### Plugin Path Dependencies

```
Python Plugin
    ↓
pyo3 (Python embedding)
    ↓
influxdb3_py_api
    ↓
influxdb3_processing_engine
    ↓
influxdb3_write (data access)
```

## Version Compatibility Matrix

| Component | Min Version | Current | Notes |
|-----------|-------------|---------|-------|
| Rust | 1.91.0 | 1.91.0 | Required for edition 2024 |
| Arrow | 55.0.0 | 55.2.0 | Major version locked |
| DataFusion | 49 | 49 | Custom fork |
| Tokio | 1.0 | 1.45 | Stable API |
| Hyper | 1.0 | 1.0 | Major version 1.x |
| Tonic | 0.12 | 0.12.3 | Pre-1.0 |

## Upgrade Considerations

### High-Risk Upgrades
- **Arrow/Parquet/DataFusion** - Tightly coupled, upgrade together
- **Tokio** - Core runtime, extensive testing required
- **Hyper/Tonic** - API changes possible

### Low-Risk Upgrades
- **serde** - Stable API
- **clap** - Well-tested migrations
- **tracing** - Backward compatible

### Blocked Upgrades
- **sysinfo** - Waiting for upstream bug fix (pinned <0.38)
- **DataFusion** - Using custom fork with InfluxDB optimizations

## Circular Dependency Prevention

The `influxdb3_internal_api` crate exists to break circular dependencies:

```
Without internal_api:
  write ←→ query (circular!)

With internal_api:
  write → internal_api ← query (no cycle)
```

This pattern allows:
- `influxdb3_write` to define implementations
- `influxdb3_query_executor` to use traits
- Both depend on shared `internal_api` traits
