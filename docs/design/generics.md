# Generics over a Uniform Representation

**Status: accepted on 2026-11-14** ([D-009](../decision-log.md)).

- **(U), compiled once.** Type arguments are erased, as on the JVM. A generic function, class or interface has one compiled body over a 64-bit word: null, an object pointer, or a tagged immediate with a 32-bit payload. `Long`, `Double` and value classes over them are boxed in generic positions. `inline` functions are expanded at the call.
- **(R), one instance per representation class.** One instance for all object types and one per primitive or inline value type, unboxed storage, primitive type arguments invariant: .NET's shape, and `memory-model.md` as written.

How to read it: measured on the reference machine (M4 Pro, 14 cores) on 2026-11-14 while other agents built and tested: load averages of 2.2 to 6.6, and 88% to 90% idle during the micro-benchmarks. Every figure is a best of 3 to 9 runs. Compiler figures come from the release `prism` of 20:02 (commit `a1185f8d` plus the uncommitted pool allocator) and the `compile_timing` binary of 19:03. Programs and scripts are in `/private/tmp/claude-501/generics-study/`.

## The decision in brief

**(U), with seven precisions to the hypothesis.** Kotlin's semantics come back whole: `List<Int>` is a `List<Any>` and rule 7 of [`surface.md`](surface.md) goes. The run-time cost is small where UI code lives: tagging costs 0 to 0.2 ns per value, the six small kinds (`Int`, `Float`, `Char`, `Boolean`, `Byte`, `Short`) never allocate, a 64-bit box costs 1.0 to 1.6 ns, and a port of Compose boxes only where Compose on the JVM boxes. The compiler loses about 2,100 lines where stage 6 would add 1,300. §3 judges it in the owner's order.

The precisions: every unboxing is checked, so an unchecked cast fails as on the JVM instead of corrupting memory (§3.2); `Int?` is the word (§3.2); an override takes the convention of the member it overrides, so there are no bridge methods (§3.3); function values are uniform always, with a typed second entry kept for later (§3.3); `inline` bodies keep today's record mechanism, so the ABI hash still covers no body (§3.4); `===` on boxes means `==`, and on a typed data class of `val`s or `String` is rejected (§3.5); and bit 1 of the word is reserved for 64-bit immediates (§3.1).

## 1. Prior practice

| System | Generic code | Cost at run time | Cost at compile time |
|---|---|---|---|
| **JVM, Kotlin** | Erased: one body over references. A number is boxed when its type is a type argument or nullable; boxed `Integer`s from -128 to 127 are cached ([Kotlin numbers]). A value class is boxed whenever it is used as another type: a type parameter, an interface, a nullable ([Kotlin value classes]). A lambda is an object called virtually, which `inline` exists to remove ([Kotlin inline]). Kotlin/Native keeps the model, caching small boxes of the integer kinds ([K/N boxing]). | An allocation per boxed value, unless escape analysis removes it. | One body. |
| **.NET** | Code is shared only among instantiations over reference types; each value-type instantiation gets its own body. Shared code finds exact types in a dictionary filled on first use ([.NET shared generics]). | None for value types; a dictionary load, or a helper call on a miss, in shared code. | A body per value instantiation, in the JIT. |
| **Swift** | Unspecialized code is one body that receives a table of function pointers and a boxed value. The optimizer specializes only where the generic's definition is visible in the module being compiled ([Swift tips]). | Indirect calls and boxes across modules. | A body per visible specialization. |
| **Go 1.18** | One body per GC shape, all pointer types sharing one, plus a dictionary ([Go design]). | A benchmark calling a method on a type parameter: 7.18 µs against 5.06 µs hand-written, 17.6 µs with an interface argument ([Go generics]). | A body per shape. |
| **OCaml** | One body over a word: an integer when its lowest bit is set (63 bits), else a pointer. A float is a one-field block; arrays and records of floats only are unboxed ([RWO]). | Boxed floats where the optimizer does not unbox. Leroy found simple untyped unboxing as good as type-directed unboxing in the best case and clearly better in the worst ([Leroy 1997]). | One body. |
| **V8, JavaScriptCore** | One word. V8 without pointer compression kept a 32-bit small integer in the upper half of the word; with compression it has 31 bits; doubles are boxed ([V8]). JavaScriptCore keeps doubles immediate by adding 2^49 to their bits ([JSC]). Float self-tagging keeps low-bit tags and still avoids allocating nearly all floats ([Self-tagging]). | Tag tests everywhere; the optimizing tiers unbox. | One body per tier. |
| **Dart** | Reified but not specialized: a generic type keeps its type arguments at run time ([Dart generics]). The only immediates are small integers ([Dart GC]); doubles are boxed. The ahead-of-time compiler unboxes fields from a whole-program type-flow analysis ([Dart unboxing]). | Boxed doubles unless that analysis proves a field's type. | One body, and a whole-program analysis. |
| **Java, Valhalla** | JEP 401, a preview in JDK 28, adds identity-free value classes that the JVM may flatten, and makes the primitive wrappers value classes ([JEP 401], [JEP 401 news]). Generics stay erased. | Fewer allocations for boxes in fields and arrays. | One body. |

**Compose is written for erasure.** Compose 1.5 added `mutableIntStateOf` and its siblings so that values are tracked "without incurring penalties for autoboxing", with a lint that asks for them ([Compose 1.5]). `Offset` is a value class over a `Long` holding two floats, and `Constraints` one over a `Long` whose four integers are limited so that they fit ([Offset], [Constraints]): a value class wraps one value, so packing is the only way two floats stay unboxed. `androidx.collection` 1.4 added `IntList`, `LongFloatMap` and the rest, which hold primitives without boxing ([Collection 1.4]). A port uses these declarations as they are.

**Nobody with separate compilation specializes everything.** .NET and Go share code for pointers, and Swift specializes only what it can see. Those that specialize by default pay in build time or code size: Scala's `@specialized` duplicates a class up to ten times per type parameter, by the miniboxing project's account ([Miniboxing]).

**A uniform word is not a boxing design.** OCaml, V8 and Dart keep the common numbers immediate, and what added unboxing later (V8's tiers, Dart's analysis, Valhalla) changed no program's meaning.

## 2. Measurements

### Run time

Standalone Rust (`bench/uniform.rs`, `bench/counts.rs`) built with `rustc -O` and auto-vectorization off, since Cranelift, Prism's backend, has none. The word is the encoding of §3.1, and every untag is checked. A boxed `Long` or `Double` is a 32-byte cell from a size-class free list; an allocate and release pair measured 1.5 to 1.9 ns, against 1.5 in the migration study.

Nanoseconds per element, typed list → uniform list, over 1,000 elements unless said:

| Operation | `Int` | `Float` | `Long`, boxed | `Double`, boxed |
|---|---|---|---|---|
| Sum | 0.26 → 0.27 | 0.55 → 0.57 | 0.26 → 0.36 | 0.55 → 0.57 |
| Update in place | 0.26 → 0.28 | 0.26 → 0.32 | | |
| Map, lambda expanded | 0.34 → 0.38 | 0.35 → 0.53 | 0.34 → 1.30 | 0.36 → 1.48 |
| Map through a function value | 0.78 → 0.78 | 0.77 → 0.78 | 0.78 → 1.78 | 0.80 → 2.70 |
| Sort, comparison expanded | 4.1 → 4.7 | 5.8 → 5.8 | 4.2 → 6.5 | 5.9 → 7.4 |
| Sort, `compareTo` through a pointer | 4.1 → 10.6 | 5.8 → 12.4 | 4.2 → 13.6 | 5.9 → 15.1 |
| Sum of 1,000,000 | 0.25 → 0.28 | 0.63 → 0.59 | 0.26 → 0.41 | 0.63 → 0.68 |
| Sort of 1,000,000, expanded | 9.5 → 10.4 | 11.9 → 11.7 | 9.8 → 29.6 | 12.4 → 32.9 |

| Shape | Typed | Uniform |
|---|---|---|
| A chain of calls through a function value, each result the next argument: `(Int) -> Int`; `(Float) -> Float` | 1.01; 1.51 ns | 2.53; 5.60 ns |
| The same with argument and result boxed: `(Long) -> Long`; `(Double) -> Double` | 1.01; 1.50 | 2.64; 3.98 |
| A measure lambda per node: `Constraints` in, `IntSize` out, both boxed | 0.86 | 2.93 |
| An `Offset` per node: a value class in typed code against an object | 0.65 | 1.74 |
| 1,000 animated states, per state: `State<Float>` as a word; `State<Double>` with a new box per write | 0.35; 0.36 | 0.41; 0.52 |
| A count pair on a known object, and on a word that may be an immediate | 0.39 | 0.39 |
| `indexOf` over `Int`s, typed `==` against `==` on words | 0.25 | 0.25 |

- **Tagging is nearly free.** A checked untag adds 0.01 to 0.03 ns to a sum; an untag and a retag add 0.02 to 0.18 ns to an update or a map. The `Float` chain is the worst case, with four moves between float and integer registers on the critical path; independent calls show no difference.
- **A box costs 1.0 to 1.6 ns**, and a large shuffled list of boxes costs cache misses: sorting 1,000,000 boxed `Long`s is three times slower.
- **A comparison through a table costs more than the word.** `sorted()` on a uniform list of `Int` or `Float` takes 2.1 to 2.6 times a typed sort, because `compareTo` is an indirect call. `IntArray.sort()` is the typed column.
- **Memory.** An `Int` or `Float` element takes 8 bytes, not 4; a `Long` or `Double` 40, not 8.
- **What (R) could gain later.** With LLVM's vectorizer on, the typed `Int` sum drops to 0.03 ns and the in-place loops to 0.04 ns, six to nine times faster than the uniform loops. Only a future optimizing tier collects that, and the primitive arrays collect it under (U) too.

Against gate 3: a frame that boxed 10,000 values would spend 15 µs, 0.4% of 4 ms. Measure lambdas that box `Constraints` and a size cost a layout pass 2.1 µs per 1,000 nodes.

### What instances cost the compiler today

The counter needs 5 instances, the todo app 25, the stage 0 samples 10 to 27: few, because the library has 46 generic functions and no collection operators yet.

The `inst` stage of `compile_timing` covers planning, substitution and the support check; lowering and Cranelift of instances are inside `lower` and `clif`. At size 4,096 (on `ui-calls` and `kept-callbacks` it is 1.3% and 0.5%):

| Shape | Instances | `inst` | All stages | Share |
|---|---|---|---|---|
| `many-instances` | 4,096 | 22.8 ms | 220 ms | 10% |
| `generic-call-chain` | 4,096 | 30.0 | 234 | 13% |
| `generic-hook-instances` | 12,288 | 100.7 | 591 | 17% |
| `library-state-uses` | 14 | 22.2 | 750 | 3% |

The whole pipeline, `prism run --timings --no-cache` to `main`, against the same program with every use at one type argument. `many` calls one trivial generic at *n* struct types. `models` gives each of *n* model types a state, a state list and a loop: eleven library generics.

| Program | Instances | Cold | One type argument | Share of instances |
|---|---|---|---|---|
| `many` 4,096 | 4,096 | 231 ms | 98.3 ms | 57% |
| `models` 64 | 704 | 87.8 | 23.5 | 73% |
| `models` 256 | 2,816 | 332 | 81.7 | 75% |
| `models` 1,024 | 11,264 | 1,345 | 323 | 76% |

An instance costs 32 µs when trivial and 91 µs for the state library's. From a warm cache `models` 1,024 starts in 328 ms against 22.9 ms: 27 µs to load each cached instance.

`prism check --no-cache` only plans instances: 167 ms against 143 ms for `models` 1,024 (14%), 67.3 against 64.7 for `many` 4,096 (4%). A file of 16,384 generic functions checks in 321 ms, against 234 ms for the same functions without their type parameter: records, Monomorphization Hashes, summaries and planning are 27% of it.

The todo app (`large.prism`) takes 40.0 ms cold, 25.4 of it code generation. Its 25 instances are 67 KB of 495 KB of cached code (14%). A run with only their cache entries deleted, less the cache writes it includes, gives about 3 ms (11%). Both are estimates. Planning them is under 1% of a check.

**What this does and does not show.** Instances times classes is a real cost: three quarters of a cold build once eleven library generics meet 64 model classes or more. (R) removes that growth too. What (U) removes beyond (R): the instances per primitive and per pair of representations, planning, a record and a hash per generic, and the load of each cached instance.

## 3. The design

Judged in the owner's order:

1. **Easy to write, Kotlin's semantics: (U).** (R) leaves an observable rule (a `List<Int>` is not a `List<Any>`) and two regimes, because a type parameter of an overridable member is boxed anyway ([`surface.md`](surface.md) §1), and so are `listOf(1, "a")`, a `Map<String, Any>` and every `Any?` key.
2. **Run-time speed for UI apps: a draw, slightly to (U).** (R) wins on numeric lists, by 1.0 to 1.6 ns per boxed element today. (U) wins wherever an `Int` meets `Any?`: `key(todo.id)`, `remember(count)`, `LaunchedEffect(id)`. Under (R) as written each is an allocation, under (U) none. §3.7 lists what boxes.
3. **Build speed: (U), by less than the tables suggest.** (R) fixes the growth with classes; (U) also removes the mechanism (§2).
4. **Compiler simplicity: (U).** One body per function, one collections runtime, one kind of slot in the compose runtime; about 2,100 lines go and fifteen spec requirements go or narrow.

Rejected for now: a hybrid that specializes chosen library generics. It keeps the whole instance machinery for a gain the primitive arrays already give, and it stays possible (§3.8).

### 3.1 The word

```
63              32 31               2  1  0
[ payload, 32 bits ][ type id, 30 bits ][0][1]   narrow immediate
[ reserved                             ][1][1]   wide immediate (not built)
[ address, low four bits zero             ]      object; 0 is null
```

- **Object.** A non-zero multiple of 16, which `object-headers` guarantees (its D15).
- **Narrow immediate.** The payload is the value in canonical form: an `Int`, the bits of a `Float`, a `Char` zero-extended, a `Byte` or `Short` sign-extended, a `Boolean` as 0 or 1. The low half is the tag, `id << 2 | 1`. A type test is one 32-bit compare of the low half, an untag one shift, a tag one shift and one or.
- **Type ids.** 1 to 15 are the runtime's: `Boolean`, `Byte`, `Short`, `Char`, `Int`, `Float`, with room for the unsigned types. A value class over one of them (`Dp(Float)`) gets an id from 16 up from a **registry** in the runtime, keyed by the type fingerprint that slot contracts already use.
- **Boxed.** A `Long`, a `Double`, and a value class over one of them or over an object: a 32-byte object with its own descriptor.
- **Wide immediate.** Bit 1 is reserved for a `Long` that fits 62 bits and for self-tagged doubles (§3.8).

**How an id is found.** A value class's descriptor has a tag word. The linker fills it from the registry when it defines the unit, by the one path that serves fresh and cached artifacts, and code that tags or tests a `Dp` loads it. So an id is never in an artifact, a cache key or an ABI hash; the ABI records that `Dp` is a value class over `Float`, which is its declaration. Every file gets the same id because the key is the fingerprint, and so does a reload, after which the registry points at the new unit's descriptor. A changed fingerprint (a new underlying type) gets a new id; ids are never reused, old values keep decoding through the old descriptor, and slots that hold them are reset by the existing rule. `prism build` assigns ids at link time. Compile-time cost: one registry lookup per value class and unit, at link.

Rejected: NaN-boxing, which keeps doubles immediate but not `Long`s, canonicalizes NaNs on every tag and assumes 48-bit pointers, while UI code computes in `Float`; and OCaml's 63-bit integers, since an `Int` is exactly 32 bits and always fits.

### 3.2 Typed code and where it converts

A value's representation follows its declared type alone, with nothing but type parameters erased:

| Declared type | Representation |
|---|---|
| `Boolean`, `Byte`, `Short`, `Int`, `Char`, `Float`; `Long`, `Double` | raw, 32 or 64 bits |
| a value class | its underlying value |
| a class, a data class, an enum entry, `String`, a collection | a pointer, known to be an object |
| a type parameter, `Any`, an interface, a nullable primitive (`Int?`) | the word |
| a function type | two words (code, environment); in a word position, the promoted closure object |

Data classes are always objects for now, the simple choice the memory model allows. Since `Int?` is the word, null is 0 and there is no flag layout.

The type checker inserts a **box** where a typed value meets a word position (an argument whose declared parameter type is a type parameter, `Any` or an interface; a store into such a field; a `T` result) and an **unbox** where a word meets a typed position (the result of a member declared to return `T`, a read of a `T` field, `as`, a smart cast). Both are coercion nodes of the typed tree, which already has explicit coercions.

**Every unbox is checked**: the tag for an immediate, the descriptor for a boxed value or a final class, a subtype test for an open class, nothing for an interface, whose dispatch checks. A failed check throws `ClassCastException`. This is the JVM's `checkcast`, at the same place, for the same reason: `x as List<Int>` is unchecked in Kotlin, and without the check a wrong element would be read as a pointer (gate 2). Measured: 0.01 ns on an `Int` sum. Compile-time cost: a constant per coercion and two instructions of code.

### 3.3 Calling conventions

**One entry per function, its signature read from its declaration.** A parameter or result declared as a type parameter is a word, and everything else is typed: `List<E>.get(index: Int): E` takes a raw `Int` and returns a word. A member of a generic class or interface has one table slot, and a field declared `T` is a word. No convention depends on a call site, so none costs compile time.

**An override takes the convention of the member it overrides.** `class Ascending : Comparator<Int> { override fun compare(a: Int, b: Int): Int }` receives two words and unboxes them on entry, whatever the static type of the receiver at the call. The compiler knows the root member, since it needs its slot, so there are no bridge methods. A member that overrides two roots with different conventions gets a thunk.

**Function values are uniform, always.** A function type is `FunctionN<P…, R>`, so its parameters and result are type-parameter positions: closure code takes the environment and words, and returns a word. A `@Composable` function type adds the composer and the change words raw. A callable reference to a typed function is an adapter closure, which the MIR already builds. A `fun interface` is an interface, so its member is typed: `MeasurePolicy.measure(measurables, constraints)` takes a raw `Constraints`, and the toolkit's hot callbacks are of that kind.

Rejected: **a typed entry beside the uniform one, now.** Function types are contravariant, so a `(Any) -> Int` is a `(Int) -> Any`, and a typed call needs either a wrapper allocated at the conversion or a guard on the callee's shape. The guard is invisible, so it can come later. Measured: nothing for independent calls with 32-bit arguments, 1.5 ns on a dependent chain (4.1 for `Float`), 1.0 to 2.5 ns per call with 64-bit ones.

### 3.4 `inline` and `reified`

`inline fun` is Kotlin's: the body is expanded at each call in the caller's unit, with the call's type arguments substituted. Inside an expansion `T` is concrete, so a local of type `T` is typed and a lambda's body runs on typed values: `fold` with a `Long` accumulator runs unboxed, and `map` on a `List<Int>` untags and retags once per element. This is the monomorphization that remains: explicit, per call, linear in the body, with no program-wide planning.

`reified T` is resolved in the expansion: `is T` is a tag or descriptor test, `T::class` a descriptor. In a function that is not inline, `T` does not exist at run time: `is T` and `T::class` are Kotlin's errors, and `x as T` is unchecked.

Inline bodies reuse today's record mechanism, narrowed. An inline function ships a record with a hash, and a caller's **code key** covers the records it expanded; its check key does not. Editing an inline body regenerates its callers' code and re-checks none of them, and the ABI hash still covers no body. That is stricter than `surface.md` §2, which puts the body in the ABI.

### 3.5 `Any`, `equals`, `hashCode`, `toString`, `is`, `as`

The descriptor of a word is the object header's, or for an immediate the registry's entry for the id in its low half. Everything follows:

- **`==` in generic code.** Identical words are equal. Otherwise two immediates differ, except two `Float` NaNs, which Kotlin's boxed `equals` calls equal; two objects go through the equality entry. Typed `Float` code keeps IEEE comparison, which is Kotlin's own split.
- **`hashCode`, `toString`, interface calls.** Inline for the six kinds, through the descriptor otherwise. A value class may override `toString` and implement interfaces, so its descriptor carries entries and method tables whose code takes the word, and a call on an interface receiver tests bit 0 first. A receiver of class type needs no test.
- **`is` and `as`.** `x is Dp` compares the low half with a tag, `x is Long` tests for the `Long` descriptor, `x is Comparable<*>` asks the descriptor.
- **`===`** compares words. On boxed values it is defined as equality of the values, so that later unboxing is invisible; Kotlin leaves the identity of boxes unspecified. In typed code, `===` with an operand typed as a data class of `val`s or a `String` is rejected (help: `==`; owner's answer to D5 of `data-enum-sealed`), so storing such values inline later changes nothing typed code sees; through `Any` or a type parameter it compares words, which for a data class is identity while data classes are objects.
- **Counts.** Retain and release of a word that may be an immediate test bit 0 and null first; measured free.

### 3.6 What the library provides

Kotlin's and AndroidX's own answers, written in Prism over packed arrays, with no compiler support:

- `kotlin`: the eight primitive arrays (`IntArray`, `FloatArray`, `ByteArray`, ...) with their inline operators; `Array<T>` holds words.
- `androidx.compose.runtime`: `mutableIntStateOf`, `mutableLongStateOf`, `mutableFloatStateOf`, `mutableDoubleStateOf`. The `Int` and `Float` holders are for source compatibility, since a `MutableState<Int>` holds an immediate; the `Long` and `Double` holders matter.
- `androidx.collection`, as the toolkit's port needs it: `MutableIntList`, `MutableLongList`, `IntObjectMap`, `LongObjectMap`, `ObjectIntMap`, `IntIntPair`.
- The toolkit's value classes, packed where Compose packs: `Dp`, `Offset`, `IntSize`, `Constraints`, `Color` and the rest.

### 3.7 The hot paths of a Compose toolkit

| Path | Under (U) |
|---|---|
| Layout: `Constraints`, `IntSize`, `Offset` through `Measurable.measure`, `MeasurePolicy.measure`, `place` | Raw: declared types. |
| The same through a plain lambda: `Modifier.layout { m, constraints -> }`, `offset { IntOffset }`, `onSizeChanged`, `onDrag(change, dragAmount)` | A box per 64-bit argument or result per call, as on the JVM. |
| Modifiers (`padding(16.dp)`, `size`) and drawing (`drawRect(color, topLeft, size)`) | Raw; modifier elements are objects in any design. |
| Animation of `Float` and `Dp`: `Animatable<Float, AnimationVector1D>`, `animateDpAsState` | An immediate. On the JVM the value is a boxed `Float` in a `State<T>`. |
| Animation of `Color`, `Offset`, `Size`, `IntOffset` | A box per value per frame, as on the JVM. |
| `MutableState<T>` | An immediate for `Int`, `Float`, `Boolean`, `Dp`. For `Long`, `Double`, `Offset`, `Color`: a box per write and none per read, or the primitive holders. |
| The composer: change tests, kept arguments, `remember` | Slots are words. A kept 64-bit primitive of a typed parameter is stored raw, flagged in its group's layout. |
| Keys: `key(id)`, `remember(k)`, `items(count) { index -> }` | An immediate for `Int`; a box for `Long`. |

### 3.8 What stays possible later, invisibly

Each keeps the uniform entry and changes no program's meaning.

1. **Wide immediates**: a `Long` that fits 62 bits, and most doubles by self-tagging. They would remove nearly all 64-bit boxes.
2. **A typed second entry for function values**, guarded by a shape word in the code descriptor.
3. **Unboxed data classes** in typed code: a data class of `val`s has no identity, so it can be passed and stored as scalars and boxed where it meets a word, by a fixed rule over its declaration.
4. **Specialized copies of hot generics** in an optimizing tier, private to a unit.

## 4. What changes in the plan

### Migration stages

| Stage | As planned | With (U) |
|---|---|---|
| 1, headers | Descriptor with reserved `hash`, `text`, `methods` | Unchanged; D15 of `object-headers` already keeps the word possible. |
| 2, `class` | Classes as shares of structs | First a `uniform-words` packet: the registry, boxed `Long` and `Double`, retain, release, equality, hash and text over words, the two coercions, `Any`. Generic classes and interfaces are compiled once from their first day. Function values get the uniform entry. As built (`generic-classes`, the owner's decision): a struct is not a type argument of a class at all and is not boxed (`E4048`), since data classes replace structs one stage later and a box would be built for a representation about to go. |
| 3, collections | "Objects as pointers, values inline": storage per representation | One `ArrayList`, `HashMap` and `HashSet` over words behind Kotlin's interfaces; the primitive arrays; `inline` and the operators. Immutable structs become data classes here, because an element must be a word. **Implemented** by `kotlin-collections` (2026-11-29): Kotlin's twelve collection interfaces live in six member files (in scope without imports, D-021, ingested once per process via layered tables); `ArrayList`, `HashMap`, `LinkedHashMap`, `HashSet` and `LinkedHashSet` are written in Prism over library-only runtime `WordArray` and `IntArray`; `for` loops and `xs[i]` on `ArrayList` take inline fast paths; all scalars and `String` implement `Comparable<Self>` via single-slot interface descriptors; Kotlin's collection operators (non-inline, until `inline-functions`) and `/prism/text/{split,lines,to_list}` are implemented; the old built-in `Type::List` machinery is deleted (-2,021 net lines). User-facing primitive arrays (`primitive-arrays`) and `inline` operators remain separate follow-up packets. |
| 4, compose | Kept objects by sharing | The same, over a slot table of words; one `MutableState<T>` class and the primitive holders. |
| 5, count optimizer | | Unchanged. |
| 6 | Shared generic instances: +1,300, -300 lines | **Generic functions compiled once**: the remaining generic functions and extensions lose their instances. A deletion, possible as soon as no type argument is a single-owner value, so right after stage 3. |
| 7, the deletion | | Also inline struct layouts, nullable flag layouts and flattening, which lose their last client once compound values are objects (an estimate). |

### The surface

- Rule 7 goes: a `List<Int>` is a `List<Any>`. Use-site projections are no longer blocked by representation; adding them is a checker-cost question.
- "`Any` is the top type": an `Int`, `Float`, `Char`, `Boolean`, `Byte`, `Short` or a value class over one becomes an `Any` without allocation; the others are boxed.
- The rule on type parameters of overridable members becomes the general rule, and the fifth least-sure decision is resolved. `reified` is as designed.
- Polymorphic recursion and non-regular generic types are accepted, as in Kotlin.

### Interoperability

- A lambda or interface that crosses takes and returns words; the shim converts by the static types in the binding record.
- `Option<i32>` is the word; `Option<i64>` is null or a box.
- `Vec<T>` stays `List<T>`, as in UniFFI's Kotlin mapping, so that one Rust core gives both UIs the same types. A `List<Int>` crosses element by element, a shift each way with no allocation; an `IntArray` crosses as one block. A `Vec<i64>` or `Vec<f64>` costs a box per element until wide immediates exist, so the export attribute gets an option that maps a `Vec` of primitives to its primitive array.
- Stage 3's "runtime entries that take a representation class" become entries that take words. The runtime table gains box, unbox and "tag of a fingerprint".

### The ABI hash and the build cache

- The ABI hash is unchanged in kind: signatures with type parameters by position, and the underlying type of a value class. It covers no body, inline included.
- Today a generic body edit re-checks no importer but regenerates every instance. With (U) it regenerates one unit, and a hot reload swaps one function.
- The cache loses the instance entry kind; record entries remain for inline functions. A library module's unit is whole, so library generics are compiled once per machine.

### Deleted, and when

At stage 6: `prism-codegen/src/instances.rs` (486 lines), `prism-typed-tree/src/instantiation.rs` (379) and most of `prism-mir/src/summary.rs` (615); `instantiate.rs` (338) and `record.rs` (271) shrink to the inline expander. With them go instance symbols, slots, cache keys, the `--instances` dumps and the `--explain-cache` lines of `prism-cli`: about 2,100 lines and their tests.

In the specs: seven requirements of `compilation-and-abi` (generic records, instance dependencies, the Monomorphization Hash, planning, keys, hook instances, code generation avoidance for instances), three of `build-cache`, five of `generics` (instances, the two on polymorphic recursion, non-regular types, invariance), and the codes `E4027` and `E6004`. The `inst` column and four instance shapes of `compile_timing` go; the new shapes are `word-coercions` (stage 2), `inline-expansions` and `interface-tables` (stage 3).

`memory-model.md` (its line on generic code and stage 6 of its table) and the guide need the matching edits, and the decision needs a decision-log entry.

## 5. Risks, and what would reverse the decision

1. **Cranelift does worse than LLVM on the coercions.** Every run-time figure here is `rustc` output. *Retire:* the first task of `uniform-words` compiles the three sequences (tag, checked untag, box) and adds `word_timing` beside `share_timing`, with a target of 1.5 times §2's figures.
2. **A 64-bit box on a path nobody listed**: `Color` animations, `Long` ids as keys, a `Flow<Long>`. *Retire:* the allocation check counts boxes by descriptor per frame, and stage 4's exit test bounds a frame animating 100 colours and offsets. The remedy is wide immediates.
3. **Checked unboxes of objects.** Reading 1,000 rows from a `List<Todo>` compares 1,000 descriptors, and the measurement here covers `Int` only. *Retire:* a stage 3 spike runs the typing frame of `large.prism` with the checks on and off. Above 1% of the frame, the check is elided where the compiler built the collection itself, or unchecked casts to generic types become errors.
4. **A lambda called per node per frame with 64-bit arguments** (`Modifier.layout`, `offset { }`). *Retire:* stage 4's layout benchmark with such a modifier on every row. The remedy is the typed second entry.
5. **The stage order.** (U) needs a word form for every type argument, which pulls the conversion of structs into stage 3 and makes every data class an object. The stage 0 spike ran that shape: every model shared, 4% more allocations on the first frame, identical recomposition. *Retire:* stage 2's codemod converts the examples first, and `app_frame_timing` holds its figures.

**What would reverse it.** A gate 3 frame that spends more than 5% in boxes, tags and checks after the library holders and wide immediates. Or Cranelift output more than twice §2's figures with no fix in lowering. Or ported apps that hold numeric data in generic containers at a scale where 40 bytes and a cache miss per element decide the frame, with arrays not an acceptable port. The first step back would be item 4 of §3.8, not (R): specialization added under (U) is invisible, and (R)'s typing rule is not.

## Not verified

- Cranelift's code for the sequences of section 2 other than these two, measured by `uniform-words` (`word_timing`, release, 2026-11-15, medians of 15 interleaved runs): a `Char` tagged, cast back with its check and dropped costs 0.04 ns over the `Char` (0.02 to 0.18 here), with the drop's test in place (0.33 to 0.50 ns when every drop was a call); a `Double` boxed, cast back and released costs 2.3 ns (1.6 here for a box), of which the checked unbox is 0.26 ns and the rest two calls of the runtime, whose fast paths are leaf functions since the review of `uniform-words` (3.3 ns before, when each made a thread-local access).
- The list of §3.7 is read from Compose's API, not from a port.
- The todo app's instance share (two indirect methods), and the line counts of §4.
- JEP 401's own text (the server refused the fetch; its status is from [JEP 401 news]), and the Dart commit beyond its summary.
- A "one type argument" baseline differs from its program by more than instances: `models` also emits glue per model type.

## Sources

[Kotlin numbers]: https://kotlinlang.org/docs/numbers.html
[Kotlin value classes]: https://kotlinlang.org/docs/inline-classes.html
[Kotlin inline]: https://kotlinlang.org/docs/inline-functions.html
[K/N boxing]: https://github.com/JetBrains/kotlin/blob/master/kotlin-native/runtime/src/main/kotlin/kotlin/native/internal/Boxing.kt
[.NET shared generics]: https://github.com/dotnet/runtime/blob/main/docs/design/coreclr/botr/shared-generics.md
[Swift tips]: https://github.com/swiftlang/swift/blob/main/docs/OptimizationTips.rst
[Go design]: https://go.googlesource.com/proposal/+/master/design/generics-implementation-dictionaries-go1.18.md
[Go generics]: https://planetscale.com/blog/generics-can-make-your-go-code-slower
[RWO]: https://dev.realworldocaml.org/runtime-memory-layout.html
[Leroy 1997]: https://xavierleroy.org/bibrefs/Leroy-unboxing.html
[V8]: https://v8.dev/blog/pointer-compression
[JSC]: https://github.com/WebKit/WebKit/blob/main/Source/JavaScriptCore/runtime/JSCJSValue.h
[Self-tagging]: https://arxiv.org/abs/2411.16544
[Dart generics]: https://dart.dev/language/generics
[Dart GC]: https://github.com/dart-lang/sdk/blob/main/runtime/docs/gc.md
[Dart unboxing]: https://dart.googlesource.com/sdk/+/9eb531bde45ae7b8417ff86cbb5f9ea496de50ae
[JEP 401]: https://openjdk.org/jeps/401
[JEP 401 news]: https://www.infoq.com/news/2026/08/jep401-value-objects-preview/
[Miniboxing]: https://scaladex.scala-lang.org/miniboxing/miniboxing-plugin
[Compose 1.5]: https://developer.android.com/jetpack/androidx/releases/compose-runtime#1.5.0
[Offset]: https://github.com/androidx/androidx/blob/androidx-main/compose/ui/ui-geometry/src/commonMain/kotlin/androidx/compose/ui/geometry/Offset.kt
[Constraints]: https://github.com/androidx/androidx/blob/androidx-main/compose/ui/ui-unit/src/commonMain/kotlin/androidx/compose/ui/unit/Constraints.kt
[Collection 1.4]: https://developer.android.com/jetpack/androidx/releases/collection#1.4.0
