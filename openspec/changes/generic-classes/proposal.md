# Proposal: generic-classes

## Why

Kotlin code declares its own generic types (`class Box<T>(val value: T)`, `interface Repository<T : Entity>`, `abstract class ViewModel<S>`, `class Money : Comparable<Money>`), and Kotlin's collections are generic interfaces and classes. Prism rejects all of them today: a type parameter on a class is `E2001` and one on an interface `E4044`. This is the last piece of stage 2 of the [memory-model migration](../../../docs/design/memory-model.md): [D-009](../../../docs/decision-log.md) decided that generic code is compiled once over a uniform word, `interfaces-and-inheritance` built the tables and moved its generic interfaces here (its D11 and D12, "For `generic-classes`" in its archived design), and the next packet builds `List`, `MutableList`, `Map` and `Set` as generic interfaces and classes of the library over this one.

## What Changes

- **Type parameters on `class` and `interface`**, as Kotlin writes them: `class Box<T>(val value: T)`, `interface Comparator<in T>`, `class Repository<T : Entity>`, `abstract class ViewModel<S>`, a generic supertype with the class's own or concrete arguments (`class Labeled<T>(v: T) : Box<T>(v)`, `class Cents : Comparable<Cents>`), object expressions and `fun interface` conversions of generic interfaces (`Comparator<Int> { a, b -> a - b }`).
- **Compiled once.** A generic class has one layout, one descriptor, one set of tables and one compiled body for each member, whatever its type arguments. A property or parameter declared `T` is a word: an `Int` is a tagged immediate (no allocation), a `Long` or `Double` a box, an object or a string its reference, `null` the zero word. Type arguments are erased at run time, as on the JVM. Nothing is instantiated per use: no instance planning, no instance in the cache, and editing a body recompiles nothing downstream.
- **Upper bounds**: one bound on a type parameter of a class, an interface or a function, a class, an interface (possibly mentioning the parameter, `T : Comparable<T>`), `Any` or `Any?`. A member of the bound is called on a value of type `T`; a type argument that does not satisfy its bound is `E4021`. `where` and several bounds stay with `generics-surface`.
- **Declaration-site variance** (`out`, `in`) on the type parameters of classes and interfaces, checked where each parameter occurs (`E4049`, new), with Kotlin's exemptions (private members, `@UnsafeVariance`); `List<String>` is a `List<Any>` when `List` declares `out E`. **Star projections** (`Box<*>`) as types and in tests. Use-site projections (`MutableList<out T>`) are rejected with `E2001` naming the declaration-site form.
- **Overrides keep their written types.** `class ByPrice : Comparator<Money> { override fun compare(a: Money, b: Money): Int }` is called through `Comparator<Money>` with words and unboxes them on entry; where two supertypes give one member different forms, a thunk joins them. No bridge methods.
- **Tests and casts** are Kotlin's: `x is Box<*>`, `x is Box<Int>` only where the static type implies the argument (else `E4039`, as Kotlin's "cannot check for instance of erased type"), `x as Box<Int>` checks the class only, and every value read from a type-parameter position is checked where it meets a typed one.
- **`compareTo` and `contains` as members** of classes and interfaces, so that `a < b` calls `Comparable<T>.compareTo`; the library gains `Comparable<in T>` and `Comparator<in T>` as small files of `/prism/core`.
- **What may be a type argument**: a type with a word form: numbers, `Char`, `Boolean`, classes, interfaces, `Any`, `String` (one counted word since `strings-as-objects`), type parameters that are words, and their nullables. A struct, an enum, a list, a function type and `Unit` are `E4048` (new; it was reserved and never reported) until stage 3 and `shared-function-values` make them objects. Nothing is breaking: every program accepted today keeps its meaning.
- **Two restrictions a Kotlin developer would notice**, each with help naming what to write: a generic function whose body (not its signature) gives its own unbounded `T` to a generic class needs `<T : Any?>`; and in the declared types of a generic class's members a type parameter appears bare, nullable or as an argument of a class or interface type, never inside a list, a struct, an `Rc` or a function type (`E4044`, not supported yet). Both are lifted when the last type without a word form goes.
- **Not in scope**: collections (the next packet), `inline` and `reified`, deleting the instances of generic functions (stage 6), type aliases, secondary constructors (`class-constructors-and-overloads`), type parameters on member functions, `where`, several bounds, use-site projections.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `generics`: type parameters on classes and interfaces, compiled once; what may be a type argument; bounds and their members; variance and star projections; constructor inference; type parameters of functions given to classes; members' declared types; polymorphic recursion through classes.
- `inheritance`: generic interfaces and supertypes, overrides of generic members and their written types, one argument list per interface, a member joining two forms, object expressions and SAM conversions of generic interfaces, `Comparable`.
- `syntax`: type parameter lists on classes and interfaces with variance and bounds, bounds on functions, star projections, the forms still rejected.
- `type-system`: subtyping with arguments and variance, conversions of type-parameter values to `Any`, tests and casts with type arguments, text of type-parameter values.
- `operators`: `compareTo` and `contains` as members of classes and interfaces.
- `classes`: a property of a type parameter read before its initialization.
- `ownership`: values of a class's type parameter, and of a function's type parameter bounded by a class or an interface, are shared.
- `typed-tree`, `mir`: type parameters with variance and bounds; coercions at type-parameter positions; overrides in the introducer's form; bodies of generic classes are not generic in MIR.
- `code-generation`: one layout, descriptor and table per generic class; conventions read from the introducing declaration; thunks.
- `compilation-and-abi`: type parameters, variance and bounds of classes and interfaces in entries; no instances for classes.
- `hot-reload`: edits of a class's type parameters swap.
- `execution`: values read through type-parameter positions are checked; `generic_timing`.
- `standard-library`: `Comparable` and `Comparator`.
- `formatting`: generic class headers.
- `diagnostics` (catalog rows, edited in place): `E4048` and `E4049` added; the rows of `E2001`, `E4021`, `E4026`, `E4035`, `E4039`, `E4044` and `E4045` changed.

## Impact

- `crates/prism-ast`, `crates/prism-parser` (`parser/classes.rs`, type parameter lists, type arguments), `crates/prism-formatter`.
- `crates/prism-typed-tree`: `TypeParameter` (owner, variance, bound), hierarchy records with supertype arguments (`hierarchy.rs`), `classes.rs` (erasure of class type parameters), `types.rs`, `validate.rs`, dumps.
- `crates/prism-typechecker`: `checker/names.rs` (`lower_type`), `classes.rs`, `inheritance.rs`, `object_expressions.rs`, `method_calls.rs`, `coercions.rs`, `words.rs`, `templates.rs`, `ownership.rs`, `operator_declarations.rs`, `operators.rs`; `types.rs` (`is_assignable_in`, `join_in`), `inference.rs`, a new `checker/variance.rs` and `checker/type_arguments.rs`.
- `crates/prism-abi` (`class.rs`, `abi_type.rs`), `crates/prism-mir` (types of erased bodies), `crates/prism-codegen` (`tables.rs` thunks and conventions, `contract.rs`, `glue.rs`, `dump.rs`).
- `library/prism/core/comparable.prism` and `comparator.prism`; `crates/prism-library`.
- `crates/prism-cli`: about 150 fixtures, a program generator (`generic_programs.rs`) with an erasure oracle, `generic_timing.rs`, five `compile_timing` shapes.
- Compile time: a substitution per member use, one memoized walk per pair of a class and an ancestor, one variance walk per member signature; nothing per type argument in use. Run time: a tag and a checked untag per `Int` crossing a type-parameter position (0.1 ns measured), a box per `Long` or `Double`.
- Decision-log candidates for the orchestrator: what may be a type argument and the `<T : Any?>` rule; members' declared types restricted to words; structs not boxed (a change to `generics.md`'s stage-2 row).
