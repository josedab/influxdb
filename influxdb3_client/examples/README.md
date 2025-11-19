# InfluxDB 3 Client Examples

This directory contains example programs demonstrating how to use the InfluxDB 3 Rust client library.

## Prerequisites

Before running these examples, ensure you have:

1. An InfluxDB 3 Core server running locally
2. Rust toolchain installed

### Starting the Server

```bash
# Build and run from the repository root
cargo build --release
./target/release/influxdb3 serve --object-store file --data-dir ./data
```

Or using Docker:

```bash
docker run -p 8181:8181 influxdb:3-core
```

## Examples

### write_data.rs

Demonstrates writing line protocol data to InfluxDB 3 Core.

```bash
cargo run --example write_data
```

This example shows:
- Creating a client connection
- Writing line protocol data
- Setting timestamp precision
- Using accept_partial for error handling

### query_data.rs

Demonstrates querying data using SQL and InfluxQL.

```bash
cargo run --example query_data
```

This example shows:
- SQL queries with different output formats
- Parameterized queries
- InfluxQL queries
- Aggregations and GROUP BY

## Running with Authentication

If your server requires authentication, modify the examples to include a token:

```rust
let client = Client::new("http://localhost:8181", None)?
    .with_auth_token("your-token-here");
```

## Output Formats

The examples demonstrate different output formats:

- `Pretty` - Human-readable table format
- `Json` - JSON array of objects
- `Csv` - Comma-separated values
- `Parquet` - Apache Parquet binary format

## Troubleshooting

### Connection refused

Ensure the InfluxDB 3 Core server is running on port 8181.

### Database not found

The examples use `example_db`. Run `write_data.rs` first to create the database and populate it with data.

### Permission denied

If authentication is enabled, add your token to the client as shown above.
