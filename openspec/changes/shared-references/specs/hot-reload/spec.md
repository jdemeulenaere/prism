## ADDED Requirements

### Requirement: Shares Keep Their Counts Across Reloads
A share made before a reload MUST keep its count and contents: closures and values holding shares keep them, the new code reads and writes through them, and every share is still dropped exactly once.

#### Scenario: A share held by a closure across a reload
- **WHEN** `struct Counter { var n: Int }`, `struct Button { val onClick: () -> Unit }` and `fun bump(c: &Counter) { c.n += 1; println(c.n) }` are declared and `fun main() { val c = Rc(Counter(0)); val b = Button({ bump(c) }); var i = 0; while (i < 3) { b.onClick(); i += 1 } }` runs under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` makes `bump` add 10, with `--check-allocations`
- **THEN** stdout holds `1`, `11` and `21`, and stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`
