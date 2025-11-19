# RFC-0004: Refactor HTTP Module

**Status:** Draft
**Author:** Codebase Analysis
**Created:** 2025-11-19
**Commit Reference:** `33d88efddebf9b45eb2d3377f92d1d82e69ed2a1`

## Summary

Refactor `influxdb3_server/src/http.rs` (2,800+ lines) into smaller, focused modules to improve maintainability, testability, and code navigation.

## Motivation

### Problem

The HTTP module has grown too large:

1. **2,800+ lines** in a single file
2. **40+ endpoints** mixed together
3. **Multiple concerns** (routing, handlers, formatting)
4. **Hard to navigate** and understand
5. **Testing complexity** increases with file size

### Evidence

From codebase analysis:
- `influxdb3_server/src/http.rs` is one of the largest files
- Contains write handlers, query handlers, management handlers, all mixed
- High cognitive load for contributors

### Impact

- **Maintenance burden**: Changes affect unrelated code
- **Review difficulty**: Large PRs touch many concerns
- **Onboarding friction**: Hard to understand structure

## Detailed Design

### Proposed Structure

```
influxdb3_server/src/
├── lib.rs              # Server lifecycle
├── http/
│   ├── mod.rs          # HTTP server setup, routing
│   ├── write.rs        # Write endpoint handlers
│   ├── query.rs        # Query endpoint handlers
│   ├── management.rs   # Database/table/token management
│   ├── system.rs       # Health, metrics, version
│   ├── auth.rs         # Authentication middleware
│   ├── format.rs       # Response formatting
│   └── error.rs        # HTTP error types
├── grpc.rs             # gRPC Flight server
└── all_paths.rs        # Route constants
```

### Module Responsibilities

#### `http/mod.rs` - Router Setup
```rust
pub struct HttpApi<W, Q, T> {
    common_state: CommonServerState,
    write_handler: WriteHandler<W>,
    query_handler: QueryHandler<Q>,
    management_handler: ManagementHandler,
    system_handler: SystemHandler,
}

impl<W, Q, T> HttpApi<W, Q, T> {
    pub async fn route_request(&self, req: Request<Body>) -> Response<Body> {
        let path = req.uri().path();
        let method = req.method();

        match (method, path) {
            // Write routes
            (POST, "/write" | "/api/v2/write" | "/api/v3/write_lp") =>
                self.write_handler.handle(req).await,

            // Query routes
            (_, "/api/v3/query_sql" | "/api/v3/query_influxql" | "/query") =>
                self.query_handler.handle(req).await,

            // Management routes
            (POST, p) if p.starts_with("/api/v3/configure/") =>
                self.management_handler.handle(req).await,

            // System routes
            (GET, "/health" | "/ping" | "/metrics") =>
                self.system_handler.handle(req).await,

            _ => not_found(),
        }
    }
}
```

#### `http/write.rs` - Write Handlers
```rust
pub struct WriteHandler<W> {
    write_buffer: Arc<W>,
    authorizer: Arc<dyn Authorizer>,
}

impl<W: WriteBuffer> WriteHandler<W> {
    pub async fn handle(&self, req: Request<Body>) -> Response<Body> {
        match req.uri().path() {
            "/write" => self.write_v1(req).await,
            "/api/v2/write" => self.write_v2(req).await,
            "/api/v3/write_lp" => self.write_v3(req).await,
            _ => not_found(),
        }
    }

    async fn write_v1(&self, req: Request<Body>) -> Response<Body> { ... }
    async fn write_v2(&self, req: Request<Body>) -> Response<Body> { ... }
    async fn write_v3(&self, req: Request<Body>) -> Response<Body> { ... }
}
```

#### `http/query.rs` - Query Handlers
```rust
pub struct QueryHandler<Q> {
    query_executor: Arc<Q>,
    authorizer: Arc<dyn Authorizer>,
}

impl<Q: QueryExecutor> QueryHandler<Q> {
    pub async fn handle(&self, req: Request<Body>) -> Response<Body> {
        match req.uri().path() {
            "/query" => self.query_v1(req).await,
            "/api/v3/query_sql" => self.query_sql(req).await,
            "/api/v3/query_influxql" => self.query_influxql(req).await,
            _ => not_found(),
        }
    }
}
```

#### `http/format.rs` - Response Formatting
```rust
pub async fn format_query_response(
    stream: SendableRecordBatchStream,
    format: QueryFormat,
) -> Result<Response<Body>, Error> {
    match format {
        QueryFormat::Json => format_json(stream).await,
        QueryFormat::Jsonl => format_jsonl(stream).await,
        QueryFormat::Csv => format_csv(stream).await,
        QueryFormat::Parquet => format_parquet(stream).await,
        QueryFormat::Pretty => format_pretty(stream).await,
    }
}
```

#### `http/error.rs` - Error Handling
```rust
#[derive(Debug, Error)]
pub enum HttpError {
    #[error("Bad request: {0}")]
    BadRequest(String),

    #[error("Unauthorized: {0}")]
    Unauthorized(String),

    #[error("Not found: {0}")]
    NotFound(String),

    #[error("Internal error: {0}")]
    Internal(String),
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response<Body> {
        let status = match &self {
            HttpError::BadRequest(_) => StatusCode::BAD_REQUEST,
            HttpError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            HttpError::NotFound(_) => StatusCode::NOT_FOUND,
            HttpError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };

        Response::builder()
            .status(status)
            .body(Body::from(self.to_string()))
            .unwrap()
    }
}
```

### Migration Strategy

1. **Phase 1**: Create new module structure, copy code
2. **Phase 2**: Update imports, ensure compilation
3. **Phase 3**: Run all tests, fix failures
4. **Phase 4**: Remove old code
5. **Phase 5**: Additional refactoring within modules

### Test Updates

Move tests to corresponding modules:

```rust
// http/write.rs
#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_write_v3_success() {
        let handler = WriteHandler::new(...);
        let req = create_test_request("cpu value=1");
        let response = handler.write_v3(req).await;
        assert_eq!(response.status(), 200);
    }
}
```

## Implementation Plan

### Week 1
- [ ] Create module structure
- [ ] Move write handlers
- [ ] Move query handlers
- [ ] Update imports

### Week 2
- [ ] Move management handlers
- [ ] Move system handlers
- [ ] Extract formatting and error code
- [ ] Run tests, fix failures

### Week 3
- [ ] Remove old http.rs
- [ ] Update documentation
- [ ] Review and cleanup

## Backwards Compatibility

No external API changes. Internal refactoring only.

## Alternatives Considered

### 1. Split by API Version

```
http/
├── v1/
├── v2/
└── v3/
```

**Rejected:** Code duplication, shared logic harder to maintain.

### 2. Keep Single File with Better Organization

**Rejected:** File size still problematic, doesn't solve navigation.

### 3. Use Router Framework (axum, actix-web)

**Deferred:** Larger change, can consider after this refactoring.

## Open Questions

1. **Handler trait**: Should we create a trait for handlers?
   - Recommendation: Not initially, evaluate after refactoring

2. **Shared utilities**: Where do helper functions live?
   - Recommendation: `http/util.rs` if needed

3. **Testing strategy**: Unit tests per module or integration tests?
   - Recommendation: Both, unit tests first

## Success Criteria

- [ ] No file exceeds 1000 lines
- [ ] Each module has single responsibility
- [ ] All existing tests pass
- [ ] Code coverage maintained or improved
- [ ] Navigation time reduced (subjective)

## Effort Estimation

**Total: 5-8 dev-days**

| Task | Days |
|------|------|
| Module structure design | 0.5 |
| Move write handlers | 1 |
| Move query handlers | 1 |
| Move management/system | 1 |
| Extract utilities | 1 |
| Test updates | 1 |
| Review and cleanup | 1 |

## Required Approvals

- [ ] Engineering Lead
- [ ] Core Contributors

## References

- [Rust Module System](https://doc.rust-lang.org/book/ch07-00-managing-growing-projects-with-packages-crates-and-modules.html)
- [Clean Code: Single Responsibility](https://blog.cleancoder.com/uncle-bob/2014/05/08/SingleReponsibilityPrinciple.html)
