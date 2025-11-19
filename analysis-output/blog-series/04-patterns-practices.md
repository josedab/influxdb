# Patterns and Practices in InfluxDB 3 Core

> **Analysis Commit:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`
> **Reading Time:** ~10 minutes

## What You'll Learn

- Key Rust patterns used throughout the codebase
- Error handling strategies and custom error types
- Testing approaches at different levels
- Code organization and module boundaries
- Best practices for contributing

## Introduction

InfluxDB 3 Core is an excellent example of modern, production-grade Rust. The codebase demonstrates thoughtful application of Rust idioms, careful error handling, and comprehensive testing. Whether you're contributing to InfluxDB or building your own systems, these patterns are worth studying.

Let's explore the patterns that make this codebase maintainable and extensible.

## Trait-Based Abstraction

The most pervasive pattern in InfluxDB 3 is trait-based design. Nearly every major component is defined as a trait first.

### The Pattern

```rust
// Define behavior as a trait
pub trait WriteBuffer: Send + Sync + 'static {
    fn write_lp(&self, ...) -> Result<WriteResult>;
    fn catalog(&self) -> Arc<Catalog>;
}

// Implement for concrete types
pub struct WriteBufferImpl { ... }

impl WriteBuffer for WriteBufferImpl {
    fn write_lp(&self, ...) -> Result<WriteResult> { ... }
    fn catalog(&self) -> Arc<Catalog> { ... }
}
```

### Why It's Used

1. **Testability**: Mock implementations for unit tests
2. **Flexibility**: Swap implementations without changing callers
3. **Documentation**: Traits document the interface contract

### Real Example

From [`influxdb3_write/src/lib.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_write/src/lib.rs):

```rust
pub trait WriteBuffer:
    Bufferer
    + ChunkContainer
    + DistinctCacheManager
    + LastCacheManager
    + ParquetCacheManager
{
    // Combines multiple capabilities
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

    fn catalog(&self) -> Arc<Catalog>;
    fn wal(&self) -> Arc<dyn Wal>;
    fn parquet_files(&self, db_id: DbId, table_id: TableId) -> Vec<ParquetFile>;
}
```

## Arc Sharing Pattern

Expensive-to-clone data structures are wrapped in `Arc` (Atomically Reference Counted) for efficient sharing.

### The Pattern

```rust
pub struct QueryExecutorImpl {
    catalog: Arc<Catalog>,           // Shared catalog
    write_buffer: Arc<dyn WriteBuffer>,  // Trait object
    exec: Arc<Executor>,
}

impl QueryExecutorImpl {
    pub fn new(
        catalog: Arc<Catalog>,
        write_buffer: Arc<dyn WriteBuffer>,
    ) -> Self {
        Self { catalog, write_buffer, ... }
    }
}
```

### When to Use Arc

- **Large data structures** that are expensive to clone
- **Shared state** accessed from multiple tasks
- **Trait objects** (`Arc<dyn Trait>`)
- **Thread-safe sharing** without locks

### Arc vs RwLock

```rust
// Arc alone: immutable sharing
let catalog: Arc<Catalog> = ...;

// Arc<RwLock>: mutable sharing
let buffer: Arc<RwLock<BufferState>> = ...;

// Reading
let state = buffer.read();

// Writing
let mut state = buffer.write();
```

## Async/Await Patterns

All I/O operations use async/await with Tokio.

### Basic Pattern

```rust
#[async_trait]
pub trait Wal: Send + Sync + 'static {
    async fn write_ops(&self, ops: Vec<WalOp>) -> Result<(), Error>;
    async fn flush_buffer(&self) -> Result<(), Error>;
}

impl WalObjectStore {
    pub async fn write_ops(&self, ops: Vec<WalOp>) -> Result<(), Error> {
        // Async object store operation
        self.object_store.put(&path, bytes).await?;
        Ok(())
    }
}
```

### Concurrent Operations

```rust
// Parallel execution
let (buffer_result, parquet_result) = tokio::join!(
    self.get_buffer_chunks(filter),
    self.get_parquet_chunks(filter),
);

// Racing operations
tokio::select! {
    result = operation1 => handle_result1(result),
    result = operation2 => handle_result2(result),
    _ = shutdown_signal => return Ok(()),
}
```

### Spawning Background Tasks

```rust
// Spawn a background task
let handle = tokio::spawn(async move {
    loop {
        tokio::time::sleep(flush_interval).await;
        if let Err(e) = wal.flush_buffer().await {
            error!("Flush failed: {}", e);
        }
    }
});
```

## Error Handling

InfluxDB 3 uses `thiserror` for custom error types and careful error propagation.

### Error Type Definition

```rust
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("Database not found: {name}")]
    DatabaseNotFound { name: String },

    #[error("Type mismatch for column {column}: expected {expected}, got {got}")]
    TypeMismatch {
        column: String,
        expected: DataType,
        got: DataType,
    },

    #[error("Object store error: {0}")]
    ObjectStore(#[from] object_store::Error),

    #[error("Query execution error: {0}")]
    Query(#[from] datafusion::error::DataFusionError),
}
```

### Error Propagation

```rust
// Use ? for propagation
pub async fn write_lp(&self, db: &str, lp: &str) -> Result<WriteResult, Error> {
    let validator = WriteValidator::initialize(self.catalog.clone(), db)
        .map_err(|e| Error::Validation(e))?;

    let batch = validator.parse(lp)?;  // ? propagates Error

    self.wal.write_ops(batch).await?;  // ? converts object_store::Error

    Ok(WriteResult { ... })
}
```

### Context Addition

```rust
use anyhow::Context;

// Add context to errors
let content = std::fs::read_to_string(&path)
    .with_context(|| format!("Failed to read config file: {}", path))?;
```

## Builder Pattern

Complex objects use builders for ergonomic construction.

### Example: TestServer Builder

From [`influxdb3/tests/server/mod.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3/tests/server/mod.rs):

```rust
pub struct TestConfig {
    auth_token: Option<(String, String)>,
    auth: bool,
    tls: bool,
    plugin_dir: Option<String>,
    // ...
}

impl TestConfig {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_auth(mut self) -> Self {
        self.auth = true;
        self
    }

    pub fn with_auth_token(mut self, hashed: String, raw: String) -> Self {
        self.auth_token = Some((hashed, raw));
        self
    }

    pub fn with_plugin_dir(mut self, dir: String) -> Self {
        self.plugin_dir = Some(dir);
        self
    }

    pub async fn spawn(self) -> TestServer {
        // Build and spawn server
    }
}

// Usage
let server = TestConfig::new()
    .with_auth()
    .with_plugin_dir("/path/to/plugins")
    .spawn()
    .await;
```

## Type State Pattern

Strongly-typed IDs prevent mixing incompatible identifiers.

### From influxdb3_id

```rust
// Each ID type is distinct
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DbId(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TableId(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TokenId(u32);

// Can't accidentally mix them
fn get_table(db_id: DbId, table_id: TableId) -> Table { ... }

// Compile error:
// get_table(table_id, db_id);  // Wrong order!
```

## Testing Patterns

InfluxDB 3 has a comprehensive testing strategy.

### Unit Tests (Inline)

```rust
// In the same file as the code
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_chunk_time_calculation() {
        let timestamp = 1640000000000000000;
        let chunk_time = chunk_time(timestamp, Gen1Duration::TenMinute);
        assert_eq!(chunk_time, 1639999800000000000);
    }

    #[tokio::test]
    async fn test_async_operation() {
        let result = some_async_fn().await;
        assert!(result.is_ok());
    }
}
```

### Parameterized Tests (rstest)

```rust
use rstest::rstest;

#[rstest]
#[case::empty_string("", true)]
#[case::valid_name("my_table", false)]
#[case::invalid_chars("my-table", true)]
fn test_name_validation(#[case] name: &str, #[case] should_fail: bool) {
    let result = validate_name(name);
    assert_eq!(result.is_err(), should_fail);
}
```

### Integration Tests (TestServer)

```rust
#[tokio::test]
async fn test_write_and_query() {
    // Spawn actual server
    let server = TestConfig::new().spawn().await;

    // Write data
    server.write_lp_to_db(
        "mydb",
        "cpu,host=server1 value=0.64",
        Precision::Second,
    ).await.unwrap();

    // Query data
    let result = server.api_v3_query_sql(&QueryParams {
        database: "mydb".into(),
        query: "SELECT * FROM cpu".into(),
        format: QueryFormat::Json,
    }).await;

    assert!(result.contains("server1"));
}
```

### Snapshot Tests (insta)

```rust
#[test]
fn test_serialization_format() {
    let catalog = create_test_catalog();
    let snapshot = catalog.snapshot();

    insta::assert_json_snapshot!("catalog_format", snapshot, {
        ".timestamp" => "[timestamp]",  // Redact dynamic values
    });
}
```

### Mock Objects

```rust
use mockall::automock;

#[automock]
pub trait ObjectStore {
    async fn get(&self, path: &Path) -> Result<Bytes>;
    async fn put(&self, path: &Path, bytes: Bytes) -> Result<()>;
}

#[tokio::test]
async fn test_with_mock() {
    let mut mock = MockObjectStore::new();

    mock.expect_put()
        .times(1)
        .returning(|_, _| Ok(()));

    let wal = WalObjectStore::new(Arc::new(mock));
    wal.write_ops(vec![...]).await.unwrap();
}
```

## Module Organization

The codebase follows consistent organizational patterns.

### Crate Structure

```
influxdb3_write/
├── Cargo.toml
├── src/
│   ├── lib.rs           # Public interface, re-exports
│   ├── write_buffer/    # Submodule directory
│   │   ├── mod.rs       # Module entry point
│   │   ├── validator.rs
│   │   ├── table_buffer.rs
│   │   └── queryable_buffer.rs
│   ├── persister.rs
│   └── paths.rs
```

### Module Visibility

```rust
// lib.rs - Public interface
pub mod write_buffer;  // Public module
mod internal;          // Private module

pub use write_buffer::{WriteBuffer, WriteBufferImpl};  // Re-export
pub(crate) use internal::helper;  // Crate-internal
```

### Feature Flags

```toml
# Cargo.toml
[features]
default = ["jemalloc_replacing_malloc"]
aws = ["object_store/aws"]
gcp = ["object_store/gcp"]
azure = ["object_store/azure"]
```

```rust
// Conditional compilation
#[cfg(feature = "aws")]
pub fn create_s3_store(config: &S3Config) -> Arc<dyn ObjectStore> {
    // S3-specific implementation
}
```

## Logging and Tracing

Structured logging with the `tracing` crate.

### Instrumentation

```rust
use tracing::{info, error, instrument, debug};

#[instrument(skip(self, lp), fields(db = %database))]
pub async fn write_lp(
    &self,
    database: &str,
    lp: &str,
) -> Result<WriteResult> {
    debug!("Parsing {} bytes of line protocol", lp.len());

    let result = self.do_write(lp).await;

    match &result {
        Ok(r) => info!(lines = r.line_count, "Write successful"),
        Err(e) => error!(error = %e, "Write failed"),
    }

    result
}
```

### Span Context

```rust
use tracing::Span;

async fn process_request(&self, req: Request) -> Response {
    let span = Span::current();

    // Propagate span to spawned task
    tokio::spawn(
        async move {
            // Work happens in same trace
        }
        .instrument(span)
    );
}
```

## Configuration Management

Configuration through CLI arguments with clap.

### Argument Definition

```rust
use clap::Parser;

#[derive(Debug, Parser)]
pub struct ServeConfig {
    /// Object store type
    #[clap(long, default_value = "file")]
    pub object_store: ObjectStoreType,

    /// Data directory for file-based object store
    #[clap(long)]
    pub data_dir: Option<PathBuf>,

    /// WAL flush interval in milliseconds
    #[clap(long, default_value = "10")]
    pub wal_flush_interval_ms: u64,
}
```

### Validation

```rust
impl ServeConfig {
    pub fn validate(&self) -> Result<(), Error> {
        if self.object_store == ObjectStoreType::File && self.data_dir.is_none() {
            return Err(Error::Config("data_dir required for file object store"));
        }
        Ok(())
    }
}
```

## Graceful Shutdown

Coordinated shutdown across components.

### Shutdown Signal

```rust
// From influxdb3_shutdown
pub struct ShutdownSignal {
    receiver: broadcast::Receiver<()>,
}

impl ShutdownSignal {
    pub async fn wait(&mut self) {
        let _ = self.receiver.recv().await;
    }
}
```

### Component Integration

```rust
async fn run_server(shutdown: ShutdownSignal) {
    let server = build_server().await;

    tokio::select! {
        result = server.serve() => {
            if let Err(e) = result {
                error!("Server error: {}", e);
            }
        }
        _ = shutdown.wait() => {
            info!("Shutdown signal received");
        }
    }

    // Cleanup
    server.graceful_shutdown().await;
}
```

## Key Takeaways

1. **Trait-based design** enables testing and flexibility
2. **Arc sharing** for efficient data structure access
3. **Comprehensive error types** with thiserror
4. **Multiple testing levels**: unit, integration, snapshot
5. **Structured logging** with tracing for observability
6. **Graceful shutdown** for clean resource cleanup

## Contributing Best Practices

When contributing to InfluxDB 3 Core:

1. **Follow existing patterns** - Consistency matters
2. **Add tests** - Unit tests for logic, integration tests for flows
3. **Document public APIs** - Use `///` doc comments
4. **Handle errors explicitly** - No `.unwrap()` in production code
5. **Use tracing** - Add spans and events for observability

## Next Steps

In the next post, we'll explore extension points:
- HTTP and gRPC API design
- The Python plugin system
- Integration patterns
- Building custom extensions

---

**Further Reading:**
- [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/)
- [Error Handling in Rust](https://blog.burntsushi.net/rust-error-handling/)
- [Tracing Documentation](https://docs.rs/tracing/)
