# Proposal: kotlin-collections

## Why

Prism's only collection is the built-in `List<T>`: three machine words held inline, one owner, laid out per element type. It is what makes Kotlin code fail in Prism: a list cannot be shared (`E5001`), an element cannot be read twice (`E4017`), `List<Todo>` cannot be a class property, a state or an `Any`, a list cannot be a type argument of a generic class (`E4048`), and there are no maps or sets. This packet is the second half of stage 3 of the memory-model migration ([`memory-model.md`](../../../docs/design/memory-model.md): "one collections runtime over words behind Kotlin's interfaces"), over `generic-classes`' contract (its D20). After it, a list is an object like any other.

## What Changes

- **Kotlin's collection interfaces** as library declarations, declared as Kotlin declares them, with `out`, `in` and `@UnsafeVariance`: `Iterator<out T>`, `MutableIterator<out T>`, `Iterable<out T>`, `MutableIterable<out T>`, `Collection<out E>`, `MutableCollection<E>`, `List<out E>`, `MutableList<E>`, `Set<out E>`, `MutableSet<E>`, `Map<K, out V>` with `Map.Entry<out K, out V>`, `MutableMap<K, V>` with `MutableMap.MutableEntry<K, V>`. Like `List` and `Any` today, their names are in scope in every file without an import: they live in **member files** that every workspace file reads, the zero-marker invariant's one existing exception, widened from two files to seven (decision for the owner, design D2).
- **Classes compiled once over words**: `ArrayList<E>`, `HashMap<K, V>` and `LinkedHashMap<K, V>` (both keep insertion order, as `mutableMapOf` does), `HashSet<E>` and `LinkedHashSet<E>`, the empty singletons, `Pair<out A, out B>` and `IndexedValue<out T>`. They are written in Prism over one small buffer primitive of the runtime, a fixed-size array of words (and of 32-bit integers for hash indices), so every call of user code (`equals`, `hashCode`, `compareTo`, a comparator, a lambda) is an ordinary call of generated code (design D3).
- **Constructors**: `listOf`, `listOfNotNull`, `emptyList`, `mutableListOf`, `arrayListOf`, `setOf`, `emptySet`, `mutableSetOf`, `hashSetOf`, `linkedSetOf`, `mapOf`, `emptyMap`, `mutableMapOf`, `hashMapOf`, `linkedMapOf`, and `a to b`.
- **Indexing, membership and iteration as operator members**: `get`, `set`, `contains` and `iterator` may be `operator` members of classes and interfaces; `xs[i]`, `xs[i] = v`, `x in xs` and `for (x in xs)` call them. `for` follows Kotlin's protocol (`iterator()`, `hasNext()`, `next()`), with an index loop for an `ArrayList` that gives the same results, `ConcurrentModificationException` included, and allocates nothing (D6).
- **Kotlin's equality, `hashCode()` and text** of lists, sets, maps, entries and pairs (`[1, 2, 3]`, `{a=1}`, `(this Collection)`), checked against Kotlin 2.1 by a generator with an oracle (D9).
- **Run-time errors as Kotlin's**: `ConcurrentModificationException` when a collection changes while an iterator walks it, `IndexOutOfBoundsException` (`Index 3 out of bounds for length 1`), `NoSuchElementException` (`List is empty.`), raised and recoverable (D-018).
- **A first set of operators** as generic extension functions, one small file each or one per family: `forEach`, `forEachIndexed`, `map`, `mapIndexed`, `mapNotNull`, `flatMap`, `filter`, `filterNot`, `filterNotNull`, `any`, `all`, `none`, `count`, `first`, `firstOrNull`, `last`, `lastOrNull`, `find`, `indexOfFirst`, `indexOfLast`, `sumOf`, `sum`, `min`, `max`, `minOrNull`, `maxOrNull`, `maxByOrNull`, `sorted`, `sortedDescending`, `sortedBy`, `sortedByDescending`, `sortedWith`, `sort`, `sortBy`, `sortWith`, `reversed`, `distinct`, `take`, `drop`, `joinToString`, `toList`, `toMutableList`, `toSet`, `toMutableSet`, `toMap`, `plus`, `minus`, `getOrNull`, `getOrElse`, `withIndex`, `associateBy`, `associate`, `groupBy`, `removeAll`, `retainAll`, `getOrPut`, `getValue`, `indices`, `lastIndex`, `isNotEmpty`, `orEmpty`; and on strings `split`, `lines` and `toList` (D8).
- **BREAKING, the flag day**: the built-in `List<T>` is replaced by the interface in every signature of the library, the toolkit, the examples and the fixtures, and its runtime, layouts, glue and intrinsics are deleted. A list is shared: no `.clone()`, no `E5001`, `E4017` or `E5003` naming a list; `xs[i]` and iteration share elements; a loop variable is a value, not a borrow. `&mut xs`, `&xs[i]`, `insert`, `removeLast` and `reverse` as members, and the consuming `filter`, go; a `vararg` parameter is a read-only `List<T>` and a spread copies (D11 to D13).
- **BREAKING for programs that put structs or enums in lists**: an element must have a word form (`generic-classes` D4), so `List<Point>` of a `struct` is `E4048` and models become classes (data classes with `data-enum-sealed`); a decision for the owner with its numbers (D5). Function values in lists wait for `shared-function-values`.
- **The toolkit's Rust side**: a measure policy receives a `List<Measurable>` that the layout pass keeps per depth and refills, whose elements are objects each node keeps (Compose's `LayoutNode` is its own `Measurable` and `Placeable`); a frame that lays out still allocates nothing (D14).
- **Composables** keep a collection argument by sharing and compare it by identity, as Compose's strong skipping does for unstable types (D15).
- **Small language pieces the interfaces need**: an interface nested in an interface or a class (`Map.Entry`); `@UnsafeVariance` on a type argument (`containsAll(elements: Collection<@UnsafeVariance E>)`); the infix word `to`; `Int`, `Long`, `Short`, `Byte`, `Char`, `Float`, `Double`, `Boolean` and `String` implementing `Comparable` (D16, D17).

## Capabilities

### New Capabilities

None. The `collections` capability is rewritten in place: its built-in list's requirements are removed and Kotlin's collections added.

### Modified Capabilities

- `collections`: the interfaces, classes, constructors, operators, iteration, equality, text, errors and costs; the built-in list removed; how scenarios written before the flag day read.
- `loops`: `for` over an `Iterable` and over any type with Kotlin's iteration protocol.
- `operators`: `get`, `set`, `iterator` and `contains` as operator members; Kotlin's iterator protocol beside the cursor protocol.
- `vararg-parameters`: a vararg parameter is a read-only `List<T>`; a spread copies.
- `generics`: collections as type arguments; what elements may be.
- `standard-library`: the member files of the interfaces; the collections module's files; scalars and strings implementing `Comparable`; `Pair` and `to`.
- `syntax`: interfaces nested in interfaces and classes; `@UnsafeVariance` on type arguments; the infix word `to`.
- `strings`: `split`, `lines` and `toList`.
- `execution`: the run-time errors of collections; collections freed with their last reference; the costs.
- `code-generation`: the runtime's arrays and their inline operations; the fast paths of `ArrayList`; the built-in list's layouts and glue removed.
- `mir`, `typed-tree`: array operations and the `ArrayList` fast paths; list operations, list projections and vararg list constructions removed.
- `compose`: collections kept by identity.
- `ui`: the layout primitive's signature; measurables and placeables as objects of their nodes.
- `diagnostics` (catalog rows, edited in place): `E4048`'s help for lists of structs, enums and functions; the rows of `E4017`, `E5001`, `E4018`, `E4003`, `E4010` and `E4023` no longer name a list.

## Impact

- `crates/prism-runtime`: `array.rs` (new), `list.rs` deleted; `panic.rs` and `errors.rs` (three error kinds); `functions.rs`; `crates/prism-object` (`ArrayContents`, `ArrayListContents`).
- `crates/prism-typed-tree` (`Type::List` deleted, `Type::WordArray` and `Type::IntArray` internal), `crates/prism-typechecker` (`checker/statements.rs` `for`, `checker/expressions.rs` indexing, `operator_declarations.rs`, `intrinsics.rs`, `checker/names.rs` built-in names, `checker/arguments.rs` varargs, `checker/type_arguments.rs` `@UnsafeVariance`), `crates/prism-parser` (nested interfaces, `to`), `crates/prism-mir` (`build/control_flow.rs` `lower_for`, `build/place.rs`, `build/call.rs`), `crates/prism-codegen` (`lower.rs`, `glue.rs`, `layout.rs`, `equality.rs`, `representation.rs`, `tables.rs` for the scalars' `Comparable` tables), `crates/prism-compose-transform/src/stability.rs`.
- `crates/prism-ui` (`layout.rs`, `runtime.rs`, `handlers.rs`, `test_support.rs`) and `crates/prism-compose`.
- `library/prism/collections/` (about 45 small files), `library/prism/core/pair.prism`, `library/prism/text/split.prism`, `lines.prism`; `library/prism/compose/{ui,layout,runtime}` signatures; `crates/prism-library`.
- `examples/` (5 files), about 540 fixture cases, 52 dumps, 347 spec scenarios read through one note; new `collection_programs.rs` (generator), `collection_timing.rs`, `compile_timing` shapes.
- Run time: a list of `Int` holds 8 bytes per element (4 today); `Long` and `Double` elements are boxed (40 bytes); an indexed read on an `ArrayList` reached through `List` costs one class test more than today; iteration of other collections allocates one iterator. Compile time: no per-element-type glue; the member files and `ArrayList` are compiled by every program that uses a list (D19).
- Decision-log candidates for the orchestrator: the seven member files (the zero-marker invariant's exception, D2); structs and enums not elements, models as classes (D5); collections compared by identity in composables (D15); a vararg is a `List` (D12).
