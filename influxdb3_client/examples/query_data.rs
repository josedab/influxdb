//! Example: Querying data from InfluxDB 3 Core
//!
//! This example demonstrates how to query data from InfluxDB 3 Core
//! using both SQL and InfluxQL.
//!
//! ## Prerequisites
//!
//! 1. Start an InfluxDB 3 Core server
//! 2. Write some data (see write_data.rs example)
//!
//! ## Run
//!
//! ```bash
//! cargo run --example query_data
//! ```

use influxdb3_client::Client;
use influxdb3_types::http::QueryFormat;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Create a client connected to the local server
    let client = Client::new("http://localhost:8181", None)?;

    // Database name
    let db = "example_db";

    // SQL Query: Get all CPU metrics
    println!("=== SQL Query: All CPU metrics ===\n");

    let result = client
        .api_v3_query_sql(db, "SELECT * FROM cpu ORDER BY time DESC LIMIT 10")
        .format(QueryFormat::Pretty)
        .send()
        .await?;

    println!("{}\n", String::from_utf8(result.to_vec())?);

    // SQL Query: Aggregate by host
    println!("=== SQL Query: Average CPU by host ===\n");

    let result = client
        .api_v3_query_sql(
            db,
            "SELECT host, AVG(value) as avg_value FROM cpu GROUP BY host",
        )
        .format(QueryFormat::Pretty)
        .send()
        .await?;

    println!("{}\n", String::from_utf8(result.to_vec())?);

    // SQL Query with parameters
    println!("=== SQL Query with parameters ===\n");

    let result = client
        .api_v3_query_sql(db, "SELECT * FROM cpu WHERE host = $host")
        .with_param("host", "server01")
        .format(QueryFormat::Pretty)
        .send()
        .await?;

    println!("{}\n", String::from_utf8(result.to_vec())?);

    // InfluxQL Query
    println!("=== InfluxQL Query: Mean CPU value ===\n");

    let result = client
        .api_v3_query_influxql(db, "SELECT mean(value) FROM cpu GROUP BY host")
        .format(QueryFormat::Pretty)
        .send()
        .await?;

    println!("{}\n", String::from_utf8(result.to_vec())?);

    // JSON format for programmatic processing
    println!("=== SQL Query: JSON format ===\n");

    let result = client
        .api_v3_query_sql(db, "SELECT host, value FROM cpu LIMIT 3")
        .format(QueryFormat::Json)
        .send()
        .await?;

    println!("{}\n", String::from_utf8(result.to_vec())?);

    println!("All queries completed successfully!");

    Ok(())
}
