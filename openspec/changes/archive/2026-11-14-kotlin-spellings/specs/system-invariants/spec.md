# Spec Delta: system-invariants

## MODIFIED Requirements

### Requirement: First-Class Compose Primitives and Native Hot Reload
The language and runtime MUST provide native support for declarative UI via composable functions, declared `@Composable fun` as in Kotlin (`compose fun`, the earlier spelling, means the same until it is removed), and state objects (`MutableState<T>`), ordinary library values owned like any value, whose observation the compose runtime keeps through ordinary entry points; the compiler MUST know nothing of state.

#### Scenario: Hot reload function pointer swapping
- **WHEN** a composable function body is edited during development
- **THEN** the Tier 1 JIT swaps the function pointer in memory while preserving the existing slot-table UI state

#### Scenario: State owned by data
- **WHEN** a struct holds a `MutableState<Bool>` field, a list of such structs is kept in a remembered state, and an event handler removes one element
- **THEN** the removed element's state is freed without a garbage collector or a reference count, after the pass that removes the nodes showing it, and no handler of the app reports a stale state
