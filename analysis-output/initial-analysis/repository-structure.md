# InfluxDB 3 Core - Repository Structure

> **Analysis Commit:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`

## Root Directory Layout

```
influxdb/
├── influxdb3/                    # Main binary crate - CLI and entry point
├── influxdb3_server/             # HTTP/gRPC server implementation
├── influxdb3_write/              # Write path, buffering, persistence
├── influxdb3_query_executor/     # Query planning and execution
├── influxdb3_catalog/            # Schema and metadata management
├── influxdb3_cache/              # Caching implementations
├── influxdb3_processing_engine/  # Embedded Python plugin system
├── influxdb3_authz/              # Authentication and authorization
├── influxdb3_wal/                # Write-Ahead Log
├── influxdb3_telemetry/          # Metrics and telemetry
├── influxdb3_system_tables/      # System metadata tables
├── influxdb3_internal_api/       # Internal trait definitions
├── influxdb3_py_api/             # Python API bindings (PyO3)
├── influxdb3_id/                 # Strongly-typed ID types
├── influxdb3_client/             # HTTP client library
├── influxdb3_shutdown/           # Graceful shutdown coordination
├── influxdb3_clap_blocks/        # CLI argument helpers
├── influxdb3_sys_events/         # System event store
├── influxdb3_process/            # Build and version information
├── influxdb3_types/              # Common HTTP types
├── influxdb3_test_helpers/       # Testing utilities
├── iox_query_influxql_rewrite/   # InfluxQL query rewriting
├── object_store_utils/           # Object store utilities
├── influxdb3_load_generator/     # Load testing tool
├── .github/                      # GitHub workflows and templates
├── .circleci/                    # CircleCI CI/CD configuration
├── docker/                       # Docker build files
├── assets/                       # Logos and assets
├── Cargo.toml                    # Workspace configuration
├── Cargo.lock                    # Dependency lock file
├── CONTRIBUTING.md               # Contribution guidelines
├── LICENSE-MIT                   # MIT License
├── LICENSE-APACHE                # Apache 2.0 License
└── README.md                     # Project readme
```

## Crate Descriptions

### Core Application Crates

#### `influxdb3/` - Main Binary
**Purpose:** Application entry point, CLI commands, startup orchestration

```
influxdb3/
├── src/
│   ├── main.rs                   # Binary entry point
│   ├── lib.rs                    # Library entry (startup function)
│   └── commands/                 # CLI subcommands
│       ├── serve.rs              # Server command (main functionality)
│       ├── query.rs              # Query execution command
│       ├── write.rs              # Write data command
│       ├── create/               # Create resources (db, table, token, etc.)
│       ├── delete/               # Delete resources
│       ├── show/                 # List resources
│       ├── enable.rs             # Enable triggers
│       ├── disable.rs            # Disable triggers
│       ├── update.rs             # Update configuration
│       ├── install.rs            # Install Python packages
│       └── test/                 # Test plugins and triggers
└── tests/                        # Integration tests
    ├── server/                   # Server integration tests
    └── cli/                      # CLI command tests
```

#### `influxdb3_server/` - HTTP/gRPC Server
**Purpose:** Request handling, routing, response formatting

```
influxdb3_server/
└── src/
    ├── lib.rs                    # Server lifecycle, TLS setup
    ├── http.rs                   # HTTP endpoint handlers (2800+ lines)
    ├── grpc.rs                   # gRPC Flight SQL server
    ├── all_paths.rs              # API route constants
    └── unified_service/          # Request routing middleware
```

**Key Endpoints:**
- `/write`, `/api/v2/write`, `/api/v3/write_lp` - Write APIs
- `/api/v3/query_sql`, `/api/v3/query_influxql` - Query APIs
- `/api/v3/configure/*` - Configuration APIs
- `/health`, `/ping`, `/metrics` - Health and monitoring

#### `influxdb3_write/` - Write Path
**Purpose:** Data ingestion, buffering, persistence to Parquet

```
influxdb3_write/
└── src/
    ├── lib.rs                    # Core traits (WriteBuffer, Bufferer)
    ├── write_buffer/
    │   ├── mod.rs                # WriteBufferImpl
    │   ├── validator.rs          # Line protocol validation
    │   ├── table_buffer.rs       # In-memory table storage
    │   ├── queryable_buffer.rs   # Query-accessible buffer
    │   └── persisted_files.rs    # Parquet file tracking
    ├── persister.rs              # Parquet serialization
    ├── deleter.rs                # Data deletion
    ├── chunk.rs                  # Chunk abstractions
    ├── paths.rs                  # Object storage paths
    └── retention_period_handler.rs  # Retention enforcement
```

#### `influxdb3_query_executor/` - Query Execution
**Purpose:** SQL/InfluxQL planning and execution via DataFusion

```
influxdb3_query_executor/
└── src/
    ├── lib.rs                    # QueryExecutorImpl
    └── query_planner.rs          # Plan generation
```

### Infrastructure Crates

#### `influxdb3_catalog/` - Metadata Management
**Purpose:** Schema definitions, database/table metadata, versioning

```
influxdb3_catalog/
└── src/
    ├── lib.rs                    # Catalog entry point
    ├── catalog/                  # Catalog implementation
    │   ├── catalog.rs            # Main struct
    │   └── versions/             # Schema versions (v1, v2, v3)
    ├── log/                      # Catalog operation logs
    ├── snapshot/                 # Catalog snapshots
    ├── serialize/                # Serialization logic
    │   └── versions/             # Format versions
    ├── object_store/             # Persistence layer
    └── channel/                  # Change notifications
```

#### `influxdb3_wal/` - Write-Ahead Log
**Purpose:** Durability layer, crash recovery

```
influxdb3_wal/
└── src/
    ├── lib.rs                    # WAL trait and core types
    ├── object_store.rs           # Object storage WAL
    ├── serialize.rs              # Binary serialization
    ├── snapshot_tracker.rs       # Snapshot coordination
    └── create.rs                 # WAL creation
```

#### `influxdb3_cache/` - Caching
**Purpose:** Query acceleration caches

```
influxdb3_cache/
└── src/
    ├── distinct_cache/           # Distinct value caching
    ├── last_cache/               # Last-N-value caching
    ├── parquet_cache/            # Parquet file caching
    └── test_helpers.rs           # Test utilities
```

### Support Crates

#### `influxdb3_processing_engine/` - Plugin System
**Purpose:** Embedded Python VM for triggers and plugins

```
influxdb3_processing_engine/
└── src/
    ├── lib.rs                    # Plugin management
    ├── plugins.rs                # Plugin file handling
    ├── virtualenv.rs             # Python venv setup
    ├── environment.rs            # Environment manager
    └── manager.rs                # Manager trait
```

#### `influxdb3_authz/` - Authentication
**Purpose:** Token-based auth, authorization policies

```
influxdb3_authz/
└── src/
    ├── lib.rs                    # AuthProvider trait
    └── token.rs                  # Token handling
```

#### `influxdb3_system_tables/` - System Tables
**Purpose:** Queryable system metadata

```
influxdb3_system_tables/
└── src/
    ├── lib.rs                    # System schema provider
    ├── databases.rs              # system.databases
    ├── tables.rs                 # system.tables
    ├── tokens.rs                 # system.tokens
    ├── parquet_files.rs          # system.parquet_files
    ├── queries.rs                # system.queries
    ├── distinct_caches.rs        # system.distinct_caches
    ├── last_caches.rs            # system.last_caches
    ├── plugins.rs                # system.plugins
    └── nodes.rs                  # system.nodes
```

### Utility Crates

| Crate | Purpose |
|-------|---------|
| `influxdb3_id/` | Strongly-typed ID wrappers (DbId, TableId, etc.) |
| `influxdb3_types/` | Common HTTP request/response types |
| `influxdb3_client/` | HTTP client for CLI commands |
| `influxdb3_shutdown/` | Graceful shutdown signaling |
| `influxdb3_clap_blocks/` | Reusable CLI argument blocks |
| `influxdb3_process/` | Build metadata and version info |
| `influxdb3_telemetry/` | Metrics collection |
| `influxdb3_sys_events/` | System event tracking |
| `influxdb3_py_api/` | Python bindings via PyO3 |
| `influxdb3_internal_api/` | Internal traits (avoiding circular deps) |
| `influxdb3_test_helpers/` | Testing utilities |
| `object_store_utils/` | Object store retry logic |
| `iox_query_influxql_rewrite/` | InfluxQL to SQL rewriting |
| `influxdb3_load_generator/` | Load testing tool |

## Configuration Files

### Build Configuration

| File | Purpose |
|------|---------|
| `Cargo.toml` | Workspace definition, shared dependencies |
| `Cargo.lock` | Locked dependency versions |
| `rust-toolchain.toml` | Rust version specification |
| `.cargo/config.toml` | Cargo build configuration |

### CI/CD Configuration

| File | Purpose |
|------|---------|
| `.circleci/config.yml` | CircleCI pipeline definition |
| `.github/workflows/` | GitHub Actions workflows |
| `.github/CODEOWNERS` | Code ownership |
| `.github/dependabot.yml` | Dependency updates |

### Docker Configuration

| File | Purpose |
|------|---------|
| `docker/Dockerfile` | Main build Dockerfile |
| `docker/docker-compose.yml` | Development compose file |

## External Dependencies (from influxdb3_core)

The project depends on an external repository (`influxdb3_core`) providing foundational crates:

```toml
# From Cargo.toml workspace dependencies
datafusion_util = { git = "https://github.com/influxdata/influxdb3_core", ... }
iox_query = { git = "https://github.com/influxdata/influxdb3_core", ... }
iox_http = { git = "https://github.com/influxdata/influxdb3_core", ... }
schema = { git = "https://github.com/influxdata/influxdb3_core", ... }
service_grpc_flight = { git = "https://github.com/influxdata/influxdb3_core", ... }
parquet_file = { git = "https://github.com/influxdata/influxdb3_core", ... }
# ... 20+ more crates
```

## File Organization Patterns

### Source Files
- Main logic in `lib.rs` for library crates
- Submodules for specific functionality
- `mod.rs` for module directories

### Test Files
- Unit tests inline with `#[cfg(test)]` modules
- Integration tests in `tests/` directories
- Test helpers in dedicated crates

### Documentation
- `README.md` at crate roots
- `CONTRIBUTING.md` for contribution guidelines
- Inline documentation with `///` doc comments
