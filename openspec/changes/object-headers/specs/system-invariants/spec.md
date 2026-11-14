## ADDED Requirements

### Requirement: Memory Safety by Automatic Sharing
The language MUST guarantee memory safety with no memory management in app code. A value is either immutable and copied, or an object that is shared: the compiler counts the references to each object and frees it when the last one goes away, and a collector that runs between frames frees cycles. Ownership and borrowing MUST stay inside the compiler, as the analysis that removes counting. There MUST be no tracing garbage collector and no lifetime annotations (`'a`).

#### Scenario: Deterministic release of the last reference
- **WHEN** the last reference to an object goes away, because its scope ends or the property that held it is overwritten
- **THEN** the object is freed there, or right after the destruction it happened in, with no pause of a tracing collector

#### Scenario: No memory syntax in app code
- **WHEN** app code shares one object between a list, a composable and a callback
- **THEN** it writes no ownership, borrowing, cloning or lifetime syntax to do so

#### Scenario: While the migration runs
- **WHEN** a stage of the migration to this model (`docs/design/memory-model.md`, decision D-004) is not implemented yet
- **THEN** the `ownership` and `references` specs still describe what the compiler accepts, and a change MUST move the implementation toward this invariant and MUST NOT extend the single-owner rules

## MODIFIED Requirements

### Requirement: First-Class Compose Primitives and Native Hot Reload
The language and runtime MUST provide native support for declarative UI via composable functions, declared `@Composable fun` as in Kotlin (`compose fun`, the earlier spelling, means the same until it is removed), and state objects (`MutableState<T>`), ordinary library values owned like any value, whose observation the compose runtime keeps through ordinary entry points; the compiler MUST know nothing of state.

#### Scenario: Hot reload function pointer swapping
- **WHEN** a composable function body is edited during development
- **THEN** the Tier 1 JIT swaps the function pointer in memory while preserving the existing slot-table UI state

#### Scenario: State owned by data
- **WHEN** a struct holds a `MutableState<Bool>` field, a list of such structs is kept in a remembered state, and an event handler removes one element
- **THEN** the removed element's state is freed deterministically, without a tracing garbage collector, after the pass that removes the nodes showing it, and no handler of the app reports a stale state

## REMOVED Requirements

### Requirement: Pure Zero-Cost Memory Safety
**Reason**: Decision D-004 (`docs/decision-log.md`, 2026-11-14) gives up "one owner per value, zero hidden reference counting": Compose's API assumes shared ownership, three single-owner designs each left rules for the user, and the run-time checks that replaced counting cost more than counting. The invariant "Memory Safety by Automatic Sharing" replaces it.
**Migration**: None for programs yet: the language is unchanged until stage 2 of `docs/design/memory-model.md`. Changes are judged against "Memory Safety by Automatic Sharing" from now on.
