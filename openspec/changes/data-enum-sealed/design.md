# Design: data-enum-sealed

## Context

See `proposal.md`. This is row 12 of `docs/design/surface.md` §8 (`data-enum-sealed`), the last language packet of stage 2 before the collections' flag day. It builds on `classes` (layouts, initialization, offset cells, D-016), `interfaces-and-inheritance` (tables and ids of D-019, `is` facts by checked casts, object expressions as anonymous final classes), `smart-casts` (the flow pass, `when (val x = e)`), `generic-classes` (implemented, under review: generic classes over words, its D20 names this packet), `uniform-words` (the word, the registry of type ids, descriptors' equality, hash and text entries), `error-unwinding` (errors raised and unwound to a protected call, D-018) and `numeric-tower` and `strings-as-objects` (Kotlin's numbers and strings, their text and hashes). Every decision is the owner's (D-003); those that change what a Kotlin developer writes or would be hard to reverse are marked **for the owner** and listed in "Open Questions" with a recommendation. None touches a founding invariant (§"Open Questions" says why).

**Baseline.** `main` at `1947a08b` (2026-11-16). Probes and measurements ran on its release `prism` on the reference machine (M4 Pro) at load averages 3.6 to 9; figures in ns are medians of 5 to 7 interleaved `prism run` pairs of 10 million iterations, the difference to a baseline loop cancelling compilation and startup. They are upper bounds, to be retaken by `data_timing.rs` (task 10.1) on a quiet machine. Kotlin 2.1.10, run offline from the local Maven cache (`kotlin-compiler-2.1.10.jar` with JDK 21), answered every Kotlin question this design cites; its programs are in this proposal's scratch directory, not committed.

**What exists, where this packet touches it.**

- **`struct`** (`Declaration::Struct`, `TypeDef::Struct`, `Type::Struct`): a value laid out inline, `Copy` or `Clone` by marker, moved and borrowed; structural `==` by equality glue (`codegen/src/equality.rs`), with IEEE comparison of floating-point fields (`ROADMAP.md`: "decide with data classes"); no text form (`E4026`) and no hash; destructured by field name (`patterns`, "Destructuring Declarations Name Fields"); a top-level `val` of the same name is its "companion value" (`type-system`). A class is the share of a hidden struct of its stored properties (`TypeDef::Struct` behind `ClassDef`).
- **`enum`** (`Declaration::Enum`, `Type::Enum`): Prism's algebraic enum, laid out in memory with an 8-, 16- or 32-bit tag (`codegen/src/layout.rs` `enum_layout`), matched by constructor patterns with bindings (`checker/patterns.rs`, `exhaustiveness.rs`'s usefulness algorithm), no word form (`E4048`, `E4039`).
- **`when`**: subject or none, patterns (constructor, value, `_`, `val x`, `in a..b`), several per branch, guards `if c` (the syntax Kotlin 2.2 made stable), `when (val x = e)`; exhaustive only in value position (`patterns`, "A when statement needs no coverage"). Parsing `is` as a branch condition fails (`E2001`, "Expected '->', found 'Circle'", probed).
- **Rejected today, probed:** `data class` ("'data' classes are not supported yet"), `enum class`, `object Name`, `sealed`, `companion object`, `typealias`, `operator fun component1` (`E4035`), `1.hashCode()` (`E4006`).
- **Not keepable today, probed:** a composable with a parameter of class type is not `skippable` (`dump-mir --composed`): `is_keepable` (`compose-transform/src/stability.rs`) takes `Copy` values, strings and shared borrows only.
- **Top-level values** initialize on first read through a state byte and a protected call; an initializer that raises leaves the value uninitialized and the next read runs it again (`codegen/src/unit.rs`, `state::INITIALIZING`). Hot reload keeps a value unless its symbol, type fingerprint or initializer hash changed.
- **The registry of type ids** (`prism-runtime/src/type_registry.rs`): a descriptor that asks for an id gets one at link, keyed by its fingerprint, `id << 2 | 1` written into its tag word; the registry publishes each id's descriptor; equality, hash and text of a word of such an id go through that descriptor. Nothing uses ids from 16 yet: value classes were its planned first user.

## Reconciliation

**At the proposal (`8c94d17f`, after `generic-classes`' archive).** `generic-classes` is archived (D-020); its requirements are in the main specs, and every MODIFIED block of this delta is copied from the main specs of `8c94d17f` (`syntax`'s "Class Forms That Are Not Supported Yet Are Rejected" and `generics`' "A Type Argument of a Class or Interface Has a Word Form" among them). `kotlin-collections` is proposed: its groups 1 to 4 may land while this packet is implemented, and its group 5, the flag day, waits for this packet's data classes and enum classes (its owner's answers). `class-constructors-and-overloads` is being implemented. Task 1.1 re-copies every MODIFIED block whose main text moved and turns ADDED requirements that contradict a newly archived one into MODIFIED blocks, as `kotlin-collections` does: in particular `kotlin-collections`' "Collections Are Kept by Identity" against this delta's "Objects and Enum Values Are Kept" (whichever archives second merges them). The diagnostics catalog is a table outside the requirements: its rows are edited in place by the tasks.

**At the apply (`00291994`, 2026-11-16, implementer 1).** No main spec moved since `8c94d17f` (`git log 8c94d17f.. -- openspec/specs` is empty), so every MODIFIED block of this delta stands as copied. Neither neighbour had landed: `class-constructors-and-overloads` (so a secondary constructor in a data class is `E4044` as in any class, and a written `copy` beside the generated one `E4010`) and `kotlin-collections` groups 1 to 4 (no interface calls on immediates, no word helper from generated code: D4's calls from glue go through the runtime's word entries, below). `E4050` is still the next free code. Every file and function the tasks of groups 1 to 4 name exists. `openspec validate data-enum-sealed --strict` passes. The owner's answer on `String` adds a MODIFIED block of `strings` to this delta (task 3.2).

**Measurements** were taken on `1947a08b`; nothing `generic-classes`' review changed touches what they measure (struct and class construction, equality, top-level storage, today's enum), except D-020's rule that a word is shared where it is read, which only adds to the stand-ins' costs, so the targets of D20 stand.

## Baselines (task 1.3)

Taken on 2026-11-16 at `00291994` with the release build of the apply's working tree (its group 2 changes touch nothing these programs compile: no data class, no generated member), on the reference machine (M4 Pro) under heavy load from other agents: load averages 12 to 22 during the runs. Wall-clock figures are therefore upper bounds; the compile-time figures are judged in instructions, which load does not move.

- `compile_timing` (instructions, growth per x4 from 256 to 4,096): `class-objects` type x4.19, mir x4.07, borrow x4.02, lower x4.12, clif x4.00; `class-members` type x3.99, mir x4.02, borrow x3.98, lower x4.29, clif x3.95. Every bound (x4.6) held in instructions; the harness called several time ratios undecided because of the load.
- `class_timing.rs` (ns over baseline, load 17 to 22): a cell read +0.12, a checked `String` read +0.09, a checked object read +0.08, a member call +0.83, an object made and dropped +1.02, a class value down five calls +5.88, an owning closure +1.17.
- `data_timing.rs` stand-ins of D2's table (a class whose members are written as Kotlin's, load 19 to 22): made and dropped over a plain class −0.08 ns, `copy` changing one of three over constructing +4.35 ns, `==` of equal distinct objects of three properties +9.80 ns, of ten `Int`s +9.42 ns, of an object with itself +0.25 ns, `hashCode()` of ten `Int`s +2.09 ns.
- `app_frame_timing` was not rerun here: its records in the repository are the baseline the stopping points hold the frames to (allocations exact, instructions within 2%).

## Goals / Non-Goals

**Goals:**
- Kotlin's data classes, enum classes, objects, sealed hierarchies and `when`, with Kotlin's results wherever both compile (D-017's first rule), checked against Kotlin 2.1 by a generator with an oracle; where Prism rejects, the error says what to write.
- Every member another file uses derived from declarations in Phase 1: no file's check reads another file's body (the hermetic-builds invariant).
- Data classes and enum classes enough for the collections' flag day at the first stopping point (D21).
- The frames of `app_frame_timing` keep their allocations exactly and their instructions within 2%.

**Non-Goals:**
- Value classes and the toolkit's value types (D15), inline storage of data classes (D5), `values()`, `enumValues<T>()`, `enumValueOf<T>()`, `EnumSet` and `EnumMap`, `Enum<E>` as a written bound, `@JvmStatic`, `@JvmField` as anything but ignored annotations, sealed subtypes in other files (D11), local object declarations (Kotlin has none) and local classes, the old `struct` and `enum` removed (stage 7, D14).

## Decisions

### D1. Order, and what this packet needs from others

| Packet | Relation | If it has not landed |
|---|---|---|
| `generic-classes` | Generic data classes are generic classes; a data class property of a type parameter is a word. | Needed: it is merged. Its review may move blocks (Reconciliation). |
| `class-constructors-and-overloads` | A data class may declare secondary constructors (they must delegate to the primary one); `copy` and `componentN` are members of one name each. | Not needed. Without it, a secondary constructor in a data class is `E4044` as in any class, and a user function named `copy` with other parameters beside the generated one is `E4010`. |
| `kotlin-collections` groups 1 to 4 | `Pair`, `IndexedValue` and `Map.Entry`'s implementation become data classes; `for ((k, v) in map)` needs `Map.Entry`'s `componentN` extensions; enums implementing `Comparable` use its interface calls on immediates (its D17). | Not needed before group 5 here. Its D17 mechanism is built by whichever packet comes first (task 5.2). |
| `kotlin-collections` group 5 | Needs groups 2 to 4 of this packet (stopping point 1): data classes for its struct elements, enum classes for its one enum element and the todo app's `Filters` (D21). | — |
| `shared-function-values` | Function types as data class and enum properties. | `E4044` with help naming it (D3). |
| `exceptions-surface` | `IllegalArgumentException` and `NoWhenBranchMatchedException` become classes that `catch` names. | They are run-time error kinds with Kotlin's messages (D10 of `error-unwinding`'s model), reported and recovered at a boundary. |
| `operators-and-delegation` | `var done by mutableStateOf(...)` in a data class body; `by lazy` in objects. | Nothing here depends on it. |
| `inline-functions` | `enumValues<T>()` (`reified`). | Cut (D23). |

### D2. What a data class is at run time: an object, with generated members as glue

**Decision.** A data class is a final class (`classes`): a counted object of a header and its stored properties, shared by every variable that holds it, as D-004 and D-009 say for now ("data classes are objects for now"). `copy` allocates. `==` calls the generated `equals`, `hashCode()` and `toString()` the generated ones. `equals`, `hashCode` and `toString` are **glue generated from the class's layout** in the class's unit (`codegen/src/glue.rs`, `equality.rs`), installed as the descriptor's equality, hash and text entries and as the class's table slots for `Any`'s three members (D-019's canonical order puts them first); `copy` and `componentN` are ordinary member functions synthesized in the typed tree. The descriptor's entries are what a word's `==`, a collection's `contains` and a map's lookup call, and what the Rust macro of `interop.md` emits for a Rust record, so a data class defined in Rust and one defined in Prism are the same thing to the runtime.

**Measured** against today's struct and against a class whose members are written out as Kotlin's data class generates them (the "stand-in": `copy` with defaults, `equals` with `===` then `as?`, Kotlin's `hashCode` formula), ns per operation over a baseline loop:

| Operation | `struct` today | class stand-in today | target for the data class (D20) |
|---|---|---|---|
| construct and drop, `(Int, String, Boolean)` | 1.82 | 9.07 | as a class: 9.1 |
| construct and drop, ten `Int`s | 0.98 | 4.71 | as a class: 4.7 |
| `copy` changing one of three | 3.6 | 14.3 (12.8 with every argument written, 9.9 rebuilt at the call) | 10.5 |
| `==`, equal distinct objects, three properties | 0.72 to 0.79 | 12.4 (7.3 calling `equals` directly; 3.9 a typed function) | 2.0 |
| `==`, equal distinct objects, ten `Int`s | 1.55 to 1.59 | 8.9 (7.7 directly; 4.2 typed) | 2.5 |
| `==`, the same object | (no identity) | 0.31 to 0.39 | 0.5 |
| `hashCode()`, ten `Int`s | (no hash) | 2.2 (2.1 typed) | 2.5 |

What follows. Construction is where a data class costs: five times a struct's, because it allocates and its drop releases its string (the classes packet measured 2.6 ns for a class of two `Int`s; generic classes' D22 attributes +2.4 to +4.2 ns to drop glue of any class holding a reference). That is the memory model's price for "it boxes for now", paid where models are made, which in UI code is on an event (a `copy` per keystroke in the settings form: 14 ns), not per frame. `==` written as Kotlin source costs 7 to 12 ns today because a narrowed read of `other` takes a share per property and `==` on class values goes through `prism_rt_word_equals` and a protected call; glue reads the other object's fields in place after one descriptor compare, so it can come within 1 ns of the struct's glue. That is why the three members are glue and not synthesized source: their run-time cost (D20), their compile-time cost (D19) and the Rust records (D22) all point the same way.

**Rejected.** (a) *Data classes as values held inline* (today's struct with generated members): two kinds of model with different sharing and a different meaning of `var`, the mutable value types D-004 removes, and every type argument would need a box for them (rejected by `generic-classes` D4). (b) *Generated members as synthesized Prism source* checked by the type checker: measured below at +1.3 ms of compile time and +20 KB of artifact per data class of eight properties, and 7 to 12 ns per `==`. (c) *Glue for `copy` too*: `copy` is a call with defaults that the type checker must see anyway; a member keeps it ordinary.

**Run-time cost**, said plainly: a model that was a struct costs an allocation per construction and per `copy`, and its reads go through a reference; equality and hash cost about one more nanosecond than a struct's equality glue. **Compile-time cost**: D19.

### D3. The generated members, by Kotlin's rules

From the primary constructor's parameters, which must all be `val` or `var` (Kotlin's rule):

- **Which properties.** Exactly the primary constructor's properties, in order, whatever their visibility (Kotlin 2.1 prints `A(x=1, y=2)` for `data class A(private val x: Int, val y: Int)`); a property declared in the body takes no part (`data class WithBody(val a: Int) { var extra = 5 }` equals another `WithBody(1)` whatever `extra` holds).
- **`equals(other: Any?)`**: `true` for the same object; `false` unless `other` is an object of this class (one descriptor compare: a data class is final); then each property pairwise by its type's equality of D4. **`hashCode()`**: `h = hash(p1)`, then `h = 31 * h + hash(pk)`, with D4's hashes. **`toString()`**: `Name(p1=text1, p2=text2)`, each property's text as `toString()` gives it, `null` for null. A data class whose body declares one of the three, or whose superclass declares it `final`, does not get that one generated (Kotlin 2.1 prints `base` for `data class C(val x: Int) : Base()` with `final override fun toString() = "base"` in `Base`), each independently.
- **`copy(p1: T1 = this.p1, …)`**: a member function constructing a new object with the given arguments and the current values of the others. Its visibility is the primary constructor's (Kotlin 2.2's rule; Kotlin 2.1 warns that a `copy` exposing a private constructor "will become an error in Kotlin 2.2").
- **`operator fun componentK(): Tk`** for each property, final, with the property's visibility (Kotlin 2.1: "cannot access 'fun component1(): Int': it is private").
- **Errors** (`E4044`, Kotlin's): no parameter ("data class must have at least one primary constructor parameter"), a plain parameter, a `vararg` parameter, `open`, `abstract`, `sealed` or `inner` with `data`; `E4010` for a body function with the signature of `copy` or of a `componentK` ("conflicting overloads").
- **Property types.** A data class's constructor properties must have a word form (a number, `Char`, `Boolean`, `String`, a class, an interface, an enum class, `Any`, a type parameter that is a word, `Rc<T>`, or the nullable of one) or be a `Copy` struct or enum, which is copied. Anything else is `E4044` with help naming what lifts it: a `List` until the collections' flag day ("a list is an object from `kotlin-collections`; until then hold it in a class"), a function type until `shared-function-values`, a struct or enum that is not `Copy` ("declare it as a data class"), a `Heap`. Why: the generated members then never move, lend or clone a single-owner value; `copy` shares or copies each property; equality, hash and text exist for every allowed type. After the collections' flag day `List<Post>` is a word and `data class Success(val posts: List<Post>)` needs nothing more. Cost: one predicate per property.
- **Generic data classes**: `data class Pair<out A, out B>(val first: A, val second: B)` is a generic class (`generic-classes` D2): its properties are words, so its glue compares, hashes and prints words (`uniform-words`' operations), and one body serves every argument. `copy` of a generic data class takes the class's type parameters (`p.copy(first = "a")` on a `Pair<Int, Int>` is a `Pair<Int, Int>` and the argument is checked against `Int`, as Kotlin does). Generic classes' own differences from Kotlin (D-020) hold for generic data classes unchanged: type arguments are inferred in one pass, so `Pair(1, 2L)` where a `Pair<Long, Long>` is expected asks for the conversion that `generic-classes` lists, and nothing here widens or narrows that.
- **A data class may extend an `open` class and implement interfaces**; `equals` ignores the superclass's state (Kotlin 2.1: `Derived(2) == Derived(2)` with `Base(1)` and `Base(2)` alike).

### D4. Equality, hash and text: Kotlin's, per property type

Checked against Kotlin 2.1 (each line printed by the oracle program):

| Property type | `equals` | hash | text |
|---|---|---|---|
| `Int`, `Short`, `Byte` | `==` | the value | decimal |
| `Long` | `==` | `(v xor (v ushr 32)).toInt()` | decimal |
| `Char` | `==` | its code | the character |
| `Boolean` | `==` | 1231 or 1237 | `true`, `false` |
| `Float` | `compare == 0`: NaN equals NaN, `0.0f` differs from `-0.0f` | bits of the canonical NaN, else the bits | Kotlin's (`1.0E10`, `-0.0`) |
| `Double` | `compare == 0` | `bits xor (bits ushr 32)`, canonical NaN | Kotlin's |
| `String` | content | Kotlin's (`31 * h + unit`, UTF-16) | the text |
| nullable of any | `null` equals only `null` | 0 for `null` | `null` |
| object, interface, `Any`, type parameter | the word's `==` (identity first, then the descriptor's equality) | the word's hash | the word's text |
| enum class | ordinal | the entry's hash (D9) | the entry's text |
| `Copy` struct | the struct's equality glue | the struct's fields as a nested data class's (no struct has a hash today) | `S(x=1, y=2)`, as a data class's |

So `Todo(1, "a", false).hashCode()` is 5205, `D(Double.NaN) == D(Double.NaN)` is `true`, `D(0.0) == D(-0.0)` is `false`, `D(Double.NaN).hashCode()` is 2146959360 and `D(-0.0).hashCode()` is -2147483648, all as Kotlin 2.1 printed them. These are also the word operations of `uniform-words` D15 for boxed numbers (probed: Prism's `(1.5 as Any).hashCode()` is 1073217536, `"a title".hashCode()` 1215015385, `"héllo🚀".hashCode()` 291564593, each Kotlin's), so a data class property and the same value in a word agree.

**Today's struct `==` stays IEEE** for floating-point fields until structs go (stage 7); the `ROADMAP.md` line is answered by data classes taking Kotlin's rule. A struct converted to a data class (the collections' flag day) changes what `==` answers for NaN and `-0.0`; D14 lists it.

**Calls from glue.** A property of object, interface or word type is compared, hashed and printed by calling its descriptor's entry **from generated code** after the inline tests (identical words, null, immediates), not through `prism_rt_word_equals`, so an error raised in a user's `equals` inside a data class's `equals` unwinds to the program's handler as Kotlin's would. This is `kotlin-collections` D9's mechanism; whichever packet lands first builds it (task 2.4), the other uses it. A data class holding itself through a `var` recurses in `toString` until the stack check raises, as the JVM overflows.

`hashCode()` on numbers, `Char` and `Boolean` in typed code (`1.hashCode()`) is added with this formula as members of the scalars' member file, so a hand-written `hashCode` ports; D-017's guide line "`hashCode()` on a number" goes.

### D5. Identity of data classes (for the owner)

The memory model (D-004 as written in `memory-model.md`, item 2) says a data class of `val`s "is a value: the compiler may store it inline or box it, and nobody can tell", and `surface.md` §1 and `generics.md` §3.5 say `===` on it means `==` so that unboxing stays invisible; the guide says so too. D-017, later, says that one source text giving two results in Prism and Kotlin "is a bug, always fixed". On a data class Kotlin's `===` is identity (Kotlin 2.1: `t === t.copy()` is `false`, with no warning). The three readings:

- **(a) `===` means `==` on a data class whose properties are all `val`** (the surface text). Different results from Kotlin for two equal distinct objects; every `===` on a word must test whether its descriptor is such a data class and call `equals` (a load and a branch per `===` of two different objects). Keeps unboxing invisible.
- **(b) `===` is identity, as Kotlin** (D-017). Today's results are Kotlin's everywhere; but a later unboxing of data classes becomes visible, so it would need a breaking change then, or never happen (the memory model's "store it inline" goes).
- **(c) `===` and `!==` with an operand typed as a data class whose properties are all `val` are rejected (`E4002`, help: `==`), as Kotlin rejects `===` on value classes; in generic code and on `Any`, `===` compares words, which is identity while data classes are objects.** No program gives a result different from Kotlin's today (D-017's second kind: Prism rejects what Kotlin accepts, rare, with an error saying what to write); typed code cannot observe identity, so storing such values inline later changes nothing it sees; generic code would then see boxes, whose identity Kotlin itself leaves unspecified for value classes, and `generics.md` §3.5 already defines `===` on boxes as `==`.

How common is the rejected line: `===` on a data class appears in none of the six study programs and is flagged by IntelliJ's inspections; its usual purpose, a fast path before `==`, is what the generated `equals` does first. **Recommended: (c).** A data class with a `var` property, a data object (one instance) and a data class used through `Any` or a type parameter keep `===` as identity. If the owner prefers (b), task 3.2 drops one check; (a) would add the descriptor test to every word `===` (task 3.2 says where).

### D6. The ABI and the build model

- **Phase 1** records `data` as a modifier of the class entry (`prism-abi/src/class.rs`, `AbiModifiers`), beside the constructor's parameters, which the entry already holds with their written types (every constructor parameter has one), `val`/`var` and visibility. The generated members' signatures are **derived** from that entry by one function used by the declaring file and by importers alike (`data_members(entry)`: `copy` with its parameters, defaults and visibility, `componentK`, and which of `equals`, `hashCode`, `toString` are generated, from the members the body declares and the superclass's `final` ones, which the entry and the supertype's entry give). Nothing about bodies enters the ABI; `prism abi` prints the derived members, marked generated.
- **Another file calls `copy(isRefreshing = true)`** with the derived signature: named arguments and defaults resolve as for any member with defaults (the presence of defaults is in the ABI, their values are the callee's). Positional `componentK` calls resolve likewise.
- **What an edit rechecks.** The property list is the class header: adding, removing, reordering, retyping or renaming a constructor property changes the entry, so files importing the class's file are checked again, which they already were for the constructor's signature. Adding `data` changes the entry. Editing a member body, a body property or an initializer changes nothing outside the unit. Generated glue is regenerated in the class's unit only.
- **Layout.** A data class's layout is a class's (D-016: other files read its properties through offset cells); the glue lives in its unit and reads its own layout at constant offsets.

### D7. Destructuring through `componentN`

- `val (a, b) = e`, `var (a, b) = e`, `for ((a, b) in xs)` and lambda parameters `{ (a, b) -> }` (also beside plain ones: `{ i, (k, v) -> }`) call `e.component1()`, `e.component2()`, … in order, each an `operator` member or extension (a convention added to `E4035`'s list). `_` calls nothing; an entry may write its type (`val (a: Int, _) = p`), checked against the component's type. Fewer entries than components is fine. A missing `componentK` is `E4024` ("destructuring declaration initializer of type 'Pair<Int, Int>' must have a 'component3()' function", Kotlin's words).
- **Beside today's destructuring of structs.** A struct keeps destructuring by field name (`val (email, name) = user`, `name as n`) until stage 7, since 1,600 fixture structs and their cases use it; any other type destructures by position. The two never meet on one type: a struct has no `componentN`, a data class has no field-name form. The `as` entry and the struct help ("`first as a`") stay for structs.
- **Lowering.** A destructuring is a sequence of locals initialized from calls, in the typed tree, with no new MIR construct; a destructuring lambda parameter is a parameter `$p` and a destructuring declaration at the start of the body. Cost: linear in entries.

### D8. Composables keep objects: by identity, data classes by `==`

A parameter of a class, interface, object or data class type, or a nullable of one, becomes **keepable**: the group keeps a share of the argument (the runtime's retain, as for strings), and the call skips when the new argument is the same object, or, for a data class whose properties are all `val`, when it is `==` to the kept one (the generated `equals`, which tries identity first). An enum class value is kept as its ordinal and compared by value. This is Compose's strong skipping: stable types (an all-`val` data class of stable types) by `equals`, unstable ones (classes with `var`s, view models) by identity. Prism also compares an all-`val` data class holding a `List` by `==`, where Compose calls it unstable and compares by identity (`user-code.md` §9): it never recomposes more than Compose, and skips when an equal copy arrives. A data class with a `var` property is compared by identity, as Compose does.

**What skipping costs**: a model of ten properties passed again as the same object costs one compare (0.4 ns measured for `==` on the same object); an equal copy (a new object after a `copy` that changed nothing this composable reads) costs the ten compares of the generated `equals` (target 2.5 ns). A `List<Model>` parameter is compared by identity (`kotlin-collections` D15), one compare whatever its length; a lazy list's rows each compare their own model, so 1,000 rows passed the same objects cost about 0.5 µs a pass, against a 1 ms frame budget.

**Why this packet does it**: today no class value is keepable (probed), so a data class parameter would make its composable never skip, a regression for every struct model the collections' flag day converts (a `Copy` struct is keepable by `==` today). It is stage 4's "Compose keeps by sharing" for the classes; `kotlin-collections` D15 does the same for collections (Reconciliation). Cost: compile time, one predicate per parameter type; run time, a retain when an argument is kept anew and one compare per kept argument per pass.

### D9. Enum classes: the ordinal in typed code, an immediate in a word

**Decision.** An enum class value is **its ordinal**, a 32-bit integer, in typed code (`Representation::Scalar(I32)`), and in a word **a narrow immediate** whose type id is the enum class's, assigned by the registry at link from its fingerprint (`code-generation`, "Type Ids Are Assigned When a Unit Is Linked"), with the ordinal as payload. `E?` is the word (null, or the immediate). So an enum in an `Any`, a list, a map key or a state allocates nothing and is never counted; `==`, `===`, `<` and a `when` over entries compare integers; the descriptor published for the id carries the equality, hash and text entries (the text and hash from static tables, no initialization needed).

**Properties, members, entries with bodies.** An enum class whose entries pass constructor arguments or whose body declares stored properties has an **entry table**: one object per entry of a hidden final class holding those properties, in one storage of N references initialized together on first access by the top-level value mechanism (its state byte, its protected call, its rule for an initializer that raises). `Color.Red.rgb` is the table's check, a load of the entry's object and a load of the property. An enum without properties (`Filter { All, Active, Done }`, `Op { Plus, Times }` with bodies but no state) has no table and no initialization: `name`, `ordinal`, `toString()` and `hashCode()` come from static data of the unit. A member function takes the ordinal as its receiver; inside it `this` is the entry. A member that entries override (`abstract fun apply(a: Int, b: Int): Int` with `Plus { override fun apply(...) = a + b }`) is one function that switches on the ordinal and calls the entry's body, so no table of virtual members exists for enums and every call is direct. An entry body may override members and declare private functions; **a property declared in an entry's body is `E4044`, not supported yet** (Kotlin accepts it; it would need a class per such entry; rare).

**Measured, as stand-ins** (today's payload-free `enum` is the ordinal design's cost; a class with three top-level `val` instances is the object design's, read through today's top-level storage):

| ns per iteration over a baseline loop | enum (ordinal) | objects through top-level storage |
|---|---|---|
| choose one of three, `when` over it | 0.21 | 2.04 (`when (e.ordinal)`), 4.71 (`===` chain) |
| choose one, read a `String` property's `length` | — | 1.74 |
| choose one, store it in an `Any?` | 0.0 (a tag) | 2.83 |

**Rejected.** (a) *Entries as objects*, a reference to an immutable entry object in typed code (`generics.md` §3.2's row "an enum entry: a pointer"): every reference to an entry reads its storage (a check, a load and, today, a share: 1.4 ns more than a local), `when` loads the ordinal before switching, and the hot-reload story is worse (an old entry object outlives an edit of the entry list; an ordinal does not need to). It is what a Rust enum crosses as anyway (`interop.md`: "Plain enum: its ordinal"). (b) *A struct-like value with the properties inline*: copies every property at every use and has no word form. (c) *Tables of virtual members per entry* for bodies: an object per entry and an indirect call, where a switch over a handful of entries is direct.

**Kotlin's members** (each checked against Kotlin 2.1): `name` (`"Green"`), `ordinal` (1), `toString()` the name unless overridden, `compareTo` by ordinal (`Red.compareTo(Blue)` is -2; `Red < Blue`), `equals` and `hashCode` final. `hashCode()` is, for every entry, the hash of the text `<package>.<Enum>.<Entry>` (the `package` line, then the enclosing classes): on the JVM it is the identity hash, different on every run, so no port depends on its value, and this one is deterministic and is the formula Kotlin uses for a `data object` (below). `entries` is a `List<E>` built once (a hidden top-level `val` initialized with `listOf(...)`, so it is the old list before the collections' flag day and Kotlin's after, with no change here); `valueOf("Pink")` raises `IllegalArgumentException` with Kotlin's message, `No enum constant probe.Color.Pink`. `values()` waits for arrays and `enumValues<T>()` for `reified` (D23). An enum class implements `Comparable<E>` and the interfaces it lists: an interface call on its word goes through the registry's descriptor of its id, whose tables hold adapters that untag and call the member (`kotlin-collections` D17 builds this for `Int : Comparable<Int>`; task 5.2).

**Today's `enum`.** Payload-free enums are what enum classes replace one for one; enums with payloads become sealed hierarchies (`surface.md` §3). Both stay until stage 7 (D14).

**Costs.** Run time: an enum class value costs today's enum (0.21 ns per `when`), a property read about 1.5 ns (target in D20), a member call a direct call. Compile time: per enum class, a static table of names and hashes, one dispatch function per overridden member, and a descriptor; linear in entries (shape `enum-entries`, D19).

### D10. Objects, data objects and companion objects

- **`object Name [: Supertypes] { members }`** declares a final class `Name` without constructors and its one instance, held in a top-level storage of its file and made **on first access**, as a top-level value is initialized on first read (Kotlin initializes an object when its class is first used, which is the same moment for a program). Initialization runs the property initializers and `init` blocks in order (`classes`' construction); an access during its own initialization raises the top-level value's error ("object 'Registry' read during its own initialization"). **An initializer that raises leaves the object uninitialized, and the next access runs it again**: Prism's rule for top-level values (`error-unwinding`), where the JVM answers every later access with `NoClassDefFoundError`; a difference only for a program whose object initializer throws (listed in "Decisions a Kotlin developer would notice").
- **Reading an object** takes no share: its storage is never written while `main` runs (a reload that replaces it keeps the old storage valid, `hot-reload`), so a read is a borrowed read. Target: an object's member access at most 0.5 ns over a local's (today's top-level class value: +1.4 ns, measured, a check and a share).
- **`data object`**: `toString()` is its simple name (`Loading`), `hashCode()` the hash of `<package>.<qualified name>` (Kotlin 2.1: `probe.UiState.Loading` hashes to 2020252717, which is what it printed), `equals` identity (one instance; Kotlin's generated `equals` tests the class, which gives the same answer). A plain `object` keeps `Any`'s defaults (`main::Name@<hash>`).
- **`companion object [Name] [: Supertypes] { members }`** in a class or an interface is a nested object named `Companion` unless named. `C.member` reads a companion member when `C` has no nested class, object or entry of that name; `C` alone in a value position is the companion (`modifier: Modifier = Modifier` with `interface Modifier { companion object : Modifier }`); companion members see the class's private members. It is initialized on its own first access, where the JVM initializes it with its class: a difference for a companion whose initializer has side effects and a class constructed before the companion is used. Cost: one more lookup step for `C.name`, in the name resolution that already finds nested classes. It is included because it costs that lookup (Compose's `Modifier`, factory functions `Todo.create()` and constants `Todo.MAX` are written with it); `ROADMAP.md`'s "Static and companion functions" and "Companion constants" (`Int.MAX_VALUE`) follow from it, the latter as members the library declares on the built-in types (a follow-up).
- **`const val`** is allowed in objects and companions, as at top level.
- **Hot reload**: an object's instance is kept across a reload that keeps its class's layout and tables; an edit of its initializers does not run them again (they ran; the instance is user state, like any object made before the edit); a layout or tables change runs `main` again (D-016, D-019).
- **ABI**: an exported object is a class entry marked `object` (no constructor) plus its storage symbol; a companion is a nested object entry. Every exported member writes its type, as class members do (`E4043`).

**Rejected.** Objects created when the program starts (startup pays for objects never used, and initialization order across files would need an order Prism does not have); objects as top-level values written by the user (`val Registry = RegistryClass()`: not Kotlin's text).

### D11. Sealed hierarchies: subtypes in the sealed type's file

**Decision.** `sealed class` and `sealed interface` declare an abstract type whose **direct subtypes are declared in the same file** (top level or nested), as `surface.md` §1 decided and Kotlin required until 1.5. Phase 1 lists them in the sealed type's entry (names, kinds and visibility; a subtype that is not exported is counted, so an importer knows it cannot be exhaustive without `else`). A class, interface or object in another file listing a sealed type as a supertype is `E4045` ("'FeedUiState' is sealed: its subtypes are declared in its file"). A sealed class's constructors are `protected` or `private` (Kotlin's), and it cannot be constructed (`E4047`). Exhaustiveness over a sealed type in any file reads its entry only.

**Why not Kotlin's rule** (subtypes anywhere in the same package and module): the list of subtypes would depend on every file of a directory, which D-013 removed; a file checking a `when` would depend on files it does not import, which the hermetic-builds invariant forbids. **What D-013 does give a meaning to** is a sealed type whose subtypes are in files *it imports* (and that import it back: import cycles are allowed, `package-resolution`): its Phase 1 would read their headers, which they export anyway, and an importer's exhaustiveness would still read one entry. That keeps the invariants and is not the user's decision; it is a follow-up (`sealed-across-files` in `ROADMAP.md`), measured against need: the six study programs declare their two sealed hierarchies in one file each, nested; Compose samples do the same for UI states; the Kotlin code that fails to port is a larger app's navigation routes or events spread one per feature file, which a port moves into one file or leaves unsealed with an `else` branch.

**Cost.** Phase 1: one pass over the file's classes. Exhaustiveness: linear in the subtypes (D12). Run time: a sealed type is an abstract class or an interface: tests and calls as `interfaces-and-inheritance` built them.

### D12. Kotlin's `when` beside today's patterns

- **Conditions.** A branch of a `when` with a subject takes, separated by commas, Kotlin's conditions: `is T` and `!is T` (a type test of the subject, with `type-system`'s rules for type arguments), `in e` and `!in e` (`e.contains(subject)` through an operator member or extension; `in a..b` and `in a..<b` keep today's range test), and value expressions compared with `==`; and today's patterns, which only `struct`s and `enum`s use (constructor patterns, `val x` bindings, `_`). `else` as before. A guard follows the conditions: `is FeedUiState.Success if state.isRefreshing ->`, Kotlin 2.2's syntax and Prism's since `payload-patterns` (experimental in Kotlin 2.1 behind `-Xwhen-guards`, probed; Kotlin 2.2 rejects a guard on a branch of several conditions, which Prism accepts: harmless).
- **Smart casts.** In a branch whose conditions are all `is` tests, a stable subject (a stable path, or the `val` of `when (val s = e)`) has the facts the tests give, joined as type facts join (`type-system`, "Type Facts Meet at Joins"): `is A ->` narrows to `A`, `is A, is B ->` to their common supertype when one is the other's. A branch's guard and body see them. This is the flow pass's `is` facts, given at the branch as `if (x is A)` gives them.
- **Exhaustiveness.** The usefulness algorithm (`exhaustiveness.rs`) gains two kinds of constructors: a sealed type's direct subtypes (a sealed subtype nested: `is S2` covers it, `is C` covers part of it) and an enum class's entries; `is T` is a constructor pattern for `T`'s place in the hierarchy, a value naming an object or an entry covers it, `null` and `Boolean` as before. A `when` used as a value must be exhaustive, as now; **a `when` statement whose subject is a sealed type or an enum class (or a nullable of one) must be exhaustive too**, Kotlin's rule since 1.7 (probed: "'when' expression must be exhaustive. Add the 'B', 'C' branches or an 'else' branch"). Prism keeps accepting non-exhaustive statements over `Boolean` and over today's `enum`, which Kotlin rejects for `Boolean`: harmless, and the old forms' fixtures keep their meaning. `E4009` names what is missing in Kotlin's form: `is Expr.Call`, `Color.Blue`, `FeedUiState.Loading`, `null`.
- **Bare entry names.** Inside an enum class's body, and in a `when` whose subject is an enum class, a bare entry name (`All ->`) is the entry: the first is Kotlin's scoping, the second is today's rule for Prism's enums and Kotlin 2.2's context-sensitive resolution (experimental there).
- **Run time.** Branches are tested in order (`execution`, "When Branches Evaluate in Order"); `is` lowers to the type-test rvalue (a display compare for a class, a directory probe for an interface, a tag compare for an enum class in a word); a `when` over an enum class's value is a switch. An exhaustive `when` without `else` over a sealed type or an enum class gets a branch raising `NoWhenBranchMatchedException` (Kotlin's), reachable only when a reload changed a type under a running program (D16).
- **One construct.** Patterns and conditions share the branch list, the guard, the evaluation order and the exhaustiveness algorithm; nothing forbids mixing them, and nothing needs to: patterns take apart structs and enums, conditions test classes. Stage 7 deletes the patterns (`surface.md` §3).
- **Cost.** Each condition is checked once; exhaustiveness is linear in the subtypes or entries per branch (shapes `sealed-whens` and `enum-entries`, D19).

### D13. Type aliases (a separable group)

`typealias Name<T, …> = Type` at top level, with a visibility, expanded at each use (`Handler` is `(Event) -> Unit` everywhere, `typealias Grid<T> = List<List<T>>`). A type alias of a class type is also its constructor (`typealias P = Pair<Int, Int>; P(1, 2)`), as in Kotlin. An exported alias's entry is its written expansion, so its users' check keys cover it; an alias more visible than a type it names, or one that reaches itself, is the new `E4050` (`InvalidTypeAlias`, Kotlin's "recursive type alias" and "exposes"); a wrong argument count is `E4020`. Nested aliases (Kotlin 2.2, experimental) are not supported. **Why here:** it is small (a declaration kind, a lookup, a substitution) and independent of the rest, so group 8 may land alone or move to another packet without changing any other group. Cost: an expansion per use, linear in the alias's size.

### D14. Today's `struct` and `enum`: kept beside the new forms until stage 7 (for the owner)

**Counts** at `1947a08b` (a script over the sources, in the scratch directory):

| Where | `struct` declarations | of which `Copy` | with a `var` field | `enum` declarations | with payloads |
|---|---|---|---|---|---|
| fixtures (about 3,900 cases) | 1,603 in about 1,190 cases | 285 | 430 | 182 in 177 cases | 143 |
| library | 43 in 28 files | 38, the toolkit's value types in 24 files (`Dp`, `Color`, `Constraints`, `TextStyle`, modifier elements) | 2 (state, state list) | 1 (`modifier.prism`) | 1 |
| examples | 7 in 5 files | 1 | 2 | 4 | 3 |

**Options.** (a) **Keep both until stage 7 (recommended).** Packet 20's codemod rewrites them once, mechanically (an all-`val` struct becomes a data class, a struct with `var`s a class, a `Copy` toolkit struct a value class once `value-classes` lands, a payload enum a sealed interface with data classes and data objects, a plain enum an enum class), together with the memory syntax those fixtures also use. Meanwhile a user sees two ways to write a model: the guide teaches only the Kotlin forms, names `struct` and `enum` as Prism's earlier forms kept for old code, and the errors that suggest a model (`E4048`'s help, `E4039`'s) name `data class` and `enum class`. This packet converts only what Kotlin code writes with the new forms and nothing else holds: the todo app's `enum Filter` becomes `enum class Filter` with `shows` as a member (todo.kt's own text), and the `Filters` list becomes `Filter.entries`. (b) **Convert in this packet**: a flag day over about 1,370 cases, most of which test the old model's moves, borrows and patterns and would change meaning (a moved struct is a shared data class; a borrowed field is a read), duplicating stage 7's codemod, which must rewrite the same files for `&`, `Rc` and `.clone()` anyway. (c) **Convert only the payload-free enums** (39 fixture cases and 1 example): small, but it makes the old `enum` keyword mean payload enums only, a third state of the language for a few cases.

**The collections' flag day** converts its 90 or so struct-element cases and the examples' list models to data classes (all `val`) or classes (the todo item holds its state, as Kotlin's `TodoItem` is a class), and its one enum element to an enum class, all after stopping point 1.

**The toolkit's value types** (`Dp`, `Color`, `Size`, `Constraints`, modifier elements, 38 `Copy` structs) stay structs held inline until `value-classes` (D15): as data classes they would allocate per value, and they are on every layout and draw path.

**Behaviour a conversion changes**, said for the flag day and the codemod: `==` on floating-point fields becomes Kotlin's (`NaN == NaN`, `0.0 != -0.0`); a model becomes shared, so a `var` property written through one variable is seen through all (structs with `var` fields become classes, never data classes, by the codemod's rule); destructuring goes from field names to positions.

### D15. Value classes: cut to `value-classes`

`value class Dp(val value: Float)` is in `surface.md`'s row 12, but it is neither small nor independent here: its values are the underlying value in typed code (a new representation through calls, layouts, glue and adapters), immediates of a registered id or boxes in a word (`generics.md` §3.1), `===` rejected, interop as the underlying type, and its purpose is the toolkit's 38 `Copy` structs, whose conversion is a flag day of the toolkit's signatures with its own frame and allocation records to hold. Enum classes use the registry's ids first (D9), which retires the mechanism's first risk. `value-classes` follows this packet (size M), and with it the decision of D5 is tested in practice.

### D16. Hot reload

- **Data classes**: a class's rules (D-016, D-019). A property list edit changes the layout and runs `main` again; generated glue is replaced with its unit; objects made before an edit that keeps the layout keep their values, compared and printed by the new glue.
- **Enum classes**: the fingerprint covers the entries in order and the constructor's property types, so adding, removing, renaming or reordering entries gives a new type id and a new layout of the entry table: `main` runs again, with `reload: the entries of <module>::<Enum> changed; running main again`. Editing an entry's arguments changes the table's initializer hash: the table is initialized again at its next access, and every ordinal held by the program still names its entry. Editing a member or an entry body reloads it like a function.
- **Objects**: D10.
- **Sealed types**: adding a subtype rechecks the files whose `when`s cover the type (its entry changed); a running `when` meeting an object of a class changed by a reload (whose old objects fail the new type's tests, `hot-reload`'s "An Object of a Changed Type Fails the Tests of the New Type") raises `NoWhenBranchMatchedException` and is recovered at its boundary.

### D17. Errors and the catalog

New code: **`E4050` `InvalidTypeAlias`** (D13), the next free code after `generic-classes`' `E4049` (task 1.1 checks that `class-constructors-and-overloads` took none). Rows edited in place: `E2001` (the forms no longer rejected; a destructuring entry in a `when` subject still rejected), `E4002` (`===` on an all-`val` data class, D5), `E4009` (names in Kotlin's form, statements over sealed types and enum classes), `E4010` (`copy` and `componentK` declared in a data class; duplicate entries), `E4024` (destructuring without `componentK`), `E4026` (data classes and enum classes have a text form), `E4035` (`componentN` conventions), `E4039` and `E4048` (enum classes have a word form; help for structs names `data class`), `E4044` (data class rules, entry-body properties, data class property types), `E4045` (a sealed type's subtype in another file), `E4047` (constructing an enum class, a sealed class or an object). Two run-time error kinds: `IllegalArgumentException` (`valueOf`) and `NoWhenBranchMatchedException`, with Kotlin's messages. No message uses the words owner, borrow, move or lifetime.

### D18. Kotlin fidelity: the generator and its oracle

`crates/prism-cli/tests/data_programs.rs` writes programs declaring data classes over every property type of D4 (NaN, `-0.0`, `Long.MIN_VALUE`, non-ASCII strings, nullables, nested data classes, enum classes, generic data classes over each), with bodies that declare `equals`, `hashCode` or `toString` or not, superclasses with `final` members; prints `==`, `hashCode()`, `toString()`, `copy` with each subset of named arguments, destructurings with `_`; enum classes with and without properties and bodies, printing `name`, `ordinal`, `compareTo`, `entries`, `valueOf` of a good and a bad name (the error's message), `when` over entries; sealed hierarchies two levels deep with objects and data objects matched by `is`, values and `else`, nullable subjects, guards. Each program is also rendered as Kotlin source; under `PRISM_DATA_KOTLIN=<dir>` the generator writes them, and the review runs 2,000 under Kotlin 2.1.10 offline and compares outputs line by line: a difference is a bug or a listed difference of the guide (an object's default text, `===` rejected under D5's (c), a data object's hash when the package line differs from Kotlin's package). The fixed seeds run in the suite.

### D19. Compile-time costs

- **Measured stand-in**: 256 classes of eight properties with their data members written as Kotlin source cost 398 ms to `main` against 43 ms for the same plain classes (front end 145 against 16 ms, code generation 238 against 26 ms), and their artifact 5.9 MB against 0.8 MB: +1.3 ms and +20 KB per data class. That is the cost this design avoids.
- **Targets** (task 10.2): a data class of eight properties adds at most 0.15 ms of front end and code generation and 4 KB of artifact over the same plain class, with its `copy`, `==` and a destructuring used once. Phase 1: the derived members are computed from the entry (linear in properties). Phase 2: `copy` and `componentN` are typed bodies of a few nodes; the glue is one function per member, linear in properties.
- **Shapes** in `compile_timing.rs`: `data-classes` (n data classes of eight properties, each constructed, copied, compared and destructured), `data-class-properties` (one data class of n properties, one `copy` naming one argument, one `==`), `enum-entries` (one enum class of n entries with a property and an overridden member, a `when` over all entries, `valueOf`), `sealed-whens` (one sealed interface of n data class subtypes and objects, a `when` with an `is` branch per subtype using its property), `objects` (n objects with two members each, each read), `type-aliases` (n aliases, each used). Bound: each stage at most x4.6 per x4 in instructions, and `when-patterns`, `enum-variants`, `class-objects`, `class-members` unmoved.

### D20. Run-time costs, measured and bounded

`crates/prism-cli/tests/data_timing.rs`, built like `class_timing.rs` (interleaved pairs against baselines), with these targets on the reference machine:

| Figure | Target |
|---|---|
| a data class `(Int, String, Boolean)` made and dropped, over a plain class with the same properties | +0.2 ns |
| `copy` changing one of three, over constructing it | +1.5 ns |
| `==` of two equal distinct data objects of three properties | 2.0 ns |
| `==` of two equal distinct data objects of ten `Int`s | 2.5 ns |
| `==` of a data object with itself | 0.5 ns |
| `hashCode()` of ten `Int`s | 2.5 ns |
| a `when` over an enum class of three entries | 0.3 ns (today's enum: 0.21) |
| an enum class property read (`String`) | 1.5 ns |
| an enum value stored in an `Any?` | 0.1 ns |
| an object's member access, over a local's | +0.5 ns |
| a `when` of three `is` branches over a sealed interface of final classes | 1.5 ns |

**Frames.** `app_frame_timing`'s records are held within 2% in instructions and exactly in allocations at each stopping point. The todo app changes in this packet only by its `Filter` becoming an enum class (the same ordinal, a member call where an extension was) and `Filter.entries` (a top-level list, as `Filters` was): no record moves. When the collections' flag day converts the todo item, it becomes a class (it holds its state, as Kotlin's `TodoItem` does), so its rows compare it by identity: one compare per row per pass, as the borrow's address today. If a model of the examples became an all-`val` data class passed to 1,000 rows, the same object passes each time and `==` stops at identity: about 0.5 µs a pass, 0.05% of the toggle frame's 1 ms budget of processor time and 0.1% of its 3.9 million instructions (the record's tolerance is 2%). Gate 3's margins are wide: toggle and typing frames take 0.2 to 0.3 ms of a 1 ms budget at the 99th percentile.

### D21. Staging: green at every commit, three stopping points

| Group | What | State after |
|---|---|---|
| 1 | Reconcile; baselines; `data_timing.rs` stand-ins | |
| 2 | Data classes: syntax, ABI, rules, `copy`, `componentN`, glue for `equals`, `hashCode`, `toString`, generic data classes, `hashCode()` of scalars | |
| 3 | Destructuring through `componentN`; identity (D5); composables keep objects (D8); timing and shapes for data classes | a checkpoint: the collections' tasks 5.1 to 5.3 may start |
| 4 | Enum classes' core: syntax, ABI, the ordinal and the word, `name`, `ordinal`, `toString`, `hashCode`, order, `entries`, `valueOf`, `when` over entries with exhaustiveness, properties and members with the entry table, kept by composables | **Stopping point 1** (implementer 1): what the collections' flag day needs, data classes and enum classes as elements; its task 5.4 may start |
| 5 | Entries with bodies, interfaces and `Comparable`, hot reload of enums, the todo app's `Filter`, shapes | |
| 6 | Objects, data objects, companion objects | **Stopping point 2** (implementer 2): every declaration form but sealed types |
| 7 | Sealed hierarchies and Kotlin's `when`: conditions, smart casts, exhaustiveness, statements, the run-time error; the study programs' lines as fixtures | |
| 8 | Type aliases (separable) | |
| 9 | The generator and Kotlin's oracle | |
| 10 | Measurements, shapes, documents | **Stopping point 3** (implementer 3): archive-ready |

**What `kotlin-collections` group 5 needs**, exactly: groups 2 and 3 before its tasks 5.2 and 5.4 (struct elements become data classes or classes, and keep skipping), and group 4 before 5.4 (its one enum-element fixture and the todo app's `Filters`, as `List<Filter>` of an enum class or `Filter.entries`, which the owner's answer to its D5 says wait for this packet's enum classes). So stopping point 1 is after group 4. Nothing of groups 5 to 10 is needed by it: entries with bodies, enums implementing interfaces, objects, sealed types and `when`'s new conditions are what Kotlin code writes, not what the flag day converts. Group 3 is a checkpoint where the collections' preparatory tasks may begin, the suite green; implementer 1 continues to group 4. Rollback is by revert, group by group: no group deletes anything.

### D22. Interoperability with Rust

A Rust struct with public fields crosses as a data class of `val`s (`interop.md` §4): its layout, descriptor and equality, hash and text entries come from the macro, and the compiler derives `copy` and `componentN` from the binding record's field list exactly as D6 derives them from a Prism header, so the two kinds of data class are one to the runtime and to callers. A plain Rust enum crosses as its ordinal (D9's representation, no conversion); a Rust enum with data crosses as a sealed class whose variants keep their names (D11; the record lists its subtypes, as a sealed type's entry does). Nothing here is built for Rust; the decisions keep its path straight.

### D23. Scope cuts, stated

Value classes (D15); inline storage of data classes (D5); `values()` and the `Array` it returns; `enumValues<T>()` and `enumValueOf<T>()` (`reified`); `EnumSet`, `EnumMap`; `Enum<E>` as a written type or bound; properties in an entry's body; sealed subtypes in other files (D11); local object declarations; nested type aliases; function types as data class or enum properties (`shared-function-values`); a `when` subject destructured (`when (val (a, b) = p)`, also not Kotlin); `@JvmStatic` and `@JvmField` (accepted, ignored). Each rejection names what it waits for.

## The study programs' lines

Every line of `docs/design/studies/user-code-samples/*.kt` that declares or uses a data class, `copy`, destructuring, an enum class, a sealed type, an object or Kotlin's `when` over them. "Group" is when it becomes writable as Kotlin writes it; "waits" names what else the line needs.

| Lines | What | Writable | Waits |
|---|---|---|---|
| chat.kt 56 | `data class Message(val id: Long, val author: String, val text: String, val sentAt: Long)` | group 2 | |
| chat.kt 68, 101 | `Message(id++, Contact, ...)` | group 2 | `random()` (tier 2), `System.currentTimeMillis()` (`kotlin.time`), flows |
| chat.kt 81, 84 | `List<Pair<String, Int>>`, `it.second` | `Pair` as a data class after group 2 | `kotlin-collections` |
| chat.kt 241 | `forEach { (author, count) -> ... }` | group 3 | `kotlin-collections` (`Pair`'s `componentN`) |
| feed.kt 60 to 67 | `data class Post(val id: Int, ...)` | group 2 | |
| feed.kt 85 to 92 | `Post(id = id, author = ..., ...)` | group 2 | `List(30) { }` (`shared-function-values`) |
| feed.kt 97 to 101 | `sealed interface FeedUiState { data object Loading : FeedUiState; data class Success(val posts: List<Post>, val isRefreshing: Boolean = false) : FeedUiState; data class Error(val message: String) : FeedUiState }` | groups 6 and 7 | `List<Post>` as a property: `kotlin-collections`' flag day |
| feed.kt 104 | `MutableStateFlow<FeedUiState>(FeedUiState.Loading)` | `FeedUiState.Loading`, group 6 | `coroutines-surface` |
| feed.kt 114 to 117 | `when (state) { is FeedUiState.Success -> state.copy(isRefreshing = true); else -> FeedUiState.Loading }` | group 7 | the `update { }` around it (`coroutines-surface`) |
| feed.kt 120, 122 | `FeedUiState.Success(repository.loadPosts())`, `FeedUiState.Error(e.message ?: "...")` | group 7 | `try`/`catch` (`exceptions-surface`), `suspend` |
| feed.kt 128 | `(uiState.value as? FeedUiState.Success)?.posts?.firstOrNull { it.id == id }` | group 7 | `firstOrNull` (`kotlin-collections`) |
| feed.kt 170 to 178 | `when (val state = uiState) { FeedUiState.Loading -> CircularProgressIndicator(); is FeedUiState.Error -> ErrorMessage(state.message, ...); is FeedUiState.Success -> PullToRefreshBox(...) { ... } }` | group 7 (a `when` in a composable with an object branch and two `is` branches) | `by collectAsState()` (`operators-and-delegation`, stage 4), `viewModel::refresh`, the toolkit's components |
| settings.kt 43 to 61 | `data class SettingsUiState(val displayName: String = "", ...) { val displayNameError: String? get() = when { ... }; ... }` | group 2 | `EmailPattern.matches` (`Regex`, tier 2) |
| settings.kt 64, 67 | `var uiState by mutableStateOf(SettingsUiState())` | the data class in a state, group 2 | `by` (`operators-and-delegation`) |
| settings.kt 69 | `uiState.isValid && uiState != saved` | group 2 | |
| settings.kt 72, 76, 80 to 83, 87, 91 | `uiState = uiState.copy(displayName = name)` and four more | group 2 | |
| settings.kt 99 | `SettingsUiState(darkTheme = uiState.darkTheme)` | group 2 | |
| todo.kt 46 to 56 | `enum class TodoFilter(val label: String) { All("All"), ...; fun shows(item: TodoItem): Boolean = when (this) { All -> true; Active -> !item.done; Done -> item.done } }` | group 4 | `item.done` read through `by` (`operators-and-delegation`) |
| todo.kt 62 | `var filter by mutableStateOf(TodoFilter.All)` | the enum in a state, group 4 | `by` |
| todo.kt 88, 140, 141, 147 | `fun select(filter: TodoFilter)`, `selected: TodoFilter`, `onSelect: (TodoFilter) -> Unit`, `filter == selected` | group 4 (and group 3's keeping, for the composable parameter) | |
| todo.kt 145 | `TodoFilter.entries.forEach { filter -> ... }` | group 4 | |
| calc.kt 9 to 15 | `sealed interface Expr { data class Num(val value: Double) : Expr; ...; data class Call(val function: String, val args: List<Expr>) : Expr }` | group 7 | `List<Expr>` as a property: the collections' flag day |
| calc.kt 37, 38, 49, 50, 58, 60, 80, 85 | `Expr.Binary('+', left, term())`, `Expr.Neg(factor())`, `Expr.Num(value)`, `Expr.Call(name, arguments())`, `Expr.Var(name)` | group 7 | |
| calc.kt 126 to 153 | `fun evaluate(expr: Expr, variables: Map<String, Double>): Double = when (expr) { is Expr.Num -> expr.value; ... }` with `when (expr.op) { '+' -> ...; else -> throw ... }` | group 7 | `throw` (`exceptions-surface`), `Map` (`kotlin-collections`), `pow` (tier 2) |
| calc.kt 155 to 161 | `fun variablesOf(expr: Expr): Set<String> = when (expr) { is Expr.Num -> emptySet(); ... }` | group 7 | `Set`, `setOf`, `flatMap`, `+` (`kotlin-collections`) |

counter.kt has none. Of the 25 rows, 13 are writable as Kotlin writes them with this packet alone (the declarations of `Message`, `Post`, `SettingsUiState` and its five `copy` lines, `!=`, the constructions, the `when`s over `FeedUiState` and `Expr` without their collection or exception parts, `TodoFilter` and its uses), 12 have this packet's part writable and wait for another packet for the rest of the line (`kotlin-collections` 6, `operators-and-delegation` 4, `coroutines-surface` 3, `exceptions-surface` 2, tier 2 3, some rows waiting for two). None waits for something this packet cuts.

## Decisions a Kotlin developer would notice

1. **`===` on a data class whose properties are all `val` is an error**; write `==` (D5, if the owner takes (c)).
2. **A sealed type's subtypes are declared in its file** (D11; `surface.md` already lists it).
3. **A data class property cannot hold a function type yet**, nor a `List` until the collections' flag day (D3).
4. **`values()`, `enumValues<T>()`, `EnumSet` and `EnumMap` do not exist**; `entries` does (D9, D23).
5. **A property declared inside an enum entry's body is rejected** (D9).
6. **An enum entry's `hashCode()` is a fixed hash of its qualified name**, where the JVM's changes every run (D9).
7. **An object or companion whose initializer threw is initialized again at the next access**, where the JVM throws `NoClassDefFoundError`; a companion is initialized at its own first access, not with its class (D10).
8. **A plain object's default `toString()` is `main::Name@1f2e`**, the format of every class's default text (`classes`).
9. **A `when` statement over `Boolean` need not be exhaustive** (Kotlin requires it); over a sealed type or an enum class it must be, as in Kotlin (D12).
10. **Value classes do not exist yet** (D15).
11. **`copy` has its primary constructor's visibility**, Kotlin 2.2's rule, which 2.1 only warns about (D3).
12. **`struct` and `enum` are still accepted**, and destructure and match differently (by field name and with constructor patterns); the guide calls them old forms (D14).

## Risks / Trade-offs

- **[The generated glue disagrees with Kotlin on an edge]** → D4's table is checked line by line against Kotlin 2.1 by the generator (D18); NaN, `-0.0`, `Long.MIN_VALUE`, surrogates and nullables are in its inputs.
- **[`==` from glue calls a user `equals` that raises, and the error is lost or ends the program]** → glue calls entries from generated code (D4); a fixture raises inside a nested property's `equals` reached from a composable's comparison and from a `when` value condition, and checks the handler gets it.
- **[Keeping class values in composables changes which composables skip]** → it only adds skipping where a parameter was not keepable; the `compose` fixtures and the example sessions are rerun, and `app_frame_timing`'s records held; a composable that relied on running every pass (none in the examples) would now skip, as in Compose.
- **[The ordinal representation of enum classes meets an interface call or a reload in a way objects would not]** → interface calls go through the registry's descriptor (one mechanism with `Int : Comparable`); a reload that changes the entries restarts `main`, so no ordinal outlives its meaning; the generator mixes enum values through `Any`, lists and `when`.
- **[An exhaustive `when` statement over an enum class breaks code ported from an older Kotlin]** → Kotlin itself requires it since 1.7; `E4009` names the missing branch and suggests `else`.
- **[Two kinds of model confuse users until stage 7]** → the guide teaches one; errors suggest the new forms; the examples' plain enum is converted now.
- **[Reconciliation with `generic-classes` and `kotlin-collections` moves blocks under this delta]** → task 1.1, as in Reconciliation.

## What a reviewer should attack

1. **D3 and D4 against Kotlin**: every row of D4's table, a data class over a generic data class over a nullable enum, a body that declares `equals` but not `hashCode`, a superclass with a `final toString`, a private constructor and `copy` from another file, `copy` of a generic data class at a narrower argument, a data class holding itself through a `var` printed (must raise its stack overflow, not crash).
2. **D5**: `===` through every path that can hide the type: a type parameter, `Any`, a smart-cast variable, a `when` value condition (`when (x) { someDataObject -> }` compares by `==`), an interface value whose class is a data class.
3. **D6**: another file calling `copy` with named and default arguments after the property list changed (the importer must be rechecked), an edit of a body property (must not be), a private property's `componentN` from another file (`E4007`).
4. **D8**: a data class kept by a composable whose `equals` was overridden to raise; a kept object replaced by an equal copy (all-`val`: skips; with a `var`: runs); a kept object released when its group goes (`--check-allocations`).
5. **D9**: an enum value through `Any`, `List<Any>`, `Any?` and back with `as`; `valueOf` of every entry and of a near miss; an entry table whose initializer raises, then a second access; a property read during the table's own initialization (an entry argument reading another entry's property); entries with bodies calling `super`-less defaults; an interface call on an enum in a word after a reload.
6. **D10**: an object read during its own initialization, through a member that reads it; two objects whose initializers read each other; an object's instance after a reload that edits an initializer; a companion as a value (`Modifier`) and as a receiver.
7. **D11, D12**: exhaustiveness over a sealed type with a sealed subtype, an object, a data object, a private subtype, an enum subtype, a nullable subject, guards (a guarded branch covers nothing), `is` of a subtype's subtype; smart casts in `is A, is B ->`; a `when` statement over a sealed type in another file after a subtype is added (the importer must be rechecked and fail); the run-time error after a reload.
8. **D19, D20**: the shapes and the timing targets, the frame records.

## The decisions I am least sure of

1. **D5's (c)**: it rejects working Kotlin to keep an optimization possible that no packet has planned; (b) is simpler and is Kotlin, and value classes may be where unboxing belongs.
2. **D9's ordinal representation**: it is faster and allocation-free, but it is the first user of registered type ids and of interface calls on user immediates, and it splits an enum's state into a static part and a lazily built table; objects (rejected (a)) would reuse classes wholesale.
3. **D8 in this packet**: keeping every class value by identity is stage 4's work brought forward; it is needed for converted models to keep skipping, but it changes the skipping of composables that take classes today by borrow only where they move to by-value parameters.
4. **D10's retry after a failed initializer**: consistent with top-level values, different from the JVM.
5. **D3's property-type rule**: rejecting `List` properties until the flag day makes data classes less useful for one packet's span; cloning lists in `copy` was the alternative.

## What the apply changed

Implementer 1 (groups 1 to 4), each item with its reason and cost.

**Group 2.**

1. **The generated members are declared by the parser, from the header** (`prism_ast::ClassDecl::data_members`, `crates/prism-ast/src/data_class.rs`), put before the written members and flagged `generated`, rather than derived again from a `data` flag by each importer (D6). The entry then lists them as it lists written members, marked `generated` (a bit of its hash), and every file that reads the entry, its own included, sees one set: one function derives them, as D6 asks, and nothing about bodies enters the entry. The dependency is the same: they are a function of the primary constructor, which the entry already covers. `prism abi` prints them with ` (generated)`. Cost: per data class, `2 + n` small declarations checked as written ones (a construction and `n` property reads); no member is synthesized for a class that is not a data class. The formatter skips them. Private members are not in an entry, as for any class, so the private `component2` of the scenario "The ABI of a data class" is not printed (calling it from another file is `E4006`, not `E4007`).
2. **`copy` and `componentK` are ordinary members with bodies** (`copy` constructs the class from its parameters, each defaulting to `this.p`; `componentK` reads `this.pk`), checked and compiled as written members. `copy`'s parameter types carry `@UnsafeVariance`, as Kotlin's generated `copy` does, so `data class Pair<out A, out B>` is accepted. `copy` takes its span from the constructor's parameter list: a member whose span is the class name's was taken for the constructor's body and never compiled.
3. **`equals`, `hashCode` and `toString` are declarations without a body** registered as overrides of `Any`'s members, so the class's table, its descriptor's adapters and every call (`p.toString()`, `"$p"`, `println(p)`, a word's `==`) reach them as any override; their code is glue of the layout (`crates/prism-codegen/src/data_classes.rs`), one function each, with the member's signature (receiver and argument taken as owned and released). Properties of object, interface and word type are compared, hashed and printed through the comparison expansion and the runtime's word entries (`prism_rt_word_hash`, `prism_rt_word_to_string`), which call a user's `equals`, `hashCode` or `toString` through the protected call and end the program if it raises (D10 of `error-unwinding`), as `==` on any class does today. **So D4's "an error raised in a user's `equals` inside a data class's `equals` unwinds to the program's handler" is not met**: it ends the program (the scenario "An equals that raises inside a data class's equals" has no fixture). Making `==` a raise site, with records for its operands, is left as a follow-up (`ROADMAP.md`); it applies to `==` on every class, not only data classes. `kotlin-collections` D9's helper did not exist; nothing was built in `codegen/src/word.rs`.
4. **`==` on a data class value calls its generated `equals` directly**, through its slot, without the descriptor test and without the protected call, since the glue raises nothing of its own. Another file's `==` does the same (the entry says which members are generated).
5. **A member a superclass declares `final`** is still a member of the data class (its entry lists it, so no importer's table differs from the declaring file's); its glue calls the superclass's through the protected call, and the class prints `base` as Kotlin does.
6. **A `Copy` enum property** (Prism's `enum`, kept by D14) hashes as its variant's index and prints its variant's name, payloads left out: no Kotlin counterpart exists, and stage 7 removes the form.
7. **A plain fix found on the way**: another file's call of a member whose default reads the receiver (`fun next(step: Int = this.step)`, and so every `copy` that leaves a later property to its default) passed no receiver to the default's generator and crashed: the entry computed the defaults' inputs without the receiver. Fixed in `prism-abi` (`parameters(.., receiver)`), with the fixture `copying-with-named-arguments-from-another-file--later-properties-from-the-receiver`.
8. **`vararg val xs: Int`** (Kotlin's order) is parsed and rejected by the type checker (`E4044`, for any class), where the parser rejected it (`E2001`): the data class rules of D3 name it.
9. **`hashCode()` of `Long`, `Float` and `Double`** calls three new runtime entries (`prism_rt_long_hash`, `prism_rt_float_hash`, `prism_rt_double_hash`); the others are written in Prism.
10. **The generator**: `crates/prism-cli/tests/data_class_programs.rs` (task 2.4's "a small differential script", ahead of group 9): random data classes over fourteen property types with edge values, their text, hash, `==` and `copy` computed by an oracle of Kotlin's rules. 12 programs of 8 classes each (576 lines) were run under Kotlin 2.1.10 offline (`PRISM_DATA_CLASS_KOTLIN=<dir>`): no line differs; 40 programs pass in Prism. Every fixture asserting a text or a hash was also checked against Kotlin 2.1.10.

**Group 3.**

11. **Destructuring by position** (`checker/destructuring.rs`): a value that is not a struct (nor an enum, which keeps its error) is held in a local of its own (`destructured#N`: a share of an object read in place, or the temporary itself), unless it is a variable, and each entry is a `let` initialized by `componentK()`: plain statements of the typed tree, which the block puts before the last through `TypeChecker::statements_before`. A variable whose declared type is an object is known without reading it; any other value is inferred once and decides. A missing `componentK` is `E4024` with Kotlin's words; `_` calls nothing; a written type is checked as a local's. In the struct form, `_` is skipped and a written type is not checked (structs go at stage 7). `componentN` is an operator convention for members and extensions (`E4035`'s list).
12. **`for ((a, b) in xs)` and `{ (a, b) -> }` are taken apart by the parser**: the loop variable or the parameter gets a name no source spells (`destructured#loop`, `destructured#<index>`) and the body starts with the destructuring declaration of the entries from it, which every later stage sees as written code; the AST keeps the entries (`For::destructured`, `ClosureParameter::destructured`) for the formatter, which prints them and leaves the declaration out. Cost: one statement per destructured loop or parameter; no stage after the parser knows of it.
13. **Identity** (D5, the owner's answer): `===` and `!==` with an operand typed as a data class of `val`s, a `String`, or the nullable of one are `E4002` with help naming `==`, unless the other operand is `null`. The `strings` requirement "Identity of Strings Is Equality" is MODIFIED in this delta (`specs/strings/spec.md`); its fixture now tests strings through `Any` only, and `surface.md` §1 and §3.5, `generics.md` §3.5 and the guide say so. Through `Any`, `===` on two strings is still `==`, as before.
14. **Composables keep objects** (D8): `is_keepable` takes every object reference (a class's share, nullable or not; an interface value is a word and is not keepable yet, a follow-up). A kept object is a share the slot owns (`stability::is_kept_by_share`, used where strings were: the keep, the restart function's arguments, the read of a kept slot). The slot's descriptor compares an object by identity, or by `equals` for a data class of `val`s (`define_type_descriptor`), which is Compose's strong skipping. The example sessions and fixtures are unchanged.

15. **`==` calls a lent form of `equals`** (`<class>.equals#lent`, one more function per data class): the member takes its receiver and argument as owned, as every member does, so calling it from `==` cost two retains and two releases through the runtime; the lent form takes neither. With it, `==` of three properties went from +4.87 to +2.60 ns.

**Measurements of group 3 (task 3.4)**, release build at `457da5e8` plus this group, 2026-11-16 14:28 to 14:33, load averages 6 to 16 (other agents' builds):

| D20 figure | Measured | Target |
|---|---|---|
| a data class `(Int, String, Boolean)` made and dropped, over a plain class | −0.03 ns | +0.2 ns |
| `copy` changing one of three, over constructing it | +4.52 ns | +1.5 ns: **missed** |
| `==` of equal distinct objects of three properties | +2.60 ns | 2.0 ns: **missed** |
| `==` of equal distinct objects of ten `Int`s | +2.14 ns | 2.5 ns |
| `==` of an object with itself | +0.28 ns | 0.5 ns |
| `hashCode()` of ten `Int`s | +1.80 ns | 2.5 ns |

The stand-ins (members written as Kotlin's) at the same time: +4.32, +10.11, +9.69, +0.24 and +2.12 ns. `copy` misses because each property left to its default is a call of its generator (`copy#default(p)`), as for any member with defaults: a generated `copy` that reads the receiver's fields in place would meet it (a follow-up). `==` of three properties misses by the string comparison's call into the runtime; the `Int` and `Boolean` parts are inline.

D19's per-class target (256 classes of eight properties, each constructed, copied, compared and destructured once, against the same plain classes constructed twice and compared; `prism run --no-cache --timings`, medians of five): front end 90.0 against 29.6 ms and code generation 222.8 against 44.8 ms, so **+0.93 ms per data class against a target of 0.15 ms: missed** (the stand-in of D19 cost +1.3 ms); the CLIF text is 12.9 MB against 2.7 MB (machine code bytes were not measured). The cost is functions: a data class of eight properties compiles 21 functions beside its constructor (`copy`, eight generators of `copy`'s defaults, eight `componentK`, `equals`, its lent form, `hashCode`, `toString`), each with its prologue, stack check and slot. Generating `copy` without generators and `componentK` as glue read in place, or compiling a member only when another unit or a call uses it, are the follow-ups.

`compile_timing`: the new shape `data-classes` (`n / 8` data classes of eight properties, each constructed, copied, compared, hashed, printed and destructured) grows x4.07 at most in instructions (mir x4.60 in time once, under load). **`data-class-properties` (one data class of `n` properties) is quadratic: mir x16.2, borrow x17.8, lower x16.3, clif x12.9 per x4 in instructions.** The cause is not the data class: `DefaultInputs` is a 64-bit set, and a function of 64 parameters or more gives every default every input (`prism_ast::default_inputs`), so `copy`'s `n` generators take `n` parameters each. Any function with more than 63 parameters and defaults has the same cost; a data class of fewer than 64 properties is linear. The fix (a set without that limit) is in `ROADMAP.md`. `class-objects`, `class-members`, `deep-hierarchies` and `interface-calls` stayed within x4.39 in instructions (their time verdicts missed under load).

**Checkpoint (task 3.5).** The tested head of group 3 is `4b7497bd` ("Implement data-enum-sealed: destructuring, identity and composables"), a fast-forward of `main` at `457da5e8`: `cargo test --workspace` 6,051 passed, 0 failed; `fmt`, `clippy` and the examples' checks clean. `kotlin-collections` tasks 5.1 to 5.3 may start from it. Stopping point 1 is not reached: group 4 is not started. The whole `compile_timing` suite with `PRISM_ASSERT_TIMING=1` at that head (load 10 to 26): over a bound in instructions, `data-class-properties` (above) and `hierarchy-depth` (type x2.51 per x2), the latter the same on `main` at `457da5e8` (x2.52, measured on the same machine minutes apart), so not this packet's; `closures-kept-past-blocks` (borrow) and `generic-overrides` (type, mir) missed in time only.

**Left for the next implementer (group 4, enum classes' core, and stopping point 1).** Nothing of group 4 is built. The pieces this apply found on the way: the parser rejects `enum class` in `parse_declaration_after_annotations` and in class bodies (`parser/classes.rs`, "'enum' classes"); the AST of a data class's generated members (`prism_ast::data_class`) is the model for the generated `name`, `ordinal`, `compareTo`, `valueOf` and `entries`; the codegen's glue of data classes (`codegen/src/data_classes.rs`) is the model for an enum's equality, hash and text entries from static tables; `TypeTable::class(id).data` is where a record of the kind belongs (`DataClassDef`), encoded in `prism-mir/src/codec.rs`; the slot descriptor's comparison (`unit.rs`, `kept_by_identity`) is where an enum class value is compared by value. `kotlin-collections`' first part has landed with error kinds that print Kotlin's exception names, which `valueOf` can raise. The collections' flag day can rely on data classes now; its one enum element and the todo app's `Filters` wait for group 4.

## Migration Plan

The task groups of D21, each one commit (more where a group says so) with the suite green: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace` read from its `test result:` lines, `prism check` on every file under `examples/`, `prism fmt --check examples/`, `prism run --check-allocations examples/run/main.prism` and the four UI entries headless. Every group that touches a compiler crate runs `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` and names every shape over a bound in instructions. Rollback by revert, group by group; nothing is deleted.

## Open Questions

**For the owner**, each with a recommendation; implementers follow the recommendation unless answered otherwise:

1. **D5, identity of data classes.** (a) `===` means `==` on all-`val` data classes (the surface text; differs from Kotlin's results); (b) identity, as Kotlin (closes inline storage of data classes); (c) `===` rejected on a typed all-`val` data class, identity through words (no different result; inline storage stays possible). Recommended **(c)**; it touches `surface.md` §1, `generics.md` §3.5, `memory-model.md` item 2 and the guide's last line on `===`, which the orchestrator updates with a decision-log entry.
2. **D14, the old forms.** (a) keep `struct` and `enum` until stage 7, convert the todo app's plain enum only; (b) convert them here (about 1,370 fixture cases); (c) convert plain enums only (40 sites). Recommended **(a)**.
3. **D9, enum classes as ordinals and immediates** rather than objects: invisible to programs, but it makes enum classes the first user of registered type ids and is costly to change once Rust bindings map enums to ordinals. Recommended as designed.
4. **D8, class values kept by composables** in this packet rather than in stage 4. Recommended as designed (decision-log candidate with D5).

**For the user: none.** No decision here makes a file depend on a file it does not import or adds an input a file does not name: generated members come from a class's own header (D6), exhaustiveness from a sealed type's own entry (D11), and Kotlin's same-package rule for sealed subtypes, which would have been the user's to decide, is not proposed. Two existing questions widen in scope without changing: the restart of `main` on a layout change (question 5 of `north-star.md`) now also covers an edit of an enum's entries and of an object's layout (D16); and nothing here depends on question 1 (which collection names need no import), since `entries` is a `List` whatever the answer.


**Owner's answers, 2026-11-16.**

1. **D5, identity of data classes: (c).** `===` and `!==` with an operand typed as a data class whose properties are all `val` are rejected, with help naming `==`; a data class with a `var`, a data object and anything seen through `Any` or a type parameter keep identity. No program then prints something else than Kotlin does (D-017), and such a value may later be stored inline without any typed code noticing. `docs/design/surface.md` section 1, `generics.md` section 3.5 and the guide are corrected in the documents group to say this instead of "`===` means `==`". **The same rule now applies to `String`**, for the same reason: `strings-as-objects` made `===` mean `==` on strings, which gives a result Kotlin does not for two equal strings made apart; with this change `===` between two operands typed `String` is rejected with the same help (task 3.2 covers both; the `strings` requirement "identity on strings" is modified in this packet's deltas; fixtures that used `===` on strings are rewritten with `==`).
2. **D14, today's `struct` and `enum` stay until stage 7's codemod: accepted.** The guide says a model is a `data class` and an alternative a `sealed` type or an `enum class`; `struct` and the payload `enum` are described as the old forms, still accepted. The collections' flag day converts the structs it meets as list elements.
3. **D9, enum classes as the ordinal in typed code and an immediate in a word: accepted.**
4. **D8, composables keep class values by a share in this packet** (identity; `==` for a data class of `val`s): accepted. It is what lets a model object be a parameter of a composable that skips.
5. **D11, sealed subtypes in the sealed type's own file: accepted as the rule, not as a first cut.** Kotlin's same-package rule would make a `when`'s exhaustiveness depend on files the `when`'s file does not import, which the explicit-imports invariant (D-013) forbids; the error for a subtype elsewhere says to move it into the sealed type's file.
6. A decision-log entry for D5, D8, D9 and D14 is written when the change is archived.
