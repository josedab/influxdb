# Extending and Integrating InfluxDB 3 Core

> **Analysis Commit:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`
> **Reading Time:** ~11 minutes

## What You'll Learn

- The HTTP and gRPC API architecture
- How to use the embedded Python plugin system
- Integration patterns with external systems
- Building custom extensions and workflows

## Introduction

InfluxDB 3 Core is designed to be extended and integrated. Whether you're building dashboards, automating data processing, or integrating with existing systems, understanding the extension points is essential.

Let's explore how to extend InfluxDB 3 and integrate it into your architecture.

## API Architecture

InfluxDB 3 exposes two primary interfaces: HTTP REST and gRPC Flight SQL.

### HTTP API Overview

The HTTP API in [`influxdb3_server/src/http.rs`](https://github.com/influxdata/influxdb/blob/33d88efddebf9b45eb2d3377f92d1d82e69ed2a1/influxdb3_server/src/http.rs) provides:

**Write Endpoints:**
- `POST /write` - InfluxDB 1.x compatibility
- `POST /api/v2/write` - InfluxDB 2.x compatibility
- `POST /api/v3/write_lp` - Native v3 API

**Query Endpoints:**
- `GET/POST /api/v3/query_sql` - SQL queries
- `GET/POST /api/v3/query_influxql` - InfluxQL queries
- `GET /query` - InfluxDB 1.x compatibility

**Management Endpoints:**
- `POST /api/v3/configure/database` - Create/delete databases
- `POST /api/v3/configure/table` - Create/delete tables
- `POST /api/v3/configure/token` - Token management
- `POST /api/v3/configure/last_cache` - Cache configuration
- `POST /api/v3/configure/distinct_cache` - Cache configuration

**System Endpoints:**
- `GET /health` - Health check
- `GET /ping` - Ping
- `GET /metrics` - Prometheus metrics
- `GET /api/v3/version` - Version info

### API Versioning Strategy

InfluxDB 3 supports multiple API versions simultaneously:

```rust
// Route matching in http.rs
match (method, path) {
    // v1 compatibility
    (POST, "/write") => self.write_v1(req).await,
    (GET, "/query") => self.query_v1(req).await,

    // v2 compatibility
    (POST, "/api/v2/write") => self.write_v2(req).await,

    // v3 native
    (POST, "/api/v3/write_lp") => self.write_v3(req).await,
    (POST, "/api/v3/query_sql") => self.query_sql(req).await,
    (POST, "/api/v3/query_influxql") => self.query_influxql(req).await,
}
```

**Recommendation:** Use v3 APIs for new integrations—they have the cleanest semantics and best performance.

### Example: Writing Data

```bash
# v3 API (recommended)
curl -X POST "http://localhost:8181/api/v3/write_lp?db=mydb" \
  -H "Authorization: Bearer your-token" \
  -H "Content-Type: text/plain" \
  -d 'cpu,host=server01 usage=0.64 1640000000000000000'

# Response
{
  "lines": 1,
  "fields": 1,
  "indexes": 0
}
```

### Example: Querying Data

```bash
# SQL Query
curl -X POST "http://localhost:8181/api/v3/query_sql" \
  -H "Authorization: Bearer your-token" \
  -H "Content-Type: application/json" \
  -d '{
    "database": "mydb",
    "query": "SELECT * FROM cpu WHERE time > now() - INTERVAL '"'"'1 hour'"'"'",
    "format": "json"
  }'

# Response formats: json, jsonl, csv, parquet, pretty
```

### Response Formats

| Format | Content-Type | Use Case |
|--------|-------------|----------|
| `json` | `application/json` | Web applications |
| `jsonl` | `application/jsonl` | Streaming processing |
| `csv` | `text/csv` | Spreadsheets, simple parsing |
| `parquet` | `application/vnd.apache.parquet` | Data pipelines |
| `pretty` | `text/plain` | Human debugging |

## gRPC Flight SQL

For high-performance data transfer, use Arrow Flight SQL:

```rust
// Flight SQL provides columnar streaming
// Much more efficient than JSON for large results

use arrow_flight::sql::client::FlightSqlServiceClient;

let mut client = FlightSqlServiceClient::connect("http://localhost:8181")
    .await?;

// Execute query
let flight_info = client.execute("SELECT * FROM cpu".to_string(), None).await?;

// Stream results as Arrow RecordBatches
for endpoint in flight_info.endpoint {
    let mut stream = client.do_get(endpoint.ticket.unwrap()).await?;
    while let Some(batch) = stream.next().await {
        process_batch(batch?);
    }
}
```

**When to use Flight:**
- Transferring large result sets
- Integration with Arrow-native tools (Pandas, Spark, DuckDB)
- Performance-critical pipelines

## The Python Plugin System

InfluxDB 3 embeds a Python VM via PyO3 for custom data processing.

### Plugin Architecture

```
┌─────────────────────────────────────────┐
│          InfluxDB 3 Core                │
│  ┌─────────────────────────────────┐    │
│  │   Processing Engine             │    │
│  │   (influxdb3_processing_engine) │    │
│  │                                 │    │
│  │  ┌──────────┐  ┌──────────┐     │    │
│  │  │ Plugin 1 │  │ Plugin 2 │     │    │
│  │  │ (Python) │  │ (Python) │     │    │
│  │  └──────────┘  └──────────┘     │    │
│  │          │          │           │    │
│  │          └────┬─────┘           │    │
│  │               │                 │    │
│  │         ┌─────┴─────┐           │    │
│  │         │ PyO3 Bridge│           │    │
│  │         │ influxdb3_py_api│      │    │
│  │         └───────────┘           │    │
│  └─────────────────────────────────┘    │
└─────────────────────────────────────────┘
```

### Creating a Plugin

1. **Write the Python code:**

```python
# my_plugin.py

def process_writes(influxdb3_local, table_batches, args):
    """Called after data is written to a table.

    Args:
        influxdb3_local: API to interact with InfluxDB
        table_batches: Dict of table_name -> list of RecordBatch
        args: Plugin arguments from configuration
    """
    for table_name, batches in table_batches.items():
        for batch in batches:
            # Process the data
            # batch is a PyArrow RecordBatch

            # Example: Calculate average and write back
            values = batch.column('value').to_pylist()
            avg = sum(values) / len(values)

            # Write derived metric
            influxdb3_local.write(
                f"{table_name}_stats",
                [{"avg_value": avg, "count": len(values)}]
            )
```

2. **Install the plugin:**

```bash
influxdb3 create plugin \
  --database mydb \
  --plugin-name my_processor \
  --code-filename my_plugin.py \
  --entry-point process_writes
```

3. **Create a trigger:**

```bash
influxdb3 create trigger \
  --database mydb \
  --trigger-name on_cpu_write \
  --plugin-name my_processor \
  --trigger-spec "table:cpu"
```

### Plugin API

The `influxdb3_local` object provides these methods:

```python
# Query data
results = influxdb3_local.query("SELECT * FROM cpu WHERE time > now() - '1h'")
for batch in results:
    # batch is a PyArrow RecordBatch
    df = batch.to_pandas()

# Write data
influxdb3_local.write("new_table", [
    {"tag1": "value", "field1": 42.0, "time": timestamp}
])

# Get info
info = influxdb3_local.info()
# Returns: database name, plugin name, trigger info
```

### Trigger Types

| Trigger | Description | Use Case |
|---------|-------------|----------|
| `table:<name>` | Fire on write to table | Data transformation |
| `schedule:<cron>` | Fire on schedule | Periodic aggregation |
| `all_tables` | Fire on any write | Global processing |

### Plugin Virtual Environments

Plugins can have dependencies:

```bash
# Install packages for a plugin
influxdb3 install \
  --database mydb \
  --plugin-name my_processor \
  --package numpy \
  --package pandas
```

This creates an isolated virtualenv for the plugin.

## Integration Patterns

### Pattern 1: ETL Pipeline

```
Source → InfluxDB → Plugin → Destination
```

```python
# etl_plugin.py
import requests

def process_writes(influxdb3_local, table_batches, args):
    for table_name, batches in table_batches.items():
        for batch in batches:
            # Transform to desired format
            data = transform(batch)

            # Forward to external system
            requests.post(
                args.get('destination_url'),
                json=data
            )
```

### Pattern 2: Real-time Alerting

```python
# alerting_plugin.py

def process_writes(influxdb3_local, table_batches, args):
    threshold = float(args.get('threshold', 90))

    for table_name, batches in table_batches.items():
        for batch in batches:
            values = batch.column('value').to_pylist()

            for i, value in enumerate(values):
                if value > threshold:
                    send_alert(
                        host=batch.column('host').to_pylist()[i],
                        value=value,
                        threshold=threshold
                    )
```

### Pattern 3: Data Enrichment

```python
# enrichment_plugin.py

def process_writes(influxdb3_local, table_batches, args):
    for table_name, batches in table_batches.items():
        for batch in batches:
            hosts = batch.column('host').to_pylist()

            # Look up enrichment data
            for host in hosts:
                location = get_host_location(host)  # External lookup

                influxdb3_local.write(
                    f"{table_name}_enriched",
                    [{
                        "host": host,
                        "location": location,
                        # Copy other fields...
                    }]
                )
```

### Pattern 4: Scheduled Aggregation

```bash
# Create plugin for hourly rollups
influxdb3 create trigger \
  --database mydb \
  --trigger-name hourly_rollup \
  --plugin-name aggregator \
  --trigger-spec "schedule:0 * * * *"  # Every hour
```

```python
# aggregator.py

def process_scheduled(influxdb3_local, args):
    # Query last hour of data
    results = influxdb3_local.query("""
        SELECT
            host,
            AVG(value) as avg_value,
            MAX(value) as max_value,
            MIN(value) as min_value,
            COUNT(*) as count
        FROM cpu
        WHERE time > now() - INTERVAL '1 hour'
        GROUP BY host
    """)

    # Write rollup data
    for batch in results:
        for row in batch.to_pylist():
            influxdb3_local.write("cpu_hourly", [row])
```

## Client Libraries

### Official Rust Client

```rust
use influxdb3_client::{Client, Precision};

let client = Client::new("http://localhost:8181", "mydb")?
    .with_token("your-token");

// Write data
client.write_line_protocol(
    "cpu,host=server01 value=0.64",
    Precision::Second,
).await?;

// Query data
let batches = client.query_sql("SELECT * FROM cpu").await?;
```

### Community Libraries

Most InfluxDB 2.x client libraries work with v3's compatibility APIs:
- **Python**: `influxdb-client-python`
- **Go**: `influxdb-client-go`
- **JavaScript**: `@influxdata/influxdb-client`

For best performance, use Arrow Flight clients.

## System Tables

Query system metadata through SQL:

```sql
-- List databases
SELECT * FROM system.databases;

-- List tables
SELECT * FROM system.tables WHERE database = 'mydb';

-- View recent queries
SELECT * FROM system.queries ORDER BY start_time DESC LIMIT 10;

-- Check authentication tokens
SELECT * FROM system.tokens;

-- View Parquet files
SELECT * FROM system.parquet_files WHERE database = 'mydb';
```

## Prometheus Integration

Export metrics to Prometheus:

```yaml
# prometheus.yml
scrape_configs:
  - job_name: 'influxdb3'
    static_configs:
      - targets: ['localhost:8181']
    metrics_path: '/metrics'
```

Key metrics:
- `http_request_duration_seconds` - Request latency
- `write_buffer_size_bytes` - Buffer memory usage
- `parquet_files_total` - Number of persisted files
- `query_count_total` - Total queries executed

## Authentication Integration

InfluxDB 3 uses token-based authentication:

```bash
# Create a read-only token
influxdb3 create token \
  --database mydb \
  --permissions read

# Create full-access token
influxdb3 create token \
  --database mydb \
  --permissions read,write,create,delete
```

### Token in Requests

```bash
# Authorization header
curl -H "Authorization: Bearer your-token" ...

# Alternative: Token header
curl -H "Authorization: Token your-token" ...
```

## Building Custom Extensions

For deeper integration, you can build Rust extensions:

### 1. Custom Write Validator

```rust
// Extend validation logic
pub struct CustomValidator {
    inner: WriteValidator,
    custom_rules: Vec<Rule>,
}

impl CustomValidator {
    pub fn validate_line(&mut self, line: &ParsedLine) -> Result<Row> {
        // Apply custom validation
        for rule in &self.custom_rules {
            rule.check(line)?;
        }

        // Delegate to standard validation
        self.inner.validate_line(line)
    }
}
```

### 2. Custom Query Functions

Register user-defined functions with DataFusion:

```rust
use datafusion::prelude::*;

// Define custom scalar function
let my_udf = create_udf(
    "my_function",
    vec![DataType::Float64],
    Arc::new(DataType::Float64),
    Volatility::Immutable,
    Arc::new(|args| {
        // Implementation
    }),
);

// Register with context
ctx.register_udf(my_udf);
```

### 3. Custom Object Store

Implement the `ObjectStore` trait for custom backends:

```rust
#[async_trait]
impl ObjectStore for MyCustomStore {
    async fn put(&self, location: &Path, bytes: PutPayload) -> Result<PutResult> {
        // Custom implementation
    }

    async fn get(&self, location: &Path) -> Result<GetResult> {
        // Custom implementation
    }

    // ... other methods
}
```

## Key Takeaways

1. **Multiple API versions** provide compatibility and modern features
2. **Flight SQL** offers best performance for large data transfers
3. **Python plugins** enable custom processing without Rust knowledge
4. **System tables** expose operational metadata via SQL
5. **Prometheus metrics** integrate with standard monitoring
6. **Token authentication** provides flexible access control

## Common Integration Patterns

| Pattern | API | Use Case |
|---------|-----|----------|
| Dashboard | HTTP JSON | Grafana, custom UIs |
| Data pipeline | Flight SQL | Spark, Pandas, DuckDB |
| IoT ingestion | HTTP Line Protocol | Edge devices |
| Alerting | Python plugin | Real-time notifications |
| Backup | Parquet files | Direct object store access |

## Next Steps

In the final post, we'll analyze performance characteristics:
- Bottleneck identification
- Tuning parameters
- Scaling strategies
- Monitoring best practices

---

**Further Reading:**
- [Arrow Flight SQL Specification](https://arrow.apache.org/docs/format/FlightSql.html)
- [PyO3 User Guide](https://pyo3.rs/)
- [InfluxDB 3 API Documentation](https://docs.influxdata.com/influxdb3/)
