# ADR-0002: Object Storage as Primary Storage

## Status

Accepted

## Context

InfluxDB 3 Core needs a storage layer that:

- Scales to handle large volumes of time series data
- Provides durability and reliability
- Supports cloud-native deployments
- Minimizes operational complexity
- Enables separation of compute and storage

Traditional approaches using local disk storage require careful capacity planning, replication management, and don't easily support cloud-native scaling patterns.

## Decision

We decided to use object storage (S3, GCS, Azure Blob Storage) as the primary storage layer for persisted data, with local filesystem support for simpler deployments.

**Key implementation details:**

- Data is persisted as Parquet files to object storage
- WAL files provide durability before data is compacted to Parquet
- The `object_store` crate provides a unified abstraction over different backends
- Snapshot files track the metadata of persisted Parquet files
- Local filesystem can be used as the object store for development and simple deployments

## Consequences

### Positive

- **Scalability:** Object storage provides virtually unlimited capacity
- **Durability:** Cloud object stores provide high durability (e.g., S3's 99.999999999%)
- **Cost efficiency:** Pay only for storage used, with tiered storage options
- **Separation of concerns:** Compute nodes are stateless and can scale independently
- **Operational simplicity:** No need to manage distributed filesystem or replication
- **Cloud native:** Natural fit for containerized and cloud deployments

### Negative

- **Latency:** Object storage has higher latency than local disk for small operations
- **Cost for frequent access:** Frequent small reads can incur higher costs
- **Eventual consistency:** Some object stores have eventual consistency (though most now offer strong consistency)
- **Network dependency:** Requires network connectivity to storage

### Neutral

- All data access goes through the object store abstraction
- Caching strategies become important for performance
- Data format (Parquet) is optimized for object storage access patterns

## Alternatives Considered

### Alternative 1: Local Disk with Replication

**Description:** Use local SSDs with built-in replication across nodes

**Pros:**
- Lower latency for local reads
- No network dependency for data access
- Familiar operational model

**Cons:**
- Requires capacity planning and disk management
- Complex replication and consistency management
- Scaling requires data rebalancing
- Higher operational burden

**Why rejected:** The operational complexity and scaling limitations don't fit our cloud-native goals.

### Alternative 2: Distributed Filesystem (HDFS, Ceph)

**Description:** Use a distributed filesystem for shared storage

**Pros:**
- POSIX-like interface
- Data locality optimization possible
- Strong consistency

**Cons:**
- Complex to operate and maintain
- Additional infrastructure to manage
- Not cloud-native

**Why rejected:** Adds operational complexity without significant benefits over object storage for our use case.

### Alternative 3: Embedded Database (RocksDB, LMDB)

**Description:** Use an embedded key-value store for all data

**Pros:**
- Very low latency
- Simple deployment
- No network dependency

**Cons:**
- Scaling limited to single node
- Backup and replication complexity
- Not suitable for analytical workloads

**Why rejected:** Doesn't meet our scalability and cloud-native requirements.

## References

- [Apache Parquet](https://parquet.apache.org/)
- [object_store crate](https://docs.rs/object_store/)
- [Amazon S3](https://aws.amazon.com/s3/)
- [Google Cloud Storage](https://cloud.google.com/storage)
- [Azure Blob Storage](https://azure.microsoft.com/en-us/services/storage/blobs/)
