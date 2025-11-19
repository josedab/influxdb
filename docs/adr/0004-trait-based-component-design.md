# ADR-0004: Trait-Based Component Design

## Status

Accepted

## Context

InfluxDB 3 Core is a complex system with multiple interacting components:

- Write buffer for data ingestion
- Query executor for data retrieval
- WAL for durability
- Catalog for metadata
- Caches for performance

We needed an architecture that:

- Enables clear separation of concerns
- Facilitates testing through dependency injection
- Allows different implementations for different deployment scenarios
- Makes the system modular and maintainable

## Decision

We decided to use Rust traits to define component interfaces, with concrete implementations provided at runtime through dependency injection.

**Key implementation details:**

- Core behaviors are defined as traits (e.g., `WriteBuffer`, `Wal`, `ChunkContainer`)
- Components receive dependencies as `Arc<dyn Trait>` parameters
- Different implementations can be swapped for testing or different deployments
- The server wires together the concrete implementations at startup

## Consequences

### Positive

- **Testability:** Components can be tested with mock implementations
- **Modularity:** Clear interfaces between components
- **Flexibility:** Easy to swap implementations (e.g., in-memory vs. persistent storage)
- **Documentation:** Traits serve as documentation of component contracts
- **Decoupling:** Components don't depend on concrete implementation details

### Negative

- **Indirection:** Dynamic dispatch adds slight runtime overhead
- **Complexity:** More traits and types to understand
- **Boilerplate:** Need to define traits and implement them for each component
- **Arc overhead:** Reference counting overhead for shared ownership

### Neutral

- Follows common Rust patterns for dependency injection
- Similar to interface-based design in other languages
- Requires careful trait design to avoid leaky abstractions

## Alternatives Considered

### Alternative 1: Concrete Types Only

**Description:** Use concrete types directly without trait abstractions

**Pros:**
- Simpler code with less indirection
- Static dispatch for better performance
- Easier to understand call chains

**Cons:**
- Hard to test components in isolation
- Tight coupling between components
- Difficult to swap implementations

**Why rejected:** Testing and modularity are too important to sacrifice.

### Alternative 2: Generic Parameters

**Description:** Use generics instead of trait objects for dependency injection

**Pros:**
- Static dispatch (no vtable overhead)
- Better compiler optimization
- Type-level guarantees

**Cons:**
- Viral generics spread through the codebase
- Longer compile times
- Complex type signatures
- Harder to work with dynamic selection

**Why rejected:** The complexity of pervasive generics outweighs the performance benefits for our use case.

### Alternative 3: Service Locator Pattern

**Description:** Use a global service registry to look up components

**Pros:**
- Simple to add new services
- Easy to access from anywhere

**Cons:**
- Hidden dependencies
- Hard to reason about initialization order
- Global mutable state
- Testing difficulties

**Why rejected:** Explicit dependency injection is clearer and more testable.

## References

- [Rust API Guidelines - Dependency Injection](https://rust-lang.github.io/api-guidelines/)
- [Designing for Testability in Rust](https://doc.rust-lang.org/book/ch11-00-testing.html)
- [Arc and Dynamic Dispatch](https://doc.rust-lang.org/book/ch17-02-trait-objects.html)
