//! Example: Writing data to InfluxDB 3 Core
//!
//! This example demonstrates how to write line protocol data to InfluxDB 3 Core
//! using the Rust client library.
//!
//! ## Prerequisites
//!
//! Start an InfluxDB 3 Core server:
//! ```bash
//! influxdb3 serve --object-store file --data-dir ./data
//! ```
//!
//! ## Run
//!
//! ```bash
//! cargo run --example write_data
//! ```

use influxdb3_client::{Client, Precision};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Create a client connected to the local server
    let client = Client::new("http://localhost:8181", None)?;

    // Database name
    let db = "example_db";

    // Write some CPU metrics
    let line_protocol = r#"
cpu,host=server01,region=us-west value=0.64,usage_system=2.5
cpu,host=server02,region=us-east value=0.72,usage_system=3.1
cpu,host=server03,region=eu-west value=0.55,usage_system=1.8
"#;

    println!("Writing CPU metrics to database '{}'...", db);

    client
        .api_v3_write_lp(db)
        .precision(Precision::Second)
        .body(line_protocol.trim())
        .send()
        .await?;

    println!("Successfully wrote CPU metrics!");

    // Write some memory metrics
    let memory_metrics = r#"
memory,host=server01 used_percent=65.5,available_bytes=8589934592
memory,host=server02 used_percent=72.3,available_bytes=6442450944
memory,host=server03 used_percent=45.1,available_bytes=12884901888
"#;

    println!("Writing memory metrics...");

    client
        .api_v3_write_lp(db)
        .precision(Precision::Second)
        .body(memory_metrics.trim())
        .send()
        .await?;

    println!("Successfully wrote memory metrics!");

    // Write with accept_partial to handle partial failures gracefully
    let mixed_data = r#"
disk,host=server01 free_bytes=107374182400
disk,host=server02 free_bytes=53687091200
"#;

    println!("Writing disk metrics with accept_partial...");

    client
        .api_v3_write_lp(db)
        .precision(Precision::Second)
        .accept_partial(true)
        .body(mixed_data.trim())
        .send()
        .await?;

    println!("Successfully wrote disk metrics!");
    println!("\nAll data written successfully to '{}'", db);

    Ok(())
}
