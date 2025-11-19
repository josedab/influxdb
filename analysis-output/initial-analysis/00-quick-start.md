# InfluxDB 3 Core - Quick Start Analysis Guide

> **Analysis Commit:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`
> **Analysis Date:** 2025-11-19
> **Codebase Version:** 3.7.0-nightly

## Executive Summary

InfluxDB 3 Core is a high-performance time series database written in Rust, featuring a **hybrid storage architecture** with in-memory buffering, Write-Ahead Log (WAL), and columnar Parquet storage on cloud object stores.

### Key Numbers

| Metric | Value |
|--------|-------|
| Total Lines of Code | ~107,000 Rust |
| Workspace Crates | 24 internal + 30+ external |
| External Dependencies | 644+ transitive |
| Test Files | 86+ test modules |
| HTTP API Endpoints | 40+ |

### Architecture at a Glance

```
┌─────────────────────────────────────────────────────────┐
│                    CLI / HTTP / gRPC                     │
├─────────────────────────────────────────────────────────┤
│  influxdb3_server (API Layer)                           │
├──────────────┬──────────────┬───────────────────────────┤
│ Query Exec   │ Write Buffer │ Processing Engine         │
│ (DataFusion) │ (In-Memory)  │ (Embedded Python)         │
├──────────────┴──────────────┴───────────────────────────┤
│  Catalog │ WAL │ Caches (Last/Distinct) │ Auth          │
├─────────────────────────────────────────────────────────┤
│  Object Storage (S3/GCS/Azure/Local)                    │
└─────────────────────────────────────────────────────────┘
```

### Critical Design Decisions

1. **Diskless Architecture** - All persistence via object storage (S3, GCS, Azure)
2. **Arrow/DataFusion Query Engine** - Columnar processing with SQL support
3. **Embedded Python VM** - PyO3-based plugin system for triggers
4. **Multi-Protocol Support** - InfluxDB 1.x, 2.x, and 3.x APIs simultaneously
5. **Trait-Based Abstractions** - Extensive use of Rust traits for testability

### Technology Stack

| Category | Technology |
|----------|------------|
| Language | Rust 2024 Edition |
| Async Runtime | Tokio 1.45 |
| Query Engine | DataFusion 49 (Apache Arrow 55) |
| Storage Format | Apache Parquet |
| HTTP Server | Hyper 1.0 |
| gRPC | Tonic 0.12 |
| Embedded Scripting | PyO3 (Python 3.13) |
| Memory Allocator | jemalloc |

## Where to Start

### Understanding the Codebase

1. **Entry Point**: Start at [`influxdb3/src/main.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3/src/main.rs)
2. **Server Setup**: [`influxdb3/src/commands/serve.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3/src/commands/serve.rs)
3. **HTTP Handlers**: [`influxdb3_server/src/http.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_server/src/http.rs)
4. **Write Path**: [`influxdb3_write/src/write_buffer/mod.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_write/src/write_buffer/mod.rs)
5. **Query Execution**: [`influxdb3_query_executor/src/lib.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_query_executor/src/lib.rs)

### Key Abstractions to Learn

- **`WriteBuffer` trait** - Core interface for data ingestion
- **`Wal` trait** - Write-ahead log operations
- **`Catalog`** - Schema and metadata management
- **`QueryExecutor`** - SQL/InfluxQL execution
- **`ChunkContainer`** - Data chunk abstraction for queries

### Running the Project

```bash
# Development build
cargo build

# Run with local storage
cargo run -- serve --object-store file --data-dir ./data

# Run tests
cargo nextest run --workspace

# Format and lint
cargo fmt --all
cargo clippy --all-targets --workspace -- -D warnings
```

## Strengths Identified

1. **Excellent Rust Patterns** - Proper use of ownership, lifetimes, and traits
2. **Comprehensive Testing** - Unit, integration, and CLI tests
3. **Modern Dependencies** - Arrow ecosystem, Tokio async, no deprecated crates
4. **Clear Module Boundaries** - Well-defined crate responsibilities
5. **Production Security** - Pure Rust crypto (rustls), no OpenSSL dependency

## Areas for Improvement

1. **Documentation** - Limited inline documentation and architecture docs
2. **Test Coverage Metrics** - No coverage tracking in CI
3. **Complex Query Planner** - High cyclomatic complexity in some modules
4. **Large File Sizes** - Some files exceed 2000+ lines

## Next Steps

1. Read **[repository-structure.md](./repository-structure.md)** for directory layout
2. Review **[metrics-summary.md](./metrics-summary.md)** for detailed metrics
3. Explore **[dependency-graph.md](./dependency-graph.md)** for dependency analysis
4. Check **[terminology-glossary.md](./terminology-glossary.md)** for project-specific terms

## Related Documents

- **Blog Series**: [`../blog-series/00-series-outline.md`](../blog-series/00-series-outline.md)
- **RFCs**: [`../rfcs/00-prioritization-matrix.md`](../rfcs/00-prioritization-matrix.md)
- **Diagrams**: [`../diagrams/`](../diagrams/)
