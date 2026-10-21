# Design: comparable-borrowing-lambdas

## Context

Strong skipping (`strong-skipping`, review item A1) keeps every argument of a restartable composable in its restart group's slots: `Copy` values by copy, a borrow as its identity (its address and its source's version), a borrowed state as its weak handle, an `escaping` function value as a duplicate when its closure owns only `Copy` captures, an `attached` one as its handle. A plain function parameter, the form Compose uses for deferred reads (`() -> T` providers), is not keepable (compose, "Parameters That Can Be Kept"), so its composable is never skippable: `LeftCount(left = { todos.count { !it.done.value } })` reruns on every pass of its caller, and the states the lambda reads register the caller. The lambda borrows its caller's data, so it cannot be `escaping` or `attached` (`E5007`), and its environment lives in the caller's frame (code-generation, `closures` D5), so the existing duplicate-and-compare path, which copies owned environments, does not apply.

Compose's strong skipping memoizes lambdas by their captures, comparing stable captures by `equals` and the others by reference, at the call site (`remember(captures) { lambda }`), and the callee then compares the lambda instance by reference. The user decided (2026-10-21, `docs/milestone-2-review-notes.md`, "C8 plan", decision (c)) to compare at the receiving site instead: the callee keeps the lambda's identity, its descriptor plus each borrowed capture's address and source version exactly as borrowed arguments are kept, owned `Copy` captures by `==`, and skips when they are the same. No allocation, no deep comparison.

Reconciled with the main specs at `1900b99f` (2026-10-21, after `shareable-handlers` was archived). `hoisted-state` runs in parallel and touches `examples/`, the `ui` and `example-apps` specs and the README, none of which this change modifies.

## Goals / Non-Goals

**Goals:**
- A composable taking a plain function parameter is skippable, and skips while its caller gives it the same closure with the same captures.
- A scope restarted alone calls the lambda it kept without reading its caller's frame and without allocating.
- A lambda whose captures have no identity never makes a restart read freed memory: its call runs in a replaceable group.
- Linear compile time, constant run-time work per lambda and capture, no allocation in steady state.

**Non-Goals:**
- Nullable plain function parameters, owning closures given to plain parameters (an `escaping` value lent to one), and plain views of attached values: all stay unkeepable at run time (`ROADMAP.md` follow-ups).
- Lambdas capturing a function value (`{ size(s) }` for a plain parameter `size`): the captured value has no identity of its own, so the lambda is not comparable (found while implementing; a follow-up could compare it through the captured lambda's kept identity).
- Memoizing lambdas at the call site (Compose's compiler); per-element versions of lists; stability inference.

## Decisions

### D1. Plain function parameters are keepable, compared at the receiving site (user direction 2026-10-21)

A parameter of a non-composable, non-nullable function type declared neither `escaping` nor `attached` is keepable (`stability::is_keepable`), so a composable returning `Unit` whose other parameters are keepable becomes skippable and a restart scope. The callee keeps the lambda it is given in the parameter's slot of its restart group and compares the next one with it: the same closure body (descriptor) with the same captures is the same argument. This is the user's decision (C8 (c)): Compose's memoization, compared where the lambda is received. Rejected alternatives were discussed with the user: call-site memoization (Compose's actual implementation, which needs a `remember` slot per lambda in the caller and a group per call), and leaving the gap until scrolling needs it.

### D2. What identifies each capture (autonomous)

A comparable lambda borrows its captures (it was built in its caller's frame), so its environment holds one pointer per capture. The identity of each capture is decided syntactically, per capture local, from its type and from where its place is:

- **Value**: a capture whose type is `Copy` and holds no borrow by its declared markers (as a `Copy` parameter is keepable), compared with `==` of its type, which for a state object and an attached handle compares words. A state object (a type with a capture function) is also a value: its handle word, kept as a borrowed state parameter keeps its weak word (`owned-state` D13), compared by identity. A reference, or a nullable of one, is a value too: the address it holds, compared by word, with a hidden version (below).
- **Address**: any other capture whose place is reached through a reference (a place starting with a dereference of a reference local, or a capture of a composable closure standing for such a place), identified as a kept borrow is: the place's address, with the version of the reference it is reached through, captured as a hidden version.
- **Version**: a hidden version capture, compared as an `Int`, and required to be non-zero.

A lambda with a capture of any other kind is not comparable: a mutable or weak capture, a place of the caller's frame that is not `Copy` (a `String` local, a function value parameter), a place behind a reference held inside a value. Rejected: addresses for `Copy` captures (a frame local's address has no identity, and `{ n + 1 }` is the most common provider), copying non-`Copy` captures (a deep copy, ruled out), comparing referents (deep comparison, ruled out).

Cost: one marker or capture-function lookup per capture type, constant work per capture.

### D3. Comparable lambdas: which closures, and their hidden captures (autonomous)

A closure is comparable when a composable body builds it and gives it, directly or through locals assigned it once, to a plain function parameter (D1) of a composable call returning `Unit`, and it borrows its captures (it does not own them). Such a closure gets the hidden version captures a composable closure gets (`strong-skipping` D6): one per reference capture and one per address capture, after its other captures, borrowing the local that holds the version in its author, so the author's identity analysis (D5 of `strong-skipping`) gives those locals their versions with no new rule. Its body gets the capture locals, which it never reads, and records one capture identity per capture local (`Body::capture_identities`, D9). A closure that captures nothing is comparable by its descriptor alone and needs no marking.

Rejected: every closure built in a composable body (closures given to `map` or `remember` would pay hidden words and `state version` calls for nothing); only closures given to callees that can skip (whether a composable of another file has explicit groups is not in its ABI; the four calls of the library's `Node`/`LeafNode` with captures pay one word each). Cost: one scan of each composable body's calls and single assignments, constant work per argument and capture.

### D4. The kept form is a valid environment, in a slot block (autonomous)

The callee keeps a comparable lambda in one typed slot whose block is laid out as `[function type record][descriptor][environment][values]`: the record of the parameter's function type (D7), the closure's descriptor, then an environment with the closure's own layout whose words point at the kept places (an address capture's word is the address itself; a value or version capture's word points at its copy in the values area of the same block), then the copies. Keeping the lambda again with the same closure overwrites the block in place; a lambda of another closure replaces the slot, the old block released at the end of the pass as any replaced slot is. A scope restarted alone passes the function value `(descriptor, block + 16)` to its composable.

Nothing is allocated except when the slot is created or its closure changes size, the block holds nothing that needs a drop, and the comparison reads the new environment's words against the block's copies. Rejected: duplicating the lambda into an owning closure (an allocation per change and a second descriptor and code per closure), rebuilding the environment in the restart function's frame (its size depends on the closure, which the restart function cannot name), keeping the caller's environment address (it dies with the caller's frame).

### D5. Restart soundness (autonomous)

A restart of the callee alone calls the kept lambda with the environment in its slot block. Every word the closure's code reads through it must be valid and must hold the data the lambda was compared on. Argued as kept borrows are (D9 of `strong-skipping`):

- **The block itself.** A typed slot's block is allocated with its slot and never moves until the slot is released at the end of a pass (compose-runtime D6). It is written only by the callee's own prologue, which runs at the start of a call of the callee. The only function value pointing into the block is the one its restart passes, alive for that call alone, and a restart passes every argument as `same`, so its prologue reads past the kept slot and never writes it. A forwarded lambda is kept by the next callee in its own block, which copies values and addresses, never pointers into this block.
- **Value captures** point into the block's values area: the copy made when the lambda was compared. For a `Copy` value of the caller's frame, the copy is the lambda's value as captured, as Compose's captured values are: the frame may be gone, but no word points at it. A state object's word and an attached handle's word are kept as borrowed states and attached arguments are kept (`owned-state` D13, `shareable-handlers` D10): the cell or entry is validated at each access by its generation, and is reached only while its owner's readers have recomposed (R1 to R3).
- **Address captures and reference values** are addresses whose version was non-zero when they were kept (the keepability test of D6 rejects a lambda with a zero version before its group starts). By D2 of `strong-skipping`, a non-zero version means the reference derives from a state's contents, a remembered value, a top-level value, or the caller's own borrowed parameter with one of these sources. The lambda is built below the place its reference is derived and given only to the caller's callees, so every keeper is a descendant of the restart scope `R` that read the state, and any write, move or removal of the data gives the state a new version and invalidates `R`, which recomposes before any of its descendants restarts alone ("Invalid Scopes Recompose in Tree Order") and either gives the callee a new lambda (a new version or address: the comparison fails, and the body runs with the live lambda) or removes it. Remembered and top-level storage outlives every keeper in the same way as for kept borrows (D19 of `strong-skipping`).
- **Version captures** are words in the values area.

A lambda with a capture that has none of these identities is not comparable (D2), or not identified at run time (a version `0`, D6), and its call runs in a replaceable group: never skipped, keeping nothing and not a restart scope, so no restart can ever call it. The argument rests on the same two properties as kept borrows: tree-order recomposition and deferred removals.

### D6. Keepability at run time, and the replaceable path (autonomous)

Before its restart group, a skippable body tests each plain function argument (`keepable_lambda`): its descriptor names a kept-lambda record (D7), and every version capture of its environment is non-zero, which the record's `identified` entry checks. Otherwise the body takes the replaceable path of `strong-skipping` D8, the same path a borrow with version `0` and an unkeepable `escaping` value take. A call site alternating between the two recreates its group at each switch, as for borrows.

### D7. Descriptors grow a fifth word: the kept-lambda record (autonomous)

A descriptor (code-generation, four words) gains a fifth word: the address of the closure's kept-lambda record, or null when the closure is not comparable. The record, `<closure symbol>#kept-lambda`, is static data: a slot type (one fingerprint shared by every kept-lambda record, the block's size and alignment, no drop and no equality entry, the name `kept <closure symbol>`) and three entries, generated per comparable closure: `#identified-environment(environment) -> Bool`, `#equals-kept-environment(kept, environment) -> Bool` and `#keep-environment(kept, environment)`. A closure that captures nothing uses one record per unit, `<unit>#kept-lambda`, whose entries are null (always identified, equal by descriptor, nothing to copy). The descriptors the runtime defines in Rust (tests) and plain views of attached values have a null fifth word.

The block's first word records the slot type of the parameter's function type, which the keeper passes; a restart reading the slot (`kept_lambda`) checks the shared fingerprint and that record against its own, so a slot written for another function type is the misuse `no slot to read` and never a call through the wrong signature (compose, "Keys Are Not Trusted for Memory Safety"). Records of two closures with the same block size match each other, which is safe because the block holds plain bytes and every keep rewrites it whole.

Rejected: an identity entry pair in the existing equality and duplicate words (they belong to owning closures and their meaning would depend on the environment kind), a per-closure fingerprint (a restart cannot name its closure), the parameter's fingerprint in the record (a closure converted in place to the parameter's type would mismatch). Cost: one word per descriptor; per comparable closure one record of 13 words and three glue functions linear in its captures.

### D8. Runtime entry points (autonomous)

`prism_compose_lambda_keepable(function) -> Bool`, `prism_compose_keep_lambda(composer, function type record, function, passed bits) -> Int` and `prism_compose_kept_lambda(composer, index, function type record, destination)`. `keep_lambda` follows `keep`'s contract (D8 of `compose-transform`): uncertain compares (descriptor, then the record's `equals` entry, called outside the runtime's state like any equality entry, since it may run an `equals` operator), different stores, same and static read past the slot or store it when missing, and the pass after a reload compares whatever the bits (D17 of `compose-hot-reload`). It returns the bits the body now knows plus 4 when the lambda changed.

### D9. Typed tree and MIR (autonomous)

The typed tree is unchanged: what a capture is and how a closure takes it are already recorded (`path-captures`), and comparability is a property of composed MIR. In MIR, `Body::capture_identities` holds one `CaptureIdentity` (`address`, `value`, `version`) per capture local of a comparable closure with captures, empty otherwise, set by the compose transform, carried by instances and the codec, printed by `prism dump-mir --composed` after the closure's header (`comparable [address, value, version]`), and checked by the validator (one per capture). Three composer operations: `keepable_lambda(&f) -> Bool`, `keep_lambda<F>(composer, &f, bits) -> Int` and, in restart functions, `kept_lambda<F> slot i (composer) -> F`.

### D10. Hot reload needs no new rule (autonomous)

A kept lambda's identity starts with its descriptor, static data of its closure's unit. A reload of that unit defines new descriptors, so the caller, whose body is in the reloaded unit and is therefore affected (compose, "A Reload Recomposes the Scopes of Affected Composables"), passes a lambda whose descriptor differs and the callee runs its body; the pass after a reload compares even `same` arguments. A kept block still naming an old descriptor stays valid: old modules stay mapped, and a closure whose captures changed got a new slot, so the old descriptor keeps calling code that reads the old layout (hot-reload D5, D7). Kept-lambda slots share one fingerprint, so a reload never resets them by type; the comparison does the work.

### D11. Costs (autonomous summary)

- **Compile time.** The transform: one scan of each composable body's calls and single-assignment locals to find comparable closures, constant work per capture, and one renumbering of each comparable closure's locals (linear in its body). The backend: one record and three glue functions per comparable closure, each linear in its captures. Shapes `comparable-lambdas` (n composables each giving a lambda with address, value and version captures) and `lambda-captures` (one lambda with n captures) in `compile_timing.rs`; both must stay near-linear.
- **Run time.** Per comparable lambda argument per pass: one `keepable_lambda` call (a load per version capture), one `keep_lambda` call; when uncertain, one `equals` call comparing each capture (a word, or `==` of a `Copy` type). On a change, one copy of the captures. In the caller, one pointer per address or reference capture in the frame environment and the version locals strong skipping already has. No allocation in steady state, or when the same closure is given other captures.
- **Memory.** Per kept lambda: 16 bytes, the environment's words and the copies of its value captures.

### D12. Allocation check (autonomous)

A kept block is a slot: created, overwritten and released by the slot table, counted among live slots by `--check-allocations`, freed when its group leaves or the composition is disposed, and holding nothing that needs a drop.

## Implementation Notes

- **D3: every closure without captures has a record** (autonomous). The backend gives the unit's shared record to the descriptor of every closure that captures nothing, marked or not, since nothing about such a closure depends on its author; only closures with captures need the transform's identities.
- **D8: the header is checked on the known path too** (autonomous). With `same` or `static` bits, `keep_lambda` reads past a kept block only when it records the same function type and descriptor; a block of another closure of the same size there is overwritten, so a later restart never calls a closure its caller no longer gives.
- **D4: hot reload with changed captures**, probed under `--watch`: after `{ n.value }` became `{ n.value + m.value }`, the reload noted that the closure's captures changed, the caller passed a lambda of a new descriptor and size, the callee stored it in a new slot and ran, and the old block was released at the end of the pass, under `--check-allocations`.

## Review Notes

The adversarial review (2026-10-21) tried to make a restarted-alone or skipped callee call a kept lambda whose captured addresses were dangling or stale, with `.prism` programs under `--check-allocations`, and found no soundness hole; it changed no code. Beside the decision each confirms:

- **D5: every path that moves a captured referent recomposes a reader first.** Restarts alone after a list grew past its capacity, after the borrowed item was removed, after a `key` reorder moved the groups, after `remember(key)` replaced the remembered value, through a `Heap` field, through a borrowed parameter's field, from a lambda built two content lambdas deep, through a `var` reference reassigned in a branch, forwarded two levels down, and with several lambda, `Copy`, borrow and state parameters in one callee all called live data. A reference parameter whose own source has no identity (a caller's local) gives the lambda version `0`, so both calls run in replaceable groups. A borrowed state parameter is kept by its cell and forwards no version, so a lambda capturing the reference itself (`{ read(s) }`) is not identified, while one reading `s.value` captures the state object by its handle: the case where a parent skips by cell identity while its list moved cannot keep an address. Three of these became scenarios ("Providers reordered by their keys restart from their new places", "A provider built in a content lambda restarts alone", "A provider capturing a borrowed state parameter is not a restart scope").
- **D5: a kept lambda runs only during a pass.** A handler or `SideEffect` capturing a plain parameter is `E5007`, `remember { n }` is `E4017` and storing it in a field `E5007`, so nothing calls a kept block after its pass. A frame-local state object cannot be captured either: making one during composition outside `remember` is `E4032` or the run-time error `state created during composition outside remember`.
- **D2: `Copy` captures.** A `var` changed after the call keeps the value the callee compared; a `Double` capture holding NaN is never equal to itself, so its callee runs whenever its caller does (never stale, only not skipping); a lambda capturing a function value runs in a replaceable group, its read registering the forwarding composable.
- **D7 and D10: hot reload.** A watch session changed a kept provider's captures (count, types and order, from `{ list.size + k.value }` to one with a `Copy` local and an element) between restarts alone: the reload split both closures' slots, the caller recomposed first and the callee stored the new closure's block; the old blocks only ever run the old code through the old descriptor's slot, since a slot is repointed only to code of the same contract and the contract covers every capture, hidden version captures included. The restart's function-type check guards the signature; the environment layout follows from the descriptor the block records.
- **D11: costs.** The `comparable-lambdas` and `lambda-captures` shapes were rerun on an idle machine (`PRISM_ASSERT_TIMING=1`, release): x4.4 and x4.7 per x4 in `compose`, at most x4.8 (`clif`), every assertion passing.

## Measurements

`PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture`, release build: `comparable-lambdas` (two lambdas per composable, 256 to 4,096 composables) grows x4.4 and x4.7 per x4 in `compose` (130 ms at 4,096, against 165 ms for `borrowed-arguments`), and every stage stays under x5; `lambda-captures` (one lambda with 3n captures) grows at most x4.8 per x4 (`clif`). The other compose shapes keep their growth (`borrowed-arguments` x4.3 to x4.8 in `compose`, `composable-lambdas` x4.7, `nested-compose-ui` x2.2 per doubling). The run's two failures (`operator-uses` in `mir`, `drop-hooks` in `abi`) were a loaded machine: rerun alone, they passed. The runtime test `kept_lambdas_allocate_nothing_in_steady_state` keeps 1,000 lambdas for 100 passes with the same captures and 100 with changing ones, with no allocation after the second pass of each series.

## Risks / Trade-offs

- **[A kept `Copy` capture is a snapshot]** → a restart calls the lambda with the value it captured, not the caller's variable as it is now; this is Compose's capture semantics, and the caller reruns, giving a new lambda, whenever the data it read to compute the value changes.
- **[Restart soundness rests on tree order and deferred removals]** → as kept borrows do (D5); a change weakening either must revisit both arguments. Regression fixtures restart a lambda alone, after its list grew, after its item was removed and after a reload.
- **[Shared fingerprint]** → two closures with blocks of equal size overwrite each other's blocks in place; safe since blocks are plain bytes rewritten whole and checked against the function type on every restart read.
- **[Library update lambdas become comparable]** → the four lambdas with captures given to `Node`/`LeafNode` gain a hidden word and a record they never use (D3).

## Migration Plan

No source changes: composables with plain function parameters start skipping. Fixtures whose output depended on such a composable never skipping would change; none exists today (checked at proposal time).

## Open Questions

None for the user beyond the recorded decisions.
