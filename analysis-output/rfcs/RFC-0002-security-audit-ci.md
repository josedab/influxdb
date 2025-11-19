# RFC-0002: Add Security Audit to CI

**Status:** Draft
**Author:** Codebase Analysis
**Created:** 2025-11-19
**Commit Reference:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`

## Summary

Add automated security vulnerability scanning to the CI pipeline using `cargo-audit` and `cargo-deny`, with automated alerts and PR blocking for critical vulnerabilities.

## Motivation

### Problem

InfluxDB 3 Core currently has no automated security scanning:

1. **No vulnerability detection** - Depends on manual review
2. **644+ transitive dependencies** - Too many to track manually
3. **No license compliance** - Potential legal risks
4. **No supply chain protection** - Vulnerable to compromised dependencies

### Evidence

From codebase analysis:
- `cargo audit` not installed in CI
- No `deny.toml` configuration
- Large dependency tree without automated scanning
- Security-conscious design (rustls, no OpenSSL) but no ongoing monitoring

### Impact

- **Security risk**: Known vulnerabilities may go unnoticed
- **Compliance risk**: License incompatibilities
- **Reputation risk**: Security incidents from known vulnerabilities

## Detailed Design

### Tools

1. **cargo-audit**: Checks dependencies against RustSec Advisory Database
2. **cargo-deny**: License checking, duplicate detection, source verification

### Implementation

#### 1. Add cargo-audit Configuration

Create `audit.toml`:

```toml
[advisories]
db-path = "~/.cargo/advisory-db"
db-urls = ["https://github.com/rustsec/advisory-db"]
vulnerability = "deny"
unmaintained = "warn"
yanked = "warn"
notice = "warn"

[advisories.ignore]
# Temporarily ignore specific advisories with justification
# "RUSTSEC-2023-XXXX" = "Waiting for upstream fix, not exploitable in our usage"
```

#### 2. Add cargo-deny Configuration

Create `deny.toml`:

```toml
[advisories]
vulnerability = "deny"
unmaintained = "warn"
yanked = "warn"
notice = "warn"

[licenses]
unlicensed = "deny"
copyleft = "warn"
allow = [
    "MIT",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "MPL-2.0",
    "Unicode-DFS-2016",
]
confidence-threshold = 0.8

[bans]
multiple-versions = "warn"
wildcards = "allow"
highlight = "all"
deny = [
    # Deny specific crates
    # { name = "openssl" }
]

[sources]
unknown-registry = "deny"
unknown-git = "warn"
allow-registry = ["https://github.com/rust-lang/crates.io-index"]
allow-git = [
    "https://github.com/influxdata/influxdb3_core",
]
```

#### 3. Update CircleCI

Add to `.circleci/config.yml`:

```yaml
security-audit:
  docker:
    - image: quay.io/influxdb/rust:ci
  steps:
    - checkout

    - run:
        name: Install security tools
        command: |
          cargo install cargo-audit cargo-deny

    - run:
        name: Run cargo-audit
        command: |
          cargo audit --deny warnings

    - run:
        name: Run cargo-deny
        command: |
          cargo deny check

    - run:
        name: Check for outdated dependencies
        command: |
          cargo outdated --exit-code 1 || true  # Warn only
```

#### 4. Add GitHub Actions Workflow

Create `.github/workflows/security.yml`:

```yaml
name: Security Audit

on:
  push:
    branches: [main]
  pull_request:
  schedule:
    - cron: '0 0 * * *'  # Daily at midnight

jobs:
  audit:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4

      - name: Run cargo-audit
        uses: rustsec/audit-check@v1.4.1
        with:
          token: ${{ secrets.GITHUB_TOKEN }}

  deny:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4

      - name: Run cargo-deny
        uses: EmbarkStudios/cargo-deny-action@v1
        with:
          log-level: warn
          command: check
          arguments: --all-features
```

#### 5. Add Dependabot

Create `.github/dependabot.yml`:

```yaml
version: 2
updates:
  - package-ecosystem: "cargo"
    directory: "/"
    schedule:
      interval: "weekly"
    open-pull-requests-limit: 10
    groups:
      arrow:
        patterns:
          - "arrow*"
          - "parquet"
          - "datafusion*"
      tokio:
        patterns:
          - "tokio*"
    ignore:
      # Ignore major version updates that need manual review
      - dependency-name: "*"
        update-types: ["version-update:semver-major"]
```

### Alert Configuration

#### Slack Integration

```yaml
# In CircleCI
- run:
    name: Notify on vulnerability
    when: on_fail
    command: |
      curl -X POST -H 'Content-type: application/json' \
        --data '{"text":"🚨 Security vulnerability found in influxdb3"}' \
        $SLACK_WEBHOOK_URL
```

#### GitHub Security Advisories

Enable in repository settings to receive automatic alerts for vulnerable dependencies.

### Response Process

1. **Critical/High**: Block PRs, fix within 24 hours
2. **Medium**: Block PRs, fix within 1 week
3. **Low**: Warn, fix in next release
4. **Unmaintained**: Evaluate alternatives within 1 month

## Example Output

```bash
$ cargo audit
    Fetching advisory database from `https://github.com/RustSec/advisory-db.git`
    Scanning Cargo.lock for vulnerabilities (644 crate dependencies)
Crate:     smallvec
Version:   1.10.0
Title:     Buffer overflow in SmallVec::insert_many
Date:      2023-01-01
ID:        RUSTSEC-2023-0001
URL:       https://rustsec.org/advisories/RUSTSEC-2023-0001
Solution:  Upgrade to >=1.10.1

error: 1 vulnerability found!
```

## Implementation Plan

### Day 1
- [ ] Install cargo-audit and cargo-deny
- [ ] Create configuration files
- [ ] Run initial audit
- [ ] Document known issues

### Day 2
- [ ] Add to CircleCI
- [ ] Add GitHub Actions workflow
- [ ] Configure Dependabot
- [ ] Set up Slack alerts

### Day 3
- [ ] Test PR blocking
- [ ] Document response process
- [ ] Update CONTRIBUTING.md

## Backwards Compatibility

No impact on existing functionality. May initially fail CI if vulnerabilities exist.

### Migration Strategy

1. Run audit in warning mode first
2. Fix critical vulnerabilities
3. Enable blocking mode
4. Address remaining warnings

## Alternatives Considered

### 1. Snyk

**Rejected:** Additional cost, cargo-audit is sufficient for Rust.

### 2. GitHub Dependabot Only

**Rejected:** Doesn't check RustSec database, less comprehensive.

### 3. Manual Periodic Audits

**Rejected:** Doesn't scale, easy to miss issues.

## Open Questions

1. **Initial vulnerabilities**: How do we handle existing issues?
   - Recommendation: Document and create tracking issues

2. **False positives**: How do we handle non-applicable advisories?
   - Recommendation: Use `audit.toml` ignore with justification

3. **Private advisories**: Do we need early access?
   - Note: RustSec provides early access for verified projects

## Success Criteria

- [ ] Zero critical/high vulnerabilities in CI
- [ ] Daily automated scans running
- [ ] PR blocking enabled for vulnerabilities
- [ ] Alert system working
- [ ] Response process documented

## Effort Estimation

**Total: 1-2 dev-days**

| Task | Days |
|------|------|
| Tool installation and config | 0.25 |
| CI integration | 0.5 |
| Alert setup | 0.25 |
| Documentation | 0.25 |
| Initial vulnerability fixes | 0.5 |

## Required Approvals

- [ ] Security Team
- [ ] Engineering Lead

## References

- [RustSec Advisory Database](https://rustsec.org/)
- [cargo-audit](https://github.com/RustSec/rustsec/tree/main/cargo-audit)
- [cargo-deny](https://github.com/EmbarkStudios/cargo-deny)
- [GitHub Dependabot](https://docs.github.com/en/code-security/dependabot)
