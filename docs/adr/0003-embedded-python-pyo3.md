# ADR-0003: Embedded Python via PyO3

## Status

Accepted

## Context

InfluxDB 3 Core needs extensibility for:

- Custom data processing and transformations
- User-defined triggers and scheduled tasks
- Data enrichment and validation
- Integration with external systems

We needed to provide a way for users to extend the system's functionality without modifying the core codebase, using a language that is:

- Widely known and accessible
- Has a rich ecosystem of libraries
- Can be embedded safely within a Rust application

## Decision

We decided to embed Python via PyO3, allowing users to write plugins and triggers in Python that execute within the InfluxDB process.

**Key implementation details:**

- PyO3 provides safe Rust bindings to the Python interpreter
- Users can write WAL triggers that process data on write
- Scheduled triggers can run periodic tasks
- Python code has access to an API for reading/writing data
- The processing engine manages plugin lifecycle and execution

## Consequences

### Positive

- **Accessibility:** Python is widely known, lowering the barrier to customization
- **Rich ecosystem:** Access to Python's extensive library ecosystem (pandas, numpy, etc.)
- **Rapid development:** Users can quickly prototype and iterate on custom logic
- **Flexibility:** Supports diverse use cases from simple transforms to complex ML inference
- **Sandboxing potential:** Can limit Python's capabilities for safety

### Negative

- **Performance:** Python execution is slower than native Rust code
- **GIL limitations:** Python's Global Interpreter Lock can limit concurrency
- **Memory overhead:** Python runtime adds memory overhead
- **Dependency management:** Users need to manage Python package dependencies
- **Security considerations:** Executing user code requires careful sandboxing

### Neutral

- Plugin development requires Python knowledge
- Processing engine adds complexity to the system
- Debugging spans Rust and Python boundaries

## Alternatives Considered

### Alternative 1: WebAssembly (WASM)

**Description:** Use WASM for sandboxed plugin execution

**Pros:**
- Language agnostic (compile from Rust, Go, C, etc.)
- Strong sandboxing guarantees
- Near-native performance
- Memory safe

**Cons:**
- Smaller ecosystem of libraries
- More complex development workflow
- Limited access to system resources
- Less accessible to typical users

**Why rejected:** WASM's ecosystem is less mature and the development experience is more complex for typical users.

### Alternative 2: Lua Scripting

**Description:** Embed Lua for lightweight scripting

**Pros:**
- Very lightweight runtime
- Fast execution
- Easy to embed
- Good sandboxing

**Cons:**
- Smaller ecosystem
- Less known than Python
- Limited library support for data processing

**Why rejected:** Lua's ecosystem doesn't support the data processing use cases our users need.

### Alternative 3: JavaScript/V8

**Description:** Embed V8 for JavaScript execution

**Pros:**
- Widely known language
- Fast JIT compilation
- Good ecosystem (npm)

**Cons:**
- Large binary size for V8
- Complex embedding
- Less suitable for data science workloads

**Why rejected:** Python's data science ecosystem makes it a better fit for our users.

### Alternative 4: Native Rust Plugins

**Description:** Allow users to compile Rust plugins as dynamic libraries

**Pros:**
- Maximum performance
- Type safety
- No runtime overhead

**Cons:**
- Steep learning curve for users
- Complex compilation and distribution
- ABI stability challenges

**Why rejected:** Too high a barrier for most users who want to add custom logic.

## References

- [PyO3](https://pyo3.rs/)
- [InfluxDB 3 Processing Engine](https://docs.influxdata.com/influxdb3/core/plugins/)
- [Python Data Science Ecosystem](https://www.scipy.org/)
