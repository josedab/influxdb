# RFC-0003: Documentation Improvements

**Status:** Draft
**Author:** Codebase Analysis
**Created:** 2025-11-19
**Commit Reference:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`

## Summary

Improve inline documentation coverage, add architecture decision records (ADRs), and enhance module-level documentation to improve onboarding and maintainability.

## Motivation

### Problem

Current documentation gaps create barriers for contributors and users:

1. **Sparse inline docs** - Many public APIs lack documentation
2. **No architecture docs** - Design decisions not recorded
3. **Missing examples** - Hard to understand usage
4. **Outdated README** - Doesn't reflect current state

### Evidence

From codebase analysis:
- Many public functions without `///` doc comments
- No `docs/` directory with architecture guides
- No ADRs explaining design decisions
- `cargo doc` builds but with many undocumented items

### Impact

- **Onboarding friction**: New contributors struggle to understand code
- **Maintenance burden**: Tribal knowledge loss when people leave
- **Support load**: More questions due to unclear documentation

## Detailed Design

### 1. Inline Documentation Standards

#### Required Documentation

All public items must have documentation:

```rust
/// Writes line protocol data to the database.
///
/// This function parses the line protocol, validates against the schema,
/// writes to the WAL for durability, and buffers in memory for immediate
/// queryability.
///
/// # Arguments
///
/// * `database` - Target database name
/// * `lp` - Line protocol data as a string
/// * `precision` - Timestamp precision
///
/// # Returns
///
/// Returns `WriteResult` with statistics on success.
///
/// # Errors
///
/// Returns an error if:
/// - Database doesn't exist and can't be created
/// - Line protocol is malformed
/// - Field types don't match existing schema
/// - WAL write fails
///
/// # Examples
///
/// ```
/// use influxdb3_write::WriteBuffer;
///
/// let result = buffer.write_lp(
///     "mydb",
///     "cpu,host=server01 value=0.64",
///     Precision::Second,
/// ).await?;
///
/// println!("Wrote {} lines", result.line_count);
/// ```
pub async fn write_lp(
    &self,
    database: &str,
    lp: &str,
    precision: Precision,
) -> Result<WriteResult, Error>
```

#### Lint Enforcement

Add to `Cargo.toml`:

```toml
[workspace.lints.rust]
missing_docs = "warn"

[workspace.lints.rustdoc]
missing_doc_code_examples = "warn"
```

Add to CI:

```yaml
- run:
    name: Check documentation
    command: |
      RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
```

### 2. Architecture Decision Records (ADRs)

Create `docs/adr/` directory with decisions:

#### ADR Template

```markdown
# ADR-XXXX: [Title]

## Status
[Proposed | Accepted | Deprecated | Superseded]

## Context
[What is the issue we're addressing?]

## Decision
[What did we decide?]

## Consequences
[What are the results of this decision?]

## Alternatives Considered
[What other options were evaluated?]
```

#### Initial ADRs to Create

| ADR | Title |
|-----|-------|
| ADR-0001 | Use Arrow/DataFusion for Query Engine |
| ADR-0002 | Object Storage as Primary Storage |
| ADR-0003 | Embedded Python via PyO3 |
| ADR-0004 | Trait-Based Component Design |
| ADR-0005 | WAL + Periodic Snapshot Architecture |

### 3. Module-Level Documentation

Each crate's `lib.rs` should have comprehensive module docs:

```rust
//! # InfluxDB 3 Write Buffer
//!
//! This crate implements the write path for InfluxDB 3 Core, handling
//! data ingestion from line protocol through to Parquet persistence.
//!
//! ## Architecture
//!
//! ```text
//! HTTP Request → Validator → WAL → Buffer → Snapshot → Parquet
//! ```
//!
//! ## Key Components
//!
//! - [`WriteBuffer`] - Main trait for write operations
//! - [`WriteBufferImpl`] - Default implementation
//! - [`Persister`] - Handles Parquet serialization
//!
//! ## Usage
//!
//! ```no_run
//! use influxdb3_write::{WriteBuffer, WriteBufferImpl};
//!
//! let buffer = WriteBufferImpl::new(config).await?;
//! let result = buffer.write_lp("mydb", "cpu value=1", precision).await?;
//! ```
//!
//! ## Configuration
//!
//! Key configuration parameters:
//! - `gen1_duration` - Time partition size (1m, 5m, 10m)
//! - `wal_flush_interval` - WAL write frequency
//! - `snapshot_size` - WAL files per snapshot
```

### 4. README Improvements

Update root `README.md`:

```markdown
# InfluxDB 3 Core

High-performance time series database built on Apache Arrow.

## Quick Start

```bash
# Build
cargo build --release

# Run
./target/release/influxdb3 serve \
  --object-store file \
  --data-dir ./data

# Write data
curl -X POST "http://localhost:8181/api/v3/write_lp?db=mydb" \
  -d 'cpu,host=server01 value=0.64'

# Query data
curl "http://localhost:8181/api/v3/query_sql" \
  -d '{"database":"mydb","query":"SELECT * FROM cpu"}'
```

## Architecture

[Link to architecture docs]

## Documentation

- [API Reference](https://docs.rs/influxdb3)
- [User Guide](https://docs.influxdata.com/influxdb3/)
- [Architecture Decisions](./docs/adr/)
- [Contributing](./CONTRIBUTING.md)

## Performance

[Brief performance characteristics]

## License

Dual-licensed under MIT and Apache 2.0.
```

### 5. Example Programs

Create `examples/` directory:

```rust
// examples/write_data.rs
//! Example: Writing data to InfluxDB 3
//!
//! Run with: cargo run --example write_data

use influxdb3_client::{Client, Precision};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::new("http://localhost:8181", "mydb")?;

    client.write_line_protocol(
        "cpu,host=server01 value=0.64",
        Precision::Second,
    ).await?;

    println!("Data written successfully");
    Ok(())
}
```

## Implementation Plan

### Week 1
- [ ] Add lint configuration for missing docs
- [ ] Create ADR directory and template
- [ ] Write first 3 ADRs

### Week 2
- [ ] Add module-level docs to core crates
- [ ] Update README
- [ ] Create example programs

### Week 3
- [ ] Document remaining public APIs
- [ ] Add CI documentation checks
- [ ] Review and iterate

## Backwards Compatibility

No impact on functionality. May introduce warnings for undocumented code.

### Migration Strategy

1. Start with warnings only
2. Document new code immediately
3. Gradually document existing code
4. Enable errors for critical crates

## Alternatives Considered

### 1. External Documentation Site

**Deferred:** Good for users, but inline docs help contributors more. Can add later.

### 2. Video Tutorials

**Deferred:** High production cost, harder to maintain. Start with written docs.

### 3. Automated Doc Generation

**Rejected:** Generated docs lack context and examples. Human-written is better.

## Open Questions

1. **Documentation hosting**: Where to host rendered docs?
   - Recommendation: docs.rs for API, GitHub Pages for guides

2. **Doc coverage threshold**: What percentage to require?
   - Recommendation: Start at 50%, increase to 80%

3. **Translation**: Support multiple languages?
   - Recommendation: English first, consider later

## Success Criteria

- [ ] All public APIs documented
- [ ] 5+ ADRs created
- [ ] Module docs for all crates
- [ ] CI checking documentation
- [ ] README updated and accurate
- [ ] 3+ example programs

## Effort Estimation

**Total: 3-5 dev-days**

| Task | Days |
|------|------|
| Lint configuration | 0.5 |
| ADRs | 1 |
| Module docs | 1 |
| API docs | 1 |
| Examples and README | 0.5 |

## Required Approvals

- [ ] Engineering Lead
- [ ] Documentation Team

## References

- [Rust API Guidelines - Documentation](https://rust-lang.github.io/api-guidelines/documentation.html)
- [Architecture Decision Records](https://adr.github.io/)
- [Write the Docs](https://www.writethedocs.org/)
