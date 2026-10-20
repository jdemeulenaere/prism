## ADDED Requirements

### Requirement: Attaching and Lending Handlers Are Coercions
A function value given to an `attached` parameter MUST be wrapped in an `attach` coercion to the attached type, marked when a composition takes it (`@DrivesComposition`), and an attached value given to a plain function parameter in a `plain view` coercion to the plain type. `prism dump-typed-tree` MUST print both, and a local initialized from an attached value MUST have its type.

#### Scenario: Coercions of handlers in the tree
- **WHEN** `prism dump-typed-tree` runs on a file declaring `fun keep(f: attached () -> Unit) {}`, `fun runNow(f: () -> Unit) { f() }` and `fun g(onClick: attached () -> Unit) { keep { println(1) }; runNow(onClick); val again = onClick; keep(again) }`
- **THEN** the closure argument of the first call of `keep` is an `attach` coercion to `attached () -> Unit`, the argument of `runNow` a `plain view` coercion of a copy of `onClick` to `() -> Unit`, and `again` has the type `attached () -> Unit`, its initializer and the argument of the second `keep` being copies

#### Scenario: Content a composition takes
- **WHEN** `prism dump-typed-tree` runs on `fun main() { val c = composition { } }` with `import /prism/compose/runtime`
- **THEN** the argument of `composition` is an `attach` coercion marked as taken by the composition
