# Prism System Invariants

## Purpose
The system invariants define the permanent, non-negotiable architectural rules of the Prism programming language that all compiler components, tooling, and runtime layers must uphold. Unlike the other specs, these are design constraints rather than a description of implemented behavior: several apply to subsystems that do not exist yet (code generation, hot reload, the memory model), or only in part (the build cache, which avoids Phase 2 only), described in `docs/architecture.md`. Every change, including those building planned subsystems, MUST preserve them.

## Requirements

### Requirement: Single File as Compilation Unit and Explicit Export Boundaries
Any `.prism` source file MUST compile independently into native machine code, with default private visibility and explicit types on exported boundaries.

#### Scenario: Default private visibility
- **WHEN** a declaration omits a visibility modifier
- **THEN** it is visible only within its declaring source file

#### Scenario: Explicit types on exported signatures
- **WHEN** a declaration is marked `public` or `package`
- **THEN** it MUST specify explicit parameter types and an explicit return type to permit independent Phase 1 ABI extraction, except that a function with a block body and no return type returns `Unit`, a type Phase 1 reads from the syntax alone (user direction 2026-10-20)

#### Scenario: Block-bodied exports return Unit
- **WHEN** `lib/greet.prism` declares `public fun greet(name: String) { println(name) }` without a return type, and `app/main.prism` imports `/lib/greet` and calls `greet("Ada")`
- **THEN** both files check, Phase 1 records `greet` as returning `Unit` without reading its body, and the program prints `Ada`; `public fun twice(x: Int) = x * 2` is still rejected, since its type would come from its body

### Requirement: Zero Mandatory Build Files and Zero Marker Files
A Prism workspace MUST require no build configuration files (`build.gradle`, `Cargo.toml`, `CMakeLists.txt`) and no marker files (`.prism-root`, `.git`).

#### Scenario: Pure path workspace root discovery
- **WHEN** the compiler discovers a project root
- **THEN** it derives the root path strictly by matching the file path against its declared package statement

### Requirement: Deterministic Hermetic Builds and Compilation Avoidance
The compilation artifact of any source file MUST be a pure, deterministic function of the file content, direct import ABI hashes, compiler version, and target triple.

#### Scenario: Identical inputs produce cache hit
- **WHEN** none of the compilation inputs have changed
- **THEN** compilation MUST be avoided completely

### Requirement: Kotlin Syntax Familiarity without Grammatical Ambiguity
Prism syntax MUST provide Kotlin-like ergonomics while maintaining unambiguous, deterministic Pratt parsing.

#### Scenario: Familiar expression and declaration constructs
- **WHEN** writing Prism code using `fun`, `val`, `var`, `struct`, `enum`, `when`, `if`, and `T?`
- **THEN** the syntax parses deterministically without grammatical ambiguities

### Requirement: Pure Zero-Cost Memory Safety
The language MUST guarantee memory safety through single-owner value semantics and deterministic destruction without a runtime GC, without hidden ARC, and without explicit lifetime annotations (`'a`).

#### Scenario: Deterministic cleanup with zero runtime overhead
- **WHEN** an owned resource leaves lexical scope
- **THEN** it is freed deterministically with zero GC pauses and zero reference-counter increments or decrements

### Requirement: First-Class Compose Primitives and Native Hot Reload
The language and runtime MUST provide native support for declarative UI via the `compose` keyword and state objects (`MutableState<T>`), ordinary library values owned like any value, whose observation the compose runtime keeps through ordinary entry points; the compiler MUST know nothing of state.

#### Scenario: Hot reload function pointer swapping
- **WHEN** a composable function body is edited during development
- **THEN** the Tier 1 JIT swaps the function pointer in memory while preserving the existing slot-table UI state

#### Scenario: State owned by data
- **WHEN** a struct holds a `MutableState<Bool>` field, a list of such structs is kept in a remembered state, and an event handler removes one element
- **THEN** the removed element's state is freed without a garbage collector or a reference count, after the pass that removes the nodes showing it, and no handler of the app reports a stale state

## Design Rationale

Decisions from `library-state` (C9's sixth packet, user direction 2026-10-21 in `docs/milestone-2-review-notes.md`: "I just want `MutableState` to be in a pure separate library that the compiler isn't aware of"; the rest decided while proposing, applying and reviewing it, logged in `docs/decisions-for-review.md`):

- **Invariant 6 amended** (D10, user direction 2026-10-21). State objects are ordinary library values owned like any value, whose observation the compose runtime keeps; no generational state handles remain, and the compiler knows nothing of state. The scenario "State owned by data" holds unchanged.
