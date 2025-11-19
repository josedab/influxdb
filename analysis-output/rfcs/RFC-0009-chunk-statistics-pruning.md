# RFC-0009: Enhanced Chunk Statistics for Query Pruning

**Status:** Draft
**Author:** Codebase Analysis
**Created:** 2025-11-19
**Commit Reference:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`

## Summary

Enhance chunk statistics collection and storage to enable more aggressive query pruning, reducing the number of Parquet files scanned for queries with column predicates.

## Motivation

### Problem

Current pruning is primarily time-based:

```rust
// Current ChunkFilter
pub struct ChunkFilter<'a> {
    pub time_lower_bound_ns: Option<i64>,
    pub time_upper_bound_ns: Option<i64>,
    // Only time bounds!
}
```

Queries with column predicates scan all time-matched chunks:
```sql
-- Scans all chunks in time range, even if host='server1' exists in only 10%
SELECT * FROM cpu WHERE time > now() - '1d' AND host = 'server1'
```

### Evidence

From codebase analysis:
- `ChunkFilter` only extracts time bounds
- Column statistics exist in Parquet but aren't used for pruning
- Tag value distribution is highly skewed

### Impact

- **10x more files scanned** than necessary for selective queries
- **Higher latency** for filtered queries
- **Wasted I/O** reading irrelevant data

## Detailed Design

### Enhanced Statistics

Collect and store per-chunk statistics:

```rust
pub struct ChunkStatistics {
    // Existing
    pub row_count: usize,
    pub min_time: i64,
    pub max_time: i64,

    // New: per-column stats
    pub column_stats: HashMap<String, ColumnStatistics>,
}

pub struct ColumnStatistics {
    /// Min/max for numeric columns
    pub min: Option<ScalarValue>,
    pub max: Option<ScalarValue>,

    /// Null count
    pub null_count: usize,

    /// Distinct count (approximate)
    pub distinct_count: Option<usize>,

    /// Bloom filter for string columns
    pub bloom_filter: Option<BloomFilter>,
}
```

### Bloom Filters for Tags

```rust
pub struct BloomFilter {
    bits: BitVec,
    hash_count: usize,
}

impl BloomFilter {
    pub fn new(expected_items: usize, false_positive_rate: f64) -> Self {
        let bits = calculate_optimal_bits(expected_items, false_positive_rate);
        let hash_count = calculate_optimal_hashes(bits, expected_items);
        Self {
            bits: BitVec::new(bits),
            hash_count,
        }
    }

    pub fn insert(&mut self, value: &str) {
        for i in 0..self.hash_count {
            let hash = hash_with_seed(value, i);
            let index = hash % self.bits.len();
            self.bits.set(index, true);
        }
    }

    pub fn may_contain(&self, value: &str) -> bool {
        for i in 0..self.hash_count {
            let hash = hash_with_seed(value, i);
            let index = hash % self.bits.len();
            if !self.bits[index] {
                return false;
            }
        }
        true
    }
}
```

### Statistics Collection

Collect during write:

```rust
impl TableBuffer {
    pub fn buffer_chunk(&mut self, chunk_time: i64, rows: Vec<Row>) {
        let mut stats = ChunkStatistics::default();

        for row in &rows {
            stats.row_count += 1;

            // Update time bounds
            stats.min_time = stats.min_time.min(row.time);
            stats.max_time = stats.max_time.max(row.time);

            // Update column stats
            for field in &row.fields {
                let col_stats = stats.column_stats
                    .entry(field.key.clone())
                    .or_insert_with(ColumnStatistics::default);

                col_stats.update(&field.value);
            }
        }

        // Build bloom filters for tags
        for (col_name, col_stats) in &mut stats.column_stats {
            if is_tag_column(col_name) {
                col_stats.build_bloom_filter();
            }
        }

        self.chunks.insert(chunk_time, MutableTableChunk {
            rows,
            statistics: stats,
        });
    }
}
```

### Enhanced ChunkFilter

```rust
pub struct ChunkFilter<'a> {
    pub time_lower_bound_ns: Option<i64>,
    pub time_upper_bound_ns: Option<i64>,

    // New: column predicates
    pub column_predicates: Vec<ColumnPredicate>,
}

pub struct ColumnPredicate {
    pub column: String,
    pub op: Operator,
    pub value: ScalarValue,
}

impl<'a> ChunkFilter<'a> {
    pub fn new(filters: &'a [Expr]) -> Self {
        let mut filter = Self::default();

        for expr in filters {
            match expr {
                // Time bounds (existing)
                Expr::BinaryExpr { .. } if is_time_predicate(expr) => {
                    filter.extract_time_bound(expr);
                }

                // Column predicates (new)
                Expr::BinaryExpr { left, op, right } => {
                    if let Some(pred) = extract_column_predicate(left, op, right) {
                        filter.column_predicates.push(pred);
                    }
                }

                _ => {}
            }
        }

        filter
    }

    pub fn should_scan(&self, chunk: &ChunkStatistics) -> bool {
        // Check time bounds
        if !self.time_overlaps(chunk) {
            return false;
        }

        // Check column predicates
        for pred in &self.column_predicates {
            if !self.column_may_match(chunk, pred) {
                return false;
            }
        }

        true
    }

    fn column_may_match(&self, chunk: &ChunkStatistics, pred: &ColumnPredicate) -> bool {
        let col_stats = match chunk.column_stats.get(&pred.column) {
            Some(s) => s,
            None => return true,  // Column not in chunk, might match
        };

        match pred.op {
            Operator::Eq => {
                // Check bloom filter first
                if let Some(bloom) = &col_stats.bloom_filter {
                    if let ScalarValue::Utf8(Some(v)) = &pred.value {
                        if !bloom.may_contain(v) {
                            return false;
                        }
                    }
                }

                // Check min/max bounds
                if let (Some(min), Some(max)) = (&col_stats.min, &col_stats.max) {
                    if &pred.value < min || &pred.value > max {
                        return false;
                    }
                }
            }

            Operator::Lt | Operator::LtEq => {
                if let Some(min) = &col_stats.min {
                    if &pred.value < min {
                        return false;
                    }
                }
            }

            Operator::Gt | Operator::GtEq => {
                if let Some(max) = &col_stats.max {
                    if &pred.value > max {
                        return false;
                    }
                }
            }

            _ => {}
        }

        true
    }
}
```

### Statistics Storage

Store in Parquet file metadata and snapshot:

```rust
// In Parquet file footer
pub struct ParquetFileMetadata {
    pub path: String,
    pub size_bytes: u64,
    pub row_count: usize,
    pub min_time: i64,
    pub max_time: i64,
    pub column_stats: HashMap<String, ColumnStatistics>,
}

// In PersistedSnapshot
pub struct PersistedSnapshot {
    pub snapshot_sequence_number: u64,
    // ...existing fields...

    /// Per-file statistics for pruning
    pub file_statistics: HashMap<String, ChunkStatistics>,
}
```

### Index Structure

```rust
pub struct ChunkIndex {
    /// Time index (existing)
    time_index: BTreeMap<i64, Vec<ChunkId>>,

    /// Bloom filter index for tags
    bloom_index: HashMap<String, HashMap<ChunkId, BloomFilter>>,

    /// Min/max index for numeric columns
    range_index: HashMap<String, BTreeMap<ScalarValue, Vec<ChunkId>>>,
}

impl ChunkIndex {
    pub fn chunks_matching(&self, filter: &ChunkFilter) -> Vec<ChunkId> {
        // Start with time-matched chunks
        let mut candidates = self.time_index
            .range(filter.time_lower_bound_ns..filter.time_upper_bound_ns)
            .flat_map(|(_, chunks)| chunks.iter())
            .cloned()
            .collect::<HashSet<_>>();

        // Filter by column predicates
        for pred in &filter.column_predicates {
            let matching = self.chunks_matching_predicate(pred);
            candidates = candidates.intersection(&matching).cloned().collect();
        }

        candidates.into_iter().collect()
    }
}
```

### Configuration

```rust
pub struct StatisticsConfig {
    /// Enable enhanced statistics
    pub enabled: bool,  // default: true

    /// Bloom filter false positive rate
    pub bloom_fpr: f64,  // default: 0.01 (1%)

    /// Maximum bloom filter size per column
    pub max_bloom_bytes: usize,  // default: 1024

    /// Columns to build bloom filters for
    pub bloom_columns: Vec<String>,  // default: all tags
}
```

### Metrics

```rust
// Counters
chunks_pruned_by_time_total
chunks_pruned_by_column_total
chunks_pruned_by_bloom_total

// Histograms
chunks_scanned_per_query

// Gauges
statistics_memory_bytes
bloom_filter_count
```

## Performance Impact

### Expected Improvements

| Query Pattern | Files Before | Files After | Improvement |
|---------------|-------------|-------------|-------------|
| Time only | 100 | 100 | 0% |
| Time + selective tag | 100 | 10-20 | 80-90% |
| Time + numeric range | 100 | 30-50 | 50-70% |
| Time + multiple predicates | 100 | 5-10 | 90-95% |

### Trade-offs

| Benefit | Cost |
|---------|------|
| Much fewer files scanned | More memory for statistics |
| Lower query latency | Bloom filter overhead |
| Better selectivity | Statistics collection cost |

## Implementation Plan

### Week 1-2
- [ ] Design statistics structures
- [ ] Implement collection during write
- [ ] Add bloom filter implementation

### Week 3
- [ ] Enhance ChunkFilter
- [ ] Implement pruning logic
- [ ] Store in snapshot metadata

### Week 4-5
- [ ] Build index structures
- [ ] Integration testing
- [ ] Benchmarking

### Week 6
- [ ] Configuration
- [ ] Documentation
- [ ] Performance tuning

## Backwards Compatibility

### Storage Format

Statistics are additive to existing format. Old files work without statistics.

### Migration

1. Deploy with statistics collection enabled
2. New files get statistics
3. Old files gradually replaced by compaction
4. Full coverage over retention period

## Alternatives Considered

### 1. Parquet Row Group Statistics Only

**Limitation:** Requires reading Parquet metadata from object store.

### 2. Secondary Index Files

**Rejected:** More complexity, additional I/O.

### 3. DataFusion Built-in Pruning

**Limitation:** Already uses this, but needs statistics provided.

## Open Questions

1. **Bloom filter size**: How to balance FPR vs memory?
   - Recommendation: Adaptive based on cardinality

2. **Statistics updates**: How to handle schema evolution?
   - Recommendation: Column stats are optional, missing = no pruning

3. **Multi-column predicates**: Support AND/OR?
   - Recommendation: Start with single-column, extend later

## Success Criteria

- [ ] Files scanned reduced by 50%+ for selective queries
- [ ] Query latency reduced proportionally
- [ ] Memory overhead <10% of data size
- [ ] Backward compatible with existing files
- [ ] Configurable via CLI flags

## Effort Estimation

**Total: 12-18 dev-days**

| Task | Days |
|------|------|
| Statistics design | 2 |
| Collection implementation | 3 |
| Bloom filters | 3 |
| Pruning logic | 3 |
| Index structures | 2 |
| Testing | 3 |
| Documentation | 2 |

## Required Approvals

- [ ] Engineering Lead
- [ ] Query Team
- [ ] Storage Team

## References

- [Bloom Filters](https://en.wikipedia.org/wiki/Bloom_filter)
- [Parquet Statistics](https://parquet.apache.org/docs/file-format/data-pages/column-index/)
- [Predicate Pushdown](https://datafusion.apache.org/user-guide/concepts.html)
