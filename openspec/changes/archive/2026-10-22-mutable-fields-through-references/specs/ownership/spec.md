## ADDED Requirements

### Requirement: Owning Closures Copy the Val Paths They Can
A closure that owns its captures MUST copy each captured path that has projections, where the closure is built, when the path's type is `Copy`, its binding is a `val`, it dereferences no `&mut` reference, and every field it reads is a `val` field, since a `var` field may be written through any path (references, "Var Fields Are Writable Through Any Path"). Otherwise the closure MUST own the path's whole binding, merged with the binding's other paths, by the rules for capturing a binding by value.

#### Scenario: Copying a field leaves its binding usable
- **WHEN** `struct User { val id: Int, val name: String }`, `struct Button { val onClick: () -> Int }` and `fun take(u: User) {}` are declared and `fun f(u: User): Button { val b = Button({ u.id + 1 }); take(u); return b }` is checked
- **THEN** the file passes `prism check`: the closure copies `u.id`, and `u` is moved only by `take(u)`

#### Scenario: A non-Copy field takes the whole binding
- **WHEN** `struct User { val id: Int, val name: String }`, `struct Button { val onClick: () -> Int }` and `fun take(u: User) {}` are declared and `fun f(u: User): Button { val b = Button({ u.name.length + u.id }); take(u); return b }` is checked
- **THEN** the borrow checker emits `E5001` at `u` in `take(u)`, with a related location at the closure labelled "value moved into closure here", because the closure owns the whole binding `u` for its path `u.name`, and `u.id` with it

#### Scenario: A var field of a val binding is not copied
- **WHEN** `struct Counter { var n: Int, val label: String }` and `struct Button { val onClick: () -> Int }` are declared and `fun f(c: Counter): Button { val b = Button({ c.n }); println(c.label); return b }` is checked
- **THEN** the borrow checker emits `E5001` at `c` in `c.label`: `c.n` is a `var` field, which a later write through `c` could change, so the closure owns the whole binding `c` rather than a copy that would not see the write

### Requirement: A Top-Level Value's Var Fields Are Writable
The `var` fields of a top-level value MUST be writable through any path, as any value's are (references, "Var Fields Are Writable Through Any Path"): the binding is immutable, not the fields its type declares `var`.

#### Scenario: A var field of a top-level value
- **WHEN** `struct Settings { var volume: Int }`, `val Global: Settings = Settings(1)` and `fun main() { Global.volume = 7; println(Global.volume) }` run with `--check-allocations`
- **THEN** stdout is `7`, and the exit status is 0

## MODIFIED Requirements

### Requirement: No Mutable Top-Level State
Top-level declarations MUST be immutable: a top-level `var` MUST be rejected by the parser with `E2001`, whatever its visibility, with a message saying that mutable state belongs in locals and parameters (and, in UI code, in state handles). Top-level `val` declarations and local `var` declarations MUST be unaffected.

#### Scenario: Top-level var rejected
- **WHEN** a file declares `var counter = 0`, `public var counter: Int = 0` or `package var counter: Int = 0` at top level
- **THEN** the parser rejects the declaration with `E2001`, pointing at `var`

#### Scenario: Top-level val and local var accepted
- **WHEN** a file declares `val LIMIT = 10` at top level and `fun f(): Int { var x = LIMIT; x = x + 1; return x }`
- **THEN** the file typechecks successfully

## REMOVED Requirements

### Requirement: Owning Closures Copy the Paths They Can
**Reason**: A `var` field of a `val` binding can now be written (references, "Var Fields Are Writable Through Any Path"), so the rule that copied such a field where an owning closure is built would show a stale value after a later write; the copy condition now requires every field on the path to be a `val` field.
**Migration**: See "Owning Closures Copy the Val Paths They Can", which keeps the scenarios "Copying a field leaves its binding usable" and "A non-Copy field takes the whole binding", and replaces "A var field of a val binding is copied" with "A var field of a val binding is not copied": copy the field into a `val` before the closure (`val n = c.n`) to keep a snapshot.
