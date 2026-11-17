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
