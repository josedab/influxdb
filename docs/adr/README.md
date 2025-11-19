# Architecture Decision Records

This directory contains Architecture Decision Records (ADRs) for InfluxDB 3 Core.

## What is an ADR?

An ADR is a document that captures an important architectural decision made along with its context and consequences.

## ADR Index

| ADR | Title | Status |
|-----|-------|--------|
| [ADR-0001](0001-arrow-datafusion-query-engine.md) | Use Arrow/DataFusion for Query Engine | Accepted |
| [ADR-0002](0002-object-storage-primary-storage.md) | Object Storage as Primary Storage | Accepted |
| [ADR-0003](0003-embedded-python-pyo3.md) | Embedded Python via PyO3 | Accepted |
| [ADR-0004](0004-trait-based-component-design.md) | Trait-Based Component Design | Accepted |
| [ADR-0005](0005-wal-snapshot-architecture.md) | WAL + Periodic Snapshot Architecture | Accepted |

## Creating a New ADR

1. Copy the template from `template.md`
2. Name the file with the next available number: `NNNN-short-title.md`
3. Fill in all sections
4. Submit for review via pull request
5. Update the index in this README

## ADR Template

See [template.md](template.md) for the ADR template.

## References

- [ADR GitHub Organization](https://adr.github.io/)
- [Michael Nygard's ADR Article](https://cognitect.com/blog/2011/11/15/documenting-architecture-decisions)
