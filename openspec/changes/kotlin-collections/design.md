# Design: kotlin-collections

## Context

See `proposal.md`. This is the second half of stage 3 of [`memory-model.md`](../../../docs/design/memory-model.md) and the collections part of packet 15 of [`surface.md`](../../../docs/design/surface.md) (`stdlib-core`, its §5 tier 1). It builds on `generic-classes` (implemented, under review; its D20 is the contract), on `strings-as-objects` (archived; the model for a flag day of this kind: the object beside the old value, the switch, the semantics, fixtures converted rather than deleted) and on `error-unwinding` (archived: errors unwind over frame records to a protected call; a runtime operation that calls user code holds nothing across the call). Every decision is the owner's ([D-003](../../../docs/decision-log.md)); those that change what users write are marked **for the owner** and listed in "Open Questions" with a recommendation.

**Baseline.** `main` at `2ffd592c` (2026-11-16): `error-unwinding` archived, `generic-classes` merged and under review (its deltas not yet in the main specs), `strings-as-objects` archived. The probes and measurements below ran on the release `prism` of `30a19322` (the same compiler for everything they touch) on the reference machine (M4 Pro), at load averages 4 to 30 from other agents' builds; figures in ns are medians of interleaved runs and are upper bounds, to be retaken by `collection_timing.rs` (task group 9) on a quiet machine. Kotlin 2.1.10, run offline from the local Maven cache with JDK 21, answered every Kotlin question this design cites ("Kotlin 2.1" below; the program is in this proposal's scratch directory, not committed).

**What exists, where this packet touches it.**

- **The built-in list.** `Type::List(Box<Type>)` (`prism-typed-tree/src/types.rs`, 119 matches of `Type::List` in 48 files), a `PrismList { pointer, size, capacity }` laid out per element type (`prism-codegen/src/layout.rs`), grown and shifted by `prism-runtime/src/list.rs` (363 lines), with per-type drop, clone, equality and index-of glue (`glue.rs`, `equality.rs`); its members are intrinsic extensions of the member file `library/prism/collections/list.prism` (`intrinsics.rs`, `BuiltinFunction::List*`); `for` over it is `ForIteration::List` (`checker/statements.rs`, `mir/build/control_flow.rs` `lower_for`); elements are places (`mir/build/place.rs`); a vararg is a list built before the call (`checker/arguments.rs`, `typed-tree` "Vararg Arguments Are List Constructions"). Eleven helper files (`map`, `filter` (consuming), `for_each`, `any`, `all`, `none`, `count`, `index_of_first`, `fold`, `sum_of`, `join_to_string`) take `(&T) -> R` callbacks.
- **Generic classes** (`generic-classes`): one body per member over words, declaration-site variance, `@UnsafeVariance` on a whole parameter type only, `Comparable<in T>` and `Comparator<in T>`, operator members `compareTo` and `contains` (D13); `get`, `set` and `iterator` members are `E4035` (probed: `operator fun get` in a class is `E4035` and its use `E4002`). A type argument must have a word form (`E4048`, D4): structs, enums, lists, function types and `Unit` have none. In members' declared types a parameter may not sit inside a list or a function type (`E4044`, D5).
- **Probed** on today's compiler (programs in the scratch directory): a generic interface with an abstract property, default methods, `@UnsafeVariance E` and an extension `fun <T> Coll<T>.firstOr(...)` run under the allocation check; `x as E` in a generic class is accepted and unchecked; an interface declared inside an interface is `E2001` ("Interfaces declared in a body are not supported yet"); `@UnsafeVariance` on a type argument (`Collection<@UnsafeVariance E>`) is still `E4049`; a member `add(x)` beside an extension `add(index, x)` is `E4010` and the two-argument call `E4004` (members are not overloaded yet); a bare type parameter as a receiver (`fun <A, B> A.to(that: B)`) is `E2001`; boxed `0.0` and `-0.0` are unequal and two boxed NaNs equal, as Kotlin's `Double.equals`.
- **A crash found while probing, not this packet's**: in a generic class, `other === this` (`override fun equals(other: Any?): Boolean { if (other === this) return true; ... }`) panics the type checker (`checker/expressions.rs:1668`, "only arithmetic, equality and ordering operators are reported by their text"); the same in a non-generic class, or with `this` first stored in an `Any?` local, runs. Every collection's `equals` starts with that line, so it is fixed first (task 1.3) as a plain fix of `generic-classes` with a regression fixture.

## Reconciliation

**At the proposal (2026-11-16, `2ffd592c`).** `error-unwinding` is archived; its requirements are in the main specs and nothing here modifies them. `generic-classes` is merged but not archived: its deltas add requirements this packet builds on ("A Type Argument of a Class or Interface Has a Word Form", "Type Parameters in Members' Declared Types Are Words", "Comparable and Comparator" with its scenario "Numbers are not comparable yet", "Ordering and Membership Operators May Be Members"), which do not exist in the main specs yet, so this packet cannot MODIFY them and ADDs requirements that state what changes instead. When `generic-classes` archives, the first task of the apply turns those ADDED requirements into MODIFIED blocks of its requirements where they contradict one (the scenario "Numbers are not comparable yet" above all), copying the main text of that day. Every MODIFIED block here is copied from the main specs of `2ffd592c`. The diagnostics catalog is a table outside the requirements: its rows are edited in place by the tasks, as `generic-classes` does.

**At the apply (2026-11-16, `main` at `8c94d17f`, task 1.1).** `generic-classes` is archived (`f9b960d0`). What moved:

- `generics` "Collections Are Type Arguments" contradicted the main requirement "A Type Argument of a Class or Interface Has a Word Form" (a `List` is `E4048`): it is now a MODIFIED block of that requirement, copied from the main text of `8c94d17f`, with "the collection interfaces among them" in the list of word forms, `a List` removed from the rejected kinds, `g` (`Box<List<Int>>`) moved from "Types that are not objects yet" to a new scenario "A collection is a type argument"; the ADDED requirement keeps its scenario "A list in a generic class and in Any" and stays ADDED (it states more than the word form).
- `standard-library` "Numbers, Characters, Booleans and Strings Are Comparable" contradicted the main "Comparable and Comparator"'s scenario "Numbers are not comparable yet". A MODIFIED block may not drop a scenario (the validator refuses it, since archive would keep it), so the main requirement is REMOVED and replaced by two ADDED ones: "Comparable and Comparator Are Library Interfaces" (its statement and its scenario "Ordering money two ways", copied unchanged) and "Numbers, Characters, Booleans and Strings Are Comparable" (unchanged from the proposal).
- Every other MODIFIED block (`loops` "For Loops Over Ranges", `standard-library` "The Core Module", "Member Files", "Built-In Types and Their Members Need No Import", "The Library's Files", `ui` "The Layout Primitive"): the main text of these requirements did not move between `2ffd592c` and `8c94d17f` (the specs changed by appending `generic-classes`' requirements only), so nothing was re-copied. `operators` gained "Ordering and Membership Operators May Be Members" (`compareTo`, `contains`), which this packet's "Indexing and Iteration Operators May Be Members" extends without contradicting.
- `openspec validate kotlin-collections --strict` passes.

**D1 and D5 at the apply (task 1.2).** `class-constructors-and-overloads` has not landed on `main` (`8c94d17f`: no overloaded members, no secondary constructors); `data-enum-sealed` is a proposal in another worktree. So, by the owner's answers: groups 1 to 3 are applied; group 4 waits for overloaded members (D1's recommended branch, the owner's answer 3: no `addAt` workaround); the flag day waits for `data-enum-sealed` (D5 (b)). Every file and function the tasks of groups 1 to 4 name exists at `8c94d17f` except `crates/prism-runtime/src/array.rs`, which group 2 creates.

**Baselines (task 1.4), at `8c94d17f` with task 1.3's fix** (release build, the reference machine at load averages 6 to 11, `PRISM_FRAME_RUNS=1`):

| Measure | Figure |
|---|---|
| `app_frame_timing`, frame instructions of the median frame (allocations) | counter click 67,003 (3); todo toggle back to back 3,885,955 (3), paced 3,914,067 (3); todo typing back to back 6,794,309 (3), paced 6,799,790 (3); counter empty click 9,840 (0); todo empty click 1,492,693 (0); todo resize 17,816,283 (0); every record met; first frame cold 47.3 ms, warm 6.3 ms |
| Todo app's cold start to `main`, the compiling thread's instructions (`PRISM_INSTRUCTION_STATS=1 PRISM_CACHE=off prism run --timings --headless examples/apps/todo/main.prism`, least of five) | **617,680,309** (617.7 to 640.9 M; 47 to 67 ms) |
| `list_timing` (`list_adds.prism`, 20 runs) | median 15.9 ms, p90 18.6 ms (under load; the design's 8.1 ms was a quieter run) |
| `compile_timing` `many-instances-4096`, millions of instructions per stage | lex 33.5, parse 69.6, abi 23.6, type 654.0, mir 177.3, borrow 287.1, inst 441.0, lower 800.6, clif 1,226.2 |
| `moves-and-drops-4096` | lex 19.7, parse 35.5, type 178.1, mir 140.7, borrow 610.4, inst 16.5, lower 341.6, clif 375.3 |
| `word-coercions-4096` | lex 277.0, parse 566.8, type 1,290.6, mir 1,366.0, borrow 10,091.7, inst 221.1, lower 4,068.7, clif 9,899.3 |

`PRISM_INSTRUCTION_STATS` is new (task 1.4): `--timings` prints the compiling thread's instructions to `main` with it, so that D19's bound is read in instructions on any load; without it the `--timings` lines are the specified ones.

**The count again (task 1.5)**, by `count_fixtures.py` (beside this design) over `crates/prism-cli/tests/fixtures` at `8c94d17f`: **542 cases** name `List`, `listOf`, a state list or `vararg` (510 without the vararg-only ones; D13: 541 and 509), **205** expect errors (D13: 204); the one more case in each is `generics/a-list-and-a-callback-of-the-element-type--a-vararg`, added by the `generic-classes` review after `2ffd592c`. The codes match D13's to the unit (`E4017` 45, `E5001` 37, `E4004` 18, `E4003` 10, `E2001` 10, ...), and the dumps too (52: 24 `mir.snap`, 18 `typed-tree.snap`, 8 `elaborated-mir.snap`, 1 `layout.snap`, 1 `instances-mir.snap`). By the conversion each needs, a case counted once, in this order of precedence:

| Conversion | Cases |
|---|---|
| struct to data class (D5 (b); or `E4048` where the struct is the point), by a written `List<S>` of a struct the case declares | 64 |
| enum element (`E4048` until enum classes) | 1 |
| function element (`E4048`), by a written `List<(...) -> ...>` | 1 |
| accepted program (an ownership error the case expects: `E4017`, `E5001`, `E5003` to `E5007`, `E4018`, `E4028`, `E4037`) | 106 |
| rewritten in Kotlin's form (`&mut` iterables, `&xs[i]`, `insert`, `removeLast`, `reverse`, `consuming fun`, `(&T) ->` callbacks, `.clone()`) | 71 |
| vararg only (D12) | 32 |
| unchanged source (the list's type and dumps change, the program does not) | 267 |

Differences from D13 and D5: struct elements are 64 written (D5: 69 written, about 90 with the inferred ones; the script reads written element types only, and a case whose struct elements are inferred from `listOf(Point(...))` is counted under another row); function elements are 1 written (D5: 5, the other four built by `listOf` of lambdas, inferred). The "accepted program" row is an upper bound: a case expecting `E5001` about a struct beside a list is counted there. The implementer of group 5 reruns it (`LIST=1 python3 count_fixtures.py crates/prism-cli/tests/fixtures`) for the lists of cases.

## What the apply changed

Differences from the decisions below, with their reasons and costs, by task group.

**Group 2 (the runtime's array and the errors).**

- **The array's layout** (`prism-object`): `ArrayContents { length: u32, kind: u32 }`, the elements at offset 8, the contents padded to a multiple of 8 (`array_contents_size`, one function for allocation and free, which cannot overflow: at most 8 + 8 x (2^31 - 1)). The kinds are 1 (words) and 2 (integers), so a zeroed or foreign header is never taken for an array of either. `VARIABLE_KIND_ARRAY` beside the string's, and `contents_size` of the runtime dispatches on it.
- **The entries take a location** (`prism_rt_array_new(kind, length, location)`, `copy_of(array, length, location)`, `copy_into(source, destination, offset, start, end, location)`, `fill(array, value, from, to, location)`), since each checks its own ranges and raises `IndexOutOfBoundsException` before changing anything: the array's safety does not rest on the classes for the operations that are calls. A negative size raises `IllegalArgumentException` (`Array size is negative.`); a zero size gives the static empty array of the kind, retained, allocating nothing. `copy_into` writes words one slot at a time in `memmove`'s direction, retaining the new word, storing it, then releasing the old, so both arrays hold valid words at every step, a release that destroys an object included; `fill` likewise. Cost: a retain and a release per word copied, which a bulk `memmove` and one pass of releases would save; growth copies into a fresh array (`copy_of`), which retains only.
- **`get` and `set` are bounds-checked in every build** (task 3.1), where D3 checked only in debug builds: an out-of-range index in a library class would otherwise read or write outside the object, and the check is a compare with the length the inline read loads anyway. Measured in group 3.
- **The errors print their Kotlin names**: `panic: IndexOutOfBoundsException: Index 3 out of bounds for length 1`, `panic: ConcurrentModificationException`, `panic: NoSuchElementException: List is empty.` (the `execution` scenario asks for the kind in the report). `NoSuchElement` (code 27) already existed for strings' `first()`; it is reused, and its report gains the name too (`strings/ends-and-indices--empty`'s `stderr.snap` changes by that prefix). `IndexOutOfBounds` is 28 and `ConcurrentModification` 29. `prism_rt_raise_no_such_element` takes the message as a string (borrowed, the error holds another reference, released with it), since `Key b is missing in the map.` is built at run time.
- **`Comparable` of the scalars** is `crates/prism-runtime/src/comparable.rs` (not `word.rs`, which is past 900 lines): one `extern "C" fn(receiver: u64, other: u64) -> i32` per kind. Kotlin 2.1.10 through `Comparable` gives the boxed JVM type's `compareTo`, which is **the difference** for `Byte`, `Short` and `Char` (`c(1.toByte(), 5.toByte())` is `-4`, `c('a', 'c')` is `-2`) and -1, 0 or 1 for `Int`, `Long`, `Boolean`, `Float` and `Double`; the entries give exactly that, and `String` the difference of units or lengths (the typed `compareTo`'s). An `other` of another type raises the class-cast error a cast to the receiver's type raises (a boxed `Long` reached as `Comparable<Int>`: `Long cannot be cast to Int`).
- **`REMOVED`** is a static object of its own descriptor (`prism::Removed`, no entries), its word given by `prism_rt_removed_word()`, a share the table releases like any word; no program value is ever that word.
- **`ArrayListContents`** is `{ elements, length: i32, modifications: i32 }`, the order D3 declares the properties in; task 4.2's test checks it against the compiler's layout.
- **Checkers**: Miri runs the array's tests but the one that raises (the protected call is assembly): `MIRIFLAGS=-Zmiri-ignore-leaks cargo +nightly miri test -p prism-runtime --lib array::tests -- --skip ranges_outside` (4 passed; only integer-to-pointer cast warnings, which words are). AddressSanitizer runs the array's, the comparisons' and the errors' tests: `RUSTFLAGS=-Zsanitizer=address CARGO_TARGET_DIR=target/asan cargo +nightly test -Zbuild-std --target aarch64-apple-darwin -p prism-runtime --lib -- array:: comparable:: errors::`.

**Group 3 (the compiler pieces), task 3.1 (`WordArray` and `IntArray`).**

- **The types** are `Type::WordArray` and `Type::IntArray` (and `PrimKind`s of the ABI, codec tags 28 and 29, contract tags 28 and 29): counted references (`is_counted_reference`, `is_shared_value`, a new `is_array`), `Clone` and never `Copy`, **no word form** (no `Any`, no type argument holds an array: they are the library's representation, never a value of a program), one pointer in layouts and machine types, dropped by the runtime's release entry and cloned in place as strings are; a word array reaches references (traced), an integer array does not.
- **The names exist in library files only**: `lower_type` binds `WordArray` and `IntArray` when the checker's origin is the library; in a workspace file they are unknown names (the ordinary unknown-type error), not `E3002`, which is a Phase 1 error of declarations (`external`, `intrinsic`, library annotations) and has no type names to report. Same effect, no new rule.
- **The members are intrinsics of a library file of their own**, `/prism/collections/array` (internal; `size`, `get`, `set`, `WordArray(size)` and `IntArray(size)`, `copyOf`, `copyInto`, `fill`), in the intrinsic catalog like `String.length`, so the declaration, its typing and its lowering cannot drift. Seven built-ins (`ArraySize` to `ArrayFill`, codec 70 to 76), each kind told by the receiver's or the call's type.
- **No MIR rvalues of their own** (departure from "Array Operations Are Rvalues"): a read, a write and `size` are MIR calls of built-ins, as `String.length` and `s[i]` are, which the code generator lowers inline (no call: a load of the length, an unsigned compare of the index, the load or store at `8 + index * size`, the share of the word read or the release of the word replaced, after the store). The MIR already has everything the borrow checker and the shadow frames need for a call of a built-in (`builtin_raises` lists the six that can raise), so new rvalues would have added a statement kind to the MIR, its codec, validator and dump for the same machine code. The `mir` scenario "An array read and write in MIR" reads as "the body holds calls of the built-ins `get` and `set` and no call of a list built-in"; group 9 rewrites the requirement's text at the archive.
- **`get` and `set` check the index in every build** (see group 2): the check is a cold block calling `prism_rt_raise_index_out_of_bounds(index, length, location)`.
- **Tests**: `prism-codegen`'s `lowering_tests.rs` compiles a library test module (`prism/test`) over every member: reads, writes, copies of overlapping ranges, fills, empty arrays allocating nothing, all under the allocation check; an index outside (2, -1) raising `IndexOutOfBoundsException` with Kotlin's message through a protected call; and the IR dump of a read and a write calling no runtime entry but the raise. A temporary probe library file running the same operations through `prism run --check-allocations` printed what the source computes and reported nothing (not committed: a workspace file cannot reach the arrays).
- **Compile-time cost**: none for programs that do not use the arrays (one more library file, read only when imported); per use, the inline sequence (about 8 instructions for a read, 10 for a write, one cold block per access).

**Group 3 (the compiler pieces), tasks 3.2 to 3.7** (the second implementer, 2026-11-16).

- **Operator members (3.2).** `get`, `set`, `iterator`, `hasNext` and `next` may be `operator` members of classes and interfaces; a member's receiver is the object, so the receiver-mode rule of the conventions does not apply to members (as it did not for `compareTo` and `contains`). Indexing already looked members up before extensions (`call_operator`), so lifting the class checker's list of member conventions was all it took; a `get` returning a value gives a value. A compound index assignment evaluates each index once into a local, as before; its receiver must still be a variable or a field path (`E4003` otherwise), which evaluates once: Kotlin's `f()[i] += 1` waits (noted in `ROADMAP.md`). The scenario "A grid indexed by members" keeps its cells in a `mutableListOf`, which group 4 brings: the case `--without-a-list` stands for it now. Compile-time cost: none (a list of names).
- **Kotlin's iteration protocol (3.3)** is `ForIteration::Protocol(IterationProtocol)`, which holds **expressions**, not paths: the checker declares two hidden `val`s of the loop (`collection#n`, holding the iterable, and `iterator#n`), and checks `collection#n.iterator()`, `iterator#n.hasNext()` and `iterator#n.next()` as ordinary operator calls (`call_operator`, marked `SpelledOperator::For`). So members, inherited members, interface members (dispatched), extensions and generic members (their words unboxed) are found and lowered as any call, and a missing or unmarked part is `E4002` with the existing help. The cursor protocol is kept for a type whose `hasNext` takes a parameter. `StatementKind::children()` gives the three expressions after the iterable, so every walker that uses it sees them; the walkers that match `For` (durability, captures, class initialization, validation, dump, class lowering, MIR) declare the two locals. The MIR (`build/iteration.rs`) declares both in the `for` statement's scope, so they are released when the loop ends (by `break` too), and binds the variable in a scope per iteration. The `hasNext` and `next` parameters of declarations may now be empty (Kotlin's) or the cursor (the old protocol). The loop holds the iterable for its whole run (a count pair per loop), which group 4's `ArrayList` form needs. `Iterator` and `MutableIterator` are in `/prism/collections/iterator` already (task 4.1's file), so the scenario "A class that counts down" is a case as written. Compile-time cost: three operator lookups and two locals per loop over a class.
- **Nested interfaces (3.4)** are `ClassDecl`s of an interface kind nested in a class or an interface, qualified `Outer.Inner` like nested classes, which every later stage already handled (registration, ABI, formatter): only the parser changed. A class nested in an interface stays rejected. **Found, not fixed:** a type name that no declaration gives is read as an opaque type in any declaration (`fun f(x: Zzz)` checks, and fails only where a value meets it), so the scenario "A nested interface does not see the outer parameters" cannot give `E4001` where `K` is written; its case pins `E4004` at the use with `expect-current` and a `FIXME(decision)`, and `ROADMAP.md` gets the line. **`@UnsafeVariance` on a type argument**: the variance walks run over the lowered type with every part the written type annotates replaced by the error type (`without_unsafe_variance`, a parallel walk of the written and lowered types while their shapes agree). **`to`**: an infix word beside the bit words, parsed as the member call `a.to(b)` (so the formatter prints it infix, and `a.to(b)` written so is accepted, as in Kotlin); the checker calls the module's or an import's function `to(a, b)` when `a`'s type has no `to` of its own, whatever local is named `to` (the operands are checked where they are written). `/prism/core/pair` declares `Pair` (a plain class with Kotlin's `equals`, `hashCode` and `toString`; `data-enum-sealed` had not landed) and `to`; it is task 4.4's file, written now for the scenario "Pairs written infix". Compile-time cost: one lookup per `.to(...)` call.
- **Comparable scalars (3.5): not done.** It needs static directories before the runtime's descriptors (`Int`'s and the other immediates' in the registry, the two boxes', the string's) with a `Comparable` table whose one slot reaches `comparable.rs`'s entries, so `Comparable`'s interface id must be fixed before any unit claims it (a reserved id in `type_registry`), the slot's code must take the generated calling convention of `compareTo(other: T): Int` on words, and `Type::is_assignable_in` must relate `Int` to `Comparable<Int>` with a box coercion to an interface type, which the checker and the backend give only to `Any` today. None of group 4 needs it (no class of group 4 sorts or compares); `sorted()` and `max()` of group 6 do. Left for the next implementer, with `generic_timing`'s `Comparator<Int>` figure to check.
- **Word operations from generated code (3.6), by another route than D9's.** D9 has generated code call an object's descriptor entry without the protected call. Done instead: the adapters keep the protected call, but an error the override raises is **left pending** (`prism_rt_pend_error`, a thread-local slot in `prism-runtime/src/pending.rs`) and the adapter returns zero; the runtime's word operations that reach an entry (`prism_rt_word_equals`, `_equals_at`, `_hash`, `_to_string`, `_default_text`) raise the pending error as their last action, holding nothing, and are marked as raising in the runtime's table; `==` on a class value whose class overrides `equals` calls `prism_rt_word_equals` instead of its own protected call; and the MIR makes `==` and `!=` of every type but numbers, `Boolean`, `Char`, `String` and `Unit` a raise site (`raise.rs`), so the caller's records are current. The result is D9's: an override's error unwinds to the program's handler (a click's error is reported and the app goes on). Why not D9's route: a direct call needs the backend to tell a class object from a box or a string before the call and to lower each of the three members at every word `==`, `hashCode()` and `toString()`; the pending slot reuses the adapters and the runtime's dispatch over all kinds, one test of a thread-local after an entry. Cost: a thread-local read per word operation, and records at each `==` of objects; no runtime path calls generated code without a raising caller, and the Rust runtime has no other caller of the entries (`runtime_calls.rs` unchanged). An error raised inside the equality glue of the old list or of a struct unwinds through the glue's frames, which hold nothing. The scenario "An equals that raises inside contains" waits for `listOf`; `an-equals-that-raises-inside-contains--two-words-in-a-handler` stands for it.
- **Timing shapes (3.7)**: `index-calls` (members `get` and `set` through an interface and a class, a compound assignment) and `iterable-loops` (loops over an interface and a class with Kotlin's protocol), both in `LINEAR_STAGES` (every stage at most x4.6 per x4 in instructions).
- **Two more error kinds for group 4**: `UnsupportedOperation` (30, `UnsupportedOperationException`, adding to a map's `keys`) and `IllegalState` (31, `IllegalStateException`, an iterator's `remove()` before `next()`), each raised with a message string as `NoSuchElement` is (`prism_rt_raise_unsupported_operation`, `prism_rt_raise_illegal_state`); D10 listed three kinds, Kotlin raises these two for operations the classes have.
- **Measured** (`PRISM_ASSERT_TIMING=1` `compile_timing`, all shapes, release, other processes using 33 to 97% of the cores): over a bound **in instructions** only `hierarchy-depth`'s `type` stage (x2.54 per x2, known on `main`, not this packet's); `index-calls` and `iterable-loops` grow x4.00 in instructions in every stage; `generic-overrides`' `type` stage x4.67 per x4 **in time** (x4.39 in instructions) at 33% load, and a dozen shapes undecided in time at 40 to 97%.

**Group 4 (Kotlin's collections beside the old list), tasks 4.1 to 4.4, 4.6 and 4.7; 4.5 not done** (the second implementer, 2026-11-16).

- **The files** (`library/prism/collections/`, each under 200 lines, imported by path; no member file is added, by the owner's answer to D2): `iterator` (`Iterator`, `MutableIterator`), `iterable`, `collection` (`Collection`, `MutableCollection`), `mutable_list` (`MutableList`, declaring `List`'s members itself while `List` is the built-in list's name), `set` (`Set`, `MutableSet`), `maps` (`Map` with `Map.Entry`, `MutableMap` with `MutableMap.MutableEntry`, and a member `operator fun set` with a default body standing for Kotlin's `MutableMap.set` extension), `array_list` with `array_list_iterator` (Java's `ArrayList.Itr`), `hash_map` with `hash_map_views` (the iterator, the entries, the three views over a shared abstract `HashMapView`), `linked_hash_map`, `hash_set` (`HashSet` and `LinkedHashSet`, the keys of a `HashMap<E, Boolean>`, as Java's `HashSet` is), `collection_text`, `set_text` and `map_text` (Kotlin's `AbstractCollection`, `AbstractSet` and `AbstractMap` text, equality and hash as internal functions), `mutable_list_of` (`mutableListOf`, `arrayListOf`), `set_of` (`setOf`, `mutableSetOf`, `hashSetOf`, `linkedSetOf`, `emptySet`), `map_of` (`mapOf`, `mutableMapOf`, `hashMapOf`, `linkedMapOf`, `emptyMap`), and `/prism/core/pair` (`Pair` a `data class` now that `data-enum-sealed` has landed, with Kotlin's `toString`; measured: a program printing a pair compiles in 78.4 M instructions with the data class against 79.6 M with the plain class).
- **What option (a) of D2 would delete later**: every import line of `iterator`, `iterable`, `collection`, `mutable_list`, `set` and `maps` in the library, the fixtures and the shapes. Today a program that calls `xs.size` on a `MutableList` imports `collection` too, since a member needs its declaring file imported (`E4014`), and one that loops over it imports `iterator` (the protocol's `hasNext` and `next`).
- **Departures from D3**: `ArrayList` is final (Kotlin's is open), so the class-id test of the fast paths compares one id; `ArrayList(initialCapacity)` with a negative capacity raises the array's `IllegalArgumentException: Array size is negative.` where Java says `Illegal Capacity: -1`; `HashMap(initialCapacity)` ignores the capacity (its arrays start empty and grow from 8); `emptySet()` and `emptyMap()` give new empty objects (the shared `EmptySet` and `EmptyMap` of `empty.prism` wait for group 5, with `EmptyList`, since `emptyList()` and `listOf()` give the built-in list until then); a removed entry stays a hole until the arrays are full (compaction then), never in `remove`, so an iterator's `remove()` never moves entries under another iterator; holes are compacted, or the arrays doubled, at the put that finds them full. A map's iterator precomputes its next entry (`LinkedHashMap`'s), so a key put after the last one was given ends the loop without an error, as Kotlin answers. `HashSet` iterates in insertion order where the JVM's `hashSetOf` iterates by hash (`hashSetOf("b", "a", "c")` prints `[b, a, c]`, Kotlin on the JVM `[a, b, c]`): the listed difference of `surface.md` §5.
- **A key's `equals` that changes the map** raises `ConcurrentModificationException` (D3's reading); Kotlin on the JVM finds the entry (`2`) in the fixtures `the-cases-kotlin-answers--a-key-whose-equals-removes-another-key` and `--clears-the-map`. A key whose `hashCode` raises unwinds to the handler like any error (3.6), the map unchanged.
- **Errors**: the classes raise through private externals; the report's location is the line of the library that raises, not the caller's: `@TrackCaller` is honoured on top-level functions, externals and accessors only, and a member reached through an interface table cannot take its caller's location without a hidden parameter in every override. The `execution` scenario "An index error located and reported" asks for the caller's line: not met (noted in `ROADMAP.md`). An iterator's `remove()` before `next()` raises `IllegalStateException`, adding to a map's view `UnsupportedOperationException` (the two kinds added in group 3).
- **Compiler fixes found by the classes** (each a plain fix, covered by the classes' cases): a nullable array (`WordArray?`, the type of a property during initialization) was laid out as a tagged value rather than a nullable pointer, so an object never released its array (`layout.rs`); the trace glue of a `WordArray` field called itself instead of visiting the array, a stack overflow in the leak report of a cycle (`glue.rs`); an array built-in given its receiver by value now releases it (`lower.rs`, `arrays_held_by_objects` in `lowering_tests.rs`); a file in an import cycle saw its own classes in the ABI of the file importing it back (`E4010` "duplicate class"; `classes.rs` now lets its declaration replace them); the ABI named an interface nested in an interface as an unbound type, so `Set<Map.Entry<K, V>>` lost its arguments across files (`abi_type.rs`); a member `set` may give a value (`MutableList.set` gives the replaced element).
- **Generic functions in the library** are instantiated per type-argument list; three of the first version's (`wordsOf<E>`, `setsEqual<E>`, `mapsEqual<K, V>`) failed the instance validator (a box of `Any?` into `Any`, a share of a `WordArray`) and are written over `Collection<*>`, `Set<*>` and `Map<Any?, Any?>` instead: a backend bug of instances over arrays and nullable words, not fixed here.
- **Not done: 4.5, the `ArrayList` fast paths.** A `for` over an `ArrayList` and `xs[i]` on an interface receiver go through the protocol and the interface call (one iterator allocated per loop, measured below). What the next implementer needs: the checker cannot build the fast path as typed-tree code, since a file that names only `MutableList` does not import `array_list` (the zero-marker invariant), so the MIR or the backend must know `ArrayList`'s class id and its layout without the file importing it: a class id reserved for `prism/collections/array_list::ArrayList` in the runtime's registry, and `prism-object`'s `ArrayListContents` (fields `storage`, `length`, `modifications`, in that order, checked against the compiler's layout by a test, also not written yet) read after the id test, as D6 and D7 say; `ForIteration::Protocol` is where the loop's mark goes (its `collection` local already holds the iterable for the loop).
- **Not done: the `collections` scenario "One body whatever the elements"** (a `dump-clif` listing) and the `ArrayListContents` layout test of 4.2.
- **Measured (4.7)**, release, `PRISM_INSTRUCTION_STATS=1 PRISM_CACHE=off prism run --timings --headless`, least of three: the todo app as it is, 619.8 M instructions to `main` (+0.3% against 1.4's 617.7 M, within D19's +3%: it loads none of the new files); the todo app whose `main` builds one `mutableListOf`, 774.0 M (**+25%**, D19's bound for a UI program that loads `ArrayList` **missed**: front end +6 ms, code generation +4 ms, for `array_list`, its iterator, the four interfaces and `collection_text`); with a map and a set too, 1,125.8 M (+82%: front end +16 ms, code generation +21 ms, for the 19 files). The remedy D19 names, `lazy-library-bodies`, is not built (the brief's rule); it is the next implementer's first measure, before the flag day makes every UI program load `ArrayList`. `compile_timing`: `collection-literals` and `collection-classes` added.

**The third implementer (2026-11-16): the owner's decisions 6 and 7, then group 4's rest.**

- **Inherited members come with the subtype's import (decision 6, task 4.9).** A class or interface reached through an import's signature (known "for its contents alone") now has its members registered like an imported one's (`ingest_class`, with its package and root read from its module path: the package is the module's directory, the library the root `prism`), so a subtype the file imports finds them by the existing walk (`inherited_owner`) and upcasts to them. What stays `E4014` is checked at the receiver, in one function (`receiver_through_imports`, `checker/names.rs`) called where a member is resolved on a written receiver (method calls, property reads and writes, operator calls): a member of a class or interface whose file is not imported is `E4014` naming that type, unless its nearest declaration's file is imported (the rule before, kept: a `Set` value's `size` with `collection` imported), or a farther supertype's is, in which case the receiver is upcast to that one. The upcast receivers are remembered (`inherited_receivers`) and not checked again. Naming a supertype is unchanged (`E4014` at the annotation), and an extension of a file not imported stays unknown (`E4006`). **One reading beyond the decision's text: a `for` loop's protocol is exempt**, since the loop names nothing: `for (k in ages.keys)` with `maps` imported runs although `MutableSet` and `MutableIterator` are not imported; `ages.keys.size` is still `E4014` naming `MutableSet`. `unimported_member_names` and `unimported_ancestor_with`, which named the ancestor, are gone. The requirement "Members of a Type Require Importing Its Module" is REMOVED and ADDED back as "Members of a Type Come With Its Module's Import" with its scenarios unchanged but the one about inheritance, which moves to a new "Inherited Members Come With the Subtype's Import" (a MODIFIED block may not drop a scenario); `inheritance`'s "An override of a member of a file not imported" is now accepted and runs. **Fixtures**: 210 import lines deleted from 30 of this packet's cases (the fixture "Pairs in a map" from 12 to 5 lines, by a script that keeps a deletion only when `prism check` answers the same), 22 from 12 library files; their reports moved by lines only. **Compile-time cost**: the members of the classes an import's exports reach are built when the import is read (a symbol per member, as for an imported class; the entries were read already), and one hash lookup per member use on an object (`is_unimported`); nothing per use otherwise. Measured with the cold start below.
- **A nullable part prints `null` (decision 7, task 4.10).** `check_text_form` (`checker/templates.rs`), which templates, `print`, `println` and `String + x` share, gives a `T?` whose `T` has a text form the text `part?.toString() ?: "null"`: for a scalar or a `String`, a safe call of its `toString()` and an elvis with the literal `null` (no box); for a class, an interface or `Any`, the value read as its word (`Any?`, then `Any`), whose `toString()` the runtime gives `null` for the null word, as a word type parameter's already did. `null` itself is the literal. A `T?` whose `T` has no text form (`Unit`, a function, a type parameter that is not a word, a struct without `toString`) stays `E4026` with `T`'s reason; the reason "nullable" and its help (`${n ?: ...}`) are gone. Checked against Kotlin 2.1.10 offline: every line of the eight cases (`"${map[key]}"` present and absent, `"a" + ages["a"] + ages["b"]` giving `a1null`, `String?`, `Int?`, `Double?` holding `-0.0`, `Char?`, `Long?`, `Boolean?`, a class with and without `toString`, a chain `${b.inner?.inner?.label}`, `print` and `println` of each and of `null`) prints what Kotlin prints; a class without `toString` prints Prism's default (`main::Plain@...`, Kotlin `Plain@...`: the qualified name, a listed difference of `classes`). Four cases that expected `E4026` for a nullable are converted (renamed after the new scenarios, and run); `operands-that-do-not-concatenate` now concatenates `log()` (`Unit`) for its `E4026`. Requirements: `type-system`'s "Parts Without a Text Form Are Rejected" and "Text Form Diagnostics Name the Fix" are REMOVED and ADDED back as "A Nullable Template Part Prints Null", "Parts Without a Text Form Are E4026" and "E4026 Names the Fix"; "String Concatenation Accepts Any Text Form", `standard-library`'s "An Any Has a Text Form" and `execution`'s "Templates Give the Text of Their Parts" are MODIFIED; the catalog's `E4026` row is edited in place. **Compile-time cost**: none for a part that is not nullable; a nullable part is a safe call and an elvis (about the code of `x?.toString() ?: "null"` written out). **Run-time cost**: a null test per nullable part; a nullable `Long` or `Double` printed through the safe call is not boxed.

**Where the second implementer stopped (2026-11-16).** Group 3 but 3.5, and group 4's 4.1, 4.3, 4.4 and 4.7, are done; stopping point 1 is **not** reached. Left, in order of need: 4.5 (the `ArrayList` fast paths, see group 4 above; until then a loop over a list allocates its iterator and `xs[i]` on an interface is an interface call), `lazy-library-bodies` or another remedy for the cold start before the flag day, 3.5 (scalars as `Comparable`, needed by group 6's sorting), 4.2's layout test and "One body whatever the elements", 4.6's caller locations (`@TrackCaller` on members), then 4.8. Every fixture of group 4 imports the interface files it uses (D2's interim answer).

**Where the first implementer stopped (2026-11-16).** Groups 1 and 2 and task 3.1 are done, each its own green commit; tasks 3.2 to 3.7 are not started, and group 4 waits for `class-constructors-and-overloads` in any case (D1, the owner's answer 3; not on `main` at the stop). What the next implementer needs:

- **D2's answer for groups 1 to 4**: no member files are added. The interfaces and classes of group 4 are ordinary library files imported by path (`import /prism/collections/mutable_list`, `/prism/collections/maps`, ...), and every fixture writes its imports; only `/prism/core/primitives` and `/prism/collections/list` (with conversions and bits) stay implicit, as `intrinsics.rs`' `MEMBER_MODULES` says today. So task 4.1's "the compiler reads them as member files" is not done: the files are written as any library file, and the case "names each interface without an import" becomes "names each interface with its import". What option (a) would delete later: the import lines of those files in the library, the examples and the fixtures, plus adding the six files to `MEMBER_MODULES` and `prism_library::MEMBER_MODULES` and making their names built-in in `checker/names.rs`.
- **The arrays** are usable from any library file that imports `/prism/collections/array` (see 3.1 above). A workspace file cannot reach them, so a run-time test of them goes in `prism-codegen`'s `lowering_tests.rs` (modules named `prism/...` are checked as library files there) until the classes of group 4 exist.
- **The runtime pieces of group 4 are ready**: `prism_rt_raise_index_out_of_bounds(index, length)`, `prism_rt_raise_no_such_element(message: String)`, `prism_rt_raise_concurrent_modification()` are in the runtime's table for private `@TrackCaller external fun`s; `prism_rt_removed_word()` gives the hash tables' hole word; `crate::comparable`'s entries wait for 3.5 to fill the scalars' `Comparable` tables.
- **Measured at the stop** (release, load averages 9 to 12): the todo app's cold start to `main` is 617,164,007 instructions (least of five), -0.08% against task 1.4's record, as expected since nothing a UI program loads changed. `PRISM_ASSERT_TIMING=1` `compile_timing`, all shapes: **no shape over its bound in instructions** (the largest growth x4.40, `interface-calls`' type stage); five stages over x4.6 in time alone (`deep-hierarchies` type x4.76 and mir x4.65, `wide-interfaces` mir x4.63, `interface-calls` type x4.67 and mir x4.66) while other processes used 23 to 33% of the cores, which fails the test as a time miss, and a dozen undecided at 70 to 98%; none of these shapes uses the arrays, and their instructions grow x4.0 to x4.4.
- **Known gaps met while probing** (not this packet's, noted for its later groups): a nullable `Any?` cannot be printed or put in a template without `?:` (`E4026`), where Kotlin prints `null`; `toString()` on an `Any?` needs a safe call.

## Goals / Non-Goals

**Goals:**
- Kotlin's collections with Kotlin's results wherever both compile (D-017's first rule), checked against Kotlin 2.1; where Prism rejects, the error says what to write.
- A list, set and map are shared objects: no memory syntax around them, no single-owner error naming them.
- One compiled body per collection class whatever its type arguments; nothing per element type in the backend.
- The frames of `app_frame_timing` keep their allocations exactly and their instructions within their bounds (D20); the million-adds benchmark keeps its target.
- Every commit green; three stopping points where the system is consistent (before the switch, after it, after the deletion).

**Non-Goals:**
- `Sequence`, `Array<T>` and the primitive arrays as user types (`primitive-arrays` follows; D4), `subList` and `listIterator` (views), `groupingBy`, persistent and immutable collections (`kotlinx.collections.immutable`), coroutine flows, `buildList`, `List(n) { }` (needs a function type stored in a generic class, D5 of `generic-classes`), sorting other than the stable sorts of D8.
- `inline` operators (`inline-functions`), function values in collections (`shared-function-values`), data classes and enum classes as elements (`data-enum-sealed`), `for ((k, v) in map)` (destructuring, `data-enum-sealed`), `SnapshotStateList` as a `MutableList` (stage 4).

## Decisions

### D1. Order, and what this packet needs from others

| Needed | From | If it has not landed |
|---|---|---|
| Overloaded member functions (`add(element)` and `add(index, element)`, `addAll` likewise) and secondary constructors (`ArrayList(elements)`, `HashMap(map)`) | `class-constructors-and-overloads` (`ROADMAP.md`, specified, group 9 of `classes`) | **Recommended: land it before group 4.** Otherwise group 4 declares `add(index, element)` as `addAt` internally and the two overloads wait, which leaves `list.add(0, x)`, common in Kotlin, rejected: worse than waiting. |
| Generic classes archived | `generic-classes` review | Group 1 re-copies its blocks (Reconciliation). |
| Data classes, enum classes | `data-enum-sealed` | Not needed: D5. If it is being implemented when group 5 starts, the struct models become data classes directly. |
| Function values as objects | `shared-function-values` | Not needed: function types stay `E4048` as elements (D5). |
| `inline` | `inline-functions` | Not needed: D8. |

### D2. The interfaces and their names: built-in names declared in member files (for the owner)

The interfaces are Kotlin's, declared in Prism with Kotlin's variance and members (Kotlin's common `kotlin.collections`), one concept per file:

| Member file | Declares |
|---|---|
| `/prism/collections/iterator` | `Iterator<out T>` (`operator fun hasNext()`, `operator fun next()`), `MutableIterator<out T>` (`remove()`) |
| `/prism/collections/iterable` | `Iterable<out T>` (`operator fun iterator()`), `MutableIterable<out T>` |
| `/prism/collections/collection` | `Collection<out E>` (`size`, `isEmpty()`, `contains`, `containsAll`), `MutableCollection<E>` (`add`, `remove`, `addAll`, `removeAll`, `retainAll`, `clear`) |
| `/prism/collections/list` | `List<out E>` (`get`, `indexOf`, `lastIndexOf`), `MutableList<E>` (`set`, `add(index, element)`, `addAll(index, elements)`, `removeAt`) |
| `/prism/collections/set` | `Set<out E>`, `MutableSet<E>` |
| `/prism/collections/maps` | `Map<K, out V>` with `Map.Entry<out K, out V>` (`size`, `isEmpty()`, `containsKey`, `containsValue`, `get`, `getOrDefault`, `keys`, `values`, `entries`), `MutableMap<K, V>` with `MutableMap.MutableEntry<K, V>` (`put`, `remove`, `putAll`, `clear`, `setValue`; `keys`, `values`, `entries` mutable) |

(`maps`, plural, because `/prism/collections/map` is the `map` operator's file, imported by name today.) As in Kotlin, the interfaces declare their members abstract (`isEmpty()` included; `AbstractCollection` is where Kotlin writes its body) except `Map.getOrDefault`, and the classes implement them, so a member file is declarations only: measured, 80 lines of such interfaces cost 0.5 ms of a cold run (D19).

**The names `Iterator`, `MutableIterator`, `Iterable`, `MutableIterable`, `Collection`, `MutableCollection`, `List`, `MutableList`, `Set`, `MutableSet`, `Map` and `MutableMap` are in scope in every file without an import**, as `List`, `String` and `Any` are today: the compiler reads the six files as member files, the zero-marker invariant's one exception ("the members of the built-in types, which the library's two member files declare for every workspace file"). Nothing else of the collections is: `ArrayList`, `HashMap`, `Pair`, `listOf`, `mapOf` and every operator are imported from their files, as `listOf` and `map` are today (D-013).

Options:
- **(a) Built-in names in member files (recommended).** `List<Todo>` keeps working without an import line in every file that writes it (about 540 fixture cases, every example); Kotlin imports these names by default too. The exception widens from two files to seven (`primitives`, the six above, and nothing else), all declarations, read by every program: the `system-invariants` spec's wording changes ("the library's member files"), which is why this goes to the owner, though no file gains a dependency it does not name today beyond what `List` already was.
- (b) Only `List` built in, the others imported: an exception for one interface whose supertypes and subtypes must be imported to be named; `MutableList` would need an import that `List` does not. Inconsistent.
- (c) Every name imported (`import /prism/collections/list` to write `List<Todo>`): the purest reading of D-013, an import line in about 600 files and every port, for a name that every Kotlin file uses.

**Compile-time cost.** Five more member files (six collection files, `list` rewritten) parsed and their ABIs read by every program: measured 0.5 ms cold for 80 lines of such declarations (D19), and about 3 µs per unit warm (`explicit-file-imports`). Nothing per use.

Rejected: **the interfaces built into the compiler** (as `List` is today): a second description of types the library can declare, and bodies (defaults, `Map.getOrDefault`) the compiler would have to write.

### D3. Representation: Prism classes over one runtime array

**The runtime gives one object kind, the array** (`prism-runtime/src/array.rs`, `prism-object`'s `ArrayContents`): the 16-byte header, a 32-bit length, and the elements inline, of one of two kinds fixed at allocation: **words** (8 bytes; released element by element when the array is freed) or **32-bit integers** (4 bytes; no release). Its descriptor is the runtime's (as the string's is), with drop and trace entries for word arrays. An array never grows: a new one is made and the old released. Static empty arrays of each kind exist (count 2^62, no allocation). It is not a user type: the library sees it as `internal` built-in types `WordArray` and `IntArray` (`Type::WordArray`, `Type::IntArray`), whose members are intrinsics lowered inline: `size`, `get(i)` (a load and a share), `set(i, w)` (store, then release the old word), and runtime calls for `WordArray(n)`, `copyOf(n)`, `copyInto(destination, at, from, to)` and `fill`. Bounds are checked by the classes, which know their own size, so the array's `get` checks against its length only in debug builds.

**The classes are written in Prism** (`library/prism/collections/array_list.prism`, `hash_map.prism`, `hash_set.prism`, `empty.prism`, ...), generic classes compiled once:

```kotlin
public class ArrayList<E>(initialCapacity: Int = 10) : MutableList<E>, RandomAccess {
    private var elements: WordArray = ...       // the runtime's empty word array until the first add
    private var length: Int = 0
    internal var modifications: Int = 0          // Kotlin's modCount
    override val size: Int get() = length
    override operator fun get(index: Int): E { checkIndex(index); return elements.get(index) as E }
    override fun add(element: E): Boolean { modifications += 1; if (length == elements.size) grow(); elements.set(length, element); length += 1; return true }
    ...
}
```

`HashMap<K, V>` (open; `LinkedHashMap<K, V> : HashMap<K, V>` adds nothing, both keep insertion order, as `surface.md` §5 decided) is an insertion-ordered open-addressing table: entries in insertion order in `hashes: IntArray`, `keys: WordArray`, `values: WordArray`; an index `IntArray` of entry numbers (0 empty) probed linearly at most three quarters full, with backward-shift deletion; a removed entry leaves a hole (its key the runtime's static `REMOVED` word) that iteration skips and growth compacts (when holes pass half the live entries, or at growth). `HashSet<E>` is the same without values (`LinkedHashSet<E> : HashSet<E>`). This is CPython's dictionary and the order Kotlin's `LinkedHashMap` gives; Kotlin 2.1 prints `{a=4, z=3}` after removing `z`, adding it again and replacing `a`, and the scheme gives that.

**Why classes in Prism, and not a runtime in Rust** (the two weighed, as the orchestrator asked):

| | Prism over an array (chosen) | Rust runtime with protected calls |
|---|---|---|
| User code (`equals`, `hashCode`, `compareTo`, a comparator, a predicate) | an ordinary call of generated code: an error unwinds over the frame's records like any; a `var` or a local read again after the call sees the map as it is now | a protected call per callback (about 40 instructions, D-018), a re-raise after the Rust frame returns, every Rust borrow and lock released before each call, and an entry per operation in `runtime_calls.rs` |
| Today's adapters (`prism_rt_word_equals` reaching an override) | not used for user code: D9 calls overrides from generated code | an error in a user `equals` reached through them ends the program (`execution`, "A Runtime Error in a Hook Ends the Program") |
| The old model | `WordArray` is a counted reference whose operations run no Prism code, so a `var` property of it is unguarded, as a `var` string is (`strings-as-objects` D11) | none |
| Speed | Cranelift code with records; D6's fast paths for the hot operations; measured models below | Rust's, plus a protected call per callback |
| Hot reload, `prism dump-*`, the allocation check, ahead-of-time builds | as for any library class | a second implementation the tools do not see |

**The modification count and user code.** A map operation that calls `equals` or `hashCode` of a key reads its arrays and its count again after each call; if the count moved (the callee changed the map), it raises `ConcurrentModificationException`. Kotlin on the JVM leaves that case unspecified (a `HashMap` changed by its key's `equals` can lose or duplicate an entry); a raised error is the safe reading of "unspecified", and no program that Kotlin runs correctly sees it. A local holding the old array keeps it alive by its count, so nothing is read freed.

**Read-only views.** `listOf(a, b)` gives the `ArrayList` its vararg built (D12) as a `List<T>`; `mutableListOf()` a new `ArrayList`; `emptyList()` and `listOf()` the static `EmptyList` object, as `emptySet()`, `emptyMap()` give `EmptySet`, `EmptyMap`. A `List<T>` obtained from a `MutableList<T>` is the same object (Kotlin: yes). A program that casts a `listOf` result to `MutableList` and adds to it succeeds where the JVM throws `UnsupportedOperationException` (an `Arrays.asList`); Kotlin/Native's `listOf` gives an `ArrayList` too, and Kotlin's documentation calls the cast a broken program, so it is a listed difference, not a bug (the guide's §6).

**Memory per element.** `List<Int>`, `Float`, `Char`, `Boolean`, `Byte`, `Short`: 8 bytes (a tagged word; 4 today for `Int`). `List<Long>`, `List<Double>`: 8 bytes and a 32-byte box each (8 today), as on the JVM (D-009). Objects and strings: 8 bytes (today 8 for a share, 32 for a string before `strings-as-objects`). A list itself: a 40-byte object and its array (16 + 8 per slot), two allocations once it holds anything (one today). A map entry: 4 + 8 + 8 bytes and at most 5.3 bytes of index, about 26 bytes, boxes aside.

**Compile-time cost.** None per element type: one body per member for every program. The old list's per-type layouts, glue and helper instances leave (D18).

Rejected:
- **The classes in Rust** (above).
- **`ArrayList` with a runtime-defined layout** (the runtime writing its fields): needed only by the toolkit's lists, which D14 builds through runtime entry points that take an `ArrayList` made in Prism.
- **A buffer that grows in place behind a pointer** (three objects per list) and **elements inline per type** (storage per representation, which D-009 rejected).
- **Open hashing with chained nodes** (Java's): an allocation per entry; **Swiss tables**: SIMD groups Cranelift does not give us portably, for maps of tens of entries.

### D4. Numbers: words, boxes, and primitive arrays next

A `List<Int>` holds tagged words: no allocation per element, a tag on the way in and a checked untag on the way out (0.01 to 0.18 ns, `generics.md`). A `List<Long>` or `List<Double>` boxes each element (2.3 ns made, D-009), as the JVM does. Measured in the model (D20): an `ArrayList` read and unboxed, 0.66 ns inline after the class test, against 0.30 for Rust's `Vec<i32>`.

**The toolkit does not regress for it**: no file of `library/prism/compose` holds a list of numbers (checked by `rg 'List<(Int|Long|Double|Float)'`: none); its lists are of measurables (D14), and text is strings. The examples hold none either.

**Primitive arrays come next** (`primitive-arrays`, a small packet once the array object exists: `IntArray`, `LongArray`, `DoubleArray`, `FloatArray`, `BooleanArray`, `CharArray`, `ByteArray`, `ShortArray` as public classes over element kinds of the same object, with `toList()`, iteration and `contentEquals`). This packet's `IntArray` stays internal. Nothing measured asks for them now; a port that holds megabytes of `Double` in a list is where they matter, and `androidx.collection`'s `MutableIntList` follows them.

### D5. Element types and the old model (for the owner)

By `generic-classes` D4 an element must have a word form: a number, `Char`, `Boolean`, `String`, a class, an interface, `Any`, `Rc<T>`, a collection (now), a type parameter that is a word, or a nullable of one. A `struct`, an `enum`, a function type and `Unit` are not, so after the switch `List<Point>` of a `struct Point` is `E4048`.

**Counted on `2ffd592c`** (a script over the fixtures' sources, in the scratch directory): 541 fixture cases name `List`, `listOf`, a state list or a `vararg`; **about 90 of them hold a struct as an element** (69 by a written element type; operators 20, references 17, execution 21, collections 9, others 23), **1 an enum**, **5 a function type**, none `Unit`. In `examples/`: **1 line** (`package val Filters: List<Filter> = listOf(Filter.All, ...)`, an enum, in the todo app); the todo app's items are already `Rc<Todo>`, a word. In the library: `List<Measurable>` of a `Copy` struct (the toolkit, D14) and the demo's `List<Placeable>`.

Options:
- **(a) Models become classes now (recommended).** A struct element is `E4048` with help "declare `Point` as a class; data classes come with `data-enum-sealed`", an enum element likewise ("enum classes come with `data-enum-sealed`"). The 90 struct cases become classes (most of them test the old model's element places and borrows and change anyway, D13); the enum case and the todo app's `Filters` are rewritten (the filter row iterates `Filter.All`, `Active`, `Done` through a `when` over an index, three lines). The Kotlin developer writes `class` or `data class` for models, which Kotlin code already does: `struct` is Prism's and leaves at stage 7.

  The todo model, before and after:

  ```kotlin
  // before                                              // after
  package struct Todo {                                  package class Todo(val id: Int, val title: String) {
      val id: Int                                            val done: MutableState<Bool> = mutableStateOf(false)
      val title: String                                  }
      val done: MutableState<Bool> = mutableStateOf(false)
  }
  package fun sampleTodos(count: Int): List<Rc<Todo>> {  package fun sampleTodos(count: Int): List<Todo> {
      var todos: List<Rc<Todo>> = listOf()                   val todos = mutableListOf<Todo>()
      for (n in 1..count) {                                  for (n in 1..count) {
          todos.add(Rc(Todo(n, "Item $n", ...)))                 todos.add(Todo(n, "Item $n", ...))
      }                                                      }
      return todos                                           return todos
  }                                                      }
  ```

  (`Rc<Todo>` keeps working as an element; the example drops it because a class is shared already. The `TodoList` struct holding the state list stays a struct until stage 4.)
- **(b) The switch waits for `data-enum-sealed`.** Groups 1 to 4 land now (the collections beside the old list, stopping point 1); the flag day follows data classes and enum classes, and struct models become data classes in one step. Costs: stage 3 ends one packet later, and with it stage 6 (which needs every type argument to be a word); the same 90 cases change, later.
- (c) **A boxed form for structs and enums**, rejected by `generic-classes` D4 and again here: a descriptor per struct per unit with equality, hash and text from struct glue, an unbox that copies, `xs[i].done = true` silently writing a copy (a struct element read from a list is a value now), all deleted one stage later.

**Function values in lists** (`List<() -> Unit>`, calc.kt's `Map<String, (List<Double>) -> Double>`): `E4048` with help "until function values are objects (`shared-function-values`)"; the 5 fixture cases expect it. **`List<Unit>`**: `E4048`, as Kotlin allows it and nobody writes it.

### D6. Iteration: Kotlin's protocol, an index loop for `ArrayList`

`for (x in e)`: `e` evaluated once; if its type has an `operator fun iterator()` (a member, the interface's, or an extension in scope), the loop calls it once and then `hasNext()` before each iteration and `next()` for each element, each found on the iterator's type as an `operator` member or extension, as Kotlin specifies. The variable is a value (a share of an object, a copy of a scalar), fresh per iteration, released at its end. `Range` and `String` loops are unchanged, and so is the cursor protocol (`operators`) for old-model types that declare it (the state list keeps it, D14): a type with both is iterated by Kotlin's protocol.

**The index loop.** When `e`'s static type is `ArrayList<T>`, or an interface `ArrayList` implements (`Iterable`, `Collection`, `List` and their mutable forms), the loop tests the object's class id against `ArrayList`'s (one load and a compare with an immediate, D-019) and, when it matches, runs Java's `ArrayList.Itr` inline, with the same observable answers:

```
val expected = list.modifications; var cursor = 0
while (cursor != list.length) {                 // hasNext
    if (list.modifications != expected) raise ConcurrentModificationException
    if (cursor >= list.length) raise ConcurrentModificationException
    val x = list.elements[cursor]; cursor += 1  // next
    body
}
```

So, as Kotlin 2.1 does: an `add` during the loop raises at the next step; removing the second-to-last element ends the loop without an error (`[1, 3]`); removing the last raises; `xs[0] = x` (not structural) raises nothing. Any other class takes the protocol and allocates its iterator (3 ns and a free).

**Gate 3.** A frame that changes nothing runs no loop. The loops the frames run are the measure policies' over `ArrayList`s (D14: index loop, no allocation) and the todo screen's over a `SnapshotStateList` (cursor protocol, unchanged), so no frame gains an allocation; `app_frame_timing` checks it exactly (D20).

**Run-time cost** (model, D20): 0.53 ns an element for the index loop (today's loop: 0.46), against 8.6 ns for `hasNext()` and `next()` through interface calls measured on today's compiler. **Compile-time cost**: the loop's two forms are emitted once per `for` over an interface type: one test, the inline loop and the protocol loop; a `for` over a `Range`, a `String` or a class other than `ArrayList` emits one form.

Rejected: **an index loop for any `List`** (`for (i in 0 until size) get(i)`): a `List` written by a user, or a `SnapshotStateList` later, may iterate otherwise, and a concurrent change would read or skip elements instead of raising. **The protocol everywhere**: 18 times today's cost per element and an allocation per loop in frames. **Escape analysis of the iterator**: not the compiler's kind of analysis (nothing across functions).

### D7. Indexing and membership as operator members

`get`, `set`, `iterator` and `contains` may be `operator` members of classes and interfaces (`generic-classes` D13 kept `get`, `set` and `iterator` out); an override is an operator without writing it. `a[i]` calls `get`, `a[i] = v` calls `set`, `a[i] op= v` calls `get` then `set` with `a` and `i` evaluated once, `x in a` calls `contains`, `for` calls `iterator`. The result of `a[i]` is a value, never a place: `xs[i].done = true` writes the property of the object `get` returned, as in Kotlin. The old conventions (extension `get` returning `&E`, a `mut` `get`) stay for old-model types until stage 7.

**The inline `get`.** As for loops, `xs[i]` and `xs.size` on a receiver whose static type is an interface `ArrayList` implements test the class id and, on `ArrayList`, read the field and the array inline (bounds check against `length`, load, share); otherwise they call through the interface. `set` and `add` call the member (a call to a final class's member is direct when the receiver's type is `ArrayList`). Measured model: 0.66 ns for the inline read against 1.00 ns through a function table in Rust, and 5.0 ns through an interface call with today's records of word results; today's inline list reads in 0.5 ns. **Compile-time cost**: one more block per `get` or `size` site on an interface receiver.

Rejected: **devirtualizing by type alone** (a `List` may be any class); **no inline path** (indexing ten times slower in loops, and `list_timing` over its target).

### D8. Operators without `inline`

The operators are generic extension functions (`fun <T, R> Iterable<T>.map(transform: (T) -> R): List<R>`), one file each, or one per family of overloads (`sum`, `sorted*`, `joinToString`), instantiated per type-argument list until stage 6, as every generic function is. Inside an instance `T` is concrete, so the lambda takes and returns typed values (an `Int` lambda gets a raw `Int`; `generic-classes` D20). The lambda is an ordinary function parameter: it is called, never stored, so under the old model it may borrow its caller's locals (an unmarked function parameter that does not escape, `references`), and needs no `escaping`. The list built is an `ArrayList` sized when the receiver is a `Collection` (`collectionSizeOrDefault`).

**The set**, from the study programs and the examples: `forEach`, `forEachIndexed`, `map`, `mapIndexed`, `mapNotNull`, `flatMap`, `filter`, `filterNot`, `filterNotNull`, `any`, `all`, `none` (with and without a predicate), `count`, `first`, `firstOrNull`, `last`, `lastOrNull`, `find`, `findLast`, `indexOfFirst`, `indexOfLast`, `sumOf` (an `Int` selector; `Long` and `Double` selectors are overloads by the lambda's result, which one-pass checking cannot choose, and wait for `inline-functions`' or an explicit name), `sum` of `Iterable<Int>`, `Iterable<Long>` and `Iterable<Double>`, `min`, `max`, `minOrNull`, `maxOrNull`, `minByOrNull`, `maxByOrNull`, `sorted`, `sortedDescending`, `sortedBy`, `sortedByDescending`, `sortedWith`, `sort`, `sortBy`, `sortWith`, `reversed`, `distinct`, `take`, `drop`, `joinToString` (separator, prefix, postfix, a transform or none), `toList`, `toMutableList`, `toSet`, `toMutableSet`, `toMap` (of pairs), `plus` and `minus` (an element or a collection), `getOrNull`, `getOrElse`, `withIndex`, `associateBy`, `associate`, `groupBy`, `MutableList.removeAll { }` and `retainAll { }`, `MutableMap.getOrPut`, `Map.getValue`, `Map.forEach`, `Map.toList`, `mapValues`, `filterKeys`, `filterValues`, `indices`, `lastIndex`, `isNotEmpty`, `isNullOrEmpty`, `orEmpty`. On strings: `split(vararg delimiters: String)` (Kotlin's results for empty parts and limits), `lines()`, `toList()`, and `Iterable<String>.joinToString` replaces the old helper. Every name the six study programs and the examples use is in it, except `random` (`kotlin.random`, tier 2), `groupingBy().eachCount()` (a `Grouping` holds a function over its type parameter: `generic-classes` D5) and `sumOf` with a `Double` selector.

**Sorting.** `sorted*` copy into a new array and run a stable merge sort (insertion sort below 16 elements, then merges; Kotlin's are stable: `sortedBy` keeps `[c, b, a, d]` in Kotlin 2.1's order), comparing through `compareTo` or the comparator, ordinary calls whose errors unwind. `sort*` on a `MutableList` sort a copy and write it back, then raise `ConcurrentModificationException` if the list changed meanwhile (the JVM's `ArrayList.sort`). Needs `Int`, `String` and the other scalars to be `Comparable` (D17).

**Cost.** An instance per type-argument list (the `inst` stage, 57 to 76% of a cold build in generic-heavy programs, `generics.md`), each instance's loop taking D6's index loop. Measured today: a `map` then `filter` chain over 1,000 `Int`s costs about 2 ns an element per operator; the target after is 6 ns (D20).

**When `inline-functions` lands**, the operators become `inline fun` as Kotlin's are, with nothing to change in programs: their lambdas then run in the caller's frame (non-local `return`, typed accumulators without words), and the instances go. **When `shared-function-values` lands**, nothing here changes: the lambdas are not stored. **Stage 6** deletes the instances of the non-inline ones.

Rejected: **operators as members of the interfaces** (Kotlin's are extensions, and a member's function type over `T` is `E4044`); **compiler intrinsics for `map` and `filter`** (a second implementation that `inline` replaces).

### D9. Equality, hash and text: Kotlin's, from generated code

The classes override `equals`, `hashCode` and `toString` with Kotlin's `AbstractList`, `AbstractSet` and `AbstractMap` rules, checked against Kotlin 2.1:

- `==` of two lists: the other is a `List` (any class), the same size, and elements equal pairwise by `==` (identity first). `listOf(1, 2, 3) == mutableListOf(1, 2, 3)` is `true`; a list is never equal to a set (`false`); two sets are equal when the other is a `Set` of the same size containing every element; two maps when the other is a `Map` of the same size with equal values for every key. `===` is identity: collections are objects.
- `hashCode()`: a list `31 * h + (e?.hashCode() ?: 0)` from 1 (`[1, 2, 3]` gives 30817), a set the sum of its elements' hashes (`{1, 2, 3}`: 6), a map the sum of `key.hashCode() xor value.hashCode()` (`{a=1}`: 96), an entry `key xor value`, a pair `31 * first + second` (`("a", 1)`: 3008).
- Text: `[1, 2, 3]`, `[[1], [], [2, 3]]`, `[a, null, b]`, `{a=1, b=2}`, `(a, 1)`, `a=1`, `IndexedValue(index=0, value=a)`; a collection holding itself prints `(this Collection)` and a map `(this Map)`.
- Elements compare by the word operations of `uniform-words` D15: a boxed `0.0` is not equal to a boxed `-0.0` and two boxed NaNs are equal (probed), so `listOf(Double.NaN) == listOf(Double.NaN)` is `true` and `listOf(0.0) == listOf(-0.0)` `false`, as Kotlin 2.1.

**User overrides are called from generated code.** Today `==` on words calls `prism_rt_word_equals`, a Rust function that reaches a class's `equals` through the descriptor's adapter under a protected call that ends the program on an error. For the collections, and for every `==`, `hashCode()` and `toString()` on a word in generated code, the backend emits the test in line (identical words, immediates, null) and calls the descriptor's entry from generated code when both are objects, so an error in a user's `equals` or `hashCode` unwinds to the program's handler as in Kotlin. The Rust runtime's own calls of those entries (leak reports, printing from Rust) keep the protected call. Cost: a few instructions of code per word `==`; the run-time path is the same.

A recursion through a structure that holds itself other than directly (a list holding a list holding the first) recurses as on the JVM, until the stack check raises its stack overflow.

### D10. Errors: Kotlin's exceptions, raised and recoverable

Three run-time error kinds join the runtime (`panic.rs`, `errors.rs`), raised by the classes through private externals and reported like the others (D-018: an error in a handler does not end the app); `exceptions-surface` makes them Kotlin's classes, catchable:

| Kind | Message (Kotlin 2.1 on the JVM) | Raised by |
|---|---|---|
| `IndexOutOfBoundsException` | `Index 3 out of bounds for length 1` | `get`, `set`, `removeAt`, `add(index, e)` (`Index: 3, Size: 1` on the JVM for `add`, Prism uses one form), the inline read |
| `NoSuchElementException` | `List is empty.`, `Collection contains no element matching the predicate.`, `Key b is missing in the map.`, none for an iterator past its end | `first`, `last`, `min`, `max`, `getValue`, `next()` |
| `ConcurrentModificationException` | none | an iterator or index loop whose collection changed structurally (`add`, `remove`, `clear`, a new key; not `set`, not replacing a value, not adding an element a set holds), a sort that saw a change, a map operation whose key's `equals` changed the map |

The JVM's messages differ between `listOf` (`Index: 1, Size: 1`), `emptyList()` (`Empty list doesn't contain element at index 0.`) and `ArrayList`; Prism gives the `ArrayList` message for every list, a difference in text only, listed in the guide. The old list's errors (`list index 3 out of range for size 1`, `removeLast() on an empty list`) go.

Each mutation-during-iteration case, as Kotlin 2.1 answers it, is a scenario: `add` in a `for` (raises), `remove` of the second-to-last (ends, `[1, 3]`), `remove` of the last (raises), `set` (no error, `[3, 2, 3]`), `clear` (raises), a new map key over `keys` (raises), an existing key replaced (no error), a set given an element it holds (no error), `forEach` adding (raises).

### D11. The flag day: what `List<T>` becomes

After the switch, `List<T>` is the interface: a word whose class is any `List`. What changes for programs:

| Today | After |
|---|---|
| `var xs = listOf(1); xs.add(2)` | `val xs = mutableListOf(1); xs.add(2)` (a `List` has no `add`: `E4006`, help naming `mutableListOf`) |
| `xs.clone()`, `E4018` for a list of a non-`Clone` type | `xs.toList()` copies; `.clone()` on a collection is `E4006` with help naming `toList()` |
| `val first = names[0]` is `E4017` | shares the element |
| `take(xs); println(xs.size)` is `E5001` | shares the list |
| `for (t in todos)` binds `&Todo`; `for (x in &mut xs) { *x += 1 }` | binds a `Todo`; `for (i in xs.indices) xs[i] += 1` (a written `&mut` iterable is `E4002`, help naming the indices) |
| `xs.add(3)` in a `for` over `xs` is `E5003` | raises `ConcurrentModificationException` at run time, as Kotlin |
| `val t: &Todo = &todos[0]`, `E5003` holding it across an `add` | `val t = todos[0]` (a share); `&xs[i]` is `E4002` (no place to borrow) |
| `insert(i, e)`, `removeLast()`, `reverse()` members | `add(i, e)` (D1), `removeLast()` and `reverse()` as Kotlin's extensions of `MutableList` |
| `consuming fun filter`, `E5001` after it | `filter` builds a new list; the receiver is unchanged |
| `(&T) -> R` callbacks | `(T) -> R` |
| `struct Model { var todos: List<Todo> }` with `m.todos[1].done = true` | the same, the list and its elements shared |
| `List<Todo>` in a class property, a state, an `Any`, a generic class | allowed (`generic-classes` D4 and D5 lift for `List`) |
| `List<Point>` of a struct | `E4048` (D5) |
| `when (xs) { listOf(1) -> ...}` | compared with `==` (`equals`), as any object value |

**What stops naming a list**: `E4017`, `E5001`, `E5003`, `E5004`, `E5005`, `E5006` (element and loop borrows), `E4018` (clone), `E4003` (a list in a `val` cannot change: a `MutableList` in a `val` can), `E4010` and `E4001` (the name `List` reserved: a declaration named `List` now clashes with the member file's interface by the ordinary rule of imported and built-in names), `E4022` (a borrow as an element is `E4048`), `E4023` (a list is an indirection: so is any object). The catalog rows say so (task 5.9).

**The ownership model's rules for a collection value**: those of an interface value (`interfaces-and-inheritance` D3, `generic-classes` D10): `Clone`, never `Copy`, shared at every consuming use, never lent in place, never guarded. One predicate (`Type::is_shared_value`) already covers interface types; nothing is added to the borrow checker, and `Type::List`'s arms in it go.

### D12. `vararg` and spread

A `vararg xs: T` parameter is a `List<T>` (Kotlin: `Array<out T>`, or `IntArray` for `Int`): the caller builds an `ArrayList` of exactly its arguments (one allocation for the object and one for its array; none for no argument, which passes `EmptyList`), and the callee reads it as a `List`. A spread `*ys` accepts any `Collection<T>` and **copies** it into the list being built (Kotlin copies an array spread), so the callee never shares a caller's mutable list: `listOf(*ys)` is a new list where it gave `ys` back. A named vararg argument is a spread, as today.

Rejected: **an array type for varargs** (`Array<out T>`): a user type this packet does not add (Non-Goals), and a `vararg` read as a `List` is what Kotlin code does with it (`size`, `[i]`, `for`, `toList()`, operators); `val a: IntArray = xs` is the rejection that remains, listed. **Passing the spread list itself**: a callee that keeps its vararg would see the caller's later changes, which Kotlin never shows.

### D13. Fixtures, snapshots and scenarios: converted, never deleted

Counted on `2ffd592c` (`count.py` in the scratch directory): **541 cases** name `List`, `listOf`, a state list or a `vararg` (509 without the vararg-only ones), in 24 specs; **204** of them expect errors, by code: `E4017` 45, `E5001` 37, `E4004` 18, `E2001` 10, `E4003` 10, `E4035` 9, `E5005` 7, `E5003` 6, `E4002` 6, `E4006` 6, `E4010` 7, `E4037` 4, `E5007` 4, `E5004` 3, `E4028` 3, `E4029` 3, `E3002` 3, the rest one or two each. **52 dumps** (18 `typed-tree.snap`, 24 `mir.snap`, 8 `elaborated-mir.snap`, 1 `layout.snap`, 1 `instances-mir.snap`) show lists. **347 scenarios** of 22 main specs mention lists or varargs (collections 56, execution 56, references 36, mir 22, vararg-parameters 21, operators 21, standard-library 19, code-generation 15, type-system 15, typed-tree 13, compose 12, the rest under 10). The migration study predicted "up to 69 list cases edited; up to 276 snapshots re-blessed": the cases are more (it counted list-only error cases), the dumps fewer.

- **A case rejected for a list's single ownership becomes an accepted program**, as `strings-as-objects` D23 did: `E4017`, `E5001`, `E5005`, `E5003` to `E5006` about the list or its elements, `E4018` on a list's clone, `E4037` and `E5007` about a list kept: `// expect: ok`, `// run: 0`, a `main` running what it declares, a `stdout.snap`, under the allocation check. A mutation during iteration (`E5003` today) becomes a run that raises `ConcurrentModificationException` with Kotlin's output before it.
- **A case whose program uses the old list's forms** (`&mut xs` loops, `*x`, `&xs[i]`, `insert`, `consuming filter`, `(&T) -> R` callbacks, `var xs = listOf()` mutated) is rewritten in Kotlin's form with the same intent and the same expected outcome where one exists; where the intent was the old model itself (element borrows overlapping, a list borrowed for its loop), the case is kept as the Kotlin program that does the same thing and pins Kotlin's output.
- **A case with a struct element** follows D5 (a class, or `E4048` where the struct was the point).
- **Dumps** are blessed per spec and read: a list type becomes the interface type, a list operation a member call, a list projection a `get` call, a vararg list a call of the `ArrayList` builder. Any other difference is a finding.
- **Scenarios elsewhere are read, not rewritten**, by one requirement of `collections` ("Scenarios Written Before Lists Were Shared"), as `strings` and `standard-library` do. The delta rewrites the requirements whose own statement is false of the new list (in `collections`, `loops`, `vararg-parameters`, `standard-library`, `ui`, `execution`, `code-generation`, `mir`, `typed-tree`), removing 51 requirements, modifying 6 and adding 40. Requirements elsewhere whose scenarios use the old forms keep their scenarios, read through the note; their fixtures are converted as above.

**Compile-time cost of the change to the tests**: none; `fixture_tests` runs one test per case.

### D14. The toolkit and the compose runtime across the Rust boundary

**Measure policies.** Compose's `Layout` gives its policy `measurables: List<Measurable>`, and `LayoutNode` is its own `Measurable` and `Placeable`: nothing is allocated per measurement. Prism does the same:

- `Measurable` becomes an `interface` (`fun measure(constraints: Constraints): Placeable`, `parentData`), and `Placeable` an `abstract class` with `width` and `height` (Compose's), both implemented by one `internal class NodeMeasurable(node: Long, element: Int)` of `/prism/compose/ui/measurable`, whose `measure` calls the runtime, stores the measured size in its own `width` and `height` and returns itself, so `measurables.map { it.measure(c) }` gives the node objects back, allocating only the list.
- **Each node keeps its objects**: one for the node (element 0) and one per layout step of its modifier chain, made by the node functions in Prism when the node is created or its chain set (the frames that set no chain make none), handed to the Rust node (`prism_ui_set_measurable(node, element, word)`), which holds a counted reference and releases it when the node or its chain goes.
- **The list a policy receives** is an `ArrayList<Measurable>` per depth of nested policies, made once by a Prism function the runtime calls at `runApp` (`internal fun newMeasurableList(): MutableList<Measurable>`), kept in the layout state, and refilled before each call through three runtime entries that touch only its words and length (`prism_rt_array_list_clear`, `prism_rt_array_list_push`, both taking the object made in Prism and its layout from `prism-object`'s `ArrayListContents`, checked against the compiler's layout of the class by a test). If the policy kept the list (its count is above the runtime's one after the call), the runtime drops it and makes another, so a kept list never changes under the program; Compose reuses it regardless.
- So **a layout pass allocates nothing**, as today (`TODO_RESIZE` records 0). Per child, a measure policy pays a word read and a count pair for the loop variable (0.6 ns), and an interface call for `measure` (+0.48 ns) where a struct's was direct: 7,000 children of the resize frame, about +7 µs, +1% of its 17.8 M instructions (bound in D20). **No Prism code runs inside a Rust borrow of the layout state** (`layout-in-prism` D21): the refill happens before the protected call of the policy, as the buffer's does today.

**The state list** (`SnapshotStateList<T>`) stays a library struct of the old model until stage 4 makes it a class implementing `MutableList<T>`. Its `items` becomes an `ArrayList<T>` (so `T` must be a word: `Rc<Todo>` and, after D5, `Todo` are), its `get` returns the element rather than lending it, `toList()` returns a copy as Compose's does (`List<T>`), and it keeps the cursor protocol for `for`, which allocates nothing.

**Compose runtime**: no list crosses it. **Children of nodes** are linked lists in Rust (`first_child`, `next`) and stay so.

**What crosses the boundary** after this packet: a collection is one word, a reference to a library class's object. Rust reads an `ArrayList` through `ArrayListContents` (length, array) and its elements as words, and builds one with the two entries above; it never calls a member. Interop (`interop.md`) maps `Vec<T>` to `List<T>` this way: the shim builds an `ArrayList` of words (an `Int` is tagged, a `String` shared, a `Long` boxed) and reads one element by element.

### D15. Collections in composables: kept by sharing, compared by identity

A parameter of a collection type (any of the interfaces or classes) is keepable, kept by a share, and the composable skips when the new argument is the same object (`===`). Compose's strong skipping does exactly this for a `List` (it is unstable to the Compose compiler: `kotlin.collections.List` may be mutable), and the user-code study's table chose it. A getter that builds a new list on each pass defeats skipping in both (`visibleTodos`), and a `MutableList` changed in place does not recompose in either: that is what `mutableStateListOf` is for. A data class holding a list compares by `==` once data classes exist; its list's `equals` tries identity first.

**Cost**: one compare per kept collection argument per pass; no deep comparison ever. Rejected: **`==`** (a pass over 10,000 posts compares 10,000 elements to skip, and a list changed in place compares equal to itself while its contents changed, so Compose's answer differs).

### D16. Small language pieces the interfaces need

- **Interfaces nested in interfaces and classes** (`Map.Entry`, `MutableMap.MutableEntry`): an `interface` declaration in an interface's or a class's body is a nested type named `Outer.Inner`, which does not see the outer type's parameters (nested, not `inner`, as nested classes are). Today `E2001`.
- **`@UnsafeVariance` on a type argument** (`fun containsAll(elements: Collection<@UnsafeVariance E>)`, `Kotlin`'s own signature): `generic-classes` exempts a whole parameter type; the variance walk now exempts any occurrence the annotation is written on. Probed: `E4049` today.
- **The infix word `to`**: after an operand on its line, `to` joins `shl` and the other bit words: `a to b` is the call `a.to(b)` written infix. Kotlin declares `infix fun <A, B> A.to(that: B): Pair<A, B>`, a bare type parameter as receiver, which `generics-surface` brings; until then `/prism/core/pair` declares `public fun <A, B> to(first: A, second: B): Pair<A, B>` and `a to b` is checked as `to(a, b)`, so the file imports `/prism/core/pair` (its help names it). When receivers of a bare type parameter land, the declaration becomes Kotlin's with no program changing. `to` stays an identifier everywhere else (`fun move(from: Int, to: Int)`).

**Compile-time cost**: none measurable: a declaration kind, an annotation position, a word.

### D17. Scalars and strings are `Comparable`

`Int`, `Long`, `Short`, `Byte`, `Char`, `Float`, `Double`, `Boolean` and `String` implement `Comparable<Self>` (Kotlin's), so `sorted()`, `max()` and `sortedBy { it.n }` (`R : Comparable<R>`) accept them; `generic-classes` D13 rejected `larger(1, 2)` for want of this. Their descriptors (the registry's descriptors of immediates and boxes, the string's) get a table for `Comparable` with one slot, filled by a function of the runtime's taking the receiver word and the other word (`compareTo` of `Double` is Kotlin's total order: `-0.0 < 0.0`, NaN last); an interface call on a word that holds an immediate goes through the registry's descriptor of its tag (`generics.md` §3.5). Typed code keeps calling the typed `compareTo` and `<` directly. Cost: one table per descriptor, built once; a `Comparable` call on an `Int` costs an interface call (+0.48 ns) and two untags, which only generic code pays.

### D18. Staging: green at every commit, three stopping points

| Group | What | State after |
|---|---|---|
| 1 | Reconcile; record the cold-start and frame figures before; fix the `===` crash | |
| 2 | The runtime's array and the three error kinds (Rust) | |
| 3 | The compiler: `WordArray` and `IntArray`, operator members, Kotlin's iteration protocol, nested interfaces, `@UnsafeVariance` on arguments, `to`, `Comparable` scalars, D9's word operations | |
| 4 | The library beside the old list: every interface but `List` (whose name is still the built-in's: `MutableList` declares `List`'s members itself until group 5), the classes, `mutableListOf` and the other constructors except `listOf`, `Pair`, equality, text, errors, the index loop and inline `get` | **Stopping point 1** (implementer 1): sets, maps and mutable lists of Kotlin work beside the old `List<T>` |
| 5 | The switch, in commits that each build: 5.1 to 5.3 prepare without changing `List` (the toolkit's measurables and placeables as objects over the old list, the examples' and fixtures' struct elements as classes, the state list over `MutableList`); 5.4 is the flag day itself (`List` is the interface, `listOf`, varargs, the eleven helpers rewritten over `Iterable`, the fixtures converted, dumps blessed); 5.5 to 5.9 frames, specs, catalog | **Stopping point 2** (implementer 2): one list type, the old one unreachable |
| 6 | The rest of the operators and the string functions | |
| 7 | The generator and Kotlin's oracle | |
| 8 | Deletion: the old runtime, layouts, glue, intrinsics, `Type::List`, `ForIteration::List`, the MIR's list operations | **Stopping point 3** (implementer 3) |
| 9 | Measurements, timing shapes, documents | archive-ready (implementer 3 or 4) |

The flag day's commit (5.4) changes the type of every list at once; everything that can land before it on its own (the toolkit's objects, struct models as classes, the state list's storage) lands first in commits that pass alone, which is what keeps 5.4 to the type, its 11 helper files, the vararg, and the fixtures' mechanical edits. Rollback is by revert down to group 4; from 5.4 the old list is unreachable, and from group 8 deleted, so fixes go forward.

### D19. Compile-time costs and the cold start

| | Cost |
|---|---|
| Member files | 6 files of declarations, read by every program: measured 0.5 ms cold for 80 lines of them (a cold `prism run` of a program importing such a file against one not, nine interleaved runs: 23.6 against 23.1 ms) |
| `ArrayList` and its iterator | measured with a stand-in of 190 lines (the members of D3 over an old list of words): front end +1.9 ms and code generation +3.5 ms cold (`prism run --timings`: 8.1 against 2.5 ms to `main`); the real class drops the stand-in's old-list instances and glue |
| Per use | nothing per element type; a substitution per member use (`generic-classes`); D6 and D7 emit two forms per loop and per `get` on an interface receiver |
| Operators | an instance per type-argument list until stage 6 |
| Removed | the old list's layout per element type, drop, clone, equality and index-of glue per element type, the helper instances per element type |

**The todo app's cold first frame is at its 50 ms target today** (to `main`: 58 to 70 ms measured under load at 4 to 30; the gate is measured on an idle machine). Every UI program will compile `ArrayList` (the toolkit's lists, the state list). Bound: **the compiling thread's instructions of the todo app's cold start (to `main`, `PRISM_CACHE=off`) at most +3% over the record taken by task 1.2**, the old list's glue that leaves counted against the classes that arrive; the gate's 50 ms is judged on the reference machine by `app_frame_timing` as today. If the bound is missed, the remedy is not looser bounds: library member bodies compiled lazily behind their function-table slots (a slot starts at a stub that compiles its body at the first call; D-019's slots make it invisible to code and tables), proposed as `lazy-library-bodies` in `ROADMAP.md` and done before the archive. What a program that uses only `listOf` and `for` pays: the member files, `ArrayList`, `EmptyList` and `list_of`, nothing of maps or sets.

**`compile_timing` shapes** (each stage at most x4.6 per x4 in instructions): `collection-literals` (n `listOf`, `mutableListOf` and `mapOf` calls of 8 elements), `iterable-loops` (n `for` loops over lists, sets and maps: D6's two forms), `index-calls` (n `xs[i]` reads and writes on `List` and `MutableList` receivers: D7's two forms), `collection-operators` (n chains of `map`, `filter` and `sortedBy` at n distinct element classes: the instances), `collection-classes` (n classes implementing `List<E>` and `Iterator<E>`). `word-coercions`, `generic-uses`, `many-instances`, `string-shares` and `moves-and-drops` must not move.

### D20. Run-time costs, measured and bounded

**Measured** (scratch programs; a Rust model of the generated code, `rustc -O`, best of seven; today's compiler, medians of nine interleaved `prism run`s, differences per operation):

| Operation | Today's inline list | Model: words, a function table | Model: inline after the class test | Rust yardstick |
|---|---|---|---|---|
| `add` of an `Int`, amortized | 1.05 ns | 1.67 ns | | `Vec<i32>::push` 0.96 ns |
| `xs[i]` of `List<Int>` | 0.5 ns | 1.00 ns (5.0 ns on today's compiler: interface call, records of a word result) | 0.66 ns | 0.30 ns |
| `xs[i].id` of a list of objects | 1.1 ns | | | |
| `for` over 1,000 `Int`s, per element | 0.46 ns | 8.6 ns (`hasNext` and `next` through interface calls, today's compiler) | 0.53 ns (index loop with the count check) | |
| `map` then `filter` over 1,000 `Int`s, per element per operator | about 2 ns | | | |
| map `get`, 8-byte `String` keys equal but not identical | none | 11.05 ns | | `HashMap<&str, _>` (SipHash) 8.71 ns |
| map `get`, `Int` keys | none | 1.74 ns | | `HashMap<i32, _>` 4.71 ns |
| map `put` of a new key, 1,000 keys from empty (growth included) | none | `String` 50 ns, `Int` 8.8 ns | | 32.6 ns, 22.5 ns |

**Bounds** (`collection_timing.rs`, task group 9, release, on the reference machine; a miss is recorded, not loosened): `add` of an `Int` at most 3 ns amortized; `xs[i]` on an `ArrayList` through `List<Int>` at most 1.2 ns; a `for` over an `ArrayList` at most 1.0 ns an element; through another `List` class at most 10 ns an element plus one allocation per loop; `map` and `filter` at most 6 ns an element each; map `get` at most 25 ns for 8-byte `String` keys and 5 ns for `Int` keys; `put` of a new key at most twice the yardstick's insert; a `Comparable<Int>` call at most 1.5 ns. **`list_timing.rs`** (a million adds and a sum, startup included): 8.1 ms today, at most 12 ms after, against its 20 ms target.

**Frames** (`app_frame_timing`, records of `error-unwinding`'s flip): `COUNTER_CLICK`, `TODO_TOGGLE`, `TODO_TYPING`, `COUNTER_EMPTY_CLICK` and `TODO_EMPTY_CLICK` within 2% of their records (the toggle frame's `count` over 1,000 items reads elements through `get` on an `ArrayList`: +1 to 2 µs, under 0.5%), and allocations equal (3, 3, 3, 0, 0); `TODO_RESIZE` within 3% (D14's interface calls, about +1%) and 0 allocations. A record that moves is rewritten with its reason in the commit that moves it, as the file says. Gate 3's 1 ms of processor time for a sustained frame: toggle 0.29 ms and typing 0.64 ms today; these bounds keep both under 0.66 ms.

### D21. Kotlin fidelity: the generator and its oracle

`crates/prism-cli/tests/collection_programs.rs` writes programs that build lists, sets and maps of `Int`, `Long`, `Double` (NaN and `-0.0` among them), `String`, `Char`, nullable elements, classes with and without `equals` and `hashCode`, and collections of collections; mutate them (every mutator, at every position, out of range included); iterate them, mutating during the loop by each case of D10; run each operator of D8 with lambdas that print what they see; and print `==`, `hashCode()`, `toString()` (self-containing ones included), sizes and the errors raised (kind and message, caught at a handler: until `exceptions-surface`, each case runs as its own program and its error report is compared). The oracle is a second rendering of each program as Kotlin source; under `PRISM_COLLECTIONS_KOTLIN=<dir>` the generator writes them, and the review runs 2,000 of them under Kotlin 2.1.10 offline (as `strings-as-objects` and `numeric-tower` did) and compares outputs line by line: a difference is a bug or a listed difference of the guide (the three messages of D10, the `listOf` cast of D3). The fixed seeds run in the suite; long runs report their counts in this design.

### D22. What the next packets get

- **`data-enum-sealed`**: data classes and enum classes are objects, so they are elements; `Pair`, `IndexedValue` and `Map.Entry`'s implementations become data classes (their `equals`, `hashCode` and `toString` are already Kotlin's), and `componentN` gives `for ((k, v) in map)`, `for ((i, x) in xs.withIndex())` and `{ (a, b) -> }`.
- **`shared-function-values`**: function values are elements; `groupingBy`, `List(n) { }` and `buildList` become writable (a function over a class's type parameter in a member).
- **`inline-functions`**: the operators become `inline` with non-local `return` and typed accumulators; `sumOf` gets its `Long` and `Double` overloads chosen by the lambda's type.
- **`generics-surface`**: `to` becomes Kotlin's extension on a bare type parameter; use-site projections would let `MutableList<out T>` be written.
- **Stage 4** (`mutableStateListOf`, `State<List<T>>`): `SnapshotStateList<T>` becomes a class implementing `MutableList<T>`, whose iterator checks its own modifications; `State<List<Todo>>` holds a list word.
- **Stage 6**: the operators lose their instances; nothing in the classes changes.
- **Rust interop**: `Vec<T>` is `List<T>` through D14's entries; `primitive-arrays` gives `IntArray` for blocks.

### D23. Errors and the catalog

No new compiler code: the new run-time errors are kinds of the runtime (D10). Rows edited in place: `E4048` (help per kind: a struct, an enum, a function type, `Unit`, naming the packet that lifts each), `E4017`, `E5001`, `E4018`, `E4003`, `E4010`, `E4022`, `E4023` (no longer name a list), `E4035` (`get`, `set` and `iterator` members allowed), `E4049` (`@UnsafeVariance` on a type argument), `E2001` (nested interfaces accepted). No message uses the words owner, borrow, move or lifetime.

### D24. Scope cuts, stated

Sequences (`asSequence` dropped by a port gives the same results eagerly, `surface.md` §5); `Array<T>` and the primitive arrays as user types (`primitive-arrays`); `subList` and `listIterator` (views: a copy would give other results after a change, so they are rejected, `E4006`); `groupingBy`, `List(n) { }`, `buildList`, `random`; sorting beyond the stable sorts of D8 (`sortDescending` aside); immutable and persistent collections; flows. Each a rejection with the error naming what to write or what it waits for.

## The study programs' collection lines

Every collection line of the six programs of `docs/design/studies/user-code-samples/*.kt`, and when it becomes writable as Kotlin writes it:

| Lines | What | Writable |
|---|---|---|
| todo.kt 60, chat.kt 75 | `val todos: List<TodoItem> get() = _todos` | this packet for `List`; stage 4 for the `SnapshotStateList` behind it |
| todo.kt 59, chat.kt 74 | `mutableStateListOf<Message>()` | stage 4 |
| todo.kt 65 | `_todos.filter { filter.shows(it) }` | this packet |
| todo.kt 66 | `_todos.count { !it.done }` | this packet |
| todo.kt 73, 81, 85 | `_todos.add(...)`, `_todos.remove(item)`, `_todos.removeAll { it.done }` | this packet on a `MutableList`; on the state list, stage 4 |
| todo.kt 102, chat.kt 157, feed.kt 191 | `items(viewModel.visibleTodos, key = { it.id })` | `LazyColumn` (phase 3); the list argument is this packet's |
| todo.kt 145 | `TodoFilter.entries.forEach { ... }` | `forEach` here; `entries` with `data-enum-sealed` |
| chat.kt 60, feed.kt 73 | `listOf("Sounds good!", ...)` | this packet |
| chat.kt 68 | `Replies.random()` | `kotlin.random` (tier 2) |
| chat.kt 81 to 84 | `List<Pair<String, Int>>`, `groupingBy { it.author }.eachCount().toList().sortedByDescending { it.second }` | `Pair`, `toList` and `sortedByDescending` here; `groupingBy` with `shared-function-values` (`groupBy { }.mapValues { it.value.size }` is writable now) |
| chat.kt 101, 90 | `_messages.add(...)` | as todo.kt 73 |
| chat.kt 127, 128, 238 | `messages.size`, `isNotEmpty()`, `lastIndex` | this packet |
| chat.kt 241 | `forEach { (author, count) -> }` | `forEach` here; the destructuring lambda with `data-enum-sealed` |
| chat.kt 247 | `messages.lastOrNull()` | this packet |
| feed.kt 70, 79 | `suspend fun loadPosts(): List<Post>` | `List<Post>` here; `suspend` with `coroutines-surface` |
| feed.kt 83 | `List(30) { index -> }` | `shared-function-values` |
| feed.kt 87 | `Authors[index % Authors.size]` | this packet |
| feed.kt 99 | `data class Success(val posts: List<Post>, ...)` | `List<Post>` in a class here; `data` with `data-enum-sealed` |
| feed.kt 128 | `posts?.firstOrNull { it.id == id }` | this packet |
| feed.kt 143 | `listOf(navArgument(...) { })` | Navigation (toolkit) |
| feed.kt 185 | `fun PostList(posts: List<Post>, ...)` | this packet (D15) |
| calc.kt 14 | `data class Call(val function: String, val args: List<Expr>) : Expr` | `List<Expr>` here (`Expr` a sealed interface: an interface is a word); `data`, `sealed` with `data-enum-sealed` |
| calc.kt 91, 92, 95 | `List<Expr>`, `mutableListOf<Expr>()`, `args.add(...)` | this packet |
| calc.kt 119 to 123 | `Map<String, (List<Double>) -> Double> = mapOf("sqrt" to { args -> sqrt(args.first()) }, ...)`, `args.min()`, `args.max()`, `args.sum() / args.size` | `mapOf`, `to`, `first`, `min`, `max`, `sum`, `size` here; a function value as a map value with `shared-function-values`; `sqrt` with tier 2 |
| calc.kt 126, 128 | `variables: Map<String, Double>`, `variables[expr.name] ?: throw ...` | this packet (`throw` with `exceptions-surface`) |
| calc.kt 145 | `expr.args.map { evaluate(it, variables) }` | this packet |
| calc.kt 155 to 160 | `Set<String>`, `emptySet()`, `setOf(expr.name)`, `flatMap { }.toSet()` | this packet |
| calc.kt 164, 173 | `MutableMap<String, Double>`, `variables[name] = value` | this packet |
| calc.kt 174 | `variablesOf(expr).sorted().joinToString().ifEmpty { "constants" }` | `sorted`, `joinToString` here; `ifEmpty` with `strings`' nullable-receiver follow-up |
| calc.kt 185, 186, 196 | `mutableMapOf("pi" to 3.14...)`, `listOf(...)`, `for (line in lines)` | this packet |
| calc.kt 199 | `variables.keys.sorted().joinToString()` | this packet |

Of the 31 rows, 15 are writable as Kotlin writes them with this packet alone; 8 have their collection part writable and wait for another packet for the rest of the line (the state list of stage 4, `data`, `suspend`, `entries`, `ifEmpty`); 8 wait: stage 4 (1), the toolkit's lazy lists and navigation (2), `kotlin.random` (1), `shared-function-values` (3, `groupingBy` among them), `data-enum-sealed`'s destructuring (1).

## Decisions a Kotlin developer would notice

1. **Structs and enums are not elements** (D5): models are classes, data classes later.
2. **`a to b` needs `import /prism/core/pair`**, and the collection classes, constructors and operators their imports (D2, D16), as `listOf` and `trim` do today; the interfaces need none.
3. **A function value is not an element yet** (D5).
4. **`add(index, element)` waits for overloaded members** if `class-constructors-and-overloads` has not landed (D1).
5. **A `vararg` is a `List`**, not an array; a spread accepts any collection and copies it (D12).
6. **Index error messages are one form** for every list (D10).
7. **`subList`, `listIterator`, `groupingBy`, `List(n) { }`, `buildList`, `random`, sequences are rejected** with what they wait for (D24).
8. **`sumOf` takes an `Int` selector only** until overloads by a lambda's result exist (D8).
9. **A cast of a `listOf` result to `MutableList` can add** where the JVM throws (D3).
10. **`List<Int>` takes 8 bytes an element and `List<Double>` boxes**, as on the JVM (D4): performance only.

## Risks / Trade-offs

- **[A frame gains an allocation or instructions]** → the frame loops are on `ArrayList`s (D6's index loop) or the state list's cursor protocol; `app_frame_timing` checks allocations exactly and instructions within 2 to 3% at 5.5 and again at group 9.
- **[The cold first frame passes 50 ms]** → member files are declarations only; the old list's glue leaves; the bound is in instructions (D19); lazy library bodies are the named remedy.
- **[The flag day commit does not build, or hides regressions in blessed dumps]** → everything separable lands before 5.4 in commits that pass alone; dumps blessed per spec and read against D13's kinds of change; the fixture conversion keeps every case directory (`git status` shows no deleted case).
- **[A word read through a collection reaches typed code unchecked]** → elements cross by `generic-classes` D3's coercions only; the generator mixes element types through `Any` and casts.
- **[User code changes a map inside `equals` or a comparator]** → arrays read again and the count compared after each call (D3); the generator writes such keys.
- **[The inline `get` or the index loop and the interface call disagree]** → the generator runs each program twice, once with a `List` written by the program that forwards to an `ArrayList` (no fast path), and compares.
- **[Two runtimes of lists at once during groups 4 and 5]** → group 4 adds names that do not clash; group 8 removes the old one.
- **[Errors in user `equals` reached from Rust still end the program]** → only the runtime's own Rust calls keep that path (leak report, Rust printing); generated code calls entries directly (D9), and `runtime_calls.rs` lists the rest.

## What a reviewer should attack

1. **D6, the index loop against Kotlin.** Every mutation during a `for` over an `ArrayList` reached through each interface type and through the class: at the first, middle, second-to-last and last element, `add`, `add(0, x)`, `remove`, `removeAt`, `clear`, `set`, `addAll` of itself; a loop over a list replaced in its `var` during the loop; a loop whose body throws (unwinding releases the loop variable once); `break` and `continue`; nested loops over one list.
2. **D7's inline `get`** on a receiver that is a `List` written by the program, an `EmptyList`, a list replaced in the `var` it was read from between the class test and the load (the inline path must hold its receiver for the whole read), and an element released by a `set` in the same statement (`xs[0] = xs[0]`).
3. **D3, maps under user code**: keys whose `hashCode` changes after insertion; an `equals` that raises; an `equals` that puts into the map, removes from it, clears it; a key that is the map itself (Kotlin overflows the stack: Prism must raise its stack overflow, not crash); growth during iteration; holes compacted while an iterator holds an index.
4. **D9**: `==`, `hashCode()` and `toString()` against Kotlin for nested, self-containing, mixed-class (`ArrayList` against `EmptyList` against a user `List`), nullable, NaN and `-0.0` elements; `equals` overrides that raise, reached through a list's `contains`.
5. **D14**: a policy that keeps its measurables in a state; a policy at depth 2 iterating a list kept from depth 1; a node removed while its measurable is held by the program; a chain set again while its step objects are kept; the resize session's allocations.
6. **D12**: a spread of a `MutableList` changed after the call; a vararg kept by the callee; a vararg of nullable elements; an empty vararg (`EmptyList` shared).
7. **D11**: every row of the table, in both directions; `E4048` for each element kind, inferred and written; a struct holding a `List` of classes (`m.todos[1].done = true`).
8. **D17**: `compareTo` of `Double` through `Comparable` (`-0.0`, NaN), of `Char` and `String` against Kotlin's order; a `Comparable<Int>` slot reached on a boxed `Long` (must fail its cast, not compare).
9. **D19, D20**: the cold first frame in instructions; the frames' records; `compile_timing`'s new shapes and `moves-and-drops`.

## The decisions I am least sure of

1. **D5, models as classes before data classes.** It sends 90 fixture cases and every Prism-written model through `class` one packet before `data class` could take them; option (b) does the same work once, later, and delays stage 3's end.
2. **D2, widening the member files to seven.** It is the cheapest path for every file that writes `List`, and it touches an invariant's wording.
3. **D6 and D7's fast paths keyed on `ArrayList`'s class id.** They make `ArrayList` special to the compiler; the alternative (an interface call per element) is 10 to 18 times slower in loops. Inline caches or `inline` operators might make them unnecessary later.
4. **D19, the cold start**: the stand-in suggests about 5 ms of `ArrayList` per cold program before the old list's glue leaves; the bound may need the lazy bodies within this packet.
5. **D14, the per-node objects**: one object per node and per layout step, made when chains are set. It is Compose's shape, but it adds allocations to the first frame (about 5,000 on the 1,000-item app, 15 µs).
6. **D10's single message form** for index errors.

## Migration Plan

The task groups of D18, each one commit (group 5 several, each green) with the suite green: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace` read from its `test result:` lines, `prism check` on every file under `examples/`, the executable example and the four UI entries headless under the allocation check. Every group that touches a compiler crate runs `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` and lists every shape over a bound in instructions. Rollback by revert down to group 4; forward fixes after 5.4.

## Open Questions

For the owner, each with a recommendation; none blocks groups 1 to 4:

1. **D2, the interfaces as built-in names in member files** (the zero-marker invariant's exception widened from two files to seven, all declarations). Recommended (a).
2. **D5, struct and enum elements**: (a) models become classes now, the flag day in this packet; (b) the flag day after `data-enum-sealed`. Recommended (a); (b) if `data-enum-sealed` is already being implemented when group 5 starts.
3. **D1, the order with `class-constructors-and-overloads`**: recommended before group 4, so that `add(index, element)` is Kotlin's from the first day.
4. **D15, collections compared by identity in composables** (decision-log candidate with D2, D5 and D12).

**Owner's answers, 2026-11-16.**

1. **D2 is not the owner's to decide alone: it widens an invariant the user set** (D-013: a file's dependencies are its import lines; the one exception is the members of the built-in types, from two member files). It is put to the user with the three options and their numbers (`docs/north-star.md`, "Questions waiting for the user"). Until the user answers:
   - Groups 1 to 4 do not depend on it: the names they add (`MutableList`, `Map`, `MutableMap`, `Set`, `MutableSet`, `Iterable`, `Collection`, `Iterator` and their mutable forms) are **imported from their files**, like every other library declaration; write the fixtures and the library that way. The built-in `List` is untouched until group 5.
   - Group 5 (the switch) does not start before the user has answered. If it must, it takes the reading closest to what is decided today: the name `List` and the members a `List` value has, inherited ones included, stay available without an import, as they are now; every other name is imported (option (b), with the member rule extended to inherited members so that `xs.size` needs no import). That can be widened to (a) later by deleting import lines; (a) cannot be narrowed without adding them to every file.
2. **D5: the flag day waits for `data-enum-sealed`** (option (b)). Models go from `struct` to `data class` once, with `copy` and structural equality, instead of to `class` now and to `data class` after; about 90 fixture cases and the examples are converted once. So: groups 1 to 4 now (Kotlin's collections beside the old list, stopping point 1); `data-enum-sealed` is proposed and implemented meanwhile; group 5 follows it. Task 5's "struct models to classes" becomes "to data classes", and enum elements wait for the same packet's enum classes.
3. **D1: `class-constructors-and-overloads` lands before group 4**, so that `add(index, element)`, `remove` and `removeAt` are Kotlin's members from the first day. It starts now, as its own small packet.
4. **D15: accepted.** Collections are compared by identity in composables, as Compose's strong skipping compares unstable parameters; the guide says so, and `mutableStateListOf` (stage 4) is the way to observe one.
5. The crash on `other === this` in a generic class (task 1.3) is a plain fix of `generic-classes`; its reviewer has it in its area, so check on `main` whether it is already fixed before doing it.

**Owner's decisions after groups 3 and 4 were merged (2026-11-16).**

6. **A member a type inherits is visible wherever the type's own members are.** Today a file that imports `/prism/collections/maps` and calls `ages.size` must also import `collection`, `iterable` and `iterator` (`E4014`: the rule the review of `interfaces-and-inheritance` gave inherited members); the fixture "Pairs in a map" has twelve import lines for three statements. The rule changes: importing the file that declares a type gives that type's members, inherited ones included; `E4014` stays for naming a supertype (`val c: Collection<Int>`) or calling something declared on it as an extension. This adds no dependency a file does not already have: the importing file's key already covers the entries of every type its imports' exports reach (`reachable_definitions`, tested by `an_override_s_form_follows_its_supertypes_edits`), so the build graph read from import lines is unchanged; it is the owner's to decide, and separate from D2 (which names are in scope with no import at all), which stays the user's. The next implementer does it first (the `type-system` requirement on members and imports is modified in this packet's deltas) and deletes the import lines it makes unnecessary in this packet's fixtures.
7. **A nullable part of a string template prints `null`, as in Kotlin**; `E4026` no longer names a nullable (it stays for `Unit`, function values and types with no text form). `"${map[key]}"` is how Kotlin code reads a map, and the owner's probe hit the rejection on its first line. The rule it replaces was an early Prism choice, not a design principle. Same implementer; the `type-system` and `execution` requirements on templates are modified here, and `print`/`println` of a nullable follow.
8. **The cold start blocks the switch.** A UI program that builds one `mutableListOf` compiles 25% more instructions to `main` (774 M against 617.7 M; bound +3%), and 82% more with a map and a set. Group 5 does not start until that is back within the bound. The remedy is a packet of its own, proposed now: the bundled library's units built once per compiler build and shipped with it (`precompiled-library`), which is what the plan has said since the library was split into small files, rather than compiling bodies at their first call (jitter on first interactions, and a JIT that compiles in the middle of a frame). The implementer of this packet builds neither.
9. **Task 4.5 (the `ArrayList` fast paths) is required before group 5**, since without it a loop costs 8.6 ns an element and `xs[i]` 5 ns where today's list costs 0.5: `ArrayList`'s field layout becomes a contract of `prism-object` checked against the class by a test, and its class id a constant derived from its name (D-019), so that no file reads another file's layout.
10. Accepted as built: errors in a user's `equals`, `hashCode` and `toString` called from the collections are left pending by the adapters and raised by the runtime (they reach the handler); `ArrayList` is final; `equals` that changes the map mid-operation raises `ConcurrentModificationException` (the JVM's answer there is whatever its table happens to hold: the guide says so); `hashSetOf` keeps insertion order.
