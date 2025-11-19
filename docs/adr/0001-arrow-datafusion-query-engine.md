# ADR-0001: Use Arrow/DataFusion for Query Engine

## Status

Accepted

## Context

InfluxDB 3 Core needs a high-performance query engine capable of:

- Executing SQL queries against time series data
- Supporting InfluxQL for backward compatibility
- Handling analytical workloads efficiently
- Working with columnar data formats (Parquet)
- Providing extensibility for custom functions

Building a custom query engine from scratch would require significant engineering effort and ongoing maintenance. We needed to evaluate existing solutions that could meet our performance and feature requirements.

## Decision

We decided to use Apache Arrow as our in-memory columnar data format and Apache DataFusion as our query execution engine.

**Key implementation details:**

- All query data is represented using Arrow RecordBatches
- DataFusion provides SQL parsing, query planning, and execution
- Custom table providers expose our data sources to DataFusion
- InfluxQL queries are transpiled to SQL for execution
- We maintain a forked version of DataFusion with InfluxDB-specific optimizations

## Consequences

### Positive

- **Performance:** Arrow's columnar format enables vectorized execution and efficient memory usage
- **Ecosystem:** Access to the growing Arrow/DataFusion ecosystem and community
- **Standards:** SQL support through a well-tested query engine
- **Parquet integration:** Native support for reading/writing Parquet files
- **Reduced maintenance:** Core query engine maintained by the community
- **FlightSQL:** Native support for Arrow Flight SQL protocol

### Negative

- **Fork maintenance:** We maintain a fork of DataFusion with custom patches that need to be rebased on updates
- **Learning curve:** Team needs to understand DataFusion internals for debugging and optimization
- **Upgrade complexity:** Major DataFusion upgrades can require significant adaptation work
- **API stability:** DataFusion's internal APIs can change between versions

### Neutral

- Query plans and execution follow DataFusion's model rather than a custom design
- Performance characteristics are tied to DataFusion's implementation choices

## Alternatives Considered

### Alternative 1: Custom Query Engine

**Description:** Build a purpose-built query engine optimized specifically for time series data

**Pros:**
- Full control over implementation and optimization
- Can be tailored exactly to our use cases
- No external dependencies

**Cons:**
- Massive engineering effort to build and maintain
- Would need to implement SQL parsing, optimization, and execution from scratch
- Limited community support and review

**Why rejected:** The effort required would be prohibitive, and DataFusion already provides excellent performance for our use cases.

### Alternative 2: DuckDB

**Description:** Use DuckDB as an embedded analytical database engine

**Pros:**
- Excellent analytical query performance
- Single-file deployment
- Active development

**Cons:**
- C++ codebase (we prefer Rust)
- Less flexibility for custom integrations
- Different data model assumptions

**Why rejected:** DataFusion's Rust implementation and native Arrow support make it a better fit for our architecture.

### Alternative 3: Velox

**Description:** Use Meta's Velox query execution engine

**Pros:**
- High performance vectorized execution
- Designed for large-scale data processing

**Cons:**
- C++ codebase
- Younger project with less community
- More complex to integrate

**Why rejected:** DataFusion's maturity and Rust implementation were preferred.

## References

- [Apache Arrow](https://arrow.apache.org/)
- [Apache DataFusion](https://datafusion.apache.org/)
- [InfluxDB 3 Core Architecture](https://docs.influxdata.com/influxdb3/core/)
- [Our DataFusion Fork](https://github.com/influxdata/arrow-datafusion)
