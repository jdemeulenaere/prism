# Proposal: smart-casts

## Why

[D-007](../../../docs/decision-log.md) gives Prism Kotlin's smart casts: this is packet 7 of [`docs/design/surface.md`](../../../docs/design/surface.md) §8, and gate 5 lists "null safety with smart casts". Today a value of type `T?` is used only through `?.`, `?:` or a `when` with a `null` branch: `if (user == null) return` followed by `user.name` is `E4006`, so every null check of a port is rewritten.

It lands in stage 1, since it needs nothing from the memory model, so that the fixtures stage 2 adds are written with Kotlin's null checks. `is` facts arrive with classes and interfaces (packet 9), which reuse the representation and the pass designed here.

## What Changes

- **Stable paths.** A fact attaches to `this`, a parameter, a `val` local, a top-level `val`, a `var` local, or `a.p` where `a` is a stable path and `p` a `val` field. A `var` field, a property with a getter, a list element and a call's result are never narrowed.
- **Null facts**: from `== null` and `!= null`, `!`, `&&`, `||`, a tested `?.` chain, the branches of `if` and `when`, branches that exit (`return`, `break`, `continue`, a call returning `Nothing`, `?: return`), `while` conditions, and an assignment or declaration of a non-null value to a local of nullable type.
- **A narrowed read has the non-null type.** `user.name`, `user.greet()`, `take(user)` and `return user` are accepted where the fact holds. **BREAKING** only for programs that were errors: no program that compiles today changes meaning.
- **`var` locals** are narrowed from a test to their next assignment. A local that a lambda assigns is never narrowed, and one that a loop assigns is not narrowed inside it by a fact from before the loop: such a read is the new `SmartCastImpossible` (`E4040`), which names the assignment.
- **`when (val x = e)`** declares a `val` scoped to the `when`, as in Kotlin.
- **`when` branches give facts**: after a `null` branch the subject is non-null, and a top-level binding (`val v ->`) after a `null` branch binds the payload. **BREAKING**: such a binding had type `T?`.
- **Two library-only annotations**, `@Asserts` and `@TrueForNull`, recorded in the ABI, by which the library's `require`, `check`, `requireNotNull`, `checkNotNull`, `isNullOrEmpty` and `isNullOrBlank` will give facts. This change adds the mechanism; `exceptions-surface` and `stdlib-core` declare the functions.
- **One typed-tree node**, `SmartCast`, a place: the narrowed read is a view of the same value, so moves, borrows, captures and the field guard see one place. MIR lowers it to the existing payload projection; no run-time test is emitted and the backend does not change.
- **A flow pass inside the type checker**: facts live in the scope of the branch that learned them, a union-find over scopes hides, merges or ends a branch's facts in near-constant time, and a join costs the facts of its smaller branch. Its cost is linear in the body, plus one step for each fact about an assigned local that survives a join.
- **Diagnostics**: a nullable used where a fact would have helped gets help naming the test to write, or why the expression cannot be narrowed (a `var` field, a getter, a call).

Not in scope: `is`, `!is` and `as` facts (packet 9; the fact representation has their slot); `!!` (with `exceptions-surface`, as one more source of the same fact); `try`/`catch`; declaring `require`, `check` and the others (they need `throw` and nullable receivers); extensions on nullable receivers; definite assignment of `val`s; local functions (packet 10, which marks the locals they assign as lambdas do).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `type-system`: stable paths, facts and where they hold, narrowed reads, `var` locals, loops, lambdas, annotated functions, the help of a nullable that is not narrowed, the pass's cost.
- `syntax`: `when (val x = e)`.
- `patterns`: facts of `when` branches, a top-level binding after a `null` branch, the subject a `when` declares.
- `extension-functions`: a `.` call on a nullable receiver is rejected only when no fact narrows the receiver.
- `typed-tree`: the `SmartCast` place node.
- `mir`: a smart cast lowers to the payload projection.
- `ownership`: consuming a narrowed path moves the value it is a view of.
- `references`: borrows of a narrowed path; what ends a fact while references exist.
- `standard-library`: the two annotations.
- `compilation-and-abi`: the annotations' flags in the ABI and its hash.
- `formatting`: the subject declaration of a `when`.
- `execution`: narrowed values at run time.
- `diagnostics` (catalog rows, edited in place as its changes always are): the new `E4040`; `E4006`, `E4002`, `E4004` and `E4026` gain the help above; `E4029` covers misuse of the two annotations.

## Impact

Counted on 2026-11-14 over the fixture corpus: 8 fixtures compare a value with `null`, none of them uses the value afterwards, and the 2 fixtures that expect `E4006` for a `.` on a nullable (`extension-functions/plain-call-on-a-nullable-receiver-rejected`, `type-system/safe-navigation-and-elvis-operator-evaluation--plain-access-on-nullable-rejected`) test nothing first: both keep their code, and their messages gain a help line. One scenario changes meaning (`patterns`, "Nullable payload" is untouched; the sentence "a binding at the top binds the whole `T?`" gains its exception). No snapshot of a passing fixture changes: a body without a null test builds the tree it builds today.

Code: `crates/prism-typechecker` (a new `flow.rs`; hooks in `checker/expressions.rs`, `statements.rs`, `names.rs`, `structs.rs`, `assignments.rs`, `ownership.rs`, `closures.rs`, `calls.rs`, `method_calls.rs`, `patterns.rs`, `bodies.rs`; `captures.rs` and `durability.rs` for the new node), `crates/prism-typed-tree` (the node, dump, validation), `crates/prism-mir` (place lowering), `crates/prism-ast` and `crates/prism-parser` (the subject declaration, the annotations), `crates/prism-abi` (two flags), `crates/prism-formatter`, `crates/prism-cli` (diagnostics, timing shapes). `crates/prism-borrowck` and `crates/prism-codegen` do not change.

Compile time: a body that tests nothing pays one comparison per place it reads. Each test, assignment and branch costs a constant number of steps, with an inverse-Ackermann factor for the union-find; a join costs the facts of its smaller branch. Three `compile_timing` shapes are added (`smart-cast-paths`, `smart-cast-nesting`, `smart-cast-assignments`).

It can be applied beside `numeric-tower` and `packages-and-imports`: it edits no library file. It should not be applied at the same time as `overloads`, which edits the same call paths of the type checker.
