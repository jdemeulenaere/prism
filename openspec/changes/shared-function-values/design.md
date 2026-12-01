# Design: shared-function-values

## Context

**Baseline.** `main` at `b01b1884` (2026-11-17). The facts below are from a read-only survey of that commit (the code references are its).

A function value is 16 bytes passed by address: the address of a static four-word descriptor (code slot, drop entry, environment-equality entry, duplicate entry) and an environment word (`crates/prism-codegen/src/layout.rs:88`, `:262`; `unit.rs:1360`; `prism-runtime/src/function_value.rs`). The environment is one of four kinds (`layout.rs:328`, `:482`): none; a block in the maker's frame holding borrows; one inline word; an allocation without header or count. A call loads four words and calls indirectly (`lower.rs:2911`). The value is single-owner: it moves, is not `Copy` or `Clone` (`E4018`), has no word form (`types.rs:2056`, so `E4048` as a type argument and `E4002` as an `Any`), and an unmarked function parameter may not be kept (`E5007`, `prism-borrowck/src/escapes.rs`). A lambda that escapes owns its captures; one that writes a captured `var` cannot escape (`E4028`). The composition keeps a lambda through `keep_value` (`prism-compose/src/composer.rs:340`), which compares it with the kept one by descriptor and environment equality, and hands composables the address of the kept value (`&() -> Unit`); a handler entry holds that address without owning it (`prism-compose/src/handlers.rs`). A kept lambda captures remembered state by a pointer into its slot (`CaptureMode::Pointer`, `prism-typechecker/src/durability.rs`, `E4037`), because `MutableState<T>` is a single-owner struct.

What a Kotlin developer hits (each run on `main`): `val g = f; g(); f()` is `E5001`; `class Row(val onClick: () -> Unit)` is `E5007`; a data class property of function type is `E4044`; `listOf({ })` is `E4048`; `Button(onClick = { n += 1 })` with a local `var n` is `E4028`; a composable `Row(onPick: () -> Unit)` that passes `onPick` on is `E5007` (fifteen fixtures); a lambda stored in the object it captures runs and leaks.

Measured today (CLIF instructions from `prism dump-clif`, stack checks aside): a lambda with a frame environment costs 8 to create, 5 to call, about 12 to drop in the callee (the glue call and its body) and about 12 more for the callee's shadow record of its owned parameter: about 37 for one higher-order call. An owning closure's share is 36 machine instructions over a closure copying an `Int` (`count-optimizer`'s table).

**What is already decided.** `docs/design/memory-model.md`: lambdas capture by sharing, a captured `var` is shared, `inline fun` says a parameter is called and not stored, parameters are lent and results owned, nothing is inferred across functions. D-024 (the user, 2026-11-17): no cycle collector; a lambda stored in the object it captures must not form a cycle. One line of the memory model is changed here (D1): it says function values stay two words.

## Goals / Non-Goals

**Goals.** Kotlin's function values: shared, storable anywhere a value is, with shared captured variables. No allocation for a lambda that is only called. Compose's signatures for callbacks, skippable composables with callback parameters. No cycle from a lambda stored in its own object. A cheaper higher-order call than today's. Less compiler than today, not more.

**Non-Goals.** Expanding `inline` functions at their calls, `reified`, non-local `return`, anonymous functions (`fun(x: Int) = …`) and local functions as values, callable references (`::name`, `obj::method`): `inline-functions` and the surface packets. `@Weak` and the cycle report: `weak-references`, `cycle-reports`. The state library as objects: `state-objects`, a prerequisite. Stable composable content that updates in place as Compose's `ComposableLambdaImpl` does: stage 4.

## Decisions

### D1. A function value is one word: a reference to a closure object

The object has the 16-byte header of every object (count word, type descriptor) followed by its captures, each one word. Its static type descriptor is an ordinary one (size, release, equality, hash, text, trace) with the code slot's address at a fixed place. A call loads the descriptor from the object, the slot from the descriptor and the code from the slot, and calls it with the object as the environment: three loads where today's call has four, and the value travels in a register instead of by address. `null` is the zero word, so `(() -> Unit)?` is one word too.

This replaces "function values stay two words" in the memory model. Two words have no word form: a function in a list, a state or an `Any` would be boxed, a second allocation beside its environment, and a generic class could not hold one without a rule of its own. One word makes a function value an object like the others, which the error messages already promise ("a function value is an object once function values are shared").

*Compile time:* one descriptor per lambda instead of one, and no per-type drop glue for function types (D11).

### D2. Three places a closure object can be, one layout

- **Static**: a lambda that captures nothing, and a named function used as a value, is a static object, as a string literal is. Creating it is taking an address; nothing counts it.
- **Frame**: a lambda with captures that is an argument, or is bound to a local, is built in the frame of the function that evaluates it, in the same layout, with a count word that says "in a frame". Nothing is allocated and nothing runs at scope exit.
- **Heap**: a counted object from the pool.

One body serves the three, since the code reads its captures at the same offsets.

### D3. Sharing a function value promotes it

Parameters are lent (`count-optimizer` D3): a callee may call a function parameter and pass it on. To keep it (write it to a property, an element or a cell, capture it in a lambda that may be kept, return it, give it to a constructor, convert it to an `Any` or to a type parameter's word) it takes a share, as for any object. For a value whose static type is a function type, the share reads the count word: a heap object is counted; a static one is left alone; a frame one is **promoted**: the runtime allocates an object of the descriptor's size, copies the captures, takes a share of each captured object and cell, and gives back the new reference, which is what is stored. The frame copy stays valid for its frame.

So the share of a function value yields a word, where the share of a class value only counts. In counted MIR it is the rvalue `share _n` for a local of function type; the count pass (`prism-mir/src/counts.rs`) inserts it exactly where it inserts a retain today, and `is_counted` gains function types. Release is the object release, unchanged: it ignores static and frame objects by the count word's flag.

Words are never frame closures: the coercion of a function value to `Any` or to a type parameter's word is a share. In checked runs the generic retain fails loudly on a frame object, which is how a missed promotion shows.

Two shares of one frame closure give two objects. They are equal (D8) and hold the same cells, so nothing a program can do tells them apart except `===` through `Any`, which Kotlin does not specify for lambdas (a capturing lambda is a new instance per evaluation on one backend, a cached one on another). A forwarding reference in the frame copy would make them one object, at three instructions per frame closure at scope exit: rejected.

*Compile time:* none beyond the count pass's existing walk.

### D4. `inline fun` marks parameters that are called and not kept

`inline`, `noinline` and `crossinline` are accepted on functions and parameters (`syntax`: they leave the `E2001` list). In an `inline fun`, a parameter of function type that is neither `noinline` nor `crossinline` is an **inline parameter**: its body may call it, or pass it as the argument of an inline parameter of another inline function, and nothing else. Any other use is `E5007`, with Kotlin's wording ("illegal usage of inline parameter") and Kotlin's fix (`noinline`). A `crossinline` parameter may also be called from a lambda or an object the function makes; for representation it is an ordinary parameter. Every other function parameter may be kept, as in Kotlin.

The marker is declared, so it is in the ABI entry and nothing is inferred from a body: editing a body still changes no importer's key.

Nothing is expanded. An `inline fun` is compiled once and called; `inline-functions` expands later, for speed, with no change of meaning. `reified` stays `E2001`.

The library's higher-order functions are marked where Kotlin's and Compose's are: the collection operators, the scope functions, `repeat`, `remember`'s calculation. A composable's content parameter that the composition keeps to restart is not inline, whatever Compose's own declaration says, and the `ui` spec records each such difference.

*Compile time:* the escape analysis of every unmarked function parameter (`escapes.rs`) shrinks to a syntactic check of inline parameters in inline bodies.

### D5. A lambda's kind is read from where it is written

- A lambda that is the argument of an inline parameter is a **borrowing** closure: a frame object whose captures are addresses of the maker's locals, written in place. It is never promoted; its descriptor says so and the runtime refuses.
- Every other lambda is an **owning** closure: its captures are values (a copy of a `Copy` value, a reference to an object, a reference to a cell). It is built static, in the frame or on the heap by D2 and promoted by D3.

The kind needs the callee's parameter modifiers and nothing else, so it costs one lookup per lambda. A lambda bound to a local and only ever passed to inline parameters is still an owning closure; it allocates nothing unless it is kept.

A frame object's captured references are lent, not counted: the frame that built it holds each of them for longer than the object lives. Promotion takes the counts.

### D6. A captured `var` that is assigned again lives in a cell

A local `var` captured by an owning closure and assigned anywhere after its declaration is a **cell**: a counted object holding one word, made where the variable is declared. The function and every lambda that captures it read and write through the cell, so they see one variable, as in Kotlin, for as long as any of them lives. A `var` that is never assigned again, a `val`, a parameter and a loop variable are captured by value. A `var` captured only by borrowing closures stays in the frame.

Two static descriptors in the runtime serve every cell (a word that is a reference, a word that is not). Cost: one allocation each time the variable's scope is entered; the six study programs make none (their captured variables are state). The count pass already holds an argument read from a captured cell for its call (`count-optimizer` D5).

`E4028` remains for one case until structs are values (stage 7): a written `var` whose type has no word form.

*Compile time:* the scan that finds written captures exists (`captures.rs`, for `E4028`).

### D7. What an owning closure may capture

A `Copy` value is copied; an object (a class instance, a string, a collection, a function value, a cell) is referenced. A single-owner value that still exists until stage 7 (a struct that is not `Copy`, a box) is moved in, as an escaping closure moves it today, and a later use is `E5001`. A borrow or a pointer into a composition slot cannot be captured by an owning closure: `E4037`, with help naming `class`. After `state-objects`, state is an object and no kept lambda needs such a pointer; `CaptureMode::Pointer` and the durability analysis are deleted here for function values.

### D8. Equality, hash and text

`f == g` is true when the two are the same object, or have the same descriptor and equal captures, compared as kept values are (`compose`, "Kept Numbers Compare as Kotlin's Boxed Values"; objects by identity, strings and values by `==`, cells by identity). It is the rule `keep_value` applies today, made the language's. `===` on operands typed as function types is an error whose help names `==`, as for strings (D-023); through `Any` it compares words. `hashCode()` hashes the descriptor's address; `toString()` is the function type's text (`() -> Unit`): Kotlin's own text is its backend's class name.

### D9. Glue from tables

A closure whose captures are all words has no generated glue. Its descriptor points at a table with one kind per capture (bits of a width, a `Float`, a `Double`, a string, a value compared by `==`, an object, a cell), and the runtime releases, traces, compares, promotes and hashes from it, as it does for a data class's members (D-023). A closure that moved a single-owner value in (D7) keeps generated entries until stage 7.

*Compile time:* a lambda costs one descriptor and one table, both data. Today's `#drop-environment` and `#equals-environment` functions and the per-type `#drop(<function type>)` glue go.

### D10. The composition keeps lambdas by comparing before allocating

In a composable body, a lambda that is an argument of a composable call or of a modifier is **memoized**: the transform builds it in the frame and gives it to the composer with its slot. If the kept object has the same descriptor and equal captures, the kept object is the argument and nothing is allocated; otherwise the candidate is promoted, kept, and the old one released at the end of the pass. This is `keep_value` as it is, taking a frame object instead of a framed pair. The callee receives a lent heap object that is the same object across passes while its captures do not change, which is what Compose's compiler arranges with `remember`.

A parameter of function type is **keepable**: compared by word, then by D8. A composable whose other parameters are keepable is skippable; today a callback parameter makes it never skippable. A handler entry (`handlers.rs`) owns a share of what it calls and is matched by word. The toolkit's parameters are `() -> Unit` in Compose's positions; `&F` and `escaping` leave the library, the fixtures and the language.

### D11. A lambda stored in a property of the object it captures is part of it (D-024)

When a lambda that captures `this` is the value written to a property of `this` (a property initializer, or an assignment to `this.p` in a member or an `init` block), it is a **part closure**. Its reference to the object is not counted, and:

- the property's reference to it does not count the object;
- any other share of it also shares the object, and its release releases the object, so whoever holds the lambda holds the object, as in Kotlin;
- writing a part closure of an object into another property of the same object, overwriting one, and destroying the object compare the closure's owner with the holder and leave the object's count alone when they are the same.

So the object's count never includes a reference that comes from itself through such a lambda, and the last outside reference frees both. The check on the property paths is a load and a compare, on function-typed properties only. A lambda reached through anything else the object holds (a list, a state, a child object) is not a part: that cycle is the developer's to mark (`weak-references`) and the development report's to show (`cycle-reports`). Object expressions stored the same way are a follow-up.

### D12. A bare `return` inside a lambda is an error

Today it leaves the lambda, so `xs.forEach { if (it > 1) return }` keeps looping where Kotlin leaves the function: both compile and differ, a bug by D-017. Until `inline-functions` gives it Kotlin's meaning, a `return` without a label inside a lambda is an error whose help names `return@forEach`. This one is a plain fix and may land before the packet.

### D13. Function types in generic positions

A function type has a word form (D1), so it is a type argument, an element and an `Any`. A function type over a class's type parameter in a member (`class Button<T>(val onClick: (T) -> Unit)`, refused by D-020) is called by code compiled once over words. A lambda written where such a type is expected is compiled **in that form**: its parameters arrive as words and its body unboxes them, as an override of a generic member is compiled in the introducer's form. A value that already has the typed form and flows into such a position is wrapped in an adapter closure, one allocation, with one adapter body per function type. The forms coincide whenever every parameter and the result are references or `Unit`, which covers `() -> Unit` and `(String) -> Unit`.

This is the last group and can be its own packet if the earlier groups run long.

### D14. Bounds

Ceilings, measured in machine instructions and nanoseconds by a new `function_value_timing.rs` and by the frame records; a miss is recorded with its cause, not loosened.

| What | Bound |
|---|---|
| Calling a lent function value | 6 instructions over a direct call |
| Creating a frame closure with n captures | 4 + n instructions, no allocation, nothing at scope exit |
| One higher-order call with a capturing lambda (create, pass, one call, return) | 14 instructions over the body called directly (about 37 CLIF instructions today) |
| A lambda with no captures | the address of a static object: 2 instructions |
| Promotion with n captures | one pool allocation and n words: 3 ns + 0.5 ns a capture |
| Sharing and releasing a heap closure | a class's pair (0.6 ns) |
| A kept lambda whose captures did not change | no allocation; 12 + 6n instructions |
| A part closure's share and release | two pairs |
| Frame records (`app_frame_timing`) | no session heavier; allocations per frame equal or fewer |
| `compile_timing`: `many-closures`, `kept-callbacks`, the lambda shapes | no shape heavier in instructions |
| Cold start (`cold_start_timing`) | no program heavier |

### D15. Staging

Each group lands green and leaves the suite, the frames and the timing shapes measured.

1. Deltas against the main specs; the plain fix of D12.
2. The representation behind today's rules: closure objects, descriptors, tables, the call, static and frame objects, the promoting share in the count pass, with `escaping` and `&F` still accepted and meaning what they did. Nothing a program can observe changes but the costs.
3. The rules: function values shared (D3, D7, D8), cells (D6), word form and type arguments.
4. `inline` (D4, D5): the library marked, unmarked parameters keep-able, `E5007` narrowed.
5. Compose (D10): memoized lambdas, keepable callbacks, handlers that own, the toolkit's signatures, the fifteen fixtures running.
6. Part closures (D11).
7. Deletion: `escaping`, `&F`, two environment kinds, the durability analysis for function values, the codemod of fixtures and examples.
8. Function types over type parameters (D13).
9. Measurements, documents (the memory model's line, the guide), archive.

## Costs in one place

Run time: D14. Compile time: fewer functions generated per lambda (D9), one analysis reduced to a syntactic check (D4), one lookup per lambda (D5), nothing new that grows with a body beyond the count pass. Memory: a closure object is 16 bytes of header and 8 a capture, where an allocated environment was its captures alone; a cell is 24 bytes.

## Risks / Trade-offs

- **A frame closure stored without a share** is a dangling reference. Mitigation: the share is inserted by the pass that inserts every retain, the counted-MIR checker learns that a function-typed local is never stored unshared, and checked runs fail on a frame object reaching the generic retain or a heap slot.
- **A lambda that is kept allocates where today's inline environment did not** (one capture of one word). The memoization of D10 keeps this off the frames; D14's allocation counts are the guard.
- **Cells allocate** where Kotlin's JIT may not. They are rare in Compose code, and the alternative is the rule the developer has to learn today.
- **Part closures put a check on function-typed property writes.** It is two instructions and bounded by D14.
- **`inline` without expansion** gives Kotlin's rules without Kotlin's speed for small lambdas. The higher-order call bound of D14 is what it costs meanwhile.

## What a reviewer should attack

1. Every way a function value is kept, against D3: properties, elements, cells, captures, results, constructor arguments, `Any`, type parameters, the composer, handler registration, each runtime entry that takes a function value. One missed share is a use after free.
2. D4's check: an inline parameter reaching a store through a local, a nested lambda, a conditional, a generic call.
3. D6 against Kotlin on loops, recursion, nested lambdas and a variable captured by both kinds of closure.
4. D8 and D10: a lambda whose captures are equal but not identical, `NaN`, a cell.
5. D11: every property path (initializer, assignment, overwrite, copy between two properties of one object, destruction, a subclass's property, a property read by another object that outlives the first).
6. Error injection and unwinding through promotion, cells and the composer.
7. Hot reload: a closure made before a reload that changes its captures.

## The decisions I am least sure of

- **D3's two objects for two shares of one frame closure.** It rests on nothing observing identity. If a library ever keys on a function value's identity, the forwarding reference is the fix.
- **D11's reach.** It removes the direct case only. Whether a state holding a callback into its owner deserves a rule of its own is to be judged from the cycle reports of real ports, not now.
- **D13's forms.** Compiling a lambda in the form its consumer calls is right for arguments; how often a typed function value flows into a generic position, and so how often an adapter is allocated, is unmeasured.

## Migration Plan

Group 2 changes no program. Groups 3 to 6 accept more programs than before and reject none that ran. Group 7 is the breaking one: a codemod removes `escaping` and rewrites `&F` to `F` in the library, the examples and the fixtures, and the specs' scenarios follow.

## Open Questions

1. Whether a named function used as a value without `::` (`twice(hello)`, which Kotlin rejects) stays accepted. Recommended: keep it until callable references exist, then make it an error whose help writes the `::`.
2. Whether `crossinline` parameters deserve the frame representation when the nested lambda that calls them is itself only called. Recommended: no; measure first.

## Reconciliation with `main`

Task 1.1, against `main` at `2ae35831` (2026-11-20). The Context above describes `b01b1884`; this section says what differs and which decisions move because of it. Everything not named here was reread and stands.

### What landed since the survey

1. **The convention flag day (`count-optimizer` groups 4 and 5).** Counted parameters and receivers are lent, and `OwnedParameters` on each MIR body and call says which a callee owns. Function types are not counted (`is_counted`, `prism-mir/src/counts.rs`), so a function-typed parameter is still moved to its callee, dropped there and recorded there: the 37 CLIF instructions of the Context are 57 machine instructions measured (table below). D3 stands as written; what it extends is in place.
2. **`state-objects` (D-026).** `State` and `MutableState` are interfaces over a shared class, kept words compare by identity, `OBJECT_LAYOUT_VERSION` is 5 and `TypeDescriptor` is 128 bytes with an `iteration` entry at its end. A class's tables start at offset 128 from its descriptor (`TABLES_OFFSET`).
3. **D12 is on `main`** (`80dde436`): a `return` without a label inside a lambda is `E4005` with a help that writes `return@name`, and `return@name` leaves the lambda. Its three cases are the ones task 1.3 lists (`type-system/a-return-without-a-label-inside-a-lambda`, `...-in-a-nested-lambda`, `...-in-a-lambda-of-a-composable`), and the requirement is `type-system`'s "A Return Inside a Lambda Names the Lambda". The duplicate requirement this packet's `function-values` delta carried is removed; D12 needs nothing more.

### Findings

- **A kept lambda still captures a remembered state by a pointer into its slot.** `Button(onClick = { count.value += 1 })` with `val count = remember { mutableStateOf(0) }` builds its closure as `[pointer _2]` (`prism dump-mir`), and so does a remembered class instance (`[pointer _3]`); the counter app's lambdas capture its remembered struct the same way. `state-objects` made the state shareable but did not change what the durability analysis chooses. So `CaptureMode::Pointer` is alive for every handler of the example apps, and D7's "no kept lambda needs such a pointer" is true of what a lambda could capture, not of what the checker emits. Consequence for staging: group 2 keeps pointer captures (a capture kind of the table, compared by address); group 3 must make an owning closure capture a state or a class value by a share before group 7 deletes the mode. D7 is unchanged; task 3.1 gains the line.
- **The composition already compares before it allocates**, for one kind of closure: a keepable closure whose environment is allocated is built in the frame when it goes to `keep_value` (`framed_closures`, `lower.rs`), and duplicated only when kept. D10's "`keep_value` as it is, taking a frame object" is therefore a generalization of an existing path to every owning closure with a table, not a new mechanism.
- **The inline environment is the cost D1 names, and three scenarios pin it.** `code-generation`'s "Small Owned Environments Are Held in the Function Value" has three scenarios whose text says that a handler capturing one word allocates nothing. With one word per function value they allocate one object each. Their dumps change in group 2 and their titles become false; the delta removes the requirement, and group 7's rule that no case directory is deleted means their directories stay with a rewritten expectation. This is the Risks entry "a lambda that is kept allocates where today's inline environment did not", met earlier than D15 expected (group 2, not group 3), because the representation is what removes the inline word.
- **Generated code retains in line**, three instructions (`retain_share`, `glue.rs`), and never calls the runtime's retain. So "the generic retain fails loudly on a frame object in checked runs" (D3, Risks) cannot be a check in every retain without instrumenting generated code. What can fail loudly: the runtime's own retain entries (`prism_rt_object_retain`, the word retain), every runtime entry that keeps a function value, and the allocation check's trace of live objects at exit, which meets every reference a heap object holds. The static guard is the counted-MIR checker. D3's sentence is narrowed to these in "D3, as adjusted" below.
- **Release needs no change.** The runtime's release subtracts one reference and destroys below one; a static object is never destroyed because its count starts at 2 to the power 46, and `destroy` tests the static bit only when a count reached zero. A frame object takes the same count with one more flag, so its release is the instructions of any release and no test is added anywhere.
- **Fifty-one fixture files write `escaping` and the library writes it in one file** (`library/prism/composer.prism`): the modifier is rarer than the Context suggests. `&F` is the common form: the toolkit's callbacks, the measure policies and `SideEffect`.

### Decisions adjusted

**D1, the descriptor's shape (a precision, not a change).** A closure's descriptor is a `TypeDescriptor` followed, at offset 128 where a class has its tables, by a closure table: the address of the code's slot (so the call's second load is at a fixed offset), the closure's flags, the address of the source location of its lambda (the leak report names where a closure was written, since a promotion has no construction site), the number of captures and one entry per capture. The descriptor's flags gain `CLOSURE_FLAG`. `OBJECT_LAYOUT_VERSION` becomes 6: the count word gains a flag.

**D2 and D9, a closure that holds a single-owner value is allocated where it is built.** D2 says every lambda with captures that is passed or bound is built in the frame, and D9 that one holding a moved single-owner value keeps generated entries. The two do not compose: promotion copies the captures and leaves the frame copy valid, which a moved struct, list or box cannot survive (two owners). So an owning closure with a capture the table cannot describe (a single-owner value that needs a drop, or a value compared by generated `==`) is allocated on the heap where it is built, as an allocated environment is today, and its share is a plain retain. Reason: it is today's behaviour for these closures, it is deleted with them in stage 7, and the alternative (a promotion that moves out of the frame copy and poisons it) would need a dynamic "moved" state in frame objects. Cost: none against today.

**D3, as adjusted.** "In checked runs the generic retain fails loudly on a frame object" becomes: under the allocation check, the runtime's retain entries stop on a frame object, every runtime entry that keeps a function value asserts it is not one after its share, and the exit trace reports a frame object reached from a heap object. In-line retains of generated code are covered by the counted-MIR checker's rule, not at run time. Reason: the finding above; instrumenting every in-line retain would cost the frames what D14 forbids, or make checked runs compile different code.

**D8 in group 2.** Group 2 changes nothing a program can observe, so its table compares a `Float` or `Double` capture with `==` (what the generated environment equality does today: a `NaN` capture never equals itself, and the lambda is kept again each pass). D8's "as kept values are" flips these two kinds to Kotlin's boxed comparison in task 3.4, where the rule becomes the language's. Two function values that are one object are equal from group 2 on, which nothing could observe before (a function value had one owner).

**D15, the order inside group 2.** The representation lands in two steps, both green: first closure objects behind today's ownership (an owning closure is a heap object where it is built, moved and released by its one owner; a borrowing closure and the composition's candidates are frame objects; one without captures is static), then the promoting share (task 2.4), which moves the allocation from where an owning closure is built to where it is kept and makes function-typed parameters lent. Reason: the count pass is being changed by `count-optimizer` groups 6 and 7 at the same time, and the first step does not touch it. The first step alone does not meet D14's rows (a callee still releases and records its function parameter); they are measured after 2.4.

### What group 7 will rewrite (task 1.2)

Files, by directory (`grep` on `main` at `2ae35831`; a file with both forms is counted in both columns).

| Where | `escaping` | `&F` |
|---|---|---|
| `crates/prism-cli/tests/fixtures/ownership` | 12 | 1 |
| `.../fixtures/syntax` | 10 | 2 |
| `.../fixtures/references` | 9 | 16 |
| `.../fixtures/execution` | 8 | 2 |
| `.../fixtures/type-system` | 6 | 5 |
| `.../fixtures/compose` | 3 | 12 |
| `.../fixtures/ui` | 0 | 3 |
| `.../fixtures/typed-tree` | 1 | 1 |
| `.../fixtures/compilation-and-abi`, `code-generation` | 1 each | 0 |
| `.../fixtures/mir`, `classes` | 0 | 1 each |
| `library/prism` | 1 (`composer.prism`) | 12 (`compose/ui` 4, `compose/foundation` 3, `compose/material3` 3, `compose/runtime/effects`, `collections/sort`) |
| `examples` | 1 (`run/main.prism`) | 1 (`apps/todo/screen.prism`) |
| `crates/prism-formatter/tests/golden` | 0 | 1 |
| `docs/design/studies` (study programs, not compiled by the suite) | 3 | 10 |
| **Prism files in all** | **55** (99 occurrences) | **69** (116 occurrences) |

Rust sources that hold Prism text or the feature itself: 59 files mention `escaping` (12 in `prism-borrowck`, 8 in `prism-codegen`, 6 in `prism-typechecker`, 5 in `prism-mir`, 4 each in `prism-typed-tree`, `prism-cli` and `prism-abi`, the rest in ones and twos), and 20 write a function reference type (6 in `prism-cli`). The fifteen `references/a-callback-parameter-kept-by-the-composition-rejected*` directories are among the fixtures above.

### D14's rows on `main` (task 1.4)

`crates/prism-cli/tests/function_value_timing.rs`, release build, `main` at `2ae35831`: machine instructions of `main`'s thread an iteration over the row's baseline (the least of 9 runs each, which load does not move) and nanoseconds (medians; the load average was 14 during the run, so the times are indicative).

| Row | Bound | `main` |
|---|---|---|
| Calling a lent function value, over a direct call | 6 instructions | 1.0 (0.04 ns) |
| A lambda with one capture created and left, over the loop without it | 5 (4 + n) | 33.0 (1.25 ns) |
| The same with three captures | 7 | 39.0 (1.26 ns) |
| One higher-order call with a capturing lambda, over its body called directly | 14 | 57.0 (2.03 ns) |
| The same with a lambda without captures | 11 (see below) | 57.0 (2.08 ns) |
| A lambda with one captured `Int` kept by a value, called and released, over a value holding the capture | 4.1 ns | 58.0, 2.47 ns, no allocation (inline environment) |
| The same with three captured `Int`s | 5.1 ns | 165.0, 4.83 ns, one allocation |

How the rows read D14: the creation rows measure a lambda bound to a local and never called, so they include what the end of its scope costs (today a drop through glue and a record: D14's "nothing at scope exit" is most of the 33). The row without captures is bounded at 11, the 14 of a capturing lambda less the 3 its creation costs over a static object's address (5 against 2). The kept rows stand for "promotion with n captures" and "sharing and releasing a heap closure" together (3 + 0.5 n + 0.6 ns), since under today's rules a kept lambda cannot be shared a second time; group 3 adds the rows that need the rules (a second share, a kept lambda whose captures did not change, a part closure). The call of a lent function value already costs one instruction over a direct call, which goes through a slot too.

### What the deltas are, and what they are not

The twelve deltas state the end of the packet, not of a group, and `openspec validate shared-function-values --strict` passes. A MODIFIED requirement must carry every scenario title of its main requirement (the validator refuses to drop one, and fixtures are named after them), so where a scenario's outcome flips (a rejection that becomes a running program) the title is kept and its text rewritten, as task 5.5 does for the fifteen fixtures. Requirements whose whole subject leaves (`escaping`, function references, keepers of callbacks, the environment kinds) are REMOVED, with new requirements ADDED beside them. Three large requirements that later groups change in part are deliberately not modified yet, because their scenario texts can only be rewritten against the fixtures as they then run: `compose`'s "Parameters That Can Be Kept" and "Kept Arguments Are Compared by Address" (group 5: their scenarios name `&() -> Int` and `escaping` parameters), and `references`' "Closures Capture by Inferred Borrow" (group 4). Each group rereads the deltas of the specs it touches before it lands.

## What the apply changed

### Group 2, first step: closure objects behind today's ownership (tasks 2.1, 2.2, 2.3, 2.5)

**What was built.**

- `prism-object`: `closure` (the table after a closure's descriptor: slot, site, flags, capture records of 8 bytes each), `FRAME_BIT` (bit 8 of the count word) and `FRAME_COUNT_WORD` (a static object's count with the flag), `CLOSURE_FLAG`, `OBJECT_LAYOUT_VERSION` 6.
- `prism-runtime/src/function_value.rs`: a function value is `#[repr(transparent)]` over a reference. The descriptor entries of a described closure are the runtime's (`prism_rt_closure_drop`, `_trace`, `_equals`, and `_hash` and `_text`, which nothing names until function types have a word form); `prism_rt_closure_allocate` makes a heap object whose creation site is its lambda's; `prism_rt_closure_share` and `_promote` are the promoting share of D3, built and tested, which only task 2.4 will call from generated code; `prism_rt_closure_move` and `_discard` are what the composition does with a candidate (below).
- `prism-codegen`: `Type::Fn` is a pointer-sized scalar and its nullable a null pointer; a closure's descriptor and table are data, with one relocation for the slot and, for a closure built on the heap, two more for its name and its site; a closure without captures is the static object `<closure>#object`; a borrowing closure is a frame object; the call is three loads; the drop of a function value is the in-line release of an object; trace glue visits a function value like a share, so the leak report follows closures. The inline environment kind is gone (one word holds the reference), and so are `#duplicate-environment`, the per-type `#drop(<function type>)` glue and, for described closures, `#drop-environment` and `#equals-environment`. A closure holding a value the table cannot describe keeps the two generated entries.
- `prism-compose` and `prism-ui`: `keep_value`, the handler table and the entries that take a function value by value (`prism_compose_start`, `_set_content`, `_start_composable`, `_set_composable`, `_end_restart_group`, `prism_ui_run_app`'s content) take one word; a function reference `&F` is still the address of a kept value, now of one word.

**An owning closure is still allocated where it is built** in this step, and moved and released by its one owner: the promoting share needs the count pass (task 2.4). One case already has the final shape: a keepable closure given to `keep_value` is built in the frame, compared with the kept object, moved to the heap only when it replaces it, and gives up its captures when it does not.

**The composition's candidates own what they capture.** Today a candidate is framed only when its captures need no drop. Under one word that left a handler capturing one share with an allocation and a free on every pass (it used to be an inline word): the todo toggle frame went from 2 allocations to 3. So every keepable closure the table describes is now a candidate built in the frame, counted captures included. Such a candidate owns its captures, as the MIR that builds it says (they are moved or shared into it), and has exactly one consumer: `keep_value` moves it to the heap without counting again (`prism_rt_closure_move`) or releases what it holds (`prism_rt_closure_discard`). On the two other ways out of its frame it is discarded too: its drop on a path that never reaches the composition, and its shadow record when an error unwinds (the record's glue is `prism_rt_closure_discard_at`). This is not D5's "a frame object's captures are lent": lending needs the count pass, and is task 2.4's.

**A bug met on the way, in this packet's own code**: `prism_compose_end_restart_group` is both a composer operation of composed MIR and an external the library declares; the first passed its restart function by address and the second, with one-word function values, by value. Fifteen `compose` fixtures failed on it. Both now pass the reference.

**A local that owns nothing costs nothing at the end of its scope.** A local written once, by a closure value that captures nothing or only borrows, holds a static object or one in its own frame: its drop is not lowered and it has no record (`unowning`, `lower.rs`; what a closure owns is read from its capture modes). This is the part of D2's "nothing runs at scope exit" that needs no count pass; a callee's function parameter and an owning closure's local still wait for 2.4.

**Lowering compile-time regressions found and fixed.** Making `Type::Fn` a one-word scalar initially left four closure shapes at 4,096 heavier in `lower`: `many-closures` (+17.6 M), `composable-lambdas` (+16.5 M), `live-handlers` (+149.2 M), and `handlers-kept-to-end` (+213.1 M). Two root causes accounted for all four: (1) `LayoutTable::environment_layout` was recomputed 4 to 6 times per closure with no cache and now built capture records on every call, while `closure()` cloned the written function type even for non-heap closures; (2) thousands of closure locals and temporaries that previously stayed in stack slots (`Representation::Memory`) now entered `shared_variables`, where long-lived counted locals walked 32 blocks in SipHash sets only to be placed in stack slots anyway. Fixing both without touching `variables.rs` (caching `Rc<EnvironmentLayout>` per `BodyId` on `UnitContext`, fast-pathing empty and borrowing environments, writing borrowed captures directly at their offset, skipping `written` for non-heap closures, extending the straight-line run scan `scan_runs` over `continued` runs for short-lived temporaries and long-lived counted locals, skipping `shared_variables` when no candidate exists, and indexing `borrowed`, `unowning`, `descriptors` and `closure_objects` by `Vec`) brought all six closure shapes well below `main` (`4418b922`).

**Measured** (release; `main` is `4418b922`, read with `PRISM_TIMING_BINARY` on the same programs and machine; instructions of `main`'s thread an iteration over each row's baseline).

| Row of D14 | Bound | `main` (`4418b922`) | This step |
|---|---|---|---|
| Calling a lent function value, over a direct call | 6 | 1.0 | 3.0 |
| A lambda with one capture created and left | 5 | 33.0 | 11.0 |
| The same with three captures | 7 | 39.0 | 15.0 |
| One higher-order call with a capturing lambda | 14 | 57.0 | 40.0 |
| The same with a lambda without captures | 11 | 57.0 | 36.0 |
| One captured `Int` kept, called and released | 4.1 ns | 58.0, 2.52 ns, no allocation | 119.1, 3.64 ns, one allocation |
| Three captured `Int`s kept, called and released | 5.1 ns | 165.1, 5.01 ns, one allocation | 129.0, 3.59 ns, one allocation |

Rows two to five are not met and cannot be before task 2.4: a callee still releases its function parameter in line and records it for unwinding. What this step removed is the glue call of the drop, the generated code behind it, the drop and record of a local that owns nothing, and the address add before borrowed capture stores (dropping three-capture creation from 16.0 to 15.0). The first row is met but two instructions heavier than `main`, although the call's CLIF is one load shorter (three loads and a call, read in `prism dump-clif`): the cause is in Cranelift's output, which no dump shows, and is not established. The suspect is that the function value is now a value kept in a register across the call where it was an address in the frame; the row is to be measured again after 2.4, which removes the record and the release that keep it live. The kept row with one capture is the cost D1 names: one object where the inline word was free.

**Frame records** (`app_frame_timing`, `PRISM_FRAME_RUNS=1`): counter click 65,459 instructions (earlier record 66,913, -2.17 %, lowered to 65,459 in its own commit; verified 65,462 / +0.00 %); todo toggle 3,708,576 back to back and 3,712,864 paced (record 3,712,766: -0.11 % and +0.00 %); todo typing 6,166,666 and 6,179,872 (record 6,170,672: -0.06 % and +0.15 %); the empty clicks 9,842 and 1,492,352 (records 9,840 and 1,491,532); todo resize 19,477,079, which stays over its record of 17,814,261 as on `main` (open miss) and is 133,049 under `main`'s 19,610,128. Every allocation count equals its record (counter click 2, toggle 2, typing 3, the others 0). **Cold start** (`cold_start_timing`): todo 209.9 M instructions to `main` (16.67 ms; still over its bound of 207 M, open miss on `main`; direct shell `prism run --timings --headless` dropped from 232.7 M on `main` `4418b922` to 219.2 M, -13.5 M / -5.8 %); todo-warm 85.0 M (4.58 ms); list 214.0 M; map-set 235.6 M (bound 250 M); println 42.8 M (bound 45 M).

**Compile time.** Full `compile_timing` suite (`PRISM_ASSERT_TIMING=1`, all 127 shapes and all 6 tests): **zero shapes over a bound in instructions**; 5 of 6 tests pass, and `every_stage_compiles_in_linear_time` has four time-only misses in stages this step does not touch (`library-state-uses` and `handlers-kept-to-end` in `borrow`, x4.02 and x4.00 in instructions; `raise-sites-4096` and `list-operations-4096` in `count`, x4.00 and x3.99 in instructions). Against `main` (`4418b922`), the six closure shapes at 4,096, in millions of instructions of the lower and Cranelift stages:

| Shape | `main` (`4418b922`), lower and clif | This step | Lower delta | Whole pipeline |
|---|---|---|---|---|
| `kept-callbacks` | 7,293.2 and 20,059.5 | 5,577.4 and 14,450.8 | -23.5 % | -19.6 % |
| `closures-kept-past-blocks` | 1,797.2 and 5,502.4 | 1,370.7 and 2,823.5 | -23.7 % | -29.3 % |
| `many-closures` | 486.2 and 1,326.0 | 390.2 and 1,325.2 | -19.7 % | -3.6 % |
| `composable-lambdas` | 644.9 and 1,985.5 | 571.1 and 1,994.3 | -11.4 % | -1.7 % |
| `handlers-kept-to-end` | 916.6 and 2,463.6 | 807.9 and 2,438.2 | -11.9 % | -2.9 % |
| `live-handlers` | 644.1 and 1,498.5 | 467.1 and 1,413.3 | -27.5 % | -7.8 % |

All six closure shapes now meet D14 (lighter than `main` in both `lower` and whole-pipeline instructions).

What a construct costs to compile (200 functions a file, instructions to `main` less an empty program's, a function; `function_values_cost_to_compile`, vs `main` `4418b922`): a function of three statements 0.37 M (0.37 on `main`); the same passing a lambda with one capture 0.93 M (0.95); without captures 0.83 M (0.85); keeping a lambda with one captured `Int` in a value 1.23 M (1.37); one that captures a string 1.37 M (1.90); calling a function value it was given 0.82 M (0.77: the callee's release of its parameter is in line, three blocks where it was a call of glue, and goes with 2.4).

**Injection and the naive mode.** `PRISM_INJECT=all` over the fixtures (an error injected at every function entry of every executable case, up to 2,000 a case, under the allocation check): 4,348 tests passed before the rebases, and after the unowning-closure, lowering and review fixes, targeted sweeps over `references/` (405 passed) and `compose/` (249 passed, including the three conditional-callback regression fixtures) passed with zero leaks and zero signals. `PRISM_COUNTS_SAMPLE=all` (every executable case run in the naive counting mode too and compared): 4,348 passed before the rebases, and `references/` (405 passed) and `compose/` (249 passed) passed on the final head.

**Dumps and reports blessed, after reading each**: two layouts (`Task` is 16 bytes and `(() -> Unit)?` a null pointer of 8, where they were 24 and 24 with a tag); five leak reports, which now list each closure object by its function type and the place its lambda is written, and a cycle through a lambda as a cycle. No other fixture's expected output changed.

### Findings and open questions

1. **Task 2.4 is not built.** What it needs, as found while building the rest: (a) `is_counted` over function types makes every function-typed parameter lent and every result owned, a convention change of the same kind as `count-optimizer`'s flag day, with the same list to reread (thunks, adapters, the Rust entries of `runtime_calls.rs`); (b) the local a closure rvalue is assigned to must be lent, which the pass can decide from the closure's captures with a type-level twin of `LayoutTable::capture_records`, since `prism-mir` has no layouts; (c) **who owns a frame closure's counted captures**. D5 says they are lent and promotion takes the counts. But the MIR builds an owning closure from operands that are already moved or shared into it, and elaboration has already deleted the drop of a local a closure took. Lending them means the pass turns each such operand back into an uncounted copy and restores a release of the moved local where the closure's local dies, on every path. Recommended: build it in two steps, as `count-optimizer` builds every rule. First the reference: a frame closure owns its captures, its promotion shares them (`prism_rt_closure_promote`, already built), and the end of its scope releases them, one release per counted capture the pass inserts from the closure's capture list (nothing for a closure of `Copy` captures, which is every row of D14). Then lending as a removal rule under the differential check (R1 extended to captures read from stable places). This is reversible, and it decides nothing a user can see.
2. **The creation bound of 4 + n instructions** (D14) assumes the two header words cost two instructions. On aarch64 the count word is a 64-bit constant (two instructions) and the descriptor's address another two, before the two stores: six and n, and one more per borrowed capture for its address. After 2.4 the row with one capture should stand near 8, not 5. Recommended: keep the bound, record the miss with this cause, and look at one `stp` of a preloaded pair only if a frame ever shows it.
3. **A checked run cannot see a frame closure stored in the heap at the store** (D3 as adjusted). A check where an object dies (trace it and test each reference against the program's stack) would catch every one, at about three instructions per destroyed object with a drop entry in every run, since the test of "is the allocation check on" sits on that path. Not built. Recommended: rely on the counted-MIR checker and on debug assertions in the runtime's keep paths (there is one in `keep_value`), and add the destruction check only behind the existing slow path if a missed promotion is ever found.
4. **A closure that holds a single-owner value is not traced** (its descriptor has no trace entry and no `NO_CYCLE_FLAG`): the leak report lists it and does not follow it, as for every closure before. It goes with single-owner values in stage 7.
5. **`prism_rt_closure_hash` and `_text` exist and are named by no descriptor**, to keep two relocations off every closure until task 3.4 gives function values `hashCode()` and `toString()`.
6. **Rust code that builds function values** (the runtimes' tests) uses `prism_runtime::Descriptor`, `FrameClosure` and `StaticClosure`. `inline_function` and `inline_handler` of the test supports return one leaked static object per descriptor and word, so that building one in a measured pass still allocates nothing.

### Group 2, second step: promoting share and lent function values (tasks 2.1b, 2.4, 2.6)

**What was built (Step A of open question 1).**

- **`prism-mir` (`counts.rs`, `validate.rs`)**:
  - `is_counted` now includes `Type::Fn` (and `Type::Nullable(Type::Fn)`), making function-typed parameters and receivers lent and results / constructor & initializer parameters owned (`OwnedParameters`), matching classes and strings.
  - Added `ClosurePlace` (`Static`, `Borrowing`, `Described { counts }`, `Heap`) — the type-level twin of `LayoutTable::environment_layout` / `capture_records`, verified by a `debug_assert!` in `lower.rs::closure()` on every compiled closure — and `FrameClosureKind` (`Static`, `BorrowingLent`, `BorrowingMoved`, `DescribedUnowning`, `DescribedOwning`), computed once per body in `classify_closure_locals` (single bit-packed `Vec<u8>` fast-pathed out in O(|locals|) for bodies without function locals).
  - `Static`, `BorrowingLent`, and `DescribedUnowning` closure locals are marked lent in both `all` and `naive` modes (never dropped, never recorded). `DescribedOwning` closures are built in the frame, own their captures (discarded via `prism_rt_closure_discard` / `DISCARD_CLOSURE_AT` on exit and unwind, moved directly into `KeepValue` with `framed = true`), and are promoted via `Rvalue::Share` + `Drop` at any other owned position. Closures with single-owner captures that the table cannot describe remain heap-allocated at construction.
  - Extended R1 (`scan_into`, `lend`, `simply_stable`) to lend call-argument temporaries (`Use`/`Subtype`/`WrapNullable` of `Move`) sourced from lent arguments or lent closure locals (e.g., `val g = { a + 1 }; runEscaping(g)`), avoiding unnecessary heap promotion when a named closure variable is passed to a lending callee. Guarded R3 (`FLAG_FRAME_CLOSURE`) and `Rvalue::Box` chaining so frame closures never bypass promotion. Fixed `apply_conventions` to emit `StorageDead` on call return edges for newly inserted call-argument share temporaries.
  - Added `check_function_values` (run by both `verify_counted` and `MirFile::validate`), enforcing that framed or lent function values never reach owned positions (stores, return place, aggregates, owned captures, boxes, `Keep`, or non-lending call arguments other than `KeepValue` arg 1) without a promoting `Rvalue::Share`, and that borrowing closures never reach `Rvalue::Share` or `KeepValue`.
- **`prism-codegen` (`glue.rs`, `lower.rs`, `unit.rs`)**:
  - Replaced `lower.rs`'s per-body `framed_closures()` and `unowning` scans with `self.counts.closure_locals`.
  - Lowered `Rvalue::Share` on function values: `Static` via inline `retain_share`, known framed closures directly via `prism_rt_closure_promote`, general `Fn` / `Nullable(Fn)` via `prism_rt_closure_share` (null-checked for nullable). Added a Group-2 bridge (`is_frame_local_plain_function_share`) lowering frame-local copies of `ParameterKind::Plain` function arguments in bodies without external function-taking calls via inline `retain_share`, so `Plain` parameters holding `BORROWING` closures (e.g. `sortBy` -> `sortByWords`, `val g = f ?: { }`) work in both `all` and `naive` modes until Group 4 replaces `Plain` with `inline`.
  - Lowered direct moves of `DescribedOwning` closures (when lowering uncounted MIR directly) via deferred `prism_rt_closure_move` + `clear_record` after all raising operands.
- **Runtime assertions and fast path (`prism-runtime`, `prism-compose`, `prism-ui`, task 2.1b)**:
  - `prism_rt_object_retain` catches any frame closure (`FRAME_BIT`) loudly (`report_check_failure` under `--check-allocations`, `report_fatal` otherwise), automatically covering `prism_rt_word_retain`, `array.rs`, `keep_share`, and foreign retains.
  - Every non-keeper runtime entry that stores a function value (`prism_compose_start`, `_set_content`, `_end_restart_group`, `keep_value`, `store`, `store_new`, `prism_compose_keep_for_readers`) asserts `!is_in_frame()` via `FunctionValue::assert_not_in_frame()` (null-safe for nullable slots). The three Group-2 `@Keeper` / `@DrivesComposition` composable-content entries (`prism_compose_start_composable`, `prism_compose_set_composable`, `prism_ui_run_app`) take `content` lent (`external_lent_argument` in `counts.rs` / `lower.rs`) and acquire ownership via `FunctionValue::share_for_keeper`, which promotes described non-borrowing frame closures (asserting `!is_in_frame()`), retains heap/static closures, and leaves valid Group-2 borrowing closures in place while `@Keeper` / `runApp` statically guarantee their frame outlives the composition. Exit-trace stack-pointer probing remains deferred per open question 3 (dereferencing dead stack addresses at exit is unsound).
  - Split `prism_rt_closure_promote` and `prism_rt_closure_move` into zero-frame leaf fast paths (tail-calling `#[cold] unsafe extern "C" fn` slow paths, with inline small-capture copies for `<= 24` bytes instead of dynamic `memcpy`), cutting ~39–41 instructions (~2.1 ns) per kept-lambda promotion and bringing both D14 kept rows under their nanosecond bounds.
  - Review fixes (rebased onto `main` `c828de60`): unified `MAXIMUM_CAPTURE_DEPTH = 256` and capture predicates between `counts.rs::describe_capture_type` and `layout.rs::capture_records`; extended `check_function_values` to cover `Operand::Move` of lent function values, borrowing closures, and `Projection::Payload`-projected function places; removed dead `VarargList` code in `list_call`, moved deferred `frame_moves` into live `vararg_call` after `varargList` returns, and ordered `copy_operand` / `WrapNullable` to evaluate raising destination addresses before `MOVE_CLOSURE`.

**Step B evaluation (R1 capture lending into frame closures).**

Extending R1 to lend counted captures read from stable places directly into frame closures (so a frame closure capturing a `String` or `class` needs no discard at scope exit) is **deferred to Group 3/4**:
- Under Group 2's language rules, non-escaping closures already use `CaptureMode::Shared` (zero count), durable composition handlers already use `CaptureMode::Pointer` (zero count), and `Described { counts: false }` already satisfies every D14 creation, call, and higher-order row.
- Lending individual captures inside a frame closure while keeping other captures owned would require per-capture ownership metadata in `ClosureTable` and turn `prism_rt_closure_move` into partial-retain promotion for no Group-2 benefit.
- Once Group 3 replaces `CaptureMode::Pointer` with shared captures for classes/states and removes `escaping`, capture lending can be added cleanly as a single differential-tested rule over uniform shared captures.

**Measured — D14 (`function_value_timing`, release, 9 interleaved runs each, load 4.9 -> 4.8, 20% other cores).**

| Row of D14 | Bound | `main` (`4418b922`) | Step 1 | **Step 2 (Task 2.4)** | Status |
|---|---|---|---|---|---|
| 1. Calling a lent function value, over direct call | 6 insns | 1.0 | 3.0 | **1.0 insns (0.02 ns, 0 allocs)** | **met** |
| 2. 1-capture created & left, over loop | 5 insns | 33.0 | 11.0 | **11.0 insns (0.27 ns, 0 allocs)** | MISSED (open Q2: aarch64 materialization) |
| 3. 3-capture created & left, over loop | 7 insns | 39.0 | 15.0 | **15.0 insns (0.62 ns, 0 allocs)** | MISSED (open Q2: aarch64 materialization) |
| 4. Higher-order call w/ capturing lambda | 14 insns | 57.0 | 40.0 | **11.0 insns (0.09 ns, 0 allocs)** | **met** (-72.5% vs Step 1) |
| 5. Higher-order call w/ capture-free lambda | 11 insns | 57.0 | 36.0 | **7.0 insns (0.23 ns, 0 allocs)** | **met** (-80.6% vs Step 1) |
| 6. 1-capture kept, called & released | 4.1 ns | 58.0, 2.52 ns, 0 alloc | 119.1, 3.64 ns, 1 alloc | **137.0 insns, 4.03 ns, 1 alloc** | **met** |
| 7. 3-capture kept, called & released | 5.1 ns | 165.1, 5.01 ns, 1 alloc | 129.0, 3.59 ns, 1 alloc | **149.1 insns, 4.30 ns, 1 alloc** | **met** |

Rows 1, 4, 5, 6, and 7 all meet their bounds (5 of 7 met). Rows 2 and 3 remain unchanged from Step 1 at 11.0 and 15.0 instructions (zero drop, zero allocation, 0.27 ns / 0.62 ns) for the aarch64 constant/address materialization cause documented in open question 2 (bounds untouched). `function_values_cost_to_compile` (200 functions, M instructions/function over empty): 3-stmt function 0.37 M; passing 1-capture lambda 0.93 M; passing capture-free lambda 0.82 M (0.83 in Step 1); keeping 1-capture lambda 1.25 M (1.23); keeping string-capture lambda 1.38 M (1.37); calling a lent function value **0.56 M** (down -31.7% from 0.82 M in Step 1 and -27.3% from 0.77 M on `main`).

**Measured — `app_frame_timing` (full 10-run release suite, quiet machine 19% other cores): 29 of 30 targets met.**

- Counter click: **65,177** insns (-0.43% vs 65,459 record), 2 allocs, 0.003 ms median / 0.007 ms p99.
- Todo toggle: **3,711,264** back-to-back (-0.04% vs 3,712,766) / **3,717,952** paced (+0.14%), 2 allocs, 0.013 ms recomposition median.
- Todo typing: **6,175,321** back-to-back (+0.08% vs 6,170,672) / **6,187,730** paced (+0.28%), 3 allocs, 0.177 ms recomposition median.
- Counter / todo empty clicks: **9,840** (+0.00%) / **1,491,839** (+0.02%), 0 allocs.
- Todo resize: **19,423,548** insns (pre-existing open miss vs 17,814,261 record; **-53,531 insns lighter** than Step 1's 19,477,079 and **-186,580 insns lighter** than `main`'s 19,610,128), 0 allocs.
- First frame: **17.465 ms** cold (bound 25 ms), **5.403 ms** warm (bound 20 ms).

**Measured — `cold_start_timing` (release):** every program improved over Step 1: `todo` **207.4 M** (16.65 ms; down -2.5 M from Step 1's 209.9 M; pre-existing open miss vs 207.0 M bound), `todo-warm` **84.6 M** (4.70 ms), `list` **211.1 M** (16.87 ms, -2.9 M), `map-set` **232.8 M** (19.29 ms, bound 250 M, -2.8 M), `println` **42.6 M** (1.30 ms, bound 45 M).

**Measured — `compile_timing` (release, `PRISM_ASSERT_TIMING=1`):**

- `constructs_compile_at_their_recorded_cost`: **passed** (all 10 constructs within 2%; 9 of 10 lighter than record: `statements` -0.00%, `while-loop` -1.66%, `range-loop` -1.06%, `array-list-loop` -0.81%, `list-loop` -0.84%, `class-list-loop` -0.71%, `string-list-loop` -0.86%, `class-objects` -0.88%, `many-composables` -0.15%, `many-closures` 510,337 vs 509,670 / +0.13%).
- `member_files_cost_per_file`, `programs_of_many_files_compile_in_linear_time`, `the_precompiled_library_loads_in_linear_time`: all **passed**.
- `instances_are_collected_in_linear_time`: linear in instructions (`generic-hook-instances` x4.07, `many-instances` x4.09); 2 pre-existing time-only misses in untouched `inst` stage.
- Six closure shapes at 4,096 (M instructions; zero instruction-growth misses; all `count` stages strictly x3.96–x4.01 per x4 in instructions):

| Shape (4,096) | `main` (`4418b922`) lower / clif | Step 1 lower / clif | **Step 2 lower / clif / count** | Lower vs Step 1 | Lower vs `main` |
|---|---|---|---|---|---|
| `kept-callbacks` | 7,293.2 / 20,059.5 | 5,577.4 / 14,450.8 | **4,225.05 / 13,502.56 / 74.34** | **-24.2%** | **-42.1%** |
| `closures-kept-past-blocks` | 1,797.2 / 5,502.4 | 1,370.7 / 2,823.5 | **926.18 / 2,664.16 / 21.48** | **-32.4%** | **-48.5%** |
| `many-closures` | 486.2 / 1,326.0 | 390.2 / 1,325.2 | **304.72 / 1,214.36 / 5.51** | **-21.9%** | **-37.3%** |
| `composable-lambdas` | 644.9 / 1,985.5 | 571.1 / 1,994.3 | **445.60 / 1,843.21 / 5.70** | **-22.0%** | **-30.9%** |
| `handlers-kept-to-end` | 916.6 / 2,463.6 | 807.9 / 2,438.2 | **616.48 / 2,212.88 / 8.70** | **-23.7%** | **-32.7%** |
| `live-handlers` | 644.1 / 1,498.5 | 467.1 / 1,413.3 | **371.37 / 1,300.59 / 7.20** | **-20.5%** | **-42.4%** |

(Wall-time-only misses in `every_stage_compiles_in_linear_time` were strictly cache-footprint transitions while instruction growth stayed x3.96–x4.17: `borrow` on 4 closure shapes and `library-state-uses`, `mir` on `class-objects`, and `count` on `closures-kept-past-blocks-4096` where instructions were 5.36 M -> 21.48 M = x4.01.)

**Verification (rebased onto `main` `c828de60`).** `openspec validate shared-function-values --strict`, `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (**6,597 passed, 0 failed**, including **4,395** fixtures), all 16 `examples/**/*.prism` checked, formatted, and run headless under `--check-allocations`, `PRISM_COUNTS_SAMPLE=all` (**4,395/4,395 passed**), and `PRISM_INJECT=all` (**4,366/4,366** full pre-rebase sweep + **1,446/1,446** post-rebase sweep over `compose/`, `ui/`, `references/`, `ownership/`, `code-generation/`, `mir/`, and `execution/a-closure-`, 0 leaks, 0 double-frees). Post-rebase `function_value_timing` matched instructions identically (row 6: 137.1 insns / 4.15 ns under load 8.2 vs 137.0 insns / 4.03 ns at load 4.9; row 7: 149.0 insns / 4.36 ns), `constructs_compile_at_their_recorded_cost` passed (all 10 constructs within 2%, `many-closures` +0.02%), and all 6 closure shapes had zero instruction-growth misses.

### Group 3: shared function values, cells, word form, and equality/hash/text (tasks 3.1–3.4)

**What was built (rebased onto `main` `5e427ce4`).**

- **Task 3.1 — Function values are shared (D3, D7):**
  - `Type::Fn` and `Type::Nullable(Type::Fn)` are shared counted values (`is_shared_value()`, `is_counted_reference()`, `is_clone()`, never `Copy`): consuming a place, reading a function-typed property, or calling `.clone()` takes a promoting `Rvalue::Share`; `E5001`, `E4017`, `E4018`, `E5005`, and `E4044` no longer reject function values or function-typed class / data-class properties. Added null-safe `prism_rt_closure_share_at` for struct/generic clone glue and tracked transitive borrowing function locals in `BodyCounts::borrowing_locals`.
  - **Reconciliation Finding 1**: `captures.rs::prepare_kept` now captures `MutableState<T>`, classes, strings, and other shared values by `CaptureMode::Share` in owning/kept closures, keeping `CaptureMode::Pointer` only for legacy remembered structs until Group 7.
  - Indirect calls through fields, cells, elements, or globals (`build/call.rs::callee_needs_share`) retain a temporary share across the call so replacing a `var` callback while it runs (`references/replacing-a-closure-while-it-runs`) stays UAF-free; extended R1 (`counts.rs::lend` and `simply_stable`) to lend that callee temporary when its root and projections are stable (`val` fields of stable locals), keeping zero overhead on immutable callback properties while preserving the share on `var` fields, cells, and elements. Traced `Rvalue::Share` temporaries back to user bindings in `prism-borrowck/src/escapes.rs` for `E5007` labels.
- **Task 3.2 — Shared cells for captured reassigned `var`s (D6):**
  - Added two static 24-byte descriptors in `prism-runtime/src/word.rs` (`SCALAR_CELL_DESCRIPTOR` with `NO_CYCLE_FLAG`; `WORD_CELL_DESCRIPTOR` with `cell_word_drop` and `cell_word_trace`), registered in `link.rs`.
  - Detected local `var`s captured by an owning closure and reassigned anywhere after declaration (`captures.rs`), marked `is_cell: bool` on typed-tree `Local` and MIR `LocalDeclaration` (encoded in `codec.rs`, printed in `dump.rs`), allocated a fresh cell at each declaration via `BuiltinFunction::CellAllocate` (including per loop iteration), lowered reads/writes through `Projection::Deref`, captured cells by share (`CaptureMode::Cell`, identity-compared in D8), marked cell dereferences unstable in `counts.rs::stable_projections`, and narrowed `E4028` to non-word-form written `var`s with help naming `class`.
- **Task 3.3 — Word form for function types (D1):**
  - Included `Type::Fn` and `Type::Nullable(Type::Fn)` in `Type::has_word_form()` / `TypeTable::has_word_form()` (keeping `Rc<Fn>` rejected for carrying loans); `E4048` and `E4002` no longer reject function types.
  - Marked `CoercionKind::Box` as an owning position in `captures.rs`, allowed boxing function values to `Any`/`Any?`/`T` via promoting share, enforced `Rvalue::Box` escape checking in `prism-borrowck/src/escapes.rs` until Group 4 lifts `escaping`, added `f.invoke(...)` / `f?.invoke(...)`, cached canonical function-type fingerprints and display names on closure descriptors (`UnitContext::function_types`), and added `prism_rt_word_is_function` so `is`/`as`/`as?` work on closure words without weakening `TypeDescriptor::matches`'s `CLOSURE_FLAG` short-circuit in `prism_rt_word_equals`.
- **Task 3.4 — Equality, hash, text, and heap-share benchmark (D8, D14):**
  - Added `CAPTURE_FUNCTION = 11` in `prism-object/src/closure.rs` (promote, drop, trace, recursive `FunctionValue::equals`), flipped `CAPTURE_FLOAT` / `CAPTURE_DOUBLE` in `prism-runtime/src/function_value.rs` to Kotlin's boxed equality (`NaN == NaN`, `-0.0 != 0.0`), made `FunctionValue::equals` null-safe, added `prism_rt_function_value_equals_word`, included `CLOSURE_FLAG` in `prism_rt_word_identical` so `===` through `Any` compares closure words by identity, and wired `prism_rt_closure_hash` / `prism_rt_closure_text` onto every closure descriptor.
  - Rejected `===`/`!==` on statically function-typed operands with `E4002` (`IdentityOfValue`, help naming `==`/`!=`), exposed `.toString()`, `.hashCode()`, and `.equals(other: Any?)` directly on function values (and `?.`) via lent `BuiltinFunction::{FunctionText, FunctionHash, FunctionEquals}`, allowed function values in string templates / `println` / `+`, and added an inline `FRAME_BIT` fast path (`BodyLowering::share_function_value`) for promoting shares of heap/static closures.
  - Added D14 benchmark row 8 (`function_value_share_heap.prism` vs `function_value_share_heap_baseline.prism`, bound 0.6 ns, 0 loop allocations) in `crates/prism-cli/tests/function_value_timing.rs`.

**Fixtures added & updated (zero directories deleted):** Added 16 new executable/diagnostic/typed-tree fixtures across `function-values/` (6), `ownership/` (3), `references/` (1), `type-system/` (5), and `typed-tree/` (1), and updated 14 previously-`E4048`/6 previously-`E4028`/function-move/template/identity fixtures to reflect the Group 3 rules (`E5007` on unmarked parameters remains until Group 4).

**Measured — D14 (`function_value_timing`, release, 9 interleaved runs each, load 3.94, 19% other cores).**

| Row of D14 | Bound | Group 2 | **Group 3 (`e7788f51`)** | Status |
|---|---|---|---|---|
| 1. Calling a lent function value, over direct call | 6 insns | 1.0 (0.02 ns) | **1.0 insns (0.04 ns, 0 allocs)** | **met** |
| 2. 1-capture created & left, over loop | 5 insns | 11.0 (0.27 ns) | **11.0 insns (0.29 ns, 0 allocs)** | MISSED (open Q2: aarch64 materialization) |
| 3. 3-capture created & left, over loop | 7 insns | 15.0 (0.62 ns) | **15.0 insns (0.61 ns, 0 allocs)** | MISSED (open Q2: aarch64 materialization) |
| 4. Higher-order call w/ capturing lambda | 14 insns | 11.0 (0.09 ns) | **11.0 insns (0.10 ns, 0 allocs)** | **met** |
| 5. Higher-order call w/ capture-free lambda | 11 insns | 7.0 (0.23 ns) | **7.0 insns (0.29 ns, 0 allocs)** | **met** |
| 6. 1-capture kept, called & released | 4.1 ns | 137.0, 4.03 ns | **137.0 insns, 4.18 ns, 1 alloc** | MISSED (+0.08 ns wall noise; identical 137.0 insns) |
| 7. 3-capture kept, called & released | 5.1 ns | 149.1, 4.30 ns | **149.0 insns, 4.21 ns, 1 alloc** | **met** |
| 8. Sharing & releasing a heap closure, over loop | 0.6 ns | — | **11.0 insns, 2.10 ns, 0 allocs** | MISSED (see note below) |

*Note on row 8 (`share_heap`):* The loop executes **11.0 instructions** per share+release pair (zero calls, zero allocations — literally +1 aarch64 `tbnz` instruction over a class/`Rc` inline pair's 10.0 instructions). On this machine, the existing `share_timing` benchmark (`shares.prism`, hammering one `Rc` header word per iteration) measures **1.92 ns** (vs our **2.10 ns**), because two consecutive load-modify-store pairs on the same 8-byte header address in a tight loop serialize on Apple Silicon's ~4-cycle store-to-load forwarding latency (~8 cycles ≈ 2.0 ns) regardless of instruction count. Bound kept at 0.6 ns per D14.

`function_values_cost_to_compile` (200 functions, M instructions/function over empty): 3-stmt function **0.37 M**; passing 1-capture lambda **0.94 M** (0.93); passing capture-free lambda **0.83 M** (0.82); keeping 1-capture lambda **1.30 M** (1.25; +0.05 M from 3 descriptor relocations + inline `FRAME_BIT` share); keeping string-capture lambda **1.44 M** (1.38); calling a lent function value **0.56 M** (0.56).

**Measured — `app_frame_timing` (release, `PRISM_FRAME_RUNS=1`, quiet machine 19% other cores): 29 of 30 targets met.**

- Counter click: **65,204** insns (-0.39% vs 65,459 record), 2 allocs, 0.003 ms median / 0.004 ms p99.
- Todo toggle: **3,707,482** back-to-back (-0.14% vs 3,712,766; -3,782 lighter than Group 2) / **3,714,392** paced (+0.04%), 2 allocs, 0.013 ms recomposition median.
- Todo typing: **6,175,272** back-to-back (+0.07% vs 6,170,672) / **6,187,557** paced (+0.27%), 3 allocs, 0.175 ms recomposition median.
- Counter / todo empty clicks: **9,842** (+0.02%) / **1,492,228** (+0.05%), 0 allocs.
- Todo resize: **19,412,595** insns (pre-existing open miss vs 17,814,261 record; **-10,953 lighter** than Group 2's 19,423,548), 0 allocs.
- First frame: **16.724 ms** cold (bound 25 ms), **5.134 ms** warm (bound 20 ms).

**Measured — `cold_start_timing` (release):** `todo` **210.1 M** (16.48 ms; pre-existing open miss vs 207.0 M; +2.7 M vs Group 2 reflecting `kotlin-collections` Groups 5–7 on `main` plus the 3 descriptor entries `name`/`hash`/`text`), `todo-warm` **85.3 M** (4.51 ms), `list` **214.5 M** (16.53 ms), `map-set` **236.8 M** (18.41 ms, bound 250 M — met), `println` **42.8 M** (1.32 ms, bound 45 M — met).

**Measured — `compile_timing` (release, `PRISM_ASSERT_TIMING=1`):**

- `constructs_compile_at_their_recorded_cost`: **passed** — all 10 constructs within 2%: `statements` -0.16%, `while-loop` -1.68%, `range-loop` -1.06%, `array-list-loop` +0.19%, `list-loop` +0.15%, `class-list-loop` +0.19%, `string-list-loop` +0.04%, `class-objects` -0.86%, `many-composables` +0.01%, `many-closures` **511,943** vs 509,670 (**+0.45%**).
- `member_files_cost_per_file`, `programs_of_many_files_compile_in_linear_time`, `the_precompiled_library_loads_in_linear_time`: all **passed**.
- **Zero instruction-growth misses** across all 125+ shapes in `every_stage_compiles_in_linear_time` and `instances_are_collected_in_linear_time` (all 46 misses were wall-time-only cache-footprint transitions while instruction growth stayed x4.0–x4.1 per x4).
- Six closure shapes at 4,096 (M instructions):
  - `many-closures-4096`: lower **313.67** / clif **1,213.93** / count **7.22** (clif -0.04% vs Group 2; lower +2.9% from 3 descriptor entries).
  - `composable-lambdas-4096`: lower **454.64** / clif **1,843.35** / count **7.60** (clif +0.01%).
  - `kept-callbacks-4096`: lower **4,582.43** / clif **14,564.24** / count **107.08** (+8.5% lower / +7.9% clif vs Group 2 from inline `FRAME_BIT` share blocks across 16,384 closures; still -37.2% lower / -27.4% clif vs pre-Group-2 `main`).
  - `closures-kept-past-blocks-4096`: lower **932.33** / clif **2,661.49** / count **25.43** (clif -0.10%).
  - `handlers-kept-to-end-4096`: lower **633.24** / clif **2,213.32** / count **12.48** (clif +0.02%).
  - `live-handlers-4096`: lower **380.83** / clif **1,299.71** / count **9.65** (clif -0.07%).

**Verification (`e7788f51` on `sfv-group3-rules-cells-word-eq`, rebased onto `main` `5e427ce4`).** `openspec validate shared-function-values --strict`, `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (**6,652 passed, 0 failed, 44 ignored**, including **4,442** fixtures and all 4 meta-tests: `fixture_names_match_spec_scenarios`, `fixture_codes_match_the_diagnostics_catalog`, `fixture_typed_trees_are_well_formed`, `fixture_counted_mir_is_balanced`), all 16 `examples/**/*.prism` formatted, checked, and runnable apps run `--headless --check-allocations`, and `PRISM_COUNTS_SAMPLE=all PRISM_INJECT=all` sweeps passed **2,774/2,774** across all 12 touched fixture directories (`function-values/`, `ownership/`, `references/`, `classes/`, `collections/`, `execution/`, `type-system/`, `compose/`, `ui/`, `typed-tree/`, `vararg-parameters/`, `generics/`) plus **905/905** re-verified post-`e7788f51` over `function-values/`, `references/`, `classes/`, and `ownership/`.

**Adversarial review fixes (`10029977`):**
1. Generalized `callee_needs_share` to retain any `Projection::Deref`/`Field`/`Index` indirect callee (`&F`, `&mut F`, `&mut F?`, returned `&F`, cells, fields) and tracked non-escaping `callee_hold_locals` in `BodyCounts` (both `all` and `naive` modes) so `lower.rs` retains them with `promote = false` (keeping heap closures alive across mid-call replacement/unwinding while never promoting or tripping `BORROWING_FLAG` on frame/borrowing closures behind `&F`).
2. Preserved written `Type::Fn` through `lower_tested`, recorded written types on function-reference/variant adapters, unboxed written-class function casts via temporary, added `FingerprintTable::function_type_fingerprint` (distinct interface/class identities with erased generic arguments, accurate `toString()`), and recursively rejected erased non-star arguments and type parameters inside tested/cast `Type::Fn` in `words.rs::tested_arguments` (`E4039`).
3. Fixed `glue.rs::lower_environment_function` to compare `Nullable(Rc(_))` and array captures by pointer identity (never invoking user `equals`), function captures via null-safe `prism_rt_function_value_equals`, and float/double/nullable-float captures with `Comparison::with_boxed_floats()` (`NaN == NaN`, `-0.0 != 0.0`).
4. Synced `conflicts.rs` `object_holder` gate with `borrows.rs`/`places.rs` (`has_classes() || any(is_cell)`), aligned `record_operand_moved` in `place.rs`, and added 6 regression fixtures. Re-verified at `10029977`: `cargo test --workspace` **6,658 passed, 0 failed, 44 ignored** (**4,448** fixtures, all 4 meta-tests passing), `PRISM_COUNTS_SAMPLE=all PRISM_INJECT=all` **1,572/1,572** across `function-values/`, `ownership/`, `references/`, `classes/`, `type-system/`, `function_value_timing` instruction counts unchanged (1.0 / 11.0 / 15.0 / 11.0 / 7.0 / 137.2 / 149.1 / 11.0), `constructs_compile_at_their_recorded_cost` passed (`many-closures` 512,224 / +0.50%), and all 6 closure shapes had zero instruction-growth misses.

**Re-review fixes:**
1. Made `TypeFingerprints::erased_function_type` variance-aware (flipping variance in `Type::Fn` parameter/receiver positions): covariant return positions still erase generic class/interface arguments (`() -> List<String>` matches `is () -> List<*>`), while contravariant parameter positions keep concrete arguments distinct from `*` so `(MutableState<Int>) -> Unit`, `(List<String>) -> Int`, and `(Box<String>) -> Int` never falsely match `is (...<*>) -> ...`, while actual star-projected closures `(List<*>) -> Int` / `(Box<*>) -> Int` still match.
2. Made `prism_mir::counts::callee_hold_function_locals` `pub` and populated `counts.callee_hold_locals` in `BodyLowering::lower` for `MirPhase::Counted` files (matching `closure_locals` and `borrowing_locals`), so `callRef(&borrowFn)` lowered via `count_file` never promotes borrowing or frame closures (`counted_mir_callee_hold_does_not_promote_borrowing_closure` in both `Mode::all()` and `Mode::naive()`).
3. Bypassed `Comparison::part`'s `#equals(T)` fallback when `self.boxed_floats` is set so large `Copy` structs (>32 fields) captured by closures keep D8 boxed float equality (`NaN == NaN`, `-0.0 != 0.0`).
4. Recorded `WrittenOf::Closure` in `prism-typed-tree/src/classes.rs` for closures/adapters mentioning function type parameters and substituted closure `written_signature[0]` in `prism-mir/src/instantiate.rs` via `substitute_written_closure_type`: non-erased arguments (`Int`, non-generic classes, concrete `Box`) substitute normally, while any argument containing `Type::Any` (which may have been lowered from an interface such as `Foo -> Any` or `List<String> -> Any`) leaves the `Type::Parameter` un-substituted. Because `is`/`as` rejects non-star type parameters (`E4039`), a closure built inside a monomorphized generic function (`wrap<Foo>`, `makeGetter<(Foo) -> Int>`) never falsely matches `is (Any) -> ...` or any unrelated interface; Group 8 / `generic-functions-once` (D-009) can refine this further if reified generic function types are ever added.

### Group 4 — `inline`, `noinline`, `crossinline`, D4 check, D5 lambda kind, and library marking (2026-11-29)

- **Group-3 review polish (`9d87e586`):** Excluded `Copy` structs with `operator fun equals` from capture-record flattening in `layout.rs::capture_records` and `counts.rs::describe_capture_type`, and made `BigFloatBox` genuinely `: Copy` captured whole in `function-values/the-same-lambda-made-twice--generated-environment` so `INLINE_BUDGET` bypass + boxed float equality (`NaN == NaN`, `-0.0 != 0.0`) is exercised end to end.
- **Task 4.1 (`ba49ed43`):** Parsed `inline` on top-level, extension, class, and private interface member functions (rejecting `open`/`abstract`/`override`/non-private interface `inline`, `noinline`/`crossinline` outside an `inline fun`'s function parameters, and `reified` with `E2001`), formatted them in Kotlin's canonical order in `prism-formatter`, recorded `is_inline` and `noinline`/`crossinline` in `prism-abi` + `abi_hash` + `prism abi`, and bumped cache/image format versions (`FORMAT_VERSION = 17`, `IMAGE_FORMAT_VERSION = 4`).
- **Tasks 4.2 & 4.3 (`c9b2091d`):**
  - Replaced unmarked-parameter escape analysis in `prism-borrowck/src/escapes.rs` with `check_inline_parameters` (O(|locals|) early skip when a body has no inline parameters; exhaustive two-pass origin + sink check rejecting stores, local bindings, returns, non-inline/`noinline`/`crossinline`/generic/`Any`/vararg calls, nested borrowing/owning lambdas, object expressions, conditionals/elvis, equality, and dead bare reads with `E5007` `"illegal usage of inline parameter '<name>'"` and help naming `noinline`, while allowing direct calls, nullable checks / `f?.invoke()`, and direct forwarding to another inline parameter).
  - Replaced the Tarjan SCC / `Scope` / `Extent` escape graph in `prism-typechecker/src/captures.rs` with D5's single-lookup position rule (`Call.inline_parameters` via a zero-alloc `InlineParameters` bitmask): a lambda borrows iff written directly as the argument of an inline parameter, and owns everywhere else (`E4037` `OwningLambdaCapturesReference` when an owning lambda captures `&T`/`&mut T`, with help naming `class`; non-borrowing composable lambdas inside `durability.is_some()` bodies stay bridged through `prepare_kept`/`decide_kept` until Groups 5 & 7 remove `&F` and `CaptureMode::Pointer`).
  - Propagated `is_inline_parameter` and `Call.inline_parameters` through MIR, codec, `prism-compose-transform` (`is_skippable` excludes inline parameters), `counts.rs` (`borrowing_function_locals`, `check_function_values`), and `codegen` (borrowing closures carry `closure::BORROWING` and `FRAME_BIT`; runtime promotion fatally rejects them).
  - Updated `openspec/specs/diagnostics/spec.md` catalog rows for `E2001`, `E4037`, and `E5007`.
- **Task 4.4 (`bc29c59e`):** Marked higher-order operators in `library/prism/collections/` (30 files, with `crossinline selector` on `sortBy`/`sortByDescending`/`sortedBy`/`sortedByDescending` and `inline` on `sortWords`/`mergeSort`/`insertionSort`), `library/prism/text/is_blank.prism` (`ifEmpty`, `ifBlank`), `library/prism/compose/runtime/{remember,key}.prism`, `library/prism/composer.prism` (`rememberInt`), `library/prism/compose/ui/measure_scope.prism` (`MeasureScope.layout`), and `library/prism/compose/ui/node.prism` (`@ExplicitGroupsComposable` `Node`/`LeafNode`/`LayoutNode`/`ToolkitLayoutNode`/`ToolkitLeafLayoutNode`). Kept `Column`, `Row`, `Box`, `Layout`, `Button`, `Surface`, `runApp`, `composition`, and `setContent` non-inline and listed all four Compose-`inline` kept-content composables (`Column`, `Row`, `Box`, `Layout`) with reasons in `specs/ui/spec.md`.
- **Task 4.5 & bugs caught by new fixtures:**
  - Updated all 15 `references/a-callback-parameter-kept-by-the-composition-rejected*` fixtures (all 15 now run with status 0 and 0 leaks under `--check-allocations`), Bucket 1/2/3/4 fixtures, and added 16 new Group-4 fixtures across `syntax/`, `function-values/`, and `references/` plus `inline_forwarding_and_nullable_allocates_nothing`.
  - Fixed two real compiler bugs exposed by the new fixtures: (1) `prism-borrowck/src/captures.rs` now treats cell captures (`is_cell == true`) as `CaptureMode::Shared` so a borrowing closure mutating a cell variable (`step = { count += 5 }`) does not falsely conflict with an owning closure sharing the same cell (`saved = { count }`) in the same call; (2) `prism-mir/src/counts.rs::classify_closure_locals` now sets `MUTABLY_BORROWED` when a local is mutably captured (`Capture::Borrowed` with `CaptureMode::Mutable`) by a closure — preventing a `var kept: () -> Unit = {}` overwritten inside a borrowing closure from being misclassified as `FrameClosureKind::Static` (`lent`) and leaking — and `verify_counted` now checks that no `lent` local is mutably borrowed or mutably captured.

**Measured — `function_value_timing` (release, `PRISM_ASSERT_TIMING=1`, 10% other cores):**
- `function_values_cost_to_compile` (**passed**): 3-stmt **0.37 M**; 1-capture passed **0.94 M**; capture-free passed **0.83 M**; 1-capture kept **1.29 M** (-0.01 M vs Group 3); string-capture kept **1.43 M** (-0.01 M vs Group 3); calling lent **0.56 M**.
- `function_values_meet_their_bounds` (**5 of 8 rows met**): row 1 **1.0 insns (0.03 ns)** met; row 2 **11.0 insns (0.32 ns, 0 allocs)** MISSED (pre-existing open Q2; +1 insn over Group 3 because non-inline `ignore` now builds a described owning frame closure copying `Int` rather than borrowing `&Int`); row 3 **16.0 insns (0.74 ns, 0 allocs)** MISSED (same); row 4 **10.0 insns (0.07 ns, 0 allocs)** met (-1 insn vs Group 3); row 5 **7.0 insns (0.27 ns, 0 allocs)** met; row 6 **137.1 insns (4.06 ns, 1 alloc)** met; row 7 **149.1 insns (4.20 ns, 1 alloc)** met; row 8 **11.0 insns (1.97 ns, 0 allocs)** MISSED (pre-existing Apple Silicon store-forwarding latency on tight same-word header loop).

**Measured — `app_frame_timing` (release, full 10 runs, quiet machine 15% other cores): 28 of 30 targets met.**
- Counter click: **65,952** insns (+0.75% vs 65,459 record — met), **3 allocs** vs 2 recorded (**MISSED**: `Button` is now non-inline per Task 4.4, so `Button { Text("Count: ${counter.count.value}") }` is an owning closure captured by `SurfaceBox`/`Row` inside `Button` and promoted +1 time per click; Group 5 Tasks 5.1–5.2 memoize and skip it), 0.003 ms median / 0.007 ms p99.
- Todo toggle: **3,708,082** back-to-back (-0.13% vs record — met) / **3,716,478** paced (+0.10% — met), **2 allocs** (met), 0.013 ms recomposition median.
- Todo typing: **6,193,344** back-to-back (+0.37% — met) / **6,258,202** paced (+1.42% — met), **3 allocs** (met), 0.172 ms recomposition median.
- Counter / todo empty clicks: **9,842** (+0.02%) / **1,492,112** (+0.04%), **0 allocs** (met).
- Todo resize: **19,418,976** insns (pre-existing Group-2 open miss vs 17,814,261 record; +0.03% vs Group 3's 19,412,595), **0 allocs** (met), 1.124 ms p99 (bound 4 ms — met).
- First frame: **16.705 ms** cold (bound 25 ms — met), **5.165 ms** warm (bound 20 ms — met).

**Measured — `cold_start_timing` (release, `PRISM_ASSERT_TIMING=1`):**
- `todo` **211.1 M** (16.57 ms; pre-existing open miss vs 207.0 M bound, +1.0 M / +0.48% vs Group 3's 210.1 M because `Column`/`Row`/`Box`/`Button` content lambdas are now owning closures per Task 4.4), `todo-warm` **85.9 M** (5.13 ms), `list` **215.4 M** (16.50 ms), `map-set` **238.5 M** (18.47 ms, bound 250.0 M — met), `println` **42.9 M** (1.51 ms, bound 45.0 M — met).

**Measured — `compile_timing` (release, `PRISM_ASSERT_TIMING=1`):**
- **Zero instruction-growth misses** across all shapes in `every_stage_compiles_in_linear_time` and `instances_are_collected_in_linear_time` (every miss was wall-clock jitter under 7–54% background load; instructions grew strictly linearly ~x3.98–x4.05 per x4, e.g., `many-closures` borrow x3.98, `closures-kept-past-blocks` borrow x4.02 / count x4.00, `handlers-kept-to-end` borrow x4.00, `kept-callbacks` borrow x4.00).
- `member_files_cost_per_file` (80,237 insns vs 300,000 bound), `programs_of_many_files_compile_in_linear_time`, and `the_precompiled_library_loads_in_linear_time` all **passed**.
- `constructs_compile_at_their_recorded_cost`: 9 of 10 constructs within 2% (`list-loop` -0.02%, `class-list-loop` -0.01%, `string-list-loop` -0.17%, `class-objects` -1.06%, `many-composables` +0.24%); **`many-closures`** moved from **509,670** to **611,681** insns/item (+20.02%) because `compile_timing.rs::many_closures` declares `fun run(f: () -> Unit)` without `inline`, so under D5 all `n` lambdas now compile as owning closures sharing a `Cell<Int>` for `total` instead of borrowing closures (record left untouched per rules; Group 7/9 can decide whether `many_closures` adds `inline` or updates its baseline).
- Closure shapes at 4,096 (M instructions): `many-closures-4096` lower **432.53** / clif **1,368.81** / count **14.26**; `composable-lambdas-4096` lower **481.22** / clif **1,818.04** (-1.37% vs Group 3) / count **8.82**; `kept-callbacks-4096` lower **4,831.81** / clif **15,507.82** / count **123.06**; `closures-kept-past-blocks-4096` lower **990.15** / clif **2,719.50** / count **33.21**; `handlers-kept-to-end-4096` lower **714.91** / clif **2,327.02** / count **20.55**.

**Verification (`sfv-group4-inline` off `070f911c`).** `openspec validate shared-function-values --strict`, `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `prism fmt --check library/ examples/`, `cargo test --workspace` (**6,679 passed, 0 failed, 44 ignored** across 149 test binaries, including **4,467** fixtures, all `fixture_` meta-tests, and `callback_parameter_programs`), and `PRISM_INJECT=all PRISM_COUNTS_SAMPLE=all` sweeps (**1,465/1,465** passed across `function-values/`, `references/`, `syntax/inline-noinline-crossinline`, `typed-tree/`, `collections/`, `ownership/`, `compose/`, `ui/`).

### Group 5 — Compose memoized lambdas, keepable callbacks, owning handlers, and Jetpack Compose signatures (2026-12-01)

- **Task 5.1 (`ecf63871`):** Memoized capturing owning lambdas written directly as arguments of composable calls or `Modifier` calls (`prism/compose/ui/modifier::Modifier`, peeling `WrapNullable`/`Subtype`/`Box`, skipping 0-capture static lambdas, inline/borrowing lambdas, and `@ExplicitGroupsComposable` bodies) in `prism-mir/src/build/{call,groups}.rs`, `prism-mir/src/counts.rs` (`FrameClosureKind::Kept`), `prism-codegen/src/lower.rs`, `prism-runtime/src/function_value.rs` (`described_equal_without_user_code`, `has_drop`), and `prism-compose/src/composer.rs` (single-borrow fast path in `keep_value` when no capture is itself a function, skipping no-op `discard()` when `drop.is_none()`, always dropping outside `with_state`). Added D14 memoized-lambda rows 9–10 (`function_value_memoized_{baseline,1,3}.prism`) to `function_value_timing.rs`.
- **Task 5.2 (`0dde0bb3`):** Marked function types (`Type::Fn`, nullable and non-nullable, including `@Composable () -> Unit`) keepable by share in `prism-compose-transform/src/stability.rs`, retained them in `lower.rs::Operation::KeptParameter`, and compared them by word then D8 structural equality (`FUNCTION_VALUE_EQUALS`) in `glue.rs::equality`.
- **Task 5.3 (`18dd250b`):** Updated `prism-compose/src/{handlers,composer,composition,thread}.rs` and `prism-ui/src/{handlers,setters,app,thread}.rs` so every handler registration and queued `SideEffect` owns a promoting share of its `FunctionValue` (never in a frame), matches unchanged handlers by word (`a == b`, 0 retain/alloc on hit), handles `Modifier.clickable`/`toggleable`/`layout` created outside a composition pass while `runApp` runs via `app_handlers`, and releases every function share outside `with_state` on replacement, error unwind, or disposal.
- **Task 5.4 (`51e51767`):** Switched `prism_compose_side_effect`, `prism_ui_register_*`, and `prism_ui_run_app`'s `elementMeasurer`/`listMaker` to direct lent `Type::Fn` arguments (`*mut u8`, `external_lent_argument` + `may_lend_arguments` in `counts.rs`), removed `@Keeper` from `Modifier`, and aligned `library/prism/compose/` (`Button`, `Checkbox` with nullable `onCheckedChange: ((Bool) -> Unit)?`, `TextField`, `BasicTextField`, `clickable`, `toggleable`, `Layout`, `Modifier.layout`, `SideEffect`, plus `noinline measurePolicy` on internal inline `LayoutNode`/`ToolkitLayoutNode`/`ToolkitLeafLayoutNode`) with Jetpack Compose (`prism abi` of `material3` and `foundation` has zero `&F` or `escaping`; remaining deviations documented in `specs/ui/spec.md`). Updated `examples/apps/{counter,todo}` (`CounterModel` and `TodoList` as `class`es, plain callback parameters in `screen.prism`).
- **Task 5.5 (`372296a5`):** Upgraded `callback_parameter_programs.rs` to assert all 195 generated `() -> Unit` cases run to exact expected output under `--check-allocations` (194 exit 0 with exact stdout; `called-in-body__state__plain` raises `state written during composition` cleanly with exit 101 and 0 leaks), verified all 15 `references/a-callback-parameter-kept-by-the-composition-rejected*` fixtures with exact output snapshots, upgraded `ui/a-modifier-stored-past-its-callbacks-rejected`, `ui/a-modifier-kept-past-the-handler-a-handler-made`, and `ui/a-remembered-modifier-kept-past-its-parent-s-handler` to executable `--check-allocations` headless apps, and added executable fixtures covering all Group-5 scenarios (`compose/`, `ui/`, `function-values/`, including `NaN`/`-0.0`/`var`-cell memoization, branched `Modifier.clickable`, and nullable `Checkbox`).

**Example app recomposition counts — before vs after Group 5 (Task 5.2):**

| App & interaction | Before Group 5 (`86a38ef5`) | After Group 5 |
|---|---|---|
| `counter`: initial + 2× click `+` + click `Reset` | `Counter` ran **1** initial, **1** on every click (4 runs total) | `Counter` ran **1** initial, **0** on every click (`Column` & `Button`'s `Row` recompose alone) |
| `todo` (1,000 items): type one character | `TodoScreen` ran **1**, `TodoRow` skipped **1000**, `FilterRow` skipped **1**, `LeftCount` skipped **1** | **0** workspace composables ran or skipped (`Row` around `TextField` recomposes alone; 0 iterations over 1,000 rows) |
| `todo` (1,000 items): toggle one item | `TodoRow` ran **1**, `LeftCount` ran **1** | `LeftCount` ran **1**, `TodoRow` ran **0** (`TodoRow`'s inner `Row` recomposes alone) |
| `todo` (1,000 items): add session (type -> add -> type) | type1: `TodoScreen` 2, `TodoRow` 1000/1000; add: `TodoScreen` 1, `TodoRow` 1/1000, `LeftCount` 1; type2: `TodoScreen` 1, `TodoRow` 0/1001 | type1: initial only (`TodoScreen` 1, `TodoRow` 1000/0); add: `TodoScreen` 0, `TodoRow` 1/1000, `LeftCount` 1; type2: **0** workspace composables |

**Measured — `function_value_timing` (release, `PRISM_ASSERT_TIMING=1`, 9 interleaved runs, 9% other cores):**
- `function_values_cost_to_compile` (**passed**): 3-stmt **0.37 M**; 1-capture passed **0.94 M**; capture-free passed **0.83 M**; 1-capture kept **1.29 M**; string-capture kept **1.43 M**; calling lent **0.56 M** (all flat vs Group 4).
- `function_values_meet_their_bounds` (**5 of 10 rows met**): rows 1–8 match Group 4 (`1.0` met / `11.0` MISSED / `16.0` MISSED / `10.0` met / `7.0` met / `137.1, 4.04 ns` met / `149.1, 4.10 ns` met / `11.0, 2.08 ns` MISSED); new D14 memoized rows:
  - Row 9 (1-capture kept lambda unchanged, over baseline): **235.2 instructions**, 8.85 ns, **0.0 allocations** (bound 18 instructions — **MISSED**; 0 steady-state allocations met; cost is the Rust FFI call through `prism_compose_keep_value`, TLS `with_state`, `Composer::check`, `Slot::Typed` lookup, and capture-table loop, whereas D14's `12 + 6n` assumed an inline check).
  - Row 10 (3-capture kept lambda unchanged, over baseline): **297.3 instructions**, 10.88 ns, **0.0 allocations** (bound 30 instructions — **MISSED**, same cause: ~204 fixed FFI/slot instructions + ~31 per capture).

**Measured — `app_frame_timing` (release, full 10 runs, quiet machine 17% other cores): 26 of 30 targets met (3 LIGHTER improvements, 1 pre-existing open miss; ALL 8 allocation records & ALL 14 latency/stability budgets met):**
- Counter click: **49,317** insns (**-24.66% LIGHTER** vs 65,459 record; 0.002 ms median / 0.004 ms p99), **2 allocs** (met — Group 4's temporary +1 allocation regression is completely eliminated!).
- Todo typing (1,000 items): **1,890,733** insns back-to-back (**-69.36% LIGHTER**, **3.26× faster** than 6,170,672 record; recomposition median **0.001 ms**, p99 P-core 0.185 ms) / **1,907,762** paced (**-69.08% LIGHTER**), **3 allocs** (met).
- Todo toggle (1,000 items): **3,695,383** back-to-back (-0.47% vs 3,712,766 — met; recomposition median 0.012 ms) / **3,716,434** paced (+0.10% — met), **2 allocs** (met).
- Counter / todo empty clicks: **9,840** (+0.00% — met) / **1,492,882** (+0.09% — met), **0 allocs** (met).
- Todo resize: **19,171,005** insns (pre-existing Group-2 open miss vs 17,814,261 record, **-247,971 lighter** than Group 4's 19,418,976), **0 allocs** (met), 1.126 ms p99 (bound 4 ms — met).
- First frame: **18.174 ms** cold (bound 25 ms — met), **5.627 ms** warm (bound 20 ms — met).

**Measured — `cold_start_timing` (release, `PRISM_ASSERT_TIMING=1`):**
- `todo` **222.0 M** (17.00 ms; pre-existing open miss vs 207.0 M bound, +10.9 M vs Group 4's 211.1 M), `todo-warm` **88.3 M** (5.15 ms), `list` **224.0 M** (18.10 ms, +8.6 M vs Group 4), `map-set` **247.1 M** (19.60 ms, bound 250.0 M — **met**), `println` **42.9 M** (1.15 ms, bound 45.0 M — **met**, +0.0 M vs Group 4). All three todo-based cold-start programs (`todo`, `list`, `map-set`) rose by ~9–11 M instructions because `TodoList` moved from `struct` to `class` (class tables/descriptor) and `TodoScreen`/`FilterRow`/`TodoRow`/`LeftCount` gained skippable restart scopes and D10 memoized `keep_value` lambdas (paying ~10 M once at cold compile to save >4.2 M instructions on every single typing frame).

**Measured — `compile_timing` (release, `PRISM_ASSERT_TIMING=1`):**
- **Zero instruction-growth misses** across all 127 shapes in `every_stage_compiles_in_linear_time` and `instances_are_collected_in_linear_time` (all misses were wall-clock-only cache-footprint transitions while instructions grew strictly linearly ~x4.0–x4.1 per x4).
- `library_imports_cost_per_file`, `member_files_cost_per_file` (80,409 insns vs 300,000 bound), `programs_of_many_files_compile_in_linear_time`, and `the_precompiled_library_loads_in_linear_time` all **passed**.
- `constructs_compile_at_their_recorded_cost`: 9 of 10 constructs within 2% (`statements` -0.09%, `while-loop` -1.67%, `range-loop` -1.16%, `array-list-loop` -0.05%, `list-loop` -0.06%, `class-list-loop` -0.02%, `string-list-loop` -0.10%, `class-objects` -1.01%, `many-composables` +0.29%); pre-existing Group-4 `many-closures` at **611,311** vs 509,670 (-370 insns vs Group 4's 611,681).
- Six closure shapes at 4,096 (M instructions): `many-closures-4096` lower **433.31** / clif **1,369.41** / count **14.29** (flat vs Group 4); `composable-lambdas-4096` lower **547.64** / clif **1,968.71** / compose **218.27** (+13.8% lower / +8.3% clif vs Group 4 because composable-content composables are now `skippable` with keep/skip/restart blocks; still -0.8% clif vs pre-Group-2 `main`); `kept-callbacks-4096` lower **4,786.55** (-0.94% lighter vs Group 4) / clif **15,272.72** (-1.52% lighter vs Group 4) / count **127.13**; `closures-kept-past-blocks-4096` lower **991.24** / clif **2,721.19** / count **33.34**; `handlers-kept-to-end-4096` lower **715.33** / clif **2,328.65** / count **20.57**; `live-handlers-4096` lower **421.22** / clif **1,263.15** / count **9.98**.

**Verification (`sfv-group5-compose` off `86a38ef5`).** `openspec validate shared-function-values --strict`, `cargo fmt --all -- --check`, `prism fmt --check library/ examples/`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (**6,748 passed, 0 failed, 44 ignored** across 149 test targets, including **4,525** fixtures, all 7 `fixture_` meta-tests, **30** `library_tests`, **13** `precompiled_library_tests`, and **195/195** generated `callback_parameter_programs`), and `PRISM_INJECT=all PRISM_COUNTS_SAMPLE=all` sweeps (**443/443** passed: `compose/` 260/260, `ui/` 149/149, `function-values/` 19/19, `references/a-callback-parameter-kept-by-the-composition-rejected*` 15/15).

#### Group 5 adversarial review fixes (rebased onto `d6bc5214`)

- **Fix #2 — `remember` of function values (`8f3e0cbd`):** `prism-typechecker/src/checker/compose.rs::infer_remember` now returns an owned share `T` directly for `Type::Fn` and `Nullable(Type::Fn)` (matching `Copy` values and `Class` shares), eliminating `E4017` when passing remembered callbacks to `Button`, `Modifier.clickable`, or any `() -> T` parameter. Added regression fixture `compose/remembered-value-survives-recomposition--function-value`.
- **Fix #1 & Minor #1 — `Modifier` as a shared `data class` owning callbacks directly (`339a2c47`, `ef058c0f`):**
  - Replaced `Copy struct Modifier` + `HandlerId`-based callback registration with `public data class Modifier internal constructor(internal val count: Int, internal val head: ModifierElement, internal val callback: Any?, internal val previous: Modifier?)` paired with companion `public val Modifier` (extending companion-value coexistence in `prism-typechecker` to non-object classes without `companion object`). Each `clickable`, `toggleable`, and `Modifier.layout` node directly owns a counted share of its callback function value; deleted `prism_ui_register_{click,toggle,layout_modifier}` and `state.app_handlers`. This eliminates both the `stale modifier handler` crash on stored/remembered modifiers across branch leaves or recomposed captures and the unbounded `app_handlers` leak when modifiers are overwritten outside a composition pass.
  - `prism-ui` nodes retain the `Modifier` object directly (1-word `node.modifier_object == word` fast path in `set_modifier_object`, `prism_ui_set_modifier` receiving `Modifier` lent via `counts.rs`), `Action::{Click,Toggle}` and `StepCall` hold `RetainedFunction` RAII shares across invocation, and `register_in_app_pass` enforces `app.composition == active` (Minor #1).
  - `prism-compose` added zero-allocation in-place replacement for 8-byte kept parameter slots (`store_kept` + `Release::ReplacedWord`) and `Applier::release_flush()` so `UiApplier` flushes dropped modifiers/callbacks during `releasing_pass` (preventing spurious re-invalidation when a removed node drops a `MutableState`). `TextField` (`FramedModifierCache`), `Checkbox` (`CheckboxModifierCache`), `Button` (`buttonContentModifier`), and `examples/apps/todo/screen.prism` keep steady-state `Modifier` allocations at zero.
  - Updated `specs/ui/spec.md`, restored verbatim `val saved = remember { mutableStateOf(Modifier) }` (removing `SavedModifier`), verified `ModifierObjectMirror` layout against `dump-layout` in `library_tests.rs`, and added all 4 executable `--check-allocations` regression fixtures (`--remembered-across-branch-leave`, `--layout-across-branch-leave`, `--recomposed-capture`, `--overwritten-drops-before-exit`).

**Refreshed measurements (release, `PRISM_ASSERT_TIMING=1`, post-rebase onto `d6bc5214`):**
- **`app_frame_timing` (full 10 runs, quiet machine 14% other cores): 26 of 30 targets met (ALL 8/8 allocation records met in every run: 2 / 2 / 3 / 0; ALL 14/14 latency & stability budgets met):**
  - Counter click: **45,743** insns (**-30.12% LIGHTER** vs 65,459 record — further improved from 49,317!), **2 allocs** (met), 0.002 ms median / 0.007 ms p99.
  - Todo typing (1,000 items): **1,888,186** back-to-back (**-69.40% LIGHTER** vs 6,170,672) / **1,907,157** paced (**-69.09% LIGHTER**), **3 allocs** (met), 0.001 ms recomposition median / 0.195 ms P-core p99.
  - Todo toggle (1,000 items): **3,689,402** back-to-back (-0.63% — met) / **3,716,933** paced (+0.11% — met), **2 allocs** (met), 0.011 ms recomposition median / 0.323 ms P-core p99.
  - Counter / todo empty clicks: **9,828** (-0.12% — met) / **1,492,717** (+0.08% — met), **0 allocs** (met).
  - Todo resize: **19,192,550** insns (+7.74% vs 17,814,261 — pre-existing Group-2 open miss), **0 allocs** (met), 1.159 ms p99 (bound 4 ms — met).
  - First frame: **18.334 ms** cold (bound 25 ms — met), **5.857 ms** warm (bound 20 ms — met).
- **`function_value_timing` (9 interleaved runs, 9% other cores):** `function_values_cost_to_compile` **passed** (0.38 M / 0.95 M / 0.84 M / 1.30 M / 1.44 M / 0.56 M); `function_values_meet_their_bounds` 5/10 met (rows 9–10 unchanged: **235.2** / **297.2** insns, **0.0 allocations**).
- **`cold_start_timing`:** `todo` **226.3 M** (17.68 ms; vs 207.0 M bound), `todo-warm` **90.7 M** (5.34 ms), `list` **228.1 M** (17.48 ms), `map-set` **250.9 M** (19.73 ms; +0.36% over 250.0 M bound after `exceptions-surface` rebase + `data class Modifier`), `println` **43.2 M** (1.16 ms; under 45.0 M bound — met).
- **`compile_timing`:** **Zero instruction-growth misses** across all 128 shapes in `every_stage_compiles_in_linear_time` and `instances_are_collected_in_linear_time` (all flagged misses were wall-clock time jitter only); `library_imports_cost_per_file`, `member_files_cost_per_file` (80,415 insns vs 300,000 bound), `programs_of_many_files_compile_in_linear_time`, and `the_precompiled_library_loads_in_linear_time` all **passed**; `constructs_compile_at_their_recorded_cost` 9/10 within 2% (`many-composables` +0.86%, `class-objects` -0.66%), pre-existing Group-4 `many-closures` at **615,249** vs 509,670 (+20.72%).

**Final verification (`sfv-group5-compose` rebased onto `d6bc5214`).** `openspec validate shared-function-values --strict`, `cargo fmt --all -- --check`, `prism fmt --check library/ examples/`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (**6,817 passed, 0 failed** across all test binaries, including **4,582** fixtures, all 7 `fixture_` meta-tests, **32** `library_tests`, **13** `precompiled_library_tests`, all `example_app_sessions`, and **195/195** generated `callback_parameter_programs`), and `PRISM_INJECT=all PRISM_COUNTS_SAMPLE=all` sweeps (**452/452** passed: `ui/` 153/153, `compose/` 265/265, `function-values/` 19/19, `references/a-callback-parameter-kept-by-the-composition-rejected*` 15/15).

### Group 6 — Part closures (D11 / D-024, 2026-12-01)

- **Task 6.1 (`1b8617f2`):** Implemented part closures end-to-end across `prism-object`, `prism-runtime`, `prism-typed-tree`, `prism-typechecker`, `prism-mir`, `prism-codegen`, `prism-pipeline`, and `prism-cli`:
  - Bumped `OBJECT_LAYOUT_VERSION` to 7 (`FORMAT_VERSION = 19`, `IMAGE_FORMAT_VERSION = 6`), keeping `STATIC_COUNT_WORD` and `FRAME_COUNT_WORD` unchanged, and added `PART_FLAG = 1 << 9` (adjacent to `FRAME_BIT = 1 << 8`), `PART_BIT = 1 << 63`, `closure::PART`, and `closure::CAPTURE_PART_OWNER` (capture 0 at offset 0).
  - `PART_BIT` routes part closures out of generated code's inline release via a signed comparison (`SignedGreaterThanOrEqual`) with zero extra instructions on non-part objects, while `PART_FLAG` disambiguates part closures from 47-bit count overflow.
  - Recognized direct `this` function-property writes (property initializers, `init` blocks, secondary constructors, member functions, custom setters, inherited properties, nullable wrappers, and conditional/block tails) in `captures.rs`, moved `this` to capture 0, and kept borrowing closures accessing class function properties capturing `&obj` so the holder reference stays available on property writes/drops.
  - Lowered part-closure allocation via `prism_rt_closure_allocate_part`, guarded direct class function-property writes, replacements, drops, and drop glue via `location_with_holder`, `prism_rt_part_closure_store_to_owner`, and `prism_rt_part_closure_release_from_owner`, updated outside shares/releases (`prism_rt_closure_share`, `prism_rt_object_retain`, `prism_rt_word_retain`, `prism_rt_closure_retain_in_place`, `release_part_closure`) to retain/release both closure and owner, and updated `Graph::of`, `prism_rt_word_trace`, and `prism_rt_trace_function_outside` so direct part-closure properties report no false cycle while outside holders (`Any?`, `List`, nested structs/boxes) still report real cycles.
  - Updated `inheritance/an-override-reading-an-object-early--through-a-lambda-the-superclass-stores` whose `Base -> read -> Base` part closure is now freed cleanly on early-read unwind (exit 101 instead of leaking with exit 102).
- **Task 6.2:** Added 12 executable `--check-allocations` fixtures under `crates/prism-cli/tests/fixtures/function-values/` (`freed-together`, `--init-and-member`, `--overwrite`, `--copy-and-self-assign`, `--subclass-property`, `--subclass-in-another-file`, `--constructor-error-and-equality`, `--compose-button`, `--non-part-cycle`, `--stored-in-any-cycle`, `held-from-outside`, `held-from-outside--other-holders`) and D14 row 11 (`function_value_share_part{,_baseline}.prism`) in `function_value_timing.rs`.

**Measured (release, `PRISM_ASSERT_TIMING=1`):**
- **`function_value_timing` (9 interleaved runs, 10% other cores):**
  - `function_values_cost_to_compile` **passed** (0.38 M / 0.95 M / 0.84 M / 1.30 M / 1.44 M / 0.56 M — flat vs Group 5).
  - `function_values_meet_their_bounds` (**5 of 11 rows met**): rows 1–7 and 9–10 flat (`1.0` met / `11.0` MISSED / `16.0` MISSED / `10.0` met / `7.0` met / `138.1, 4.00 ns` met / `150.1, 4.24 ns` met / `235.0, 8.36 ns, 0 allocs` MISSED / `297.3, 10.84 ns, 0 allocs` MISSED); row 8 (`sharing and releasing a heap closure`) at **12.0 insns, 2.25 ns, 0.0 allocs** (+1 insn vs Group 5's 11.0 because testing two bits `FRAME_BIT | PART_FLAG` emits `tst + b.ne` instead of single-bit `tbnz`); new row 11 (`sharing and releasing a part closure`, bound 1.2 ns) at **40.1 insns, 3.16 ns, 0.0 allocs** (**MISSED**: outside share/release of a part closure routes through `prism_rt_closure_share` and `prism_rt_object_release` -> `release_part_closure` to keep non-part objects at zero extra inline instructions, plus Apple Silicon store-forwarding latency on the tight loop).
- **`app_frame_timing` (full 10 runs, quiet machine 15% other cores): 26 of 30 targets met (ALL 8/8 allocation records met: 2 / 2 / 3 / 0; ALL 14/14 latency & stability budgets met):**
  - Counter click: **45,772** insns (-30.08% LIGHTER vs 65,459; 0.002 ms median / 0.004 ms p99), **2 allocs** (met).
  - Todo typing (1,000 items): **1,887,921** back-to-back (-69.40% LIGHTER) / **1,908,086** paced (-69.08% LIGHTER), **3 allocs** (met), 0.001 ms recomposition median / 0.185 ms P-core p99.
  - Todo toggle (1,000 items): **3,691,191** back-to-back (-0.58% — met) / **3,714,202** paced (+0.04% — met), **2 allocs** (met), 0.011 ms recomposition median / 0.325 ms P-core p99.
  - Counter / todo empty clicks: **9,828** (-0.12% — met) / **1,492,862** (+0.09% — met), **0 allocs** (met).
  - Todo resize: **19,214,892** insns (+7.86% vs 17,814,261 — pre-existing Group-2 open miss), **0 allocs** (met), 1.163 ms p99 (bound 4 ms — met).
  - First frame: **18.431 ms** cold (bound 25 ms — met), **5.812 ms** warm (bound 20 ms — met).
- **`cold_start_timing`:** `todo` **227.7 M** (18.36 ms; +1.4 M / +0.62% vs Group 5's 226.3 M, pre-existing open miss vs 207.0 M bound; cold `retain_word` owner-check block in generic collection code), `todo-warm` **90.8 M** (5.51 ms), `list` **229.5 M** (18.35 ms), `map-set` **252.4 M** (20.17 ms; +1.5 M vs Group 5's 250.9 M, pre-existing open miss vs 250.0 M bound), `println` **43.1 M** (1.18 ms; under 45.0 M bound — met).
- **`compile_timing`:** **Zero instruction-growth misses** across all 128 shapes in `every_stage_compiles_in_linear_time` and `instances_are_collected_in_linear_time` (all flagged misses were wall-clock time only); `library_imports_cost_per_file`, `member_files_cost_per_file` (80,394 insns vs 300,000 bound), `programs_of_many_files_compile_in_linear_time`, and `the_precompiled_library_loads_in_linear_time` all **passed**; `constructs_compile_at_their_recorded_cost` 9/10 within 2% (`statements` +0.50%, `while-loop` +0.54%, `range-loop` +0.93%, `array-list-loop` +0.42%, `list-loop` +0.38%, `class-list-loop` +1.43%, `string-list-loop` +1.16%, `class-objects` -0.35%, `many-composables` +0.86%), pre-existing Group-4 `many-closures` at **614,812** vs 509,670 (-437 insns vs Group 5's 615,249). Six closure shapes at 4,096 (M instructions): `many-closures` lower **435.64** / clif **1,369.28**; `composable-lambdas` lower **551.72** / clif **1,970.43**; `kept-callbacks` lower **4,795.84** / clif **15,429.40**; `closures-kept-past-blocks` lower **999.05** / clif **2,720.08**; `handlers-kept-to-end` lower **718.90** / clif **2,325.94**; `live-handlers` lower **423.81** / clif **1,261.39**.

**Verification (`sfv-group6-part-closures` off `15bac99a`).** `openspec validate shared-function-values --strict`, `cargo fmt --all -- --check`, `prism fmt --check library/ examples/`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (**6,845 passed, 0 failed, 46 ignored** across 151 test targets, including **4,604** fixtures, all 7 `fixture_` meta-tests, **33** `library_tests`, **13** `precompiled_library_tests`, and **195/195** generated `callback_parameter_programs`), and `PRISM_INJECT=all PRISM_COUNTS_SAMPLE=all` sweeps (**275/275** passed: `function-values/` 31/31, `classes/` + `enum-classes/` 140/140, `inheritance/` 104/104).

#### Group 6 adversarial review fixes (rebased onto `d1312efd`)

- **Rebase & delegated properties (`property-delegation`):** Rebased cleanly onto `main` (`d1312efd`) and added `is_delegated_property` in `captures.rs` (inspecting `<prop>#delegate` vs `<prop>` up the superclass chain) so `var cb: () -> Unit by Delegate()` on `this` stays a normal owning closure rather than being misclassified as a part closure. Added `freed-together--delegated-property-not-part` (exit 102, cycle `Owner -> CallbackDelegate -> () -> Unit -> Owner`) and a `captures.rs` unit test asserting `is_part == false`.
- **Finding 1 — `ExpressionKind::Try` in `record_part_closures`:** Recursed into `try` body and each `catch` body in `captures.rs::record_part_closures`. Added `freed-together--try-catch` covering `try`, `catch`, `finally`, nullable `try`, and outside-held results (exit 0, 0 leaks).
- **Finding 2 — interface default methods as part-closure owners:** Extended `this_owner_local` (peeling `CoercionKind::Box` alongside `Upcast`/`Subtype`, excluding `/prism/core/comparable::Comparable` whose scalar implementers are narrow immediates, and skipping external interface extensions), `prism-typed-tree/src/validate.rs`, `prism-mir/src/validate.rs`, and `prism-codegen/src/glue.rs` (`EnvironmentFunction::Equals` identity compare on capture 0) to accept `Type::Interface` (`Type::Any` in MIR) as a part-closure owner, plus `debug_assert!(word::is_reference(owner as u64))` in `prism-runtime/src/object.rs`. Added `freed-together--interface-default` (same-file, cross-file, sub-interface, sealed interface, and outside holder; exit 0, 0 leaks).
- **Minor coverage additions:** Added `held-from-outside--nested-lambda-inside-part` (inner lambda outliving both owner and outer part closure), `freed-together--reordered-owner-and-parameters` (`pos != 0` owner reorder with `String`, `var` cell, and single-owner struct + `(Int, String) -> Int` parameters), `contract::tests::part_closure_contract_tracks_is_part_flag`, and live hot-reload test `reload_tests::part_closure_reloads_in_place_and_splits_on_part_static_flip` (in-place body swap + part↔static slot splits with 0 leaks). No hot-path generated code changed.
- **Re-verified (`sfv-group6-part-closures` rebased onto `d1312efd`):** `openspec validate shared-function-values --strict`, `cargo fmt --all -- --check`, `prism fmt --check library/ examples/`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (**6,907 passed, 0 failed, 46 ignored** across 151 targets, including **4,657** fixtures, all 7 `fixture_` meta-tests, **33** `library_tests`, **13** `precompiled_library_tests`, **11** `reload_tests`), all 6 `PRISM_COUNTS` modes (`all`, `naive`, `-lent`, `-fusion`, `-immediates`, `-last-use`) on all new exit-0 fixtures, and `PRISM_INJECT=all PRISM_COUNTS_SAMPLE=all` sweeps (`function-values/` **36/36**, `delegat*` **47/47**, `lazy*` **5/5**).

### Group 7 — Deletion (Tasks 7.1–7.3, 2026-12-01)

- **Task 7.1 (`cae2a6eb` — 104 files, +355 / -344):** Removed `escaping` and rewrote `&F` / `&(@Composable ...)` to `F` across `library/prism/`, `examples/`, `crates/prism-formatter/tests/golden/`, Rust inline Prism test strings, and every fixture counted in Task 1.2, preserving every fixture directory. Zero occurrences of `escaping` or function-reference types remain in `library/prism/` and `examples/`, and `prism fmt --check library/ examples/` is clean.
- **Task 7.2a (`3e4a20eb` — 106 files, +311 / -1,233):** Deleted `ParameterKind` (`escaping`) across `prism-ast`, `prism-parser`, `prism-formatter`, `prism-abi`, `prism-typed-tree`, `prism-typechecker`, `prism-mir`, `prism-borrowck`, `prism-compose-transform`, and `prism-codegen`; rejected `&` / `&mut` before `TypeKind::Function` and `TypeKind::Nullable(Function)` in the parser with `E2001` (`"A function value is shared and is written without '&': write the function type alone"`); bumped `FORMAT_VERSION` 19→20 (`crates/prism-cli/src/cache.rs`) and `IMAGE_FORMAT_VERSION` 6→7 (`crates/prism-pipeline/src/image.rs`); deleted Group-2/4 `&F` bridges in `prism-typechecker` and 3 dead formatter golden pairs.
- **Task 7.2b (`99196b66` — 57 files, +613 / -2,373):**
  - Deleted `CaptureMode::Pointer` and `Capture::Pointer` across `prism-typed-tree`, `prism-typechecker`, `prism-mir` (retired codec tags 2/3), `prism-borrowck` (including `LoanKind::Capture::pointer`), `prism-compose-transform`, and `prism-codegen`. (`EnvironmentKind` already had only `None`, `Frame`, and `Allocated` after Group 2.)
  - Deleted `FunctionValue::share_for_keeper` (`prism-runtime/src/function_value.rs`, `prism-compose/src/entry.rs`, `prism-ui/src/entry.rs`), adding `owned.assert_not_in_frame()` in `FunctionValue::share()`. `@Keeper` remains solely for `Composition` (`library/prism/compose/runtime/composition.prism`).
  - Deleted 14 dead `OwnershipReasonKind` variants (keeping only `ObjectExpression` and `NotInlineArgument`; retired codec tags 0..=14), deleted `BodyKind`, and deleted the legacy kept-closure flow graph from `crates/prism-typechecker/src/captures.rs` (-818 lines).
  - Deleted `Durability`, `Walk.content`, `is_function_reference`, `is_written_function`, `held_function`, and callback-keeper handling from `crates/prism-typechecker/src/durability.rs` (-183 lines); added `BodyBuilder::has_composable_calls` (`builder.rs`) so `checker/bodies.rs` skips `decide_durability` completely on bodies without non-builtin composable calls. `durability.rs` remains solely for non-function `&T` arguments to composables and `@DrivesComposition` content captures.
  - Deleted `is_composable_fn_input`, `in_composable_context`, and `contains_composable_function` (`places.rs`), `check_composition_functions` / `has_pointer_or_keep` / closure-escape logic / stale `escaping` suggestions (`escapes.rs`, -617 lines), and 7 dead `EscapingHolder` variants (`error.rs`, keeping `Keeper` and `Remembered`); `check_escapes` runs `check_inline_parameters` and skips loan-flow scanning whenever `!has_keeper`.
  - Updated affected fixtures without deleting any directory (`compose/a-composable-whose-parameters-changed-restarts-with-the-new-code--with-a-borrowed-type`, `exceptions/caught-by-a-parent-class--composable-param-escape-through-try-rejected`, `references/a-kept-lambda-capturing-a-reference-rejected--composable*` [3], `references/storing-a-composition-that-holds-borrows-rejected`, `standard-library/a-keeper-declared-by-its-annotation`, `ui/counter-screen`), added `syntax/a-function-reference-type-rejected` (`E2001`) and formatter golden pair `inline-modifiers-formatted{,.expected}.prism`, updated `openspec/specs/diagnostics/spec.md` catalog rows (preserving all `exceptions-surface` and `property-delegation` clauses), and reconciled all delta specs (adding `compilation-and-abi`, `formatting`, and `standard-library` deltas).
  - **Cumulative code diff (`c14e6d50..99196b66`):** 246 files changed, +1,276 / -3,947 (**-2,671 net lines**; `crates/` only: 236 files, +1,087 / -3,920, **-2,833 net lines**).

**Measured (Task 7.3 — release, `PRISM_ASSERT_TIMING=1` on `99196b66`):**
- **`function_value_timing` (9 interleaved runs, 8% other cores):**
  - `function_values_cost_to_compile` **passed**: 3-stmt **0.38 M**, 1-capture passed **0.94 M** (-0.01 M vs Group 6), capture-free passed **0.83 M** (-0.01 M), 1-capture kept **1.29 M** (-0.01 M), string-capture kept **1.44 M**, calling lent **0.56 M**.
  - `function_values_meet_their_bounds` (**5 of 11 rows met**, flat vs Group 6): row 1 **1.0 insns, 0.06 ns, 0 allocs** (met); row 2 **11.0 insns, 0.26 ns, 0 allocs** (MISSED, pre-existing); row 3 **16.0 insns, 0.79 ns, 0 allocs** (MISSED, pre-existing); row 4 **10.0 insns, 0.04 ns, 0 allocs** (met); row 5 **7.0 insns, 0.27 ns, 0 allocs** (met); row 6 **138.1 insns, 4.05 ns, 1.0 allocs** (met, bound 4.1 ns); row 7 **150.1 insns, 4.27 ns, 1.0 allocs** (met, bound 5.1 ns); row 8 **12.0 insns, 2.26 ns, 0 allocs** (MISSED, pre-existing); row 9 **235.2 insns, 8.74 ns, 0.0 allocs** (MISSED, pre-existing); row 10 **297.3 insns, 11.10 ns, 0.0 allocs** (MISSED, pre-existing); row 11 **40.0 insns, 3.15 ns, 0.0 allocs** (MISSED, pre-existing).
- **`app_frame_timing` (full 10 runs, quiet machine 14% other cores): 26 of 30 targets met (3 LIGHTER improvements, 1 pre-existing Group-2 resize miss; ALL 8/8 allocation records met: 2 / 2 / 3 / 0; ALL 14/14 latency & stability budgets met):**
  - Counter click: **45,777** insns (-30.07% LIGHTER vs 65,459; 0.002 ms median / 0.006 ms p99), **2 allocs** (met).
  - Todo typing (1,000 items): **1,888,084** back-to-back (-69.40% LIGHTER; 0.001 ms recomposition median / 0.183 ms P-core p99) / **1,906,562** paced (-69.10% LIGHTER), **3 allocs** (met).
  - Todo toggle (1,000 items): **3,691,800** back-to-back (-0.56% — met; 0.011 ms recomposition median / 0.321 ms P-core p99) / **3,716,361** paced (+0.10% — met), **2 allocs** (met).
  - Counter / todo empty clicks: **9,828** (-0.12% — met) / **1,492,779** (+0.08% — met), **0 allocs** (met).
  - Todo resize: **19,215,634** insns (+7.87% vs 17,814,261 — pre-existing Group-2 open miss), **0 allocs** (met), 1.185 ms P-core p99 (bound 4 ms — met).
  - First frame: **18.270 ms** cold (bound 25 ms — met), **5.783 ms** warm (bound 20 ms — met).
- **`cold_start_timing`:** `todo` **227.3 M** (17.91 ms; -0.4 M vs Group 6's 227.7 M, pre-existing open miss vs 207.0 M bound), `todo-warm` **91.0 M** (5.64 ms), `list` **229.2 M** (18.42 ms; -0.3 M vs Group 6), `map-set` **252.2 M** (20.48 ms; -0.2 M vs Group 6, pre-existing open miss vs 250.0 M bound), `println` **43.2 M** (1.22 ms; under 45.0 M bound — met).
- **`compile_timing`:** **Zero instruction-growth misses** across all shapes in `every_stage_compiles_in_linear_time` and `instances_are_collected_in_linear_time` (all flagged misses were wall-clock time only); `library_imports_cost_per_file`, `member_files_cost_per_file` (80,775 insns vs 300,000 bound), `programs_of_many_files_compile_in_linear_time`, and `the_precompiled_library_loads_in_linear_time` all **passed**; `constructs_compile_at_their_recorded_cost` 9/10 within 1.4% (`statements` +0.35%, `while-loop` +0.32%, `range-loop` +0.69%, `array-list-loop` +0.12%, `list-loop` +0.18%, `class-list-loop` +1.36%, `string-list-loop` +0.90%, `class-objects` -0.15%, `many-composables` +0.51%), and pre-existing Group-4 `many-closures` improved by **-3,672 insns/item** to **611,140** (+19.91% vs 509,670, down from Group 6's 614,812) after deleting durability/escape closure scanning. Six closure shapes at 4,096 (M instructions):
  - `many-closures`: lower **433.40** (-2.24 M vs Group 6) / clif **1,368.75** (-0.53 M) / type **176.82** / borrow **397.27** / count **14.49**
  - `composable-lambdas`: lower **546.35** (-5.37 M) / clif **1,969.42** (-1.01 M) / compose **219.20**
  - `kept-callbacks`: lower **5,015.11** (+219.27 M) / clif **17,498.03** (+2,068.63 M) / count **145.93** — expected shift from Task 7.2a rewriting the generator's `Row` parameters from `&() -> Unit` to `() -> Unit`, so `Row` now keeps and compares 4 function values via memoized `keep_value` + structural equality instead of bare `&F` pointer compares (linear x4.2 scaling preserved)
  - `closures-kept-past-blocks`: lower **994.58** (-4.47 M) / clif **2,714.88** (-5.20 M) / count **33.81**
  - `handlers-kept-to-end`: lower **716.04** (-2.86 M) / clif **2,325.68** (-0.26 M) / count **20.87**
  - `live-handlers`: lower **421.81** (-2.00 M) / clif **1,262.80** / count **10.20**

**Verification (`sfv-group7-deletion` off `c14e6d50`):** `openspec validate shared-function-values --strict`, `cargo fmt --all -- --check`, `prism fmt --check library/ examples/`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (**6,906 passed, 0 failed, 46 ignored** across 151 test targets, including **4,658** fixtures and all 7 `fixture_` meta-tests), and `PRISM_INJECT=all PRISM_COUNTS_SAMPLE=all` sweeps (**1,230/1,230** passed: `function-values/` **36/36**, `references/` **422/422**, `compose/` **266/266**, `ui/` **153/153**, `ownership/` **353/353**).

#### Group 7 adversarial review fixes (rebased onto `0e33433b`)

- **Rebase & Finding #5 (spec reconciliation):** Rebased cleanly onto `main` (`0e33433b`, archiving `property-delegation`), reconciled `openspec/specs/diagnostics/spec.md` and `openspec/changes/shared-function-values/specs/syntax/spec.md` (`Class Forms That Are Not Supported Yet Are Rejected`) so every `property-delegation` clause (`Delegation Errors Use Existing Codes`, `E2001`, `E4002`, `E4035`, `E4042`, `E4043`, `E4044`, `E4046`, and updated `by` syntax wording) is preserved alongside Group 7's edits.
- **Finding #1 (stack UAF in `durability.rs`):** Scoped `Origin::Durable(u32)` to the current owning-closure scope (`owning_scope`, incremented in `O(1)` on every owning closure and inherited unchanged only by direct borrowing closures of `inline` parameters via shared `captures::direct_inline_closure`), and skipped mutable `var` / `&mut` locals in `mark_content_captures`. Added executable `--check-allocations` fixture `compose/a-composable-restarts-alone-from-a-durable-argument--nested-owning-lambda` (covering `&Outer`, `Holder(g)`, `remember`, nested owning lambda in `composition`, stack clobbering, and reassigned `var` captured by `composition`) and diagnostic fixture `compose/a-composable-restarts-alone-from-a-durable-argument--nested-owning-lambda-copy-struct-rejected` (`E4037`).
- **Finding #2 (heap UAF on throwing `Composition::set_content`):** Added `State::parked_functions` in `prism-compose` (`thread.rs`, `composition.rs`, `composer.rs`) and recorded replaced root content in `state.replaced_slots` inside `Composition::set_content` so `abort_scope` parks old root content closures on the root group whenever `setContent` throws (immediately or mid-tree after partial replacement), keeping skipped children's durable `&S` pointers valid until the root group next finishes a clean pass or is disposed. Added executable `--check-allocations` fixture `compose/a-recomposition-that-raises--set-content-throws-preserves-old-content`.
- **Finding #3 (`@Keeper` escaping via `Rvalue::Closure`):** Added `Rvalue::Closure` `Capture::Owned` scanning in `crates/prism-borrowck/src/escapes.rs` (`E5007`, `"captured by a closure here"`). Added diagnostic fixture `references/storing-a-composition-that-holds-borrows-rejected--captured-by-closure` (all 4 exploit shapes) and executable `--check-allocations` fixture `references/storing-a-composition-that-holds-borrows-rejected--borrow-free-captured-by-closure`.
- **Finding #4 (stale `&() -> Unit` in `E5008`):** Updated `LoanKind::Kept` note and help in `crates/prism-borrowck/src/returns.rs`. Added diagnostic fixture `references/returning-a-borrow-of-a-local-under-any-rule--kept-composable-argument`.
- **Finding #6 (`&mut Class` / `&mut StructHoldingClass` bypassing `E4037`):** Guarded all `entry.share` writes in `crates/prism-typechecker/src/captures.rs` with `!entry.mutable_reference`. Added diagnostic fixture `references/paths-that-a-closure-cannot-copy-keep-the-reference--mutable-reference-to-class`.
- **Minor polish:** Rejected `.clone()` on inline parameters (including `?.clone()`) with `E5007` (`ownership.rs` + fixture `function-values/an-inline-parameter-stored--clone-rejected`) and cleaned up 8 stale comments across `prism-borrowck`, `prism-codegen`, `prism-mir`, `prism-abi`, `prism-ast`, and `prism-formatter`.
- **Re-verified (`sfv-group7-deletion` rebased onto `0e33433b`):** `openspec validate shared-function-values --strict`, `cargo fmt --all -- --check`, `prism fmt --check library/ examples/`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (**6,924 passed, 0 failed, 47 ignored** across 152 targets, including **4,676** fixtures, **33** `library_tests`, **13** `precompiled_library_tests`, all 7 `fixture_` meta-tests), `PRISM_INJECT=all PRISM_COUNTS_SAMPLE=all` sweeps (**1,239/1,239** passed: `function-values/` **37/37**, `references/` **426/426**, `compose/` **269/269**, `ui/` **154/154**, `ownership/` **353/353**), release `compile_timing` (**0 instruction-growth misses**, `member_files` 79,676 vs 300k, `many-closures` 611,322 insns/item), and release `app_frame_timing` (full 10 runs: **26/30 met**, **8/8 allocs met** [2/2/3/0], **14/14 latency/stability met**, counter click 46,162 [-29.48%], todo typing 1,888,222 [-69.40%] / 1,907,605 [-69.09%], todo toggle 3,732,432 [+0.53%] / 3,746,658 [+0.91%], resize 19,216,776 [+7.87%, pre-existing], first frame 18.76 ms cold / 6.04 ms warm).
