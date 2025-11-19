//! Chunk statistics for query pruning
//!
//! This module provides enhanced statistics collection and storage to enable
//! more aggressive query pruning based on column predicates, not just time bounds.

use datafusion::common::ScalarValue;
use datafusion::logical_expr::Operator;
use datafusion::prelude::Expr;
use hashbrown::HashMap;
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// Configuration for statistics collection
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatisticsConfig {
    /// Enable enhanced statistics collection
    pub enabled: bool,
    /// Bloom filter false positive rate (0.0 - 1.0)
    pub bloom_fpr: f64,
    /// Maximum bloom filter size per column in bytes
    pub max_bloom_bytes: usize,
    /// Columns to build bloom filters for (empty = all tags)
    pub bloom_columns: Vec<String>,
}

impl Default for StatisticsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            bloom_fpr: 0.01, // 1% false positive rate
            max_bloom_bytes: 1024,
            bloom_columns: Vec::new(), // All tags by default
        }
    }
}

/// A simple bloom filter implementation for string columns
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BloomFilter {
    /// Bit vector storage
    bits: Vec<u8>,
    /// Number of bits in the filter
    num_bits: usize,
    /// Number of hash functions
    hash_count: usize,
}

impl BloomFilter {
    /// Create a new bloom filter for the expected number of items
    pub fn new(expected_items: usize, false_positive_rate: f64) -> Self {
        // Calculate optimal number of bits: m = -n * ln(p) / (ln(2)^2)
        let ln2_squared = std::f64::consts::LN_2 * std::f64::consts::LN_2;
        let num_bits = (-(expected_items as f64) * false_positive_rate.ln() / ln2_squared).ceil()
            as usize;
        let num_bits = num_bits.max(8); // Minimum 8 bits

        // Calculate optimal number of hash functions: k = (m/n) * ln(2)
        let hash_count =
            ((num_bits as f64 / expected_items as f64) * std::f64::consts::LN_2).ceil() as usize;
        let hash_count = hash_count.max(1).min(16); // Between 1 and 16 hashes

        // Allocate byte vector
        let bytes_needed = (num_bits + 7) / 8;

        Self {
            bits: vec![0u8; bytes_needed],
            num_bits,
            hash_count,
        }
    }

    /// Create a bloom filter with a maximum size constraint
    pub fn with_max_size(expected_items: usize, false_positive_rate: f64, max_bytes: usize) -> Self {
        let mut filter = Self::new(expected_items, false_positive_rate);

        // Constrain to max size
        if filter.bits.len() > max_bytes {
            filter.num_bits = max_bytes * 8;
            filter.bits = vec![0u8; max_bytes];
            // Recalculate hash count for new size
            filter.hash_count = ((filter.num_bits as f64 / expected_items as f64)
                * std::f64::consts::LN_2)
                .ceil() as usize;
            filter.hash_count = filter.hash_count.max(1).min(16);
        }

        filter
    }

    /// Insert a value into the bloom filter
    pub fn insert(&mut self, value: &str) {
        for i in 0..self.hash_count {
            let hash = self.hash_with_seed(value, i);
            let index = hash % self.num_bits;
            let byte_index = index / 8;
            let bit_index = index % 8;
            self.bits[byte_index] |= 1 << bit_index;
        }
    }

    /// Check if a value may be in the set
    ///
    /// Returns false if the value is definitely not in the set.
    /// Returns true if the value may be in the set (with possible false positives).
    pub fn may_contain(&self, value: &str) -> bool {
        for i in 0..self.hash_count {
            let hash = self.hash_with_seed(value, i);
            let index = hash % self.num_bits;
            let byte_index = index / 8;
            let bit_index = index % 8;
            if (self.bits[byte_index] & (1 << bit_index)) == 0 {
                return false;
            }
        }
        true
    }

    /// Get the size of the bloom filter in bytes
    pub fn size_bytes(&self) -> usize {
        self.bits.len() + std::mem::size_of::<Self>()
    }

    fn hash_with_seed(&self, value: &str, seed: usize) -> usize {
        let mut hasher = DefaultHasher::new();
        seed.hash(&mut hasher);
        value.hash(&mut hasher);
        hasher.finish() as usize
    }
}

/// Statistics for a single column
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ColumnStatistics {
    /// Minimum value (for numeric and string columns)
    pub min: Option<ScalarValue>,
    /// Maximum value (for numeric and string columns)
    pub max: Option<ScalarValue>,
    /// Number of null values
    pub null_count: usize,
    /// Distinct count (approximate)
    pub distinct_count: Option<usize>,
    /// Bloom filter for string/tag columns
    #[serde(skip)]
    pub bloom_filter: Option<BloomFilter>,
}

impl ColumnStatistics {
    /// Create new column statistics
    pub fn new() -> Self {
        Self::default()
    }

    /// Update statistics with a new value
    pub fn update(&mut self, value: &ScalarValue) {
        if value.is_null() {
            self.null_count += 1;
            return;
        }

        // Update min/max
        match (&self.min, &self.max) {
            (None, None) => {
                self.min = Some(value.clone());
                self.max = Some(value.clone());
            }
            (Some(min), Some(max)) => {
                if value < min {
                    self.min = Some(value.clone());
                }
                if value > max {
                    self.max = Some(value.clone());
                }
            }
            _ => {}
        }
    }

    /// Update statistics with a string value (for tags)
    pub fn update_string(&mut self, value: &str) {
        let scalar = ScalarValue::Utf8(Some(value.to_string()));
        self.update(&scalar);

        // Update bloom filter if present
        if let Some(ref mut bloom) = self.bloom_filter {
            bloom.insert(value);
        }
    }

    /// Update statistics with an i64 value
    pub fn update_i64(&mut self, value: i64) {
        let scalar = ScalarValue::Int64(Some(value));
        self.update(&scalar);
    }

    /// Update statistics with an f64 value
    pub fn update_f64(&mut self, value: f64) {
        let scalar = ScalarValue::Float64(Some(value));
        self.update(&scalar);
    }

    /// Update statistics with a u64 value
    pub fn update_u64(&mut self, value: u64) {
        let scalar = ScalarValue::UInt64(Some(value));
        self.update(&scalar);
    }

    /// Update statistics with a boolean value
    pub fn update_bool(&mut self, value: bool) {
        let scalar = ScalarValue::Boolean(Some(value));
        self.update(&scalar);
    }

    /// Initialize a bloom filter for this column
    pub fn init_bloom_filter(&mut self, expected_items: usize, fpr: f64, max_bytes: usize) {
        self.bloom_filter = Some(BloomFilter::with_max_size(expected_items, fpr, max_bytes));
    }
}

/// Statistics for a chunk (collection of rows)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChunkStatistics {
    /// Total number of rows
    pub row_count: usize,
    /// Minimum timestamp
    pub min_time: i64,
    /// Maximum timestamp
    pub max_time: i64,
    /// Per-column statistics
    pub column_stats: HashMap<String, ColumnStatistics>,
}

impl ChunkStatistics {
    /// Create new chunk statistics
    pub fn new() -> Self {
        Self {
            row_count: 0,
            min_time: i64::MAX,
            max_time: i64::MIN,
            column_stats: HashMap::new(),
        }
    }

    /// Update time bounds
    pub fn update_time(&mut self, time: i64) {
        self.min_time = self.min_time.min(time);
        self.max_time = self.max_time.max(time);
    }

    /// Get or create column statistics
    pub fn get_or_create_column(&mut self, column: &str) -> &mut ColumnStatistics {
        self.column_stats
            .entry(column.to_string())
            .or_insert_with(ColumnStatistics::new)
    }

    /// Increment row count
    pub fn increment_rows(&mut self, count: usize) {
        self.row_count += count;
    }

    /// Get the memory size of these statistics
    pub fn size_bytes(&self) -> usize {
        let mut size = std::mem::size_of::<Self>();

        for (name, stats) in &self.column_stats {
            size += name.len();
            size += std::mem::size_of::<ColumnStatistics>();
            if let Some(ref bloom) = stats.bloom_filter {
                size += bloom.size_bytes();
            }
        }

        size
    }
}

/// A predicate on a specific column
#[derive(Debug, Clone)]
pub struct ColumnPredicate {
    /// Column name
    pub column: String,
    /// Comparison operator
    pub op: Operator,
    /// Value to compare against
    pub value: ScalarValue,
}

impl ColumnPredicate {
    /// Create a new column predicate
    pub fn new(column: String, op: Operator, value: ScalarValue) -> Self {
        Self { column, op, value }
    }
}

/// Extract column predicates from filter expressions
pub fn extract_column_predicates(exprs: &[Expr]) -> Vec<ColumnPredicate> {
    let mut predicates = Vec::new();

    for expr in exprs {
        extract_predicate_from_expr(expr, &mut predicates);
    }

    predicates
}

fn extract_predicate_from_expr(expr: &Expr, predicates: &mut Vec<ColumnPredicate>) {
    match expr {
        Expr::BinaryExpr(binary) => {
            // Check if this is a simple column comparison
            if let (Some(col_name), Some(value)) = extract_column_and_value(&binary.left, &binary.right) {
                predicates.push(ColumnPredicate::new(col_name, binary.op.clone(), value));
            } else if let (Some(col_name), Some(value)) = extract_column_and_value(&binary.right, &binary.left) {
                // Reverse the operator if the column is on the right side
                let reversed_op = reverse_operator(&binary.op);
                predicates.push(ColumnPredicate::new(col_name, reversed_op, value));
            }

            // Recursively process AND expressions
            if matches!(binary.op, Operator::And) {
                extract_predicate_from_expr(&binary.left, predicates);
                extract_predicate_from_expr(&binary.right, predicates);
            }
        }
        _ => {}
    }
}

fn extract_column_and_value(left: &Expr, right: &Expr) -> (Option<String>, Option<ScalarValue>) {
    let col_name = match left {
        Expr::Column(col) => Some(col.name.clone()),
        _ => None,
    };

    let value = match right {
        Expr::Literal(scalar) => Some(scalar.clone()),
        _ => None,
    };

    (col_name, value)
}

fn reverse_operator(op: &Operator) -> Operator {
    match op {
        Operator::Lt => Operator::Gt,
        Operator::LtEq => Operator::GtEq,
        Operator::Gt => Operator::Lt,
        Operator::GtEq => Operator::LtEq,
        _ => op.clone(),
    }
}

/// Check if a chunk may match a column predicate based on its statistics
pub fn chunk_may_match_predicate(stats: &ChunkStatistics, pred: &ColumnPredicate) -> bool {
    let col_stats = match stats.column_stats.get(&pred.column) {
        Some(s) => s,
        None => return true, // Column not in stats, might match
    };

    match pred.op {
        Operator::Eq => {
            // Check bloom filter first for string values
            if let Some(ref bloom) = col_stats.bloom_filter {
                if let ScalarValue::Utf8(Some(v)) = &pred.value {
                    if !bloom.may_contain(v) {
                        return false;
                    }
                }
            }

            // Check min/max bounds
            if let (Some(min), Some(max)) = (&col_stats.min, &col_stats.max) {
                if pred.value < *min || pred.value > *max {
                    return false;
                }
            }
        }

        Operator::NotEq => {
            // Can only prune if all values are equal to the predicate value
            if let (Some(min), Some(max)) = (&col_stats.min, &col_stats.max) {
                if min == max && *min == pred.value {
                    return false;
                }
            }
        }

        Operator::Lt => {
            if let Some(min) = &col_stats.min {
                if pred.value <= *min {
                    return false;
                }
            }
        }

        Operator::LtEq => {
            if let Some(min) = &col_stats.min {
                if pred.value < *min {
                    return false;
                }
            }
        }

        Operator::Gt => {
            if let Some(max) = &col_stats.max {
                if pred.value >= *max {
                    return false;
                }
            }
        }

        Operator::GtEq => {
            if let Some(max) = &col_stats.max {
                if pred.value > *max {
                    return false;
                }
            }
        }

        _ => {}
    }

    true
}

/// Check if a chunk should be scanned based on all column predicates
pub fn chunk_should_scan(stats: &ChunkStatistics, predicates: &[ColumnPredicate]) -> bool {
    for pred in predicates {
        if !chunk_may_match_predicate(stats, pred) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bloom_filter_basic() {
        let mut bloom = BloomFilter::new(100, 0.01);

        bloom.insert("server1");
        bloom.insert("server2");
        bloom.insert("server3");

        assert!(bloom.may_contain("server1"));
        assert!(bloom.may_contain("server2"));
        assert!(bloom.may_contain("server3"));

        // This might have false positives, but "definitely_not_here" is unlikely to match
        let false_positives = (0..1000)
            .filter(|i| bloom.may_contain(&format!("unknown_{}", i)))
            .count();

        // With 1% FPR, we expect about 10 false positives out of 1000
        assert!(false_positives < 50, "Too many false positives: {}", false_positives);
    }

    #[test]
    fn test_bloom_filter_max_size() {
        let bloom = BloomFilter::with_max_size(10000, 0.01, 256);
        assert!(bloom.bits.len() <= 256);
    }

    #[test]
    fn test_column_statistics_numeric() {
        let mut stats = ColumnStatistics::new();

        stats.update_i64(10);
        stats.update_i64(5);
        stats.update_i64(20);

        assert_eq!(stats.min, Some(ScalarValue::Int64(Some(5))));
        assert_eq!(stats.max, Some(ScalarValue::Int64(Some(20))));
        assert_eq!(stats.null_count, 0);
    }

    #[test]
    fn test_column_statistics_string() {
        let mut stats = ColumnStatistics::new();
        stats.init_bloom_filter(10, 0.01, 1024);

        stats.update_string("apple");
        stats.update_string("banana");
        stats.update_string("cherry");

        assert_eq!(
            stats.min,
            Some(ScalarValue::Utf8(Some("apple".to_string())))
        );
        assert_eq!(
            stats.max,
            Some(ScalarValue::Utf8(Some("cherry".to_string())))
        );

        // Check bloom filter
        assert!(stats.bloom_filter.as_ref().unwrap().may_contain("apple"));
        assert!(stats.bloom_filter.as_ref().unwrap().may_contain("banana"));
    }

    #[test]
    fn test_chunk_statistics() {
        let mut chunk_stats = ChunkStatistics::new();

        chunk_stats.update_time(100);
        chunk_stats.update_time(200);
        chunk_stats.increment_rows(2);

        assert_eq!(chunk_stats.min_time, 100);
        assert_eq!(chunk_stats.max_time, 200);
        assert_eq!(chunk_stats.row_count, 2);
    }

    #[test]
    fn test_chunk_may_match_predicate_eq() {
        let mut chunk_stats = ChunkStatistics::new();
        let col_stats = chunk_stats.get_or_create_column("host");
        col_stats.update_string("server1");
        col_stats.update_string("server2");

        // Value in range
        let pred = ColumnPredicate::new(
            "host".to_string(),
            Operator::Eq,
            ScalarValue::Utf8(Some("server1".to_string())),
        );
        assert!(chunk_may_match_predicate(&chunk_stats, &pred));

        // Value out of range
        let pred = ColumnPredicate::new(
            "host".to_string(),
            Operator::Eq,
            ScalarValue::Utf8(Some("server9".to_string())),
        );
        assert!(!chunk_may_match_predicate(&chunk_stats, &pred));
    }

    #[test]
    fn test_chunk_may_match_predicate_with_bloom() {
        let mut chunk_stats = ChunkStatistics::new();
        let col_stats = chunk_stats.get_or_create_column("host");
        col_stats.init_bloom_filter(10, 0.01, 1024);
        col_stats.update_string("server1");
        col_stats.update_string("server2");

        // Value in bloom filter
        let pred = ColumnPredicate::new(
            "host".to_string(),
            Operator::Eq,
            ScalarValue::Utf8(Some("server1".to_string())),
        );
        assert!(chunk_may_match_predicate(&chunk_stats, &pred));

        // Value not in bloom filter
        let pred = ColumnPredicate::new(
            "host".to_string(),
            Operator::Eq,
            ScalarValue::Utf8(Some("server99".to_string())),
        );
        assert!(!chunk_may_match_predicate(&chunk_stats, &pred));
    }

    #[test]
    fn test_chunk_may_match_predicate_lt() {
        let mut chunk_stats = ChunkStatistics::new();
        let col_stats = chunk_stats.get_or_create_column("value");
        col_stats.update_i64(10);
        col_stats.update_i64(20);

        // Value less than min - should not match
        let pred = ColumnPredicate::new(
            "value".to_string(),
            Operator::Lt,
            ScalarValue::Int64(Some(10)),
        );
        assert!(!chunk_may_match_predicate(&chunk_stats, &pred));

        // Value greater than min - should match
        let pred = ColumnPredicate::new(
            "value".to_string(),
            Operator::Lt,
            ScalarValue::Int64(Some(15)),
        );
        assert!(chunk_may_match_predicate(&chunk_stats, &pred));
    }

    #[test]
    fn test_chunk_may_match_predicate_gt() {
        let mut chunk_stats = ChunkStatistics::new();
        let col_stats = chunk_stats.get_or_create_column("value");
        col_stats.update_i64(10);
        col_stats.update_i64(20);

        // Value greater than max - should not match
        let pred = ColumnPredicate::new(
            "value".to_string(),
            Operator::Gt,
            ScalarValue::Int64(Some(20)),
        );
        assert!(!chunk_may_match_predicate(&chunk_stats, &pred));

        // Value less than max - should match
        let pred = ColumnPredicate::new(
            "value".to_string(),
            Operator::Gt,
            ScalarValue::Int64(Some(15)),
        );
        assert!(chunk_may_match_predicate(&chunk_stats, &pred));
    }

    #[test]
    fn test_chunk_should_scan_multiple_predicates() {
        let mut chunk_stats = ChunkStatistics::new();

        // Host column
        let col_stats = chunk_stats.get_or_create_column("host");
        col_stats.update_string("server1");
        col_stats.update_string("server2");

        // Value column
        let col_stats = chunk_stats.get_or_create_column("value");
        col_stats.update_i64(10);
        col_stats.update_i64(100);

        // Both predicates match
        let predicates = vec![
            ColumnPredicate::new(
                "host".to_string(),
                Operator::Eq,
                ScalarValue::Utf8(Some("server1".to_string())),
            ),
            ColumnPredicate::new(
                "value".to_string(),
                Operator::Gt,
                ScalarValue::Int64(Some(5)),
            ),
        ];
        assert!(chunk_should_scan(&chunk_stats, &predicates));

        // One predicate doesn't match
        let predicates = vec![
            ColumnPredicate::new(
                "host".to_string(),
                Operator::Eq,
                ScalarValue::Utf8(Some("server9".to_string())),
            ),
            ColumnPredicate::new(
                "value".to_string(),
                Operator::Gt,
                ScalarValue::Int64(Some(5)),
            ),
        ];
        assert!(!chunk_should_scan(&chunk_stats, &predicates));
    }

    #[test]
    fn test_extract_column_predicates() {
        use datafusion::prelude::{col, lit};

        // Simple equality predicate
        let exprs = vec![col("host").eq(lit("server1"))];
        let predicates = extract_column_predicates(&exprs);
        assert_eq!(predicates.len(), 1);
        assert_eq!(predicates[0].column, "host");
        assert!(matches!(predicates[0].op, Operator::Eq));

        // Comparison predicate
        let exprs = vec![col("value").gt(lit(100i64))];
        let predicates = extract_column_predicates(&exprs);
        assert_eq!(predicates.len(), 1);
        assert_eq!(predicates[0].column, "value");
        assert!(matches!(predicates[0].op, Operator::Gt));

        // AND expression
        let exprs = vec![col("host")
            .eq(lit("server1"))
            .and(col("value").gt(lit(100i64)))];
        let predicates = extract_column_predicates(&exprs);
        // Note: The AND expression itself is extracted plus the nested ones
        assert!(predicates.len() >= 2);
    }
}
