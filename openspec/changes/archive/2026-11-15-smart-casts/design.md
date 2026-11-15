# Design: smart-casts

## Context

See `proposal.md` for the motivation. What the code does today:

- **A nullable is opened by syntax only.** `?.` builds a chain whose `NonNullPayload` node leaves it with `null` (`open_chain`, `close_chain` in `checker/coercions.rs`), `?:` joins two operands (`infer_binary_op` in `checker/expressions.rs`), and a `when` matches `null` and patterns of the payload (`checker/patterns.rs`, `Pattern::NonNull`). A member read with `.` on a `T?` is `E4006` (`member_type` in `checker/structs.rs`), and so is a `.` call of an extension (`method_call_on` in `checker/method_calls.rs`, with help suggesting `?.`).
- **The checker is one forward pass over each body** (`check_function_body_in_scope` in `checker/bodies.rs`). `if`, `when`, loops, closures and the short-circuit operators are checked where they are met (`infer_expr_kind`, `infer_when_expr`, `check_statement`, `check_closure`), with nothing recorded between a condition and its branches.
- **Places are nodes.** A read of a local is `Local`, of a field `Field { base, .. }` through explicit `Deref` nodes, of a top-level value `TopLevelValue` (`symbol_node` in `checker/names.rs`, `build_member_access` in `checker/structs.rs`). A consumed place is wrapped in `Move` or `Copy` (`consume`), a lent one in `Borrow` (`borrow` in `checker/ownership.rs`).
- **MIR already has the projection.** `Projection::Payload` is "the payload of a nullable that is not `null`", and the borrow checker folds it into the nullable: a move of `(u as payload)` moves `u` (`move_paths.rs`).
- **Jumps have type `Nothing`**, but a block that ends with one has type `Unit` (`check_block`), so "this branch exits" cannot be read from a branch's type.
- **Library facts travel as flags.** `@Keeper`, `@DrivesComposition`, `@TrackCaller` and `@ObservableRead` are argument-free annotations, library-only (`E3002`), recorded on ABI entries and hashed (`prism_abi::ExportedSymbol`).

File names: the checker is being split from `checker.rs` into files under `checker/` while this is written; the names above are those of the split, and the function names are the reference.

Constraints: the memory model is being replaced ([`memory-model.md`](../../../docs/design/memory-model.md)), so nothing here extends the borrow checker, the field guard, keepers or durability; the new node is given to them as a step they already know. `throw`, `!!`, `is`, classes and nullable receivers do not exist yet.

Baselines assumed: `kotlin-spellings` and `kotlin-format` have landed; `object-headers` is landing; `numeric-tower`, `packages-and-imports` and `uniform-words` are proposed. None changes what this design relies on. `uniform-words` takes `E4039`, so this change takes `E4040`; the first task reconciles.

## Reconciliation (2026-11-14, at apply)

Checked against `main` at `48db8358`, with `kotlin-spellings`, `kotlin-format` and `pool-allocator` archived and the type checker split into `checker/*.rs` (`crates/prism-typechecker/README.md`). `numeric-tower`, `uniform-words` and `overloads` have not landed, so `is` and `as` do not exist; `packages-and-imports` is being applied beside this change (it owns `imports.rs`, `names.rs`, `declarations.rs`, the resolver and `prism-cli`'s workspace and cache code).

- **Specs.** The three MODIFIED blocks ("Safe-Navigation Calls", "Nullable Subjects Match Patterns of Their Payload", "Library Annotations") still sit on the main text they were written against: each keeps every scenario of its requirement, and "Library Annotations" counts six annotations in main, eight here. No ADDED requirement exists in main. `openspec validate smart-casts --strict` prints `Change 'smart-casts' is valid` and nothing else.
- **`E4040`.** `E4038` is the last code of the catalog; `E4039` is reserved by `uniform-words` (proposed), `E4041` by `overloads`. This change keeps `E4040` and leaves `E4039` unused until `uniform-words` lands.
- **Functions.** Every function the tasks name exists under the name given: `symbol_node`, `bind_local` (`checker/names.rs`), `build_member_access`, `member_type` (`checker/structs.rs`), `infer_binary_op`, `infer_expr_expecting`, `check_expr` (`checker/expressions.rs`), `infer_when_expr`, `check_statement`, `check_local`, `check_block` (`checker/statements.rs`), `check_closure`, `enter_closure`, `exit_closure` (`checker/closures.rs`), `check_assignment`, `assignment_target` (`checker/assignments.rs`), `borrow`, `write_through`, `pass_receiver`, `infer_unary_op`, `check_move_source` (`checker/ownership.rs`), `fit` (`checker/coercions.rs`), `infer_operator_unary` (`checker/operators.rs`), `call_found_extension`, `call_extension`, `method_call_on` (`checker/method_calls.rs`), `build_call_with_context` (`checker/calls.rs`), `bind_pattern_name` (`checker/patterns.rs`), `start_body`, `finish_body` (`checker/bodies.rs`), `check_annotations`, `register_function_decl`, `register_extension_decl` (`checker/declarations.rs`), `ingest_file_abi` (`checker/imports.rs`), `parse_when`, `when_subject`, `hash_expr_span_free`, `is_library_annotation`, `FORMAT_VERSION`, `CORPUS_CHECKS`, `LINEAR_DEPTH` and `DEPTHS`.
- **What moved, and what this apply does differently from the task list.**
  - *Three `if` sites, not two.* An `if`/`else` whose value is discarded is checked by `infer_discarded_expr` (`checker/statements.rs`), beside `check_expr_kind` and `infer_expr_kind`. All three open, end and join the branches' scopes through one helper.
  - *`FlowFacts` lives in `BodyBuilder`* (`builder.rs`), not in a field of `TypeChecker` saved by `BodyContext`. The builder is already the value `start_body` replaces and `infer_declaration` swaps, so the facts of a body are reset and swapped with its arenas, no mode field is added to the list of the crate's README, and the checker struct, which `packages-and-imports` edits, is not touched.
  - *Reads are narrowed in `infer_expr_kind`* (the `Ident` and `This` arms), not inside `symbol_node`: `names.rs` belongs to the other implementer, and `assignment_target`'s binding arm calls `symbol_node` directly, so the place an assignment replaces keeps its declared type without a flag. `infer_unary_op`'s `BorrowMut` arm unwraps the smart cast its operand may be.
  - *The lambda depth of a local* is not recorded in `bind_local`: `BodyBuilder` already knows whether a local is older than the innermost open closure (`is_capture`), which is the question D7 asks.
- **Rules the design did not state, found while applying** (D15 to D21 below).
- **Scenarios corrected.** "Elvis with a return" wrote `val n = u?.nick ?: return 0`, which moves a `String` out of a field (`E4017` today, with or without smart casts): it now tests `u?.nick?.length`. "A tree without tests has no smart cast" named fixtures that compare nothing with `null`, but a declaration with a nullable type and a `when` with a `null` branch give facts too: it now names the fixtures whose sources hold neither `null` nor a nullable type, which is what `a_tree_without_tests_has_no_smart_cast` checks. A requirement was added for D15 and D16 ("A Test Against Null Reads the Declared Type").

## Goals / Non-Goals

**Goals:** Kotlin's smart casts for null facts, by the rules of `surface.md` §2; a fact representation and a pass that `is` facts enter without change; a cost linear in the body; no change to the borrow checker or the backend; no change to a body that tests nothing.

**Non-Goals:** `is` and `as` facts; `!!`; `try`; contracts written by users; definite assignment; facts about properties with getters or `var` properties, in any form; inferring from equality with a non-null value (`x == y`); keeping facts across a `do`/`while` body that always runs once.

## Decisions

### D1. Stable paths, and which exist today

A **path** is a root and a list of fields. Kotlin's three rules (`surface.md` §2) read on today's language:

| Rule | Today |
|---|---|
| 1. `this`, a parameter, a `val` local, the subject a `when` declares | The same bindings, and a top-level `val`, which is rule 3's stored final property with no receiver: it is immutable and initialized once. |
| 2. A `var` local that no lambda assigns, from the test to its next assignment | The same (D5, D6, D7). |
| 3. `a.p`, `a` stable, `p` a stored final `val` property | `p` is a `val` field of a struct, in any file: the ABI records each field's `var` flag. The field is reached through the references, boxes and shares around `a`, as a field read is. |

Never stable: a `var` field, an extension property (it has a getter), a list element, a call's result, a safe navigation, and a binding whose *own* type is a reference to, or a box or share of, a nullable (`r: &String?`, `h: Heap<String?>`): its payload is behind the pointer, where "the whole local" is not what a consuming use would move. Such a binding keeps reading as `(&T)?` (`references`, the borrowed-nullable view), which `?:` and a `val` open. A nullable reference (`(&T)?`) and a nullable box (`Heap<T>?`) are ordinary nullables and are narrowed.

Kotlin restricts rule 3 to the property's module; Prism does not (`surface.md` §2).

**Identity.** A path gets a `PathId` the first time a condition tests it or an assignment gives it a fact: a root's id by its `LocalId` (or its declaration path, for a top-level value), a field's by `(parent id, field index)` in one hash map. A place node that is read looks its id up only when its base has one, so a body that tests nothing never hashes: each `Local` read compares one array slot.

- *Compile time:* one array read per place node; one hash lookup per field read whose base has an id; one insertion per tested path, proportional to the text of the test.
- *Rejected:* paths as strings or as vectors of steps compared at each read (cost proportional to the path at every read); interning every place the body reads (a hash insertion per member access in bodies that test nothing).

### D2. Facts, and what gives them

```rust
struct Fact {
    not_null: bool,
    /// Types the value is known to have, none of them implied by another: `is` facts.
    /// Empty until `interfaces-and-inheritance`.
    types: SmallVec<[Type; 1]>,
}
```

The narrowed type of a path of declared type `D` is `D` without its `?` when `not_null`, then the most specific of `D` and `types`. Two facts **meet** (at a join) by keeping what both hold: `not_null` if both, and the types present in both; `interfaces-and-inheritance` decides whether a type one side has and a supertype the other has meet as the supertype. `x != null` is the fact Kotlin writes `x is Any`, which is why one record serves both.

A condition gives a pair of fact lists, what holds when it is **true** and when it is **false**:

| Condition | When true | When false |
|---|---|---|
| `p != null`, `null != p` | `p` not null | nothing |
| `p == null`, `null == p` | nothing | `p` not null |
| `!c` | what `c` gives when false | what `c` gives when true |
| `a && b` | both lists; `b` is checked under `a`'s true list | the facts in both false lists |
| `a \|\| b` | the facts in both true lists | both lists; `b` is checked under `a`'s false list |
| a call of a `@TrueForNull` function (D11) | nothing | its first argument, or receiver, not null |
| later: `p is T`, `p !is T` | `p` is `T` | nothing (swapped for `!is`) |

Where `p` is `a?.b?.c` or `a?.f()`, "not null" is given to every stable receiver of the chain and to the whole path when it is stable: `a?.b != null` proves `a` and `a.b`.

Other sources:

- `p ?: e`, `c || e` and `c && e` where `e` exits: after the expression, `p` is not null, or `c`'s true list (false list for `&&`) holds (D8).
- A branch of a `when` (D9).
- An assignment `x = v`, or a declaration `val x: T? = v`, whose value has a non-null type: `x` is not null. The value's type is read after narrowing, so `val y: String? = x` under a fact about `x` gives one about `y`.
- A call of an `@Asserts` function (D11).
- later: `p!!`, and `p as T`, give their fact to the code after them.

The lists are linked through one arena, so `&&` and `||` concatenate in constant time; an intersection marks one list's paths and walks the other, and both lists are consumed by it.

- *Compile time:* constant per operator; an intersection costs the two lists it consumes, each element of which was produced by one test.
- *Rejected:* facts about "is null" (Kotlin narrows to `Nothing?`, which no port relies on); facts from `x == y` with `y` non-null (Kotlin's rule depends on `equals` being the built-in one; revisit with classes).

### D3. A narrowed read is one node, a place

`ExpressionKind::SmartCast { place }` is the place `place` read at the type its facts prove. For a null fact, `place` has type `T?` and the node type `T`. It is a place when its operand is, and it is the only new node.

- **Where it is built.** Where a place node is built for a read: `symbol_node` (a `Local`, a `TopLevelValue`), the `This` arm of `infer_expr_kind`, and the `Field` arm of `build_member_access`. If the node's path has an id and a fact holds for it, the node is wrapped. Everything downstream sees the narrowed type with no other change: member lookup, extension lookup, argument fitting, `when` subjects, operators.
- **Where it is not.** The place an assignment replaces (`x = v`) and the operand of `&mut` keep the declared type: `assignment_target`'s binding arm and `infer_unary_op`'s `BorrowMut` arm build their top place with narrowing off. Their bases are read as usual, so `u.count = 1` works under a fact about `u`.
- **MIR** lowers it to `place.project(Projection::Payload)` (`build/place.rs`), with no test: the chain machinery of `lower_payload` is not involved.
- **Dump:** `smart cast` over its operand, with the node's type.
- **Validation** (`prism_typed_tree::validate`): the operand is a place and its type is the nullable of the node's type. No chain is needed around it, and it may stand inside one (`s?.at(s.length)`).

`is` facts reuse the node: an operand of a supertype, lowered as a pointer of the narrower type.

- *Compile time:* one node per narrowed read.
- *Rejected:*
  - *`NonNullPayload` outside a chain.* Its meaning is "leave the chain when null", every consumer relies on a chain being open, and a smart cast that is not a null fact could not use it.
  - *A hidden local holding the payload* (`val x' = x!!` at the test). Two places for one value: a move of `x'` would not move `x`, a borrow of `x` would not conflict with one of `x'`, and a `Copy` payload would be read stale after a write the pass missed.
  - *Changing the local's type in the scope.* Assignments must still see the declared type, and the tree would not say where a payload is read without a test.

### D4. Facts live in the scope that learned them

The pass keeps, for each path, what is known where the checker stands. It must give each branch the facts of its start, hide one branch's facts from the next, and meet them at the join. Copying a map per branch costs the live facts at every branch, and a journal undone at each branch end rewrites, at every level, each fact that outlives its `if` because the other branch exits (`if (a != null) { … } else return`, nested). So nothing is copied and nothing is undone: **a fact belongs to the scope that learned it, and a scope is hidden, kept or ended in one step.**

**Scopes.** A scope is opened for each stretch of code that may not run, or may not reach what follows: each branch of an `if` or a `when`, the rest of a `when` after a branch, the right operand of `&&`, `||` and `?:`, the arguments of a `?.` call, a loop body, a lambda body. The body is the outermost scope. A scope is `Open` (the checker is inside it), `Aside` (it ended, and the statement it belongs to is still being checked), `Dead`, or merged into its parent. Merging is a union-find link, so "is this entry's scope open?" is one `find`.

**Entries.** `top[path]` is the newest entry written for a path. An entry holds its fact, the scope it was written in, `seen` (the entry a read of the path returned when this one was written) and `below` (the entry it was written over).

- **Read.** While the top entry's scope is `Dead`, unlink it. If it is `Open`, it is the answer. If it is `Aside`, the answer is its `seen`, skipping (and unlinking from the `seen` chain) entries of the same hidden scope; what is reached was readable from an enclosing scope when the hidden branch ran, and enclosing scopes are still open.
- **Write.** If the entry a read returns was written in the current scope, it is updated in place. Otherwise a new entry is pushed, with `seen` and `below` set, and appended to the current scope's list.
- **A branch ends**: `Dead` if it exits (D8), else `Aside`. One assignment.
- **A join** of the branches of one statement, in the scope `P` around them:
  - no branch reaches the join: `P` is marked as exited;
  - one branch reaches it: its scope is merged into `P`, and its list appended to `P`'s. Its facts hold after the statement, with no step per fact: this is the guard clause, `else return`, and `x ?: return`;
  - several reach it: for each entry of the branch with the shortest list, the other branches' entries of that path are found on the path's stack; if every branch has one, their meet is written in `P`, whose `below` skips the branches' entries. Then the branches' scopes are `Dead`.

**Why it is linear.** Let `N` be the number of nodes of the body.

1. Each test, assignment, declaration and operator writes a bounded number of entries and list cells, and each branch opens a bounded number of scopes: `O(N)` entries and scopes.
2. A read unlinks dead entries, each once in the pass, takes one step, and shortens a `seen` chain by each entry it skips, each once per chain. Scope tests are `find`s: `O(α(N))` amortized.
3. A join of several branches costs the sum of its branches' lists (the walk of a path's stack meets one entry per branch that has the path, and `k` times the shortest list is at most the sum). It writes at most the shortest list, so at most half of what it reads. Give each entry two credits when it is written: a join spends one credit per entry it reads and leaves two on each entry it writes, which the entries it read paid for. So all joins together cost at most twice the entries written outside joins.
4. A join that one branch reaches, and the end of any branch, cost `O(α(N))`.

So the pass costs `O(N α(N))` for facts that no assignment ends, which is every fact about `this`, parameters, `val`s and their `val` fields. D5 adds the one term that is not of this form.

- *Compile time:* as proved; no allocation per branch beyond two scope records.
- *Rejected:*
  - *A persistent map per program point* (Kotlin's and TypeScript's shape): `O(log n)` per operation and a merge proportional to the smaller map at best, with allocation per update.
  - *A journaled map, undone at each branch end.* Simple, and enough for most code, but a fact that outlives `k` nested `if`s through exits is rewritten `k` times, and an assignment in a branch is re-applied at every enclosing join: both are steps proportional to nesting depth, which `compile_timing` holds to linear growth.
  - *Deferring all narrowing to a pass over the typed tree.* Types must be known when each expression is checked.

### D5. Assignments: a local's facts end where the assignment can be seen

A path's facts are about the value its root holds. Each root that has an id has an **epoch**; an entry records its root's epoch when written and is valid while that is still the root's epoch. An assignment writes a fresh epoch.

The epoch is kept like a fact, in entries of scopes, with one difference: **the scope of a branch's writes is merged into the parent at every join the branch reaches**, where its facts scope dies. So:

- inside the branch, the root has the new epoch, and the facts from before are not valid;
- in a sibling branch, the writing branch is `Aside`, a read of the epoch answers its `seen`, and the facts from before are valid: `if (c) { x = null } else { x.length }` is accepted, as in Kotlin;
- after the join the write is visible and the facts from before are gone, without a step per fact, per local or per enclosing join.

A fact written in a branch about a root that the branch has assigned (`name = name.trim()`) goes to a second list of its scope. At a join that several branches reach, each such fact is examined: it holds after the join when every branch ends with a valid fact for the path, its own or, in a branch that did not assign the root, the one from before. If so the meet is written in `P` under the root's epoch after the join. This is the one place where the pass takes a step per surviving fact per join: it is the φ-function of SSA form, for the facts that live through it.

**What counts as an assignment.** Under the target language: an assignment, compound assignment, `++` or `--` of a `var` local. While references exist, a path's root can also be replaced through it, so the following end the facts of every path starting at a local, exactly as an assignment does: a write through it (`*r = v`), a mutable borrow of it or of what it refers to through references and boxes (`&mut x`, the receiver of a `mut fun`, a `&mut` binding passed on, which is reborrowed). A shared borrow, a read and a call that takes the local by shared reference end nothing. A write to a `var` field ends nothing either: no stable path goes through a `var` field. All of these are places the checker already builds (`check_assignment`, `write_through`, `borrow` with `mutable`, `pass_receiver`, `Adjustment::Reborrow`), which call one function, `FlowFacts::assigned(local, span)`; it does nothing for a local that has no path id.

A move needs no rule: a moved local cannot be read until it is assigned.

- *Compile time:* constant per assignment of a tested local, nothing for any other; a join costs one step per fact about an assigned local that the join examines, `Φ` in total. `Φ` is zero for a body that assigns no tested local inside a branch, and at most (such facts) × (nesting depth).
- *Rejected:*
  - *Ending the facts by walking them* at each assignment and re-ending them at each join: (facts) × (depth).
  - *The textual rule* (a fact ends at the next assignment in source order, wherever it is): one counter, no scopes for writes, but it rejects `if (c) { x = null } else { x.length }` and a use after `if (bad) { x = null; return }`, which Kotlin accepts.
  - *Dropping, at a join, every fact about a local that one branch assigned* (no φ): removes `Φ`, but rejects `if (trim) { name = name.trim() }` followed by `name.length`.

### D6. Loops

A loop body may run again, so a fact from before the loop about a local the loop assigns is not valid inside it, even before the assignment in source order. Kotlin clears those facts on entry, which needs the loop's assignments before its body is checked. Instead:

- **A read inside a loop that a fact from before the loop narrows is provisional** when the fact's root is a local. Each entry records the loop depth it was written at; the read is added to the list of the outermost loop entered since. At that loop's end, the read stands if the local's last write is older than the loop's start (one comparison), and is `E4040` otherwise, labelled at the write.
- A `while` condition is checked in the loop's scope, and its true list holds in the body. After a `while` that no `break` leaves, its false list holds: `while (x == null) { x = next() }` proves `x`. A `do`/`while` condition is checked in the body's scope when no `continue` targets the loop, else in a scope of its own; the same rule applies after it.
- Facts written in the body die with its scope. The body's writes are merged into the parent, since the body may have run.
- A branch that exits inside a loop may be a `break` or a `continue`, whose writes reach the code after the loop. Its writes are not dropped: they are merged into a scope the loop keeps for them, which stays hidden from the rest of the body (the path that continues did not run them) and is merged into the parent at the loop's end.

- *Compile time:* constant per provisional read and per loop; no scan of a loop body before it is checked.
- *Rejected:* a syntactic scan of each loop body for assigned names before checking it (each statement scanned once per enclosing loop, or a pre-pass over every body of every file to avoid that); refusing every fact about a `var` local inside loops (rejects `while (node != null) { use(node.value); node = node.next }`'s sibling forms where the test is before the loop).

### D7. Lambdas

`surface.md` §2: a `var` local that a lambda assigns is never stable, wherever the lambda is. The pass cannot know, at a read, whether a later lambda assigns the local, so it narrows and remembers:

- every narrowed read of a path rooted at a local is recorded (local, span, narrowed type);
- an assignment (D5) inside a lambda to a local declared outside it marks the local, with the assignment's span;
- when the body ends, each recorded read of a marked local is `E4040`, labelled at the lambda's assignment.

Inside a lambda body, which may run later and more than once:

- a fact established outside holds when its path starts at a `val` that is not a mutable reference: nothing can change it;
- any other fact from outside is not used (the read is simply not narrowed); a test inside the lambda gives facts as anywhere else, valid until the lambda's own next assignment of the local, since no other code runs between;
- the body is a scope: its facts are `Dead` at its end, and its writes are those marks.

`E4040` reports once per read, with the read's narrowed type, so no error follows from it.

- *Compile time:* one record per narrowed read of a local, one comparison per record at the body's end.
- *Rejected:* the pre-pass Kotlin's front end runs to find captured writes (a walk of every body before checking it); Kotlin's finer rule, which accepts a read before the lambda is created (`surface.md` decided against looking at where the lambda is).

### D8. Exits

A scope **exits** when its end cannot be reached. Since a block ending in `return` has type `Unit`, the pass keeps a flag per scope: it is set when an expression of type `Nothing` has been checked in the scope (`return`, `break`, `continue`, a call returning `Nothing`), and by a join that no branch reaches. One comparison per expression in `infer_expr_expecting` and `check_expr`.

For `a ?: e`, `a || e` and `a && e`, the right operand is a scope; when it exits, the expression's facts are written in the enclosing scope: `a` not null for `?:` (for each stable receiver of a chain), `a`'s true list for `||`, its false list for `&&`. When it does not exit, its facts die and its writes are merged.

`throw` (packet 14) is one more expression of type `Nothing`. A `try` is a branch whose facts die and whose writes are merged; `exceptions-surface` states it.

### D9. `when`

A `when` is checked as the chain of `if`s it means: `when (s) { p1 -> b1; p2 -> b2; else -> b3 }` opens, after each branch, a scope for the rest. A branch's scope gets what its patterns give when they match; the rest's scope gets what they give when they do not. At the end the chain is joined from the inside out, each join a two-branch join of D4. So `k` branches cost `k` scopes and the facts of the smaller side at each join.

What a pattern gives, for a subject that is a stable path of type `T?`:

| Branch | When it matches | When it does not |
|---|---|---|
| `null` | nothing | subject not null |
| a constructor or variant pattern, a literal other than `null`, a range | subject not null | nothing |
| `_`, a binding, `else` | nothing | nothing |
| several patterns | the facts every pattern gives | the facts any pattern gives |
| a guard | the guard's true list, added to the patterns' | nothing: a guarded branch that fails says nothing |

A `when` without a subject takes each branch condition's lists, as an `if` chain.

**`when (val x = e)`.** `ExprKind::When` gains a subject declaration (name and optional type). The checker binds a `val` local in a scope around the `when`, initialized by `e` (a consuming position, as a local's initializer is), and the subject is that local. It is rule 1's subject, so the branches narrow it. The local is not visible after the `when`.

**A binding after `null`.** `when (f()) { null -> a; val v -> v.length }` cannot use a fact, because the subject is not a path. So a top-level binding of a branch that follows an unguarded branch whose only pattern is `null` binds the payload: `Pattern::NonNull(Binding)`, which the tree, the exhaustiveness check and MIR already have. One flag while the branches are walked. A nested binding (`Slot.Of(val n)`) keeps binding the part as it is: deciding it would need the usefulness matrix per binding, and patterns leave in stage 7 (`surface.md` §3).

- *Compile time:* constant per branch.
- *Rejected:* giving later branches the earlier branches' false lists by copying them into each branch (`k²` for `k` branches).

### D10. With today's ownership rules

A narrowed `String?` is a view of the same value. Each rule sees one place because the node is a projection of the place, and the borrow checker already folds a payload into its nullable.

| Use of a narrowed path | What happens | Why nothing new is needed |
|---|---|---|
| Consumed (returned, passed by value, initializing a local) | `check_move_source` judges the written expression: a whole local or parameter moves, a field path is `E4017` with its usual help. The node is `Move(SmartCast(Local))`. | MIR moves `(x as payload)`; `move_paths.rs` records a move of `x`. A later use of `x` is `E5001` naming `x`. |
| `Copy` payload | `Copy(SmartCast(place))` | A read. |
| Borrowed (`&x`, an argument for `&T`, a receiver) | A shared borrow of the payload place. | Loans on a projection conflict with writes to its base, as for a field. |
| `&mut x` | Not narrowed: the borrow is of the declared `T?`, and it ends `x`'s facts (D5). | A `&mut String` into the payload would let a view outlive its fact. |
| Assigned | The target is the declared place; the assignment ends the facts, then gives its own. | |
| A `when` subject | The patterns see the narrowed type; a pattern that moves a part takes the local apart. | `Projection::Payload` is folded. |
| Captured by a lambda | The capture is the path below the cast (`captures.rs` stops a captured path at a `SmartCast` as at any step that is not a field or a dereference); the body applies the cast to its capture. A borrowing lambda borrows the nullable, an owning one moves or copies it. | A `var` is not narrowed inside a lambda by a fact from outside (D7), and an owning lambda cannot capture a `var` (`E4028`). |
| Given to a composable | `durability.rs` walks through the cast as through a payload step. | |
| The field guard | Never involved: a guarded field is a `var` field, and no stable path goes through one. A value lent out of a guarded field and read through a `val` or a reference is protected by the access the guard holds, at run time. | |

The typed tree's consumers that enumerate place nodes get one arm each: `captures.rs`, `durability.rs`, `validate.rs`, `dump.rs`, `prism-mir`'s `build/place.rs`, `build/access.rs` and `build/call.rs`, `checker/operators.rs` (the two walks that look through payloads).

When stage 3 removes references, the second half of D5's list (writes through, mutable borrows) and the reference clause of D7 are deleted with them; nothing else here depends on ownership.

### D11. The library's annotations

Two argument-free annotations, library-only (`E3002` in a workspace file), on functions and extensions:

- **`@Asserts`**: a call that returns has proved its first argument. If the first parameter is a `Boolean`, the argument's true list holds after the call (`require(x != null)`); if it is a nullable or a reference to one, the argument is not null after the call, for each stable receiver of its chain (`requireNotNull(x)`). Any other first parameter is `E4029`.
- **`@TrueForNull`**: the function returns `true` whenever its first argument (its receiver, for an extension, once receivers may be nullable) is `null`, so a call gives, when false, that argument not null (`isNullOrEmpty`, `isNullOrBlank`). The function must return `Boolean` and that parameter must be a nullable or a reference to one, or `E4029`.

`ExportedSymbol::Function` gains `asserts` and `true_for_null`, in the hash and in `prism abi`'s text, as `drives_composition` is. The checker reads them where a call node is built (`build_call_with_context`, `call_extension`): the argument's lists are those D2 left for its node.

The functions themselves need `throw` and nullable receivers, so this change tests the mechanism with library test modules (`run_library_tests.rs`), as "Library Annotations" is tested; `exceptions-surface` and `stdlib-core` annotate the real ones. Kotlin's `contract { }` stays unsupported for users (`surface.md` §7): a body-level fact would enter the ABI.

- *Compile time:* two flag tests per call of an annotated function.
- *Rejected:* one annotation with arguments (`@Contract("returns(false) implies this != null")`): annotation arguments are kept as text today, and a parser for a contract language is not worth six functions; trusting names (`require`) in the checker (the compiler would know library names).

### D12. Diagnostics

- **`E4040` `SmartCastImpossible`**, new: a read that a fact narrowed, of a local that a lambda assigns (D7) or that the enclosing loop assigns (D6). The message is Kotlin's: `smart cast to 'String' is impossible: 'x' is assigned in a lambda` (or `by this loop`), with the assignment as a related location and help suggesting a `val` copy (`val current = x`).
- **Help where a nullable is not narrowed.** When a `T?` is used where a `T` is needed (`E4006` for a member or a `.` call, `E4002`, `E4004`, `E4005`, `E4026`), the diagnostic gains one help line, computed on the error path from the expression's node:
  - a stable path: `'u' may be null here: test it ('if (u != null)') or use '?.'`;
  - a `var` field or an extension property: `'u.profile' is not smart cast because 'profile' is a 'var' property; read it into a 'val' first`;
  - a call or another expression: `bind the value to a 'val' and test it`.
  The existing help of the `.` call on a nullable receiver (`u?.greet()`) stays first.
- **`E4029`** covers the two annotations' misuse.
- No error mentions a payload, a view, a move or a borrow.

### D13. Timing shapes and the differential test

Three shapes in `crates/prism-cli/tests/compile_timing.rs`:

- `smart-cast-paths` (256, 1,024, 4,096): one function with `n` nullable parameters and a struct with `n` nullable `val` fields; `n` guard clauses, `n` conjunctions of two tests, and a read of every path afterwards. Measures ids, entries and reads with many live facts.
- `smart-cast-nesting` (depths 30, 60, 120; in `LINEAR_DEPTH`): `d` nested `if (p_i != null) { … } else { return }` alternating with `if`/`else` that both continue and `when` chains, each level reading the paths of the levels around it and of the outermost, with all `d` paths read at the bottom and again after the nest. This is "deep nesting and many paths": every fact outlives every `if`, which a journal would rewrite at each level.
- `smart-cast-assignments` (256, 1,024, 4,096 at a fixed depth of 8): `n` `var` locals tested, reassigned in one branch and read after the join, in loops and beside lambdas. Measures epochs and `Φ`.

The `type` column must grow near-linearly on all three; the first task of the timing group records the figures in this document.

**Differential test.** `flow.rs` gets a reference implementation in its test module: the same interface over whole maps copied at every branch. A seeded generator builds bodies from the constructs of D2 to D9, and the test compares, read by read, which reads are narrowed and which are `E4040`. A soundness error here is a read of a payload that is not there, so the test runs in `cargo test`, not only under timing.

**As landed (2026-11-15).** The shapes differ from the sketches above where the sketch measured something else than the pass:

- *`smart-cast-paths`*: `2n` parameters of type `Int?` and a struct of `2n` `String?` `val` fields behind a `&Wide`. A guard leaves through a call of `fun stop(): Nothing`, not `return`: an early `return` exits the scopes of every binding, so `2n` of them over `4n` bindings make the body's MIR quadratic whatever the checker does. The shape is not compiled by the backend (`compiled: false`): `4n` parameters live across `2n` guards make Cranelift's register allocation quadratic, which is no cost of this change.
- *`smart-cast-nesting`*: 64 functions per program at each depth, so that the `type` stage takes long enough to measure, with parameters of type `(&String)?`, which an early `return` does not drop.
- *`smart-cast-assignments`*: `Int?` locals, each tested, reassigned under 8 nested `if`s, read after them, then tested by a `while` whose body reassigns it, beside a lambda.

The `type` column, in milliseconds, best of the harness's runs, on a quiet machine (load average 2.5 to 4, two runs each):

| Shape | 256 (30) | 1,024 (60) | 4,096 (120) | Growth |
|---|---|---|---|---|
| `smart-cast-paths` | 3.1–3.2 | 12.4–12.5 | 54.5–54.7 | x3.9, then x4.4 per x4 |
| `smart-cast-nesting` | 21.8 | 42.8 | 91.9–95.9 | x2.05–2.10 per x2 on average; no stage above x2.19 (bound x2.5) |
| `smart-cast-assignments` | 3.8–3.9 | 17.2–17.5 | 85.9–87.2 | x4.5–4.6, then x5.0 per x4 (`n^1.12` on average) |

`smart-cast-assignments` is above the x4.6 the other near-linear stages are held to, and the pass is not what makes it so. The same three bodies with every nullable removed (`control-assignments`, `control-paths`, `control-nesting`: temporary shapes run in a scratch export, not committed) were timed at the commit before group 3 and after group 7:

| Shape (`type`, ms) | Before the pass | After |
|---|---|---|
| `control-assignments` | 3.0 / 13.7 / 71.0 (x4.6, x5.2) | 3.1–3.2 / 14.8–15.1 / 73.3–74.0 (x4.7, x4.9) |
| `control-paths` | 2.2 / 8.3 / 37.2 | 2.3 / 9.0 / 40.0 |
| `control-nesting` | 9.2 / 18.9 / 37.7 | 10.0 / 19.8 / 39.6–39.9 |
| `many-statements` | 0.2 / 0.4 / 1.8 | 0.2 / 0.4 / 1.7 |
| `sequential-ifs` | 0.3 / 1.0 / 3.6 | 0.3 / 1.1 / 3.8 |
| `nested-blocks` | 0.1 / 0.1 / 0.2 | 0.1 / 0.1 / 0.2 |

So a body of 4,096 statements of the form `if (c) { if (c) { … s = i … } }`, `while`, `run { }` grew x4.6 then x5.2 per x4 in the checker before this change, with no nullable in it: the growth of `smart-cast-assignments` is that body's, a cost of the checker on one very long body that this change does not add (a `ROADMAP.md` line asks for its profile). With facts the same body costs 15% to 18% more than without (85.9 against 73.3 at 4,096): the entries, epochs and joins of D5. A body that tests nothing pays 3% to 7% on the control shapes and nothing measurable on `many-statements` and `nested-blocks`; `sequential-ifs` is 0.2 ms slower at 4,096 `if`s, at the edge of the run-to-run noise, which is what D23 leaves of a scope opened and closed per branch.

**The whole suite** (`PRISM_ASSERT_TIMING=1`, release, in an export of the committed tree, 2026-11-15) ran twice on a machine shared with two other agents' test runs (load average 6 to 22), and neither run passed whole. The first reported `list-operations-4096 (clif)` and `list-element-types-4096 (lex)`; the second `smart-cast-nesting` at depth 120 (parse x2.70, type x2.67 and mir x2.51 per x2), `durable-arguments` (parse, borrow), `layout-policies` (type, lex) and `extension-properties` (parse): each time with a stage this change does not touch (lex, parse) slowed at one size. Every one of them passes when rerun alone, as the three shapes of this change do: on top of `packages-and-imports`' library move their `type` times are 3.4 / 13.5 / 58.6 (`smart-cast-paths`, x4.0 then x4.3), 21.8 / 43.2 / 92.6 (`smart-cast-nesting`, x2.06 per x2 on average, no stage above x2.16) and 3.9 / 17.8 / 86.6 (`smart-cast-assignments`, x4.6 then x4.9). One pass of the whole suite on an idle machine is left to the nightly workflow and to the reviewer.

**The full run of the differential test** (`the_pass_agrees_with_copied_maps_on_ten_thousand_bodies`, ignored, 2026-11-15): 10,000 generated bodies, 334,335 reads compared between the scopes and the copied maps, of which 70,916 narrowed and 29,155 impossible, with no disagreement; 5,824 of the bodies also ran on values in the test's interpreter, where every narrowed read held a value. `cargo test` runs 2,000 seeds, not the 500 the task named: they take 0.3 s, and the generator's rarest constructs (a lambda that assigns inside a loop under a `when`) appear a few times per thousand bodies. Beside it, a debug build runs the copied maps next to the scopes for every body the checker checks and panics on a difference, so every debug test over the fixture corpus and the library is a differential test too.

### D14. Order

Each group is one commit with `cargo test --workspace` green.

1. **Reconcile.**
2. **The node**: `SmartCast` in the typed tree, its dump, validation, MIR lowering, and the arms of every consumer, tested with hand-built trees and no checker support. No behaviour changes.
3. **The pass, for `val` paths**: `flow.rs` (paths, scopes, entries, joins, exits), conditions' lists, `if`, `&&`, `||`, `!`, `?:`, `?.`, narrowed reads, the help lines. `var` locals are not narrowed yet.
4. **`var` locals, loops and lambdas**: epochs, what assigns, provisional reads, `E4040`.
5. **`when`**: branch facts, `when (val x = e)` (parser, formatter, checker), the binding after `null`.
6. **Annotations**: `@Asserts`, `@TrueForNull`, the ABI flags.
7. **Timing and the differential test's full run.**
8. **Documents and final checks.**

### D15. A test against `null` reads its operand at its declared type (added at apply)

`p == null` and `p != null` read `p` without narrowing, and so does the subject of a `when` one of whose patterns is `null`: the node is the place, not a smart cast of it, and the read is not recorded as a narrowed one.

- *Why.* Comparing a value of a non-null type with `null` is `E4002` today, and so is a `null` pattern over one. A narrowed operand would turn every test Kotlin calls redundant into an error: `if (x == null) return` followed by `if (x != null) { … }`; `val k: T? = make()` followed by `when (k) { null -> …; else -> … }`, which a fixture of the corpus writes; and above all `if (node == null) return; while (node != null) { …; node = node.next }`, whose condition would otherwise read `node` under the fact from before the loop and be `E4040` at the loop's end. Kotlin accepts all three, with a warning for the first two. This removes what was the sixth difference from Kotlin.
- The lists such a test gives are those of D2 either way.
- *Compile time:* none; one test of the other operand's syntax, or of the branches' patterns.
- *Rejected:* accepting `T == null` for every non-null `T` (it hides real mistakes on values that were never nullable, and changes an existing error).

### D16. A place lent to a parameter of type `&T?` is lent at its declared type (added at apply)

References are invariant, so a narrowed place of type `String` does not fit a parameter of type `&String?`, which the same place fitted before the test (`show(s)` in the scenario "Moving a narrowed parameter moves the parameter"). When the parameter's type is a reference to a nullable (`&T?`, `&mut T?`) and the argument is a place, the argument is read at its declared type; a narrowed read could never fit. A program accepted without the test is therefore accepted after it. Generic parameters follow the same rule on their declared type (`fun <T> requireNotNull(value: &T?)`).

- *Compile time:* one test of the parameter's type per place argument.
- *Rejected:* a conversion from `&T` to `&T?` (unsound for `&mut`, and a new coercion in a model that is being replaced); retrying the declared place when the narrowed one does not fit (the smart cast node would be left unreachable in the tree, which its validation forbids).

### D17. What ends a local's facts, stated on the place (added at apply)

D5 lists the checker's functions that call `assigned`. The rule they implement is stated on the place written or mutably borrowed: when its node is reached from a local through dereferences, payloads, smart casts and `val` fields only, every fact of the local ends. A place reached through a `var` field or an element ends nothing, since no stable path goes through either. This is D5's list ("a local or reached from one through dereferences alone") widened to `val` fields, which a `val` field of mutable-reference type would otherwise escape.

- *Compile time:* a walk of the place's own nodes at each write and mutable borrow, which the checker has just built.

A smart cast on the way to the place stays true: a write below a payload, or a mutable borrow of it, cannot make its nullable `null`. So the facts of the casts on the way are learned again after the others end, and `xs.add(1)` on a narrowed `var xs: List<Int>?` keeps `xs` narrowed, as does `n += 1`. D5 as written ended them, which made every `mut fun` of a narrowed local callable once.

### D18. The writes of a branch that exits inside a loop are a list, not a hidden scope (added at apply)

D6 keeps the writes of a `break` or `continue` branch in a scope of the loop, hidden from the rest of the body. Hidden entries would stay on each local's stack of writes until the loop ends, under every later write of the body, and a join that looks for a branch's own write would walk over them. Instead each scope keeps the list of the locals it assigned (cells in the arena, concatenated in constant time); a branch that exits inside a loop hands its list to the loop and dies, and the loop's end assigns each local of the list once, in the scope around the loop. The effect is D6's: the rest of the body does not see those writes, the code after the loop does.

- *Compile time:* one step per local assigned in an exiting branch, at the end of each loop the branch leaves.

### D19. What the pass keeps that D2 to D8 did not state (added at apply)

Found while writing the pass against its reference and against an interpreter of generated bodies (D13):

- **A fact of a condition is stamped with the value it was observed on.** A list cell records its root's epoch. `assume` skips a cell whose root has been assigned since, so `s != null && clear(&mut s)` proves nothing in the branch, and an intersection keeps a path only if both cells are current, so `(s == null || clear(&mut s)) && s == null` proves nothing when false. Without the stamp both were accepted, and read a payload that was not there.
- **What a loop's condition gives when false is kept from the condition to the loop's end**, whatever the body assigns in between (`while (s == null) { s = next() }`): the condition ran last. The cells that are current when the condition ends are kept (`retain_current`) and learned after the loop without looking at their stamps (`assume_now`).
- **A fact written by a join is as old as the oldest fact it meets.** Each entry records the number of loops open when what it knows was established, and a join writes the minimum of its branches'. Otherwise `if (c) { s = "x" }` inside a loop, after a test before it, would give a fact that looks established inside the loop, and the read after it would not be provisional (D6).
- **A test inside a loop does not inherit what was known before the loop** about a local that may be assigned: the entry it writes holds what the test gives alone, so that reads under it are not provisional. This must be revisited when a fact holds more than one piece of knowledge (`is` facts): the entry would then need a depth per piece.
- **A fact about a local that was assigned on the way to it** goes to its scope's second list, whichever scope assigned it, an enclosing one included: `if (c) { s = next(); if (s == null) return }` leaves `s` non-null in the branch, written by the guard's scope, and the join with the branch beside it must examine it. D5 named only the scope that wrote the fact.
- **A root that both branches of a join assigned gets a fresh epoch**, so that no cell observed in one branch can be current after the join.
- **A lambda's body ends as a scope that was reached**, however it leaves (`return` leaves the lambda only), and inside it a join does not meet a branch's fact with one from outside the lambda.
- **`mark_exit` covers expressions of type `Nothing`**; `break` and `continue` are recorded per loop in the body builder (`loop_jumps`), beside its open loops.

- *Compile time:* a stamp read per cell; a walk of the condition's false list once per loop; nothing else beyond D4 and D5.

### D20. A null test of a chain ending in a nullable place reads its tag in place (added at apply)

`u?.profile?.bio != null`, with `bio: String?`, panicked in MIR lowering before this change: the chain was evaluated into a temporary, which is a move of a place read in place. `lower_binary` now compares the tag of the chain's final place inside the chain (`compare_chain_tag`), for a body that is a nullable place of a type that is not `Copy`; the other shapes lower as before, so no existing MIR snapshot changes. The scenario "A tested safe navigation" runs it.

### D21. Analyses that follow values look through a smart cast (added at apply)

The capture pass follows function values from bindings to the places that keep them (`tops`, `unwrapped`), and the durability pass follows references and keepers (`held`, `held_function`, `lent_step`). Each matched a binding under a move or a borrow, and treated anything else as a value that needs no care, so `val k: (() -> Int)? = h; Button(k ?: { 0 })`, where the read of `k` is now a smart cast, stopped marking `h` as escaping: a closure stored in a field without owning its captures. Each of these walks now looks through the node. A consumer of the typed tree that matches place shapes and defaults to "nothing to do" must be given the arm.

### D22. A local initialized or assigned a value that is not `null` changes two scenarios (added at apply)

D2 gives a local the fact that it is not `null` when its declaration writes a nullable type and its initializer is not nullable. Two scenarios of `type-system` used exactly that to get a nullable: "Compound operator not applicable rejected" (`var m: Int? = 1; m += 1`) and "Increment of another type rejected" (`var m: Int? = 1; m++`), both expecting `E4002`. Both now typecheck, as they do in Kotlin, so the two requirements are MODIFIED: their forms take the nullable from a parameter (`var m = a`). The proposal counted no such fixture because it searched for comparisons with `null`.

- *Compile time:* none.
- *Rejected:* no fact from a declaration (it is the idiom `var x: T? = null` … `x = make()` in reverse, and Kotlin narrows it; ports write `val x: T? = compute()` only when the value may be `null`).

### D23. A body that tests nothing opens no scope (added at apply)

D4 costs two scopes per branch: a push, a pop and a union-find node each, in every body, although most bodies of a UI program test nothing. Until the first path gets its id (`is_idle`), `open`, `enter_loop` and `enter_lambda` push one small entry on a `Pending` stack and `close` pops it, returning a branch token with no scope; the exit flag is the only thing recorded. The first `intern_local` or `intern_value` opens the pending entries for real, in order (`materialize`), and a join that meets a token made while idle treats it as a scope that learned and assigned nothing. Without it `sequential-ifs` took 4.0 ms at 4,096 (3.6 before the pass, 3.8 with it), and the control shapes 1% to 3% more than they do.

At review the body's own scope joined the pending ones (it is opened with the first path, so an idle body allocates nothing for the pass), and `p ?: e` with a literal or a name for `e` gives `p` no path, so the commonest use of a nullable in UI code leaves its body idle (D31 has the figures).

- *Compile time:* one vector push and pop per branch while idle; the pending entries are opened once, in time proportional to the nesting depth at the first test.
- *Rejected:* a pre-scan of each body for tests (a second walk of every body, to save one of the few that test); making every scope lazy (each read would have to ask whether its scope exists).

### D24. Smaller decisions taken at apply

- **The samples' nullable lines are fixtures.** The lines of `docs/design/studies/user-code-samples/*.kt` that handle a nullable are ported as four executable variants of `type-system` scenarios, run under `--check-allocations`: `parameters-and-val-locals--chat-latest-message` (`val latest = messages.lastOrNull(); if (latest != null) …`), `the-branches-of-an-if--feed-post-screen` (`post?.title ?: "Post"`, `if (post == null) … else …`, `postId?.let { … }` written as its `if`), `a-val-is-narrowed-inside-a-lambda--settings-supporting-text` (`isError = error != null`, `supportingText = { if (error != null) Text(error) }`, `displayNameError == null && emailError == null` over getters) and `a-guard-clause--calc-evaluator` (`peek() ?: throw …` and `variables[name] ?: throw …` with `return` for `throw`). They print where the samples compose, clone a `String` out of a borrow where today's ownership asks, and use no library module beyond `/prism/core` and `/prism/collections`. The lines that test a type (`is FeedUiState.Success`, `as?`) wait for `interfaces-and-inheritance`.
- **`AGENTS.md` §3 holds one line per spec** since 2026-11-14, so task 8.1 edits two of the seven lines it names (`type-system`, `patterns`); the others already cover what this change adds. The guide describes the target language and no longer says that a null check needs `?.` or `when`: it gains the four cases where Prism asks for more than Kotlin.

- **A chain's receivers are followed through calls whose only argument is their receiver.** `u?.nick?.length ?: return 0` learns `u` and `u.nick` not null: `chain_receivers` walks the chain's body through member reads and through calls with a receiver and no written argument (`length`, `trim()`), and stops at a call with arguments, whose evaluation is not part of the receiver's path. D2's table said "each stable receiver" without saying what the walk crosses.
- **The receiver of an annotated extension is its first argument** (D11): `@TrueForNull fun String?.isNullOrEmpty()` cannot be written until receivers may be nullable, so the library test modules annotate functions; `register_fact_function` and `learn_from_fact_call` already take the receiver of an extension as the argument, and `fact_annotation_problem` checks the receiver's type for one.
- **`WhenSubject` is boxed in `ExprKind::When`.** The declared subject added a name, an optional type and a span to the largest expression variant, and the parser's depth test (`test_deep_nesting_reports_error_instead_of_overflowing`) overflowed its stack: each level of the recursive descent holds an `Expr` by value.
- **`FORMAT_VERSION` of the build cache goes from 4 to 6**: one step for the node (cached typed results), one for the two ABI flags. `packages-and-imports` bumps it again for its own changes.
- **A `do`/`while` loop's condition is checked inside the loop's scope**, so a test in it reads the body's facts, unless the body holds a `continue`, which reaches the condition from the middle of the body: the condition then sees what the body assigned and none of what it learned. Its false list holds after the loop as a `while`'s does; the body's own facts do not (difference 4 below).

## Review (2026-11-15)

The reviewer attacked the change with about 150 programs run under `--check-allocations`. Seven accepted programs read a `null` as a value, three of them freed memory; one shape crashed the compiler. D25 to D28 are the fixes, each with fixtures named after the scenarios added to the delta specs. D29 is the fix of the sixth difference from Kotlin the implementer reported, and D30 and D31 the tests and timings of the review.

### D25. A smart cast holds where its place is read (added at review)

The checker narrows a place where it is written, and MIR evaluates a place where it is used. The two differ in three constructs, and in each a later-written expression ran first and could assign the binding: `u.p.count = wipe(&mut u)` wrote through a box that `wipe` had freed (the allocation check reported `freed memory was written`), `xs[wipe(&mut xs)]` read a freed list, and `when (s) { A if wipe(&mut s) -> …; B(val t) -> … }` tested the payload of a `null` in its later branches. The borrow checker sees nothing: no loan is live between the two.

`recheck_place` (`checker/smart_casts.rs`) walks the nodes of such a place once the code that runs before it is checked, and asks the flow pass whether each smart cast still holds (`FlowFacts::still_narrows`); if not it reports `E4040` with a third obstacle, `'u' is assigned before it is read here`, the assignment as a related location, and help saying to move the assignment to a statement before. It is called for the target of `=` and of a compound assignment after the value, for an indexed list after its index, and for the subject of a `when` after each branch's patterns and guard. A compound assignment's target reached through a reference is pinned by MIR before its value runs (`pin_referent`), whose two walks now look through a smart cast.

Every other operand is evaluated where it is written (arguments, operator operands, template parts, receivers: copies are made in order, and borrows hold a loan that the borrow checker enforces), which the reviewer checked with programs for each.

- *Compile time:* the nodes of the place, once, at each assignment, index and `when` branch of a body that has tested something; nothing in a body that has not.
- *Rejected:* checking the value before the target (the target's type is the value's expected type); evaluating targets first in MIR, as Kotlin does (a place is a path from a local, not a pointer: there is nothing to evaluate early without a borrow, which the memory model's migration will give); ending the fact where the binding is assigned and narrowing lazily (the node is built when the place is typed).

### D26. No stable path goes through a reference to a `Copy` value (added at review)

`fun g(n: &Node, h: &Holder): Int { if (n.n != null) { h.node = Node(null); return n.n + 1 }; return 0 }`, called as `g(h.node, h)` with `struct Node : Copy { val n: Int? }` and `struct Holder { var node: Node }`, returned garbage: `n` refers to the `var` field, which `h` may write, and a `var` field of a `Copy` type has no guard, because a read of it copies. D10 relied on the guard for every reference into a `var` field. The same held for `this` in an extension of a `Copy` struct.

So a path stops at a dereference of a reference (`&T`, `&mut T`) whose referent type is `Copy` (`refers_to_copy`, asked when a path gets its id). A box owns its contents, a share's are never replaced, and the variable of a `for` loop over a list refers to an element, which nothing writes while the loop holds its list: those three are not such references. The help says why and suggests `val current = r.n`.

This asks for a `val` in extensions of `Copy` structs that test their own nullable fields. It ends with references, at stage 3 of the memory model: a value is then immutable and copied.

- *Compile time:* one type test per dereference of a path that gets an id.
- *Rejected:* ending such facts at every call and every write of a `var` field (a second kind of epoch in both implementations of the pass, for a rule the next stages delete); copying a `Copy` field out where it is lent (a change to the references of a model that is being replaced).

### D27. A `when`'s guard and later patterns are operands, and its subject is read once (added at review)

Three holes in D9, each of which read a `null`:

- *A guard was checked in its branch's scope*, so what it assigned was hidden from the branches after it, although it had run when they do: `when (x) { 5 if clear(&mut s) -> 0; else -> s.length }` read a freed string. A guard is now checked as the right operand of `&&` is (`in_operand`, under what the patterns give), before the branch's scope opens.
- *The patterns and conditions of a branch after its first were checked in the scope of what follows the `when`'s earlier branches*, although they run only when those before them did not match: `when { c, (s != null || return 0) -> s.length }` learned `s` from a condition that had not run. Each is now checked as the right operand of `||` is, a condition under what those before it give when false, so `when { s == null, s.length == 0 -> … }` typechecks, as in Kotlin.
- *Each branch observed the subject's facts when it was checked*, although a `Copy` subject that a guard or pattern may write is copied once, before the branches (`lower_when`): after `5 if clear(&mut n) -> …`, the branch `else -> n + 1` read `n` as the value the copy held. The subject's facts are now observed once, where the subject is read, and each branch takes a copy of that list (`FlowFacts::duplicate`), whose stamps a later assignment makes stale (D19).

- *Compile time:* one more scope per guard and per pattern after a branch's first; the subject's facts are computed once instead of once per branch.

A call of a fact function (D11) had the same shape as the third hole: what its first argument proves was observed once the call was built, after its other arguments ran. `requireValue(n, clear(&mut n))`, for a library function taking the value and one more argument, left `n` non-null. No such function exists yet, so nothing was reachable; `learn_from_fact_call` now says nothing of a value argument unless every argument after it is a literal, a lambda or a place read (`assigns_nothing`). A condition's lists were already stamped where the condition was evaluated.

### D28. A narrowed value taken apart moves through a temporary (added at review)

`val (name, nick) = u` and `when (u) { User(val a, val b) -> … }` on a narrowed `u` panicked in MIR lowering (`a value taken apart is a whole local`): the place is the local's payload. `take_apart` moves such a place into a temporary first, as it does the payload a non-null pattern matched, and `declare_branch_locals` plans the temporary when the subject's place is not a whole local.

### D29. A fact narrows a read only where the narrowed type is needed (added at review)

D22 gives every `var x: T? = value` a fact, so the sixth difference was not a corner: `var current: String? = "start"; while (…) { show(current); current = next() }` was `E4040` for a `show` that takes a `String?`. A read is now at its declared type, with no smart cast node and nothing recorded, where that type serves:

| Read | Why the declared type serves |
|---|---|
| A place checked against the type it is declared with (an argument, an assigned value, a declaration with a written type, a returned value) | It fits as it is. `check_expr_kind` hands the expectation to the place's arm of `infer_expr_kind`. |
| The left operand of `?:`, the receiver of `?.` | They test for `null`, as `== null` does (D15). A safe call's result is nullable whatever is known of its receiver, as in Kotlin since 1.7. |
| An operand of `==` or `!=` | A `T?` is compared with a `T`. An operand holding a pointer (`(&T)?`, `Heap<T>?`) is still narrowed: the operator reads through the pointer. |
| The subject of a `when` with an `else` branch and no binding at the top of a branch | Patterns match a nullable as they match its payload, and `else` covers `null`. A top-level binding takes the subject's type, so it keeps the narrowed one. |

**Facts handed on.** `val y: T? = x` and `y = x` used to make `y` non-null because the value was a smart cast made nullable again. With `x` read at its declared type, `assigned_non_null` asks the pass instead (`FlowFacts::carries`): `y` gets the fact when one holds for `x` that is not from before a loop the checker is in, and the read of `x` is recorded as one that used the fact, so a lambda that assigns `x` makes it `E4040` there. A fact from before a loop is not handed on, since the rest of the loop may assign `x`: `y` is then nullable, and a use of it says so.

What still differs from Kotlin is listed below (6 to 8).

- *Compile time:* one type comparison per place checked against a nullable type; nothing per body.
- *Rejected:*
  - *Deciding when the body ends, and rewriting the reads that were not needed.* A read that was made nullable again could lose its cast, but the facts it handed on, and the types inferred from it, could not be taken back.
  - *Provenance on facts* (each entry naming the read it came from, through joins), which would make `y`'s reads the errors rather than `x`'s: a set per entry in both implementations of the pass, for a corner.
  - *Reading every `when` subject at its declared type.* A `when` without `else` needs the narrowed type to be exhaustive without a `null` branch.

### D30. The pass is also tested through the checker (added at review)

The differential test of D13 drives `FlowFacts` as the checker does, by hand, so it could not see D25 or D27: both were errors of the checker's calls, not of the pass. `crates/prism-typechecker/tests/smart_cast_programs.rs` has `generated_programs_never_read_null`: a seeded generator of real source (the constructs of D13's generator, and those the review found holes in: a `when` with a subject, guards, several patterns or conditions per branch, assignments and compound assignments whose value assigns their target's binding, lambdas stored and called later, `?:` with an exit, facts handed on by an assignment), parsed and checked by the type checker, then run forty times on random values by an interpreter of the same program that knows which reads the checker accepted. A read accepted at a non-null type that meets `null` fails the test. In a debug build each of these bodies also runs the scopes against the copied maps.

- `cargo test` runs 1,500 programs in about 3 s. The ignored test runs 58,500: 38,508 of them are run (the others hold an `E4040` on a statement that also writes, which cannot be taken out of the program), 686,069 reads of which the checker accepts 114,944, 1,540,320 runs, and no accepted read meets `null`; in a debug build the two implementations of the pass agree on every one (2026-11-15, 25 s in release, 111 s in debug).
- The pass's own differential test (D13) was run on a million more bodies after the review's changes and the rebase on `uniform-words`: 33,679,696 reads compared between the scopes and the copied maps, 7,112,380 narrowed and 2,853,607 impossible, with no disagreement, and every narrowed read of the 580,035 bodies that ran held a value (200 s in a debug build).
- The test finds what the review found by hand: without the recheck of an assignment's target (D25) it fails at seed 2, and with a guard's writes hidden from the branches after it (D27) at seed 34.
- It also found that its own oracle was wrong once: a compound assignment whose smart cast is `E4040` still leaves its target narrowed for the reads after it, since the checker reports the cast and goes on. The program is rejected, so nothing reads `null`; the test sets such programs aside.

### D31. Timings at review (added at review)

Measured on 2026-11-15 between 09:13 and 09:18, when the machine was quiet (load average 1.5 to 6; it was 15 to 45 for most of the review, when two runs of the same shape differed by 30%). `type` stage, ms, the harness's best of its runs, two or three runs each. The control shapes are the three shapes with every nullable removed, as the implementer's were; "off" is a build in which every entry point of the pass returns at once. Neither is committed.

| Shape | 256 (30) | 1,024 (60) | 4,096 (120) |
|---|---|---|---|
| `smart-cast-paths` | 3.4–3.5 | 13.7–14.1 | 60.2–60.6 |
| `control-paths` | 3.0–3.1 | 11.9–12.2 | 51.5–52.7 |
| `control-paths`, pass off | 3.1 | 12.3–12.5 | 53.2–54.3 |
| `smart-cast-nesting` | 21.4 | 43.0 | 89.3 |
| `control-nesting` | 19.3–19.7 | 38.2–39.6 | 75.8–76.2 |
| `control-nesting`, pass off | 18.7–19.1 | 38.1–38.2 | 75.0–76.0 |
| `smart-cast-assignments` | 3.8 | 17.2–17.3 | 87.7–88.7 |
| `control-assignments` | 3.1–3.2 | 14.4–14.9 | 72.6–75.3 |
| `control-assignments`, pass off | 3.1 | 14.5–14.6 | 72.4–72.7 |
| `sequential-ifs`, pass on and off | 0.3 | 1.1 | 3.7–3.8 |

- **Facts cost 10% to 19%** of the `type` stage on bodies that are nothing but tests: 10% to 17% on `smart-cast-paths`, 9% to 18% on `smart-cast-nesting`, 16% to 19% on `smart-cast-assignments`. The review's fixes changed none of the three (the implementer's figures were 3.1–3.2 / 12.4–12.5 / 54.5–54.7, 21.8 / 42.8 / 91.9–95.9 and 3.8–3.9 / 17.2–17.5 / 85.9–87.2; `smart-cast-paths` is 10% slower here on every size, the control shape included, so it is the machine or the checker's other changes).
- **A body that tests nothing pays nothing that can be measured.** With the pass on and off the control shapes are within 3% of each other in both directions. The 3% to 7% the implementer reported compared two commits, with other changes of the checker between them. The review still removed what such a body did for the pass: the body's own scope is opened with the first path (`FlowFacts::unopened`), so a body that tests nothing allocates nothing for the pass (six allocations before); on 32,768 three-statement functions the difference is under 2%.
- **A fallback for `null` no longer starts the pass.** `x ?: "none"` gave `x` a path, for the fact it would leave if its right side never returned, and every branch after it then opened real scopes: 12% on a body of `val v = p ?: 1` followed by two `if`s (13.8 ms against 12.3 for the same body without `?:`, at 4,096). A right side that is a literal or a name returns, so nothing is observed for it (12.7 ms).
- **The growth of `smart-cast-assignments` is the checker's own, and it is not a super-linear step.** `control-assignments` grows x4.6 to x4.7 then x4.9 to x5.1 per x4 with no nullable in it and with the pass off. Its five kinds of statement measured alone each grow x3.9 to x4.4 (declarations 0.5 / 2.0 / 8.0, guards 0.9 / 3.4 / 13.4, nested `if`s 1.2 / 5.3 / 23.2, loops 1.1 / 4.5 / 18.6, lambdas 1.1 / 4.3 / 18.9), and the same body at 4,096, 16,384 and 65,536 locals takes 72.9, 312.2 and 1,349.1 ms: x4.28 then x4.32. A quadratic term large enough to show at 4,096 would dominate at 65,536. What grows is the cost per local, 12.1 µs at 256, 17.7 µs at 4,096 and 20.6 µs at 65,536, most of it where the body's trees outgrow the caches. A profile at 32,768 locals shows no hot spot: 60% in the checking walk, 24% in the durability walk and 17% in the capture graph, each a walk of the body. `ROADMAP.md` asks whether the durability walk can skip a body that reaches no composable.

The whole timing suite with `PRISM_ASSERT_TIMING=1` could not be run on a quiet machine during the review (see the report); the three shapes of this change were run alone.

## Where this differs from Kotlin

1. A `val` field of a struct of another file is narrowed (`surface.md` §2).
2. A local that a lambda assigns is never narrowed, even before the lambda is created (`surface.md` §2).
3. A read that a loop invalidates is an error at the read (`E4040`), where Kotlin silently does not narrow and reports the use; the program is rejected by both.
4. Facts established in a `do`/`while` body do not hold after the loop.
5. `x == y` with a non-null `y` proves nothing about `x`.
6. A read that a loop or a lambda makes impossible is `E4040` where the read takes its type from the narrowed one, although nothing later needs it: a declaration without a written type (`val t = s`, where Kotlin gives `t` the nullable type and reports its uses), an argument that gives a type parameter its type (`listOf(s)`), the subject of a `when` without `else`, and a place whose fact an assignment hands on when a lambda later assigns it (D29). Every other read that needs no narrowing is accepted, as in Kotlin.
7. A fact from before a loop is not handed on by `val y: T? = x` or `y = x` inside the loop (D29): Kotlin narrows `y` when the loop does not assign `x`.
8. A path through a reference to a `Copy` value is not narrowed (D26), nor is a binding that is itself a reference to a nullable (D1): both ask for a `val` and end with references.
9. An assignment, an index or a `when` whose later-written part assigns a binding that its place narrowed is `E4040` (D25). Kotlin evaluates the receiver first and accepts.

## Risks / Trade-offs

- [The pass is unsound somewhere, and a payload is read from `null`] → the differential test against copied maps; validation of the node; every executable fixture runs under `--check-allocations`; the reviewer's brief lists the constructs to attack (assignments in sibling branches, exits inside loops, lambdas that run later, `&mut` through a parameter).
- [The scope machinery is more than a journal would be] → it is one file with a reference implementation beside it; the journal's cost was the alternative, and D4 says where it shows.
- [`Φ` grows with depth for facts about reassigned locals] → inherent to keeping them (D5); `smart-cast-assignments` measures it, and the textual rule remains available if a real program ever shows it.
- [A snapshot of a passing fixture changes] → none should: a fixture that reads a nullable after testing it could not compile. The apply step checks with an unfiltered `fixture_tests` run before blessing anything.
- [`overloads` edits the same call paths] → the two are applied one after the other; the second reconciles.
- [The ownership-era rules of D5 and D7 are forgotten at stage 3] → they are listed in D10's last paragraph and in `ROADMAP.md`.

## Migration Plan

D14 is the plan. Groups 2 to 6 only accept programs that were errors, except the binding after a `null` branch (group 5), whose type changes from `T?` to `T`: no fixture binds one. A group reverts as one commit.

Entries worth adding to `docs/decision-log.md`, for the orchestrator: a read invalidated by a loop or a lambda is its own error at the read, even where the narrowed type was not needed (difference 6); facts follow assignments by control flow, not by source order; a local declared with a nullable type and initialized or assigned a value that is not `null` is narrowed, so `var m: Int? = 1; m += 1` typechecks (D22); a binding after a `null` branch has the payload's type (D9). Each changes what users may write.

At review (2026-11-15) the first of the four changed: a read that needs no narrowing is no longer an error (D29), and what is left of it is the read whose type is inferred. The second and third are Kotlin's own rules, and the fourth is about a pattern syntax that leaves in stage 7. The reviewer's report says which deserve an entry.

## Open Questions

- Whether two `is` facts of different types meet as their common supertype: for `interfaces-and-inheritance`, which has the subtype relation.
- Whether `do`/`while` should keep its body's facts: decided by the first port that needs it.
