# RFC Prioritization Matrix

> **Analysis Commit:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`
> **Date:** 2025-11-19

## Overview

This document prioritizes the proposed RFCs based on impact and effort, helping stakeholders decide which improvements to pursue first.

## Prioritization Criteria

**Impact:** How much value does this provide?
- 🟢 High - Significant user/developer benefit
- 🟡 Medium - Notable improvement
- 🔴 Low - Minor enhancement

**Effort:** How much work is required?
- 🟢 Low - < 1 week
- 🟡 Medium - 1-4 weeks
- 🔴 High - > 1 month

## Quick Wins (High Impact, Low Effort)

Implement these first—they provide immediate value with minimal investment.

| RFC | Title | Impact | Effort | Dev-Days |
|-----|-------|--------|--------|----------|
| [RFC-0001](./RFC-0001-test-coverage-reporting.md) | Add Test Coverage Reporting | 🟢 High | 🟢 Low | 2-3 |
| [RFC-0002](./RFC-0002-security-audit-ci.md) | Add Security Audit to CI | 🟢 High | 🟢 Low | 1-2 |
| [RFC-0003](./RFC-0003-documentation-improvements.md) | Documentation Improvements | 🟡 Medium | 🟢 Low | 3-5 |

## Strategic Improvements (High Impact, Medium Effort)

These provide substantial value and should be prioritized after quick wins.

| RFC | Title | Impact | Effort | Dev-Days |
|-----|-------|--------|--------|----------|
| [RFC-0004](./RFC-0004-refactor-http-module.md) | Refactor HTTP Module | 🟡 Medium | 🟡 Medium | 5-8 |
| [RFC-0005](./RFC-0005-wal-write-batching.md) | WAL Write Batching | 🟢 High | 🟡 Medium | 8-12 |
| [RFC-0006](./RFC-0006-async-catalog-updates.md) | Async Catalog Updates | 🟢 High | 🟡 Medium | 6-10 |

## Long-Term Investments (High Impact, High Effort)

These are architectural improvements requiring significant investment.

| RFC | Title | Impact | Effort | Dev-Days |
|-----|-------|--------|--------|----------|
| [RFC-0007](./RFC-0007-local-cache-tier.md) | Local SSD Cache Tier | 🟢 High | 🔴 High | 15-25 |
| [RFC-0008](./RFC-0008-query-result-caching.md) | Query Result Caching | 🟢 High | 🔴 High | 20-30 |
| [RFC-0009](./RFC-0009-chunk-statistics-pruning.md) | Enhanced Chunk Statistics | 🟡 Medium | 🔴 High | 12-18 |

## Visual Matrix

```
                    EFFORT
              Low      Medium     High
         ┌─────────┬──────────┬──────────┐
    High │ RFC-001 │ RFC-005  │ RFC-007  │
         │ RFC-002 │ RFC-006  │ RFC-008  │
IMPACT   ├─────────┼──────────┼──────────┤
  Medium │ RFC-003 │ RFC-004  │ RFC-009  │
         │         │          │          │
         ├─────────┼──────────┼──────────┤
    Low  │         │          │          │
         │         │          │          │
         └─────────┴──────────┴──────────┘
```

## Recommended Implementation Order

### Phase 1: Foundation (Weeks 1-2)
1. RFC-0001: Test Coverage Reporting
2. RFC-0002: Security Audit to CI
3. RFC-0003: Documentation Improvements

**Rationale:** These establish quality baselines without changing functionality.

### Phase 2: Code Quality (Weeks 3-6)
4. RFC-0004: Refactor HTTP Module

**Rationale:** Improves maintainability before adding new features.

### Phase 3: Performance (Weeks 7-14)
5. RFC-0005: WAL Write Batching
6. RFC-0006: Async Catalog Updates

**Rationale:** These address the primary performance bottlenecks.

### Phase 4: Advanced Features (Weeks 15+)
7. RFC-0007: Local SSD Cache Tier
8. RFC-0008: Query Result Caching
9. RFC-0009: Enhanced Chunk Statistics

**Rationale:** Major architectural work building on stable foundation.

## Success Metrics

Each RFC should be measured by:

| RFC | Primary Metric | Target |
|-----|---------------|--------|
| RFC-0001 | Test coverage % | >70% |
| RFC-0002 | Security vulnerabilities | 0 critical/high |
| RFC-0003 | Documentation coverage | >50% public APIs |
| RFC-0004 | Max file size | <1000 lines |
| RFC-0005 | Write throughput | +50% |
| RFC-0006 | Schema change latency | -80% |
| RFC-0007 | Cold query latency | -70% |
| RFC-0008 | Repeated query latency | -90% |
| RFC-0009 | Files scanned | -30% |

## Resource Requirements

| Phase | Engineers | Duration | Total Dev-Weeks |
|-------|-----------|----------|-----------------|
| Phase 1 | 1 | 2 weeks | 2 |
| Phase 2 | 1-2 | 4 weeks | 5 |
| Phase 3 | 2 | 6 weeks | 12 |
| Phase 4 | 2-3 | 8+ weeks | 20+ |

## Dependencies

```
RFC-0001 ─┐
RFC-0002 ─┼─→ RFC-0004 ─→ RFC-0005 ─→ RFC-0007
RFC-0003 ─┘              RFC-0006 ─→ RFC-0008
                                   → RFC-0009
```

## Risks and Mitigations

| Risk | Impact | Mitigation |
|------|--------|------------|
| Breaking changes | High | Feature flags, gradual rollout |
| Performance regression | High | Benchmark suite before/after |
| Test failures | Medium | Comprehensive integration tests |
| Community disruption | Medium | Clear communication, migration guides |

## Stakeholder Sign-off Required

- [ ] Engineering Lead
- [ ] Product Manager
- [ ] DevOps/SRE
- [ ] Documentation Team

## Related Documents

- [Quick Start Analysis](../initial-analysis/00-quick-start.md)
- [Metrics Summary](../initial-analysis/metrics-summary.md)
- [Performance Analysis Blog](../blog-series/06-performance-analysis.md)
