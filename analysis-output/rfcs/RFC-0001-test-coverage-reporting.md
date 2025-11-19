# RFC-0001: Add Test Coverage Reporting

**Status:** Draft
**Author:** Codebase Analysis
**Created:** 2025-11-19
**Commit Reference:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`

## Summary

Add automated test coverage reporting to the CI pipeline using `cargo-llvm-cov` or `tarpaulin`, with coverage thresholds and trend tracking to improve code quality visibility.

## Motivation

### Problem

Currently, InfluxDB 3 Core has no visibility into test coverage:

1. **No coverage metrics** - Unable to identify undertested code
2. **No trend tracking** - Can't tell if coverage is improving or declining
3. **No PR enforcement** - New code may reduce overall coverage
4. **No targeted testing** - Don't know which modules need more tests

### Evidence

From the codebase analysis:
- 86 test modules found, but coverage percentage unknown
- 35+ files with `#[test]` macros
- No `tarpaulin.toml` or `llvm-cov` configuration
- CI runs tests but doesn't measure coverage

### Impact

- **Quality risk**: Critical code paths may be untested
- **Review burden**: Reviewers can't assess test adequacy
- **Regression risk**: Changes may break untested code silently

## Detailed Design

### Tool Selection: cargo-llvm-cov

Recommend `cargo-llvm-cov` over `tarpaulin`:

| Feature | cargo-llvm-cov | tarpaulin |
|---------|----------------|-----------|
| Speed | Faster | Slower |
| Accuracy | Higher (LLVM) | Good |
| Maintenance | Active | Active |
| Integration | Better GitHub Actions | Good |

### Implementation

#### 1. Add Configuration

Create `.cargo/llvm-cov.toml`:

```toml
[coverage]
# Exclude test utilities and generated code
exclude = [
    "influxdb3_test_helpers/*",
    "influxdb3_load_generator/*",
    "*/tests/*",
]

# Include all workspace crates
include = ["influxdb3*", "iox_query_influxql_rewrite", "object_store_utils"]
```

#### 2. Update CircleCI

Add to `.circleci/config.yml`:

```yaml
coverage:
  docker:
    - image: quay.io/influxdb/rust:ci
  resource_class: 2xlarge+
  steps:
    - checkout
    - run:
        name: Install coverage tools
        command: |
          rustup component add llvm-tools-preview
          cargo install cargo-llvm-cov

    - run:
        name: Run coverage
        command: |
          cargo llvm-cov --workspace \
            --ignore-filename-regex '(tests|test_helpers)' \
            --codecov \
            --output-path codecov.json

    - run:
        name: Upload to Codecov
        command: |
          curl -Os https://cli.codecov.io/latest/linux/codecov
          chmod +x codecov
          ./codecov upload-process \
            --file codecov.json \
            --token $CODECOV_TOKEN

    - run:
        name: Check threshold
        command: |
          COVERAGE=$(cargo llvm-cov --workspace --json | jq '.data[0].totals.lines.percent')
          if (( $(echo "$COVERAGE < 60" | bc -l) )); then
            echo "Coverage $COVERAGE% is below 60% threshold"
            exit 1
          fi
```

#### 3. Add GitHub Status Checks

Add to `.github/workflows/coverage.yml`:

```yaml
name: Coverage

on:
  pull_request:
  push:
    branches: [main]

jobs:
  coverage:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4

      - name: Install Rust
        uses: dtolnay/rust-action@stable
        with:
          components: llvm-tools-preview

      - name: Install cargo-llvm-cov
        uses: taiki-e/install-action@cargo-llvm-cov

      - name: Generate coverage
        run: cargo llvm-cov --workspace --lcov --output-path lcov.info

      - name: Upload to Codecov
        uses: codecov/codecov-action@v4
        with:
          files: lcov.info
          fail_ci_if_error: true
```

#### 4. Add Coverage Badges

Update `README.md`:

```markdown
[![Coverage](https://codecov.io/gh/influxdata/influxdb/branch/main/graph/badge.svg)](https://codecov.io/gh/influxdata/influxdb)
```

### Coverage Thresholds

| Phase | Threshold | Timeline |
|-------|-----------|----------|
| Initial | Report only | Week 1 |
| Baseline | 50% minimum | Week 2 |
| Target | 60% minimum | Month 1 |
| Goal | 70% minimum | Month 3 |

### Per-Crate Targets

| Crate | Target | Rationale |
|-------|--------|-----------|
| influxdb3_write | 75% | Core functionality |
| influxdb3_query_executor | 70% | Query correctness |
| influxdb3_catalog | 70% | Schema integrity |
| influxdb3_wal | 75% | Data durability |
| influxdb3_server | 60% | HTTP handlers |

## Example Usage

### Running Locally

```bash
# Install
cargo install cargo-llvm-cov

# Run with HTML report
cargo llvm-cov --workspace --html --open

# Run specific crate
cargo llvm-cov -p influxdb3_write --html

# Show uncovered lines
cargo llvm-cov --workspace --show-missing-lines
```

### PR Workflow

1. Developer runs `cargo llvm-cov` locally
2. PR triggers CI coverage job
3. Codecov comments on PR with coverage diff
4. Coverage below threshold fails PR

## Implementation Plan

### Week 1
- [ ] Install and configure cargo-llvm-cov
- [ ] Run initial coverage report
- [ ] Identify baseline coverage

### Week 2
- [ ] Add to CircleCI pipeline
- [ ] Configure Codecov integration
- [ ] Add GitHub status check

### Week 3
- [ ] Set initial thresholds
- [ ] Add README badge
- [ ] Document in CONTRIBUTING.md

## Backwards Compatibility

No impact on existing functionality. This is purely additive tooling.

## Alternatives Considered

### 1. Tarpaulin

```bash
cargo install cargo-tarpaulin
cargo tarpaulin --workspace
```

**Rejected:** Slower, less accurate than LLVM-based coverage.

### 2. grcov

```bash
RUSTFLAGS='-Cinstrument-coverage' cargo build
grcov . --binary-path ./target/debug/ -o coverage/
```

**Rejected:** More complex setup, cargo-llvm-cov wraps this better.

### 3. Codecov without CI

**Rejected:** Loses enforcement capability and PR integration.

## Open Questions

1. **Threshold enforcement**: Should we block PRs immediately or start with warnings?
   - Recommendation: Warnings for month 1, then enforce

2. **Exclusions**: Should we exclude integration tests from coverage calculation?
   - Recommendation: Yes, focus on unit test coverage

3. **Cost**: Codecov pricing for private repos?
   - Note: Free for public repos, $5/user/month for private

## Success Criteria

- [ ] Coverage reports generated on every PR
- [ ] Codecov integration working with PR comments
- [ ] Baseline coverage measured and documented
- [ ] Coverage trending visible in dashboard
- [ ] Threshold enforcement enabled

## Effort Estimation

**Total: 2-3 dev-days**

| Task | Days |
|------|------|
| Tool installation and config | 0.5 |
| CI integration | 0.5 |
| Codecov setup | 0.5 |
| Documentation | 0.5 |
| Testing and refinement | 0.5 |

## Required Approvals

- [ ] Engineering Lead
- [ ] DevOps/CI Team

## References

- [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov)
- [Codecov Documentation](https://docs.codecov.com/)
- [Rust Code Coverage Guide](https://doc.rust-lang.org/rustc/instrument-coverage.html)
