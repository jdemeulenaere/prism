# Design: generic-functions-once

## Context

**Baseline.** `main` at `9af45cfa` (2026-11-17); facts from a read-only survey of it.

**Today.** A generic function is checked once (`generics` spec: "An instantiation MUST NOT be checked against the generic body") and lowered once to polymorphic MIR. Its file's summary carries a **record** (the elaborated MIR, defaults, closures, definitions), outside the ABI hash. `plan_instances` (`prism-codegen/src/instances.rs:79`) walks the program's summaries; each instance is a unit of its own with its own slot and symbol (`lib/box::keep<lib/user::User>`), built by `GenericRecord::instantiate` (`prism-mir/src/instantiate.rs`), keyed by record hash and type arguments, cached per program. The precompiled library image holds records and no instance code. Measured on a two-file program: editing an exported generic's body leaves its ABI hash and its importers untouched and regenerates every instance.

**What exists to reuse.** Generic classes: the word (a tagged 32-bit immediate, an object, null; `Long` and `Double` boxed), the typed-tree coercions `Box`, `Unbox`, `UnboxOrNull`, `Upcast`, inserted by the checker "by the declared position alone" (`checker/generic_members.rs`: `word_of`, the checked read), thunks between forms. A function's type parameter is already classed as a **word parameter** when it is bounded by a type or its signature gives it to a class or an interface (`function_type_parameters_from_abi`, `declarations.rs:1426`), and `E4048` already refuses a type argument without a word form for such a parameter. The eighth implementer of `kotlin-collections` wrote five helpers over `Any?` by hand (`setOfWords`, `mapOfPairs`, `arrayListOfWords`, `sortWords`, `compareWords`) to stop instances: this packet makes that the compiler's work.

**The census.** Library: 180 generic functions (collections 156, compose/runtime 20, core and root 4). Fixtures: 293. In the 2,869 fixture programs that check, 642 make 2,019 instances over 2,180 type arguments: 32-bit scalars 1,280, `String` 432, classes and data classes 180, `Any` 81, `Long`/`Double` 40, `Rc<…>` 43, function types 20, nullables 31, enum classes 15, and without a word form: structs 46 (17 cases), `Unit` 3, `Heap<Int>` 1. Bodies that need the concrete type: 15 library functions cast to `T` (`selector(a as T)`), which an instance checks on a word `T`; `is T` on a word `T` is answered per instance; `==`, hashing and text on `T` already go through the word runtime; 55 fixture functions take or return a borrow of a `T`; 53 have `Copy` or `Clone` bounds. The todo app's 24 instances: 15 of the state family over `Boolean`, `Filter` and `String`, 7 of the state list over `Rc<Todo>`, `mutableListOf` and `mutableStateListOf`.

**Costs measured.** A checked untag 0.01 to 0.03 ns; a box 1.0 to 1.6 ns; a `Double` boxed, read back and released 2.3 ns; a direct call in generic form +1.3 to +1.5 ns over the typed call (41 instructions), mostly owned word arguments and their records, which the count optimizer's lent parameters remove.

## Goals / Non-Goals

**Goals.** No instance of a library function in any program. One compiled function per generic function whose parameters are words; one unit recompiled by its body's edit. No program rejected by the first phase. The instance machinery deleted by the second.

**Non-Goals.** Expanding `inline` functions (`inline-functions`), which is what gives a lambda over `Long` or `Double` its raw values back, as in Kotlin. `reified`. Wide immediates. Use-site variance. The state library (`state-objects`).

## Decisions

### D1. Which functions are compiled once, from the declaration alone

In phase 1, a generic function is **compiled once** when every type parameter of its is a word parameter by the rule that exists (bounded by a type, or given by its signature to a class or an interface) and its signature has none of: a borrow of a type parameter (`&T`, `&mut T`), a `Copy` or `Clone` bound, or (until `shared-function-values` gives lambdas their forms) a function type over a type parameter. Everything else is instantiated as today. Both the declaring file and its importers compute this from the signature with one function, so nothing is inferred from a body and the ABI is unchanged in kind.

In phase 2 the rule becomes: every generic function.

*Compile time:* one predicate per generic declaration.

### D2. The body is lowered over words

In a function compiled once, a parameter, local or result whose type is a type parameter or a nullable of one is a word, as a generic class's own `T` is `Any?` in its body (`recorded_type`). A type that contains a type parameter (`List<T>`, `Map<K, V>`, `Pair<A, B>`) is what it is: a reference. The function is an ordinary function of its file's unit: one symbol, one slot, its defaults and closures beside it. `T?` needs no flattening (a null word is null whatever `T` is), and Elvis on a `T` tests the word.

### D3. Callers convert by the declared position

The checker inserts, at a call of a function compiled once, what it inserts at a call of a generic class's member: `Box` on an argument whose parameter type is a type parameter, checked `Unbox` (or `UnboxOrNull`) on a result whose type is one. `generic_members.rs` is generalized, not copied. An argument of type `List<Int>` passes as it is. A caller that is itself over words passes its word through.

*Compile time:* one coercion node per such argument or result, where an instance was a unit.

### D4. `Unit` and `Nothing` as type arguments

`Unit` gets a word form, one immediate, so that `fun <R> run(block: () -> R): R` stays generic over a lambda that returns nothing. `Nothing` and `Nothing?` are accepted where they are today.

### D5. What a body may do with `T`

- `==`, `hashCode()`, `toString()` and a string template on a `T` go through the word runtime, as today.
- `x as T` checks nothing in the body; the typed code that reads the value has the checked unbox. This is Kotlin's unchecked cast. Today an instance checks it on the spot, so a wrong cast is reported later than before, where Kotlin reports it.
- `x is T` and `x as? T` are `E4039` for every type parameter, with Kotlin's reason. Today a word `T` is tested per instance, which Kotlin rejects.
- A member called through a bound is a virtual or interface call on the word.
- A kept or remembered `T` in a generic composable uses the word's slot record.

### D6. What a function compiled once is to the build

- Its code is in its file's unit. "A file's code contains no instance of a generic" becomes "a file's code contains its generics that are compiled once".
- The ABI hash covers no body, as before; and now a body edit recompiles one unit and no importer and no instance, so the exception in founding invariant 3 ("editing a non-generic body") narrows to the functions still instantiated, and goes in phase 2.
- The record of such a function is not written. Records remain for instantiated functions, and later for `inline` expansion.
- The precompiled library holds the library's generics that are compiled once as part of their units, and a unit is still defined only when something of it is linked.
- A reload of a generic's body swaps one function.

### D7. Phase 2: every type parameter is a word

When structs are values that are objects, or are gone (stage 7), `<T>` means `<T : Any?>`; a struct, a box, a borrow or `Heap<…>` as a type argument of a function is `E4048`, as for a class; `Copy` and `Clone` bounds leave with their markers; borrows of a type parameter leave with references. Then no instance exists and `instances.rs`, `instantiation.rs`, most of `summary.rs`, the instance parts of `record.rs`, `instantiate.rs`, `plan.rs`, `cache.rs`, `run.rs`, `image.rs` and the dumps, `recursion.rs` with `E4027`, and `E6004` are deleted (about 2,100 lines and their tests, by `generics.md`). The 17 fixture cases that pass a struct are converted as the collections' were (the struct becomes a data class, or the case expects `E4048` when the struct was its point).

### D8. Staging

1. Deltas; the baseline measurements.
2. Phase 1a: functions compiled once that take no function type over a type parameter (the constructors, `first`, `take`, `plus`, `distinct`, `sorted`, `toList`, …); the five hand-written word helpers folded back into their public functions.
3. Phase 1b, after `shared-function-values` group 8: the higher-order functions (`map`, `filter`, `fold`, …), whose lambdas are compiled in word form.
4. `E4039` for `is T` and `as? T`; `Unit`'s word; polymorphic recursion accepted for functions compiled once.
5. Measurements; then phase 2 as its own group when stage 7 allows.

### D9. Bounds

Ceilings; a miss is recorded with its cause.

| What | Bound |
|---|---|
| Instances of library functions in the example apps (`--explain-cache`) | 0 after phase 1b and `state-objects` |
| The todo app's cold start | under its 207 M bound (218.8 M today, of which instances 31.1 M) |
| A call of a function compiled once, per scalar argument or result | 6 instructions over its instance today; nothing for a reference |
| `collection_timing`: `map`, `filter`, `fold`, `first`, `indexOf` over `List<Int>` and `List<String>` | within 10% of the instances' figures on `main`, per element |
| A lambda over `Long` or `Double` through a type parameter | one box a call (2.3 ns), stated in the guide; `inline-functions` removes it |
| `compile_timing` | no shape heavier; a new shape `generic-calls` linear in every stage |
| A generic body's edit | one unit recompiled, no importer, no instance (a cache test) |
| The library image | its growth stated; cold start of a program that calls none unchanged |

## Costs in one place

Compile time falls for every program (no instance of a library function) and for every edit of a generic body. Run time: tags at scalar positions; boxes for `Long` and `Double` through a type parameter, where an instance had none. Compiler size: phase 1 adds the predicate and generalizes the coercions; phase 2 deletes about 2,100 lines.

## Risks / Trade-offs

- **`Long` and `Double` through a lambda box per call**, where Kotlin's `inline` operators do not. Most UI arithmetic is `Int` and `Float`, which are immediates. If `collection_timing` or an app shows it matters before `inline-functions` exists, the remedy is that packet, not instances.
- **A wrong cast surfaces later** (D5). It is Kotlin's behaviour, and the proposal to make unchecked casts errors (`ROADMAP.md`) removes the case for user code; the library's own casts from its word arrays need a marked internal form then.
- **Two kinds of generic function for a while** (phase 1). The predicate is one function, and `--explain-cache` shows which are still instantiated.

## What a reviewer should attack

1. D3's coercions at every kind of call: extension receivers, defaults, varargs, named arguments, a generic calling a generic, a call from a generic class's body, a composable.
2. D5 against the 15 library functions that cast to `T` and against programs that tested `is T`.
3. Equality of results between an instance and the function compiled once, by running the generators (`generic_programs`, `overload_programs`, the collection cases) in both modes while both exist.
4. Hot reload and the cache through an edit of a generic body.
5. The image: a library generic defined only when linked; a program that uses none paying nothing.

## The decisions I am least sure of

- **Accepting the boxes of D9's fifth row** rather than keeping instances for wide scalars.
- **D1's exclusion of borrows and `Copy` bounds** from phase 1: it leaves the legacy fixtures on instances until stage 7, which is what keeps phase 1 from rejecting anything, at the price of both paths living longer.

## Migration Plan

Phases 1a and 1b reject no program. Group 4 rejects `is T` and `as? T` on a word parameter, which Kotlin rejects or warns about. Phase 2 is the breaking one and waits for stage 7.

## Open Questions

1. Whether `as? T` should be Kotlin's unchecked success instead of an error. Recommended: the error, with help naming a bound or a test for a concrete type; a silent success hides a bug.
