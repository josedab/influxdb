# Deep Dive: Query Execution in InfluxDB 3 Core

> **Analysis Commit:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`
> **Reading Time:** ~11 minutes

## What You'll Learn

- How SQL and InfluxQL queries are processed through DataFusion
- Time-based chunk pruning and query optimization
- The difference between querying buffered vs. persisted data
- Memory management and concurrency control during queries
- Performance tuning for query workloads

## Introduction

Querying in InfluxDB 3 Core is where the Arrow ecosystem really shines. Rather than building a custom query engine, InfluxDB 3 leverages Apache DataFusion—a blazing-fast SQL query engine built on Arrow. This gives you SQL semantics with time series optimizations.

Let's trace a query from HTTP request to streamed results.

## Query Architecture Overview

```
SQL Query → Parse → Plan → Optimize → Execute → Stream
    │         │       │        │          │        │
DataFusion  InfluxDB  DataFusion  Arrow   Arrow    Arrow
                      Time Pruning
```

The query executor lives in [`influxdb3_query_executor/src/lib.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_query_executor/src/lib.rs):

```rust
pub struct QueryExecutorImpl {
    catalog: Arc<Catalog>,
    write_buffer: Arc<dyn WriteBuffer>,
    exec: Arc<Executor>,               // DataFusion executor
    datafusion_config: Arc<HashMap<String, String>>,
    query_log: Arc<QueryLog>,
    query_execution_semaphore: Arc<Semaphore>,
}
```

## Stage 1: Query Reception

Queries enter through HTTP endpoints in `http.rs`:

```rust
// SQL Query API
async fn query_sql(&self, req: Request<Body>) -> Result<Response<Body>> {
    let params: QueryParams = extract_params(&req)?;

    // Execute query
    let stream = self.query_executor
        .query_sql(&params.database, &params.query, params.params)
        .await?;

    // Format response (JSON, CSV, Parquet, Pretty)
    format_response(stream, params.format).await
}

// InfluxQL Query API
async fn query_influxql(&self, req: Request<Body>) -> Result<Response<Body>> {
    let params = extract_params(&req)?;

    let stream = self.query_executor
        .query_influxql(&params.database, &params.query, params.params)
        .await?;

    format_response(stream, params.format).await
}
```

## Stage 2: Query Planning

The query planner converts SQL/InfluxQL to DataFusion logical plans. In [`influxdb3_query_executor/src/query_planner.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_query_executor/src/query_planner.rs):

### SQL Planning

```rust
pub struct SqlQueryPlanner {
    ctx: IOxSessionContext,
}

impl SqlQueryPlanner {
    pub async fn query(&self, database: &str, sql: &str) -> Result<LogicalPlan> {
        // Parse SQL using DataFusion's parser
        let statement = self.ctx.sql_to_statement(sql)?;

        // Apply parameter substitution
        let statement = self.apply_params(statement, params)?;

        // Convert to logical plan
        let plan = self.ctx.statement_to_plan(statement).await?;

        Ok(plan)
    }
}
```

### InfluxQL Planning

InfluxQL requires additional conversion:

```rust
pub struct InfluxQLQueryPlanner {
    ctx: IOxSessionContext,
}

impl InfluxQLQueryPlanner {
    pub async fn query(&self, database: &str, influxql: &str) -> Result<LogicalPlan> {
        // Parse InfluxQL
        let statement = influxdb_influxql_parser::parse(influxql)?;

        // Convert to DataFusion logical plan
        // This handles InfluxQL-specific features like:
        // - GROUP BY time()
        // - fill()
        // - derivative()
        let plan = self.statement_to_plan(statement).await?;

        Ok(plan)
    }
}
```

**Key Difference:** InfluxQL has time series-specific features that get translated to equivalent SQL operations.

## Stage 3: Time Bound Analysis

One of InfluxDB 3's most important optimizations is time-based chunk pruning. The `ChunkFilter` analyzes query predicates to extract time bounds:

```rust
// From influxdb3_write/src/lib.rs
pub struct ChunkFilter<'a> {
    pub time_lower_bound_ns: Option<i64>,
    pub time_upper_bound_ns: Option<i64>,
    filters: &'a [Expr],
}

impl<'a> ChunkFilter<'a> {
    pub fn new(filters: &'a [Expr]) -> Self {
        let mut filter = Self {
            time_lower_bound_ns: None,
            time_upper_bound_ns: None,
            filters,
        };

        // Analyze expressions to find time bounds
        for expr in filters {
            filter.analyze_expr(expr);
        }

        filter
    }

    fn analyze_expr(&mut self, expr: &Expr) {
        // Extract time predicates
        // WHERE time > '2025-01-01' AND time < '2025-01-02'
        //       ↓                         ↓
        // time_lower_bound_ns      time_upper_bound_ns

        match expr {
            Expr::BinaryExpr { left, op, right } => {
                if is_time_column(left) {
                    match op {
                        Operator::Gt | Operator::GtEq => {
                            self.time_lower_bound_ns = Some(extract_timestamp(right));
                        }
                        Operator::Lt | Operator::LtEq => {
                            self.time_upper_bound_ns = Some(extract_timestamp(right));
                        }
                        _ => {}
                    }
                }
            }
            Expr::Between { .. } => { /* Handle BETWEEN */ }
            _ => {}
        }
    }
}
```

**Why this matters:** If your query is `WHERE time > now() - 1h`, InfluxDB only reads chunks that overlap with the last hour—potentially skipping gigabytes of data.

## Stage 4: Chunk Collection

With time bounds determined, the query engine collects relevant chunks from both the buffer and persisted files:

```rust
// From influxdb3_write/src/write_buffer/queryable_buffer.rs
impl ChunkContainer for QueryableBuffer {
    fn get_table_chunks(
        &self,
        db_id: DbId,
        table_id: TableId,
        filter: &ChunkFilter,
        projection: Option<&Vec<usize>>,
    ) -> Result<Vec<Arc<dyn QueryChunk>>> {
        let mut chunks = Vec::new();

        // Get buffer chunks
        let buffer_chunks = self.get_buffer_chunks(db_id, table_id, filter)?;
        chunks.extend(buffer_chunks);

        // Get Parquet chunks
        let parquet_chunks = self.get_parquet_chunks(db_id, table_id, filter)?;
        chunks.extend(parquet_chunks);

        // Apply file limit
        if chunks.len() > self.query_file_limit {
            return Err(Error::TooManyFiles {
                count: chunks.len(),
                limit: self.query_file_limit,
            });
        }

        Ok(chunks)
    }
}
```

### Buffer Chunks

Buffer chunks are fast—they're already in memory as Arrow RecordBatches:

```rust
fn get_buffer_chunks(&self, ...) -> Vec<BufferChunk> {
    let state = self.state.read();

    let table_buffer = state
        .db_to_table
        .get(&db_id)?
        .get(&table_id)?;

    // Filter chunks by time
    table_buffer.chunks
        .range(filter.time_lower_bound_ns..filter.time_upper_bound_ns)
        .map(|(_, chunk)| BufferChunk::from(chunk))
        .collect()
}
```

### Parquet Chunks

Parquet chunks require more work—they're lazy-loaded from object storage:

```rust
fn get_parquet_chunks(&self, ...) -> Vec<ParquetChunk> {
    let persisted_files = self.persisted_files.read();

    // Filter files by time range
    persisted_files
        .files_for_table(db_id, table_id)
        .filter(|file| {
            // Skip files outside time range
            file.max_time >= filter.time_lower_bound_ns.unwrap_or(i64::MIN)
                && file.min_time <= filter.time_upper_bound_ns.unwrap_or(i64::MAX)
        })
        .map(|file| {
            ParquetChunk::new(
                file.path.clone(),
                file.size_bytes,
                self.object_store.clone(),
            )
        })
        .collect()
}
```

**Important:** Parquet files are not read at this stage—only metadata is collected. Actual I/O happens during execution.

## Stage 5: Physical Plan Creation

DataFusion optimizes and converts the logical plan to a physical plan:

```rust
// From lib.rs
async fn create_physical_plan(&self, logical_plan: LogicalPlan) -> Result<Arc<dyn ExecutionPlan>> {
    // DataFusion optimization passes:
    // 1. Predicate pushdown
    // 2. Projection pushdown
    // 3. Filter optimization
    // 4. Join reordering

    let physical_plan = self.ctx.create_physical_plan(&logical_plan).await?;

    Ok(physical_plan)
}
```

**Optimization examples:**

```sql
-- Predicate pushdown: filter applied during Parquet read
SELECT * FROM cpu WHERE time > '2025-01-01' AND host = 'server1'

-- Projection pushdown: only requested columns read
SELECT time, value FROM cpu  -- doesn't read 'host' column

-- Aggregation pushdown: aggregates computed during scan
SELECT host, AVG(value) FROM cpu GROUP BY host
```

## Stage 6: Execution

The physical plan is executed using DataFusion's parallel execution engine:

```rust
// From lib.rs
pub async fn query_sql(
    &self,
    database: &str,
    sql: &str,
    params: StatementParams,
) -> Result<SendableRecordBatchStream> {
    // Acquire execution semaphore (concurrency control)
    let _permit = self.query_execution_semaphore.acquire().await?;

    // Log query start
    let query_id = self.query_log.log_start(database, sql);

    // Create plan
    let plan = self.planner.query(database, sql, params).await?;
    let physical_plan = self.create_physical_plan(plan).await?;

    // Execute
    let stream = self.ctx.execute_stream(physical_plan).await?;

    // Log completion
    self.query_log.log_complete(query_id);

    Ok(stream)
}
```

### Parallel Execution

DataFusion executes queries in parallel across multiple threads:

```
┌─────────────────────────────────────┐
│         AggregateExec               │
└─────────────┬───────────────────────┘
              │
    ┌─────────┴─────────┐
    │                   │
┌───┴───┐           ┌───┴───┐
│Partition 0│       │Partition 1│
└───┬───┘           └───┬───┘
    │                   │
┌───┴───┐           ┌───┴───┐
│ParquetExec│       │ParquetExec│
└───────┘           └───────┘
```

The number of partitions is based on:
- Available CPU cores
- Number of files
- DataFusion configuration

## Stage 7: Result Streaming

Results are streamed as Arrow RecordBatches:

```rust
// RecordBatch is the Arrow in-memory format
pub type SendableRecordBatchStream = Pin<Box<dyn Stream<Item = Result<RecordBatch>> + Send>>;

// Example RecordBatch:
// ┌─────────────────┬─────────────┬───────┐
// │ time            │ host        │ value │
// ├─────────────────┼─────────────┼───────┤
// │ 2025-01-15 14:00│ server1     │ 0.64  │
// │ 2025-01-15 14:01│ server1     │ 0.71  │
// │ 2025-01-15 14:00│ server2     │ 0.45  │
// └─────────────────┴─────────────┴───────┘
```

The HTTP layer then formats these batches according to the requested format:

```rust
// From http.rs
async fn format_response(
    stream: SendableRecordBatchStream,
    format: QueryFormat,
) -> Result<Response<Body>> {
    match format {
        QueryFormat::Json => {
            let rows = stream_to_json(stream).await?;
            Ok(Response::new(Body::from(rows)))
        }
        QueryFormat::Csv => {
            let csv = stream_to_csv(stream).await?;
            Ok(Response::new(Body::from(csv)))
        }
        QueryFormat::Parquet => {
            let bytes = stream_to_parquet(stream).await?;
            Ok(Response::new(Body::from(bytes)))
        }
        QueryFormat::Pretty => {
            let table = stream_to_pretty_table(stream).await?;
            Ok(Response::new(Body::from(table)))
        }
    }
}
```

## Cache Acceleration

InfluxDB 3 includes specialized caches for common query patterns:

### Last Cache

For queries like "get the latest value for each host":

```rust
// Query: SELECT LAST(value) FROM cpu GROUP BY host
// Instead of scanning all data, use the cache

impl LastCacheProvider {
    fn get_last_values(
        &self,
        table_id: TableId,
        key_columns: &[String],  // e.g., ["host"]
        value_columns: &[String], // e.g., ["value"]
    ) -> Option<RecordBatch> {
        let cache = self.caches.get(&table_id)?;
        cache.get_last_n(key_columns, value_columns, 1)
    }
}
```

### Distinct Cache

For queries like "list all unique hosts":

```rust
// Query: SELECT DISTINCT host FROM cpu
// Use cache instead of full scan

impl DistinctCacheProvider {
    fn get_distinct_values(
        &self,
        table_id: TableId,
        column: &str,
    ) -> Option<Vec<String>> {
        let cache = self.caches.get(&table_id)?;
        cache.distinct_values(column)
    }
}
```

## Query File Limit

To prevent runaway queries, InfluxDB 3 limits the number of Parquet files per query:

```rust
// Default: 432 files
// At 10-minute partitions, this is ~3 days

if chunks.len() > self.query_file_limit {
    return Err(Error::TooManyFiles {
        count: chunks.len(),
        limit: self.query_file_limit,
    });
}
```

**Rationale:** With 10-minute Gen1Duration, 432 files = 72 hours. This prevents queries without time bounds from scanning unbounded data.

## Memory Management

Queries are memory-bounded through several mechanisms:

### 1. Execution Semaphore

```rust
// Limit concurrent queries
let semaphore = Arc::new(Semaphore::new(num_cpus));

// Acquire before executing
let _permit = semaphore.acquire().await?;
```

### 2. DataFusion Memory Pool

```rust
// Configure per-query memory limit
let config = SessionConfig::new()
    .with_target_partitions(num_cpus)
    .with_batch_size(8192);
```

### 3. Streaming Results

Results are streamed rather than materialized:

```rust
// Good: stream results
let stream = ctx.execute_stream(plan).await?;

// Bad: materialize everything in memory
let batches = ctx.collect(plan).await?;  // Avoid for large results
```

## Performance Characteristics

### Latency Breakdown

| Stage | Typical Latency | Notes |
|-------|----------------|-------|
| Parse SQL | 100-500 µs | CPU-bound |
| Plan & optimize | 1-10 ms | Depends on complexity |
| Collect chunks | 1-5 ms | Metadata only |
| Buffer scan | 1-10 ms | Memory speed |
| Parquet scan | 10-500 ms | Object store I/O |
| Aggregation | 1-100 ms | CPU-bound |

### Factors Affecting Performance

1. **Time range**: Narrower = fewer chunks = faster
2. **Selectivity**: More selective filters = less data
3. **Projection**: Fewer columns = less I/O
4. **Aggregation**: Pushdown reduces data transfer
5. **File count**: More files = more metadata overhead

## Query Optimization Tips

### 1. Always Include Time Bounds

```sql
-- Good: specific time range
SELECT * FROM cpu WHERE time > now() - 1h

-- Bad: unbounded (hits file limit)
SELECT * FROM cpu
```

### 2. Push Down Predicates

```sql
-- Good: filter in WHERE (pushed to Parquet)
SELECT * FROM cpu WHERE host = 'server1' AND time > now() - 1h

-- Less efficient: filter in application
SELECT * FROM cpu WHERE time > now() - 1h
-- Then filter in code
```

### 3. Project Only Needed Columns

```sql
-- Good: specific columns
SELECT time, value FROM cpu WHERE time > now() - 1h

-- Less efficient: all columns
SELECT * FROM cpu WHERE time > now() - 1h
```

### 4. Use Appropriate Aggregations

```sql
-- Good: aggregate in database
SELECT host, AVG(value) FROM cpu
WHERE time > now() - 1h
GROUP BY host

-- Less efficient: aggregate in application
SELECT * FROM cpu WHERE time > now() - 1h
-- Then aggregate in code
```

## Troubleshooting Queries

### Query Too Slow?

1. Check time bounds—add `WHERE time > ...`
2. Check selectivity—add more filters
3. Check projection—remove unused columns
4. Check `system.queries` for similar patterns

### File Limit Exceeded?

1. Narrow time range
2. Increase `--query-file-limit` (carefully)
3. Consider data aggregation/downsampling

### Out of Memory?

1. Stream results instead of collecting
2. Reduce concurrent queries
3. Add time bounds to reduce data volume

## Key Takeaways

1. **DataFusion powers everything**: SQL semantics with Arrow performance
2. **Time bounds are critical**: They enable chunk pruning
3. **Chunks are the unit of parallelism**: More chunks = more parallel execution
4. **Buffer queries are fast**: In-memory Arrow data
5. **Parquet queries are I/O bound**: Object store latency dominates
6. **Caches accelerate common patterns**: Last values and distinct values

## Next Steps

In the next post, we'll explore patterns and practices:
- Rust patterns used throughout the codebase
- Error handling strategies
- Testing approaches
- Code organization principles

---

**Further Reading:**
- [Apache DataFusion](https://datafusion.apache.org/)
- [Arrow Columnar Format](https://arrow.apache.org/docs/format/Columnar.html)
- [Parquet Predicate Pushdown](https://parquet.apache.org/docs/file-format/data-pages/encodings/)
