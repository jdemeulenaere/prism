## ADDED Requirements

### Requirement: The State Library
`/prism/compose/runtime` MUST declare in Prism, over the compose runtime's observation entry points, `State<T>` (its value in a private `var` field of type `Rc<T>`, beside an observation record), `MutableState<T>` (its `State<T>` in an `@Embedded` field), `mutableStateOf`, both `value` properties, `update`, `SnapshotStateList<T>`, `mutableStateListOf` and `SideEffect`; only `remember`, `key` and `currentComposer` stay intrinsic.

#### Scenario: Signatures of the state library
- **WHEN** `prism abi` prints the ABI of `/prism/compose/runtime`
- **THEN** it holds the structs `State<T>`, `MutableState<T>` (its `State<T>` field `@Embedded`) and `SnapshotStateList<T>`, each with private fields, and `@TrackCaller public fun <T> mutableStateOf(value: T): MutableState<T>`, `@ObservableRead @TrackCaller public val <T> State<T>.value: &T`, `@ObservableRead @TrackCaller public var <T> MutableState<T>.value: &T`, `@TrackCaller public fun <T> MutableState<T>.update(transform: (&T) -> T): Unit`, `@TrackCaller public fun <T> mutableStateListOf(vararg elements: T): SnapshotStateList<T>` and `public compose fun SideEffect(effect: &() -> Unit): Unit`, and no `intrinsic` state declaration

#### Scenario: A program's own state type beside the library's
- **WHEN** a file that does not import `/prism/compose/runtime` declares `struct MutableState<T> { var v: T }` and `fun main() { val s = MutableState(1); s.v = 2; println(s.v) }`
- **THEN** it runs and prints `2`: nothing in the compiler names the library's state types

#### Scenario: State declarations are imported
- **WHEN** a file declaring `import /prism/compose/runtime` declares `compose fun Counter() { val count = remember { mutableStateOf(0) }; SideEffect { } }` and `public fun counter(): MutableState<Int> = mutableStateOf(0)`
- **THEN** it typechecks, and `prism abi` writes the signature of `counter` as `public fun counter(): MutableState<Int>`

#### Scenario: Assigning the value of a read-only handle
- **WHEN** `fun f(s: &State<Int>) { s.value = 1 }` is checked
- **THEN** the type checker emits `E4003`, saying that `value` has no setter

#### Scenario: A state of an Int is not Copy
- **WHEN** `fun g(s: MutableState<Int>): Int { val a = s; val b = s; return 1 }` is checked
- **THEN** the borrow checker emits `E5001` at the second `s`: `MutableState<Int>` holds a `State<Int>`, which holds an `Rc<Int>` and an observation record, neither of them `Copy`

### Requirement: Embedded Fields
A library struct MAY annotate one `val` field `@Embedded`: a borrow of the struct then converts to a borrow of that field where the field's type is expected, and lookups that miss on the struct continue on the field's type (type-system, "Mutable State Handles Convert to Read-Only Ones", "Lookups on a Mutable Handle Fall Back to State"). A workspace file using `@Embedded` MUST be `E3002`; two embedded fields, or one on a `var` field, MUST be `E4029`.

#### Scenario: Misused embedded fields in the library
- **WHEN** a library test module declares `public struct A { @Embedded val x: Int, @Embedded val y: Int }` and `public struct B { @Embedded var x: Int }`
- **THEN** the type checker emits `E4029` for each

### Requirement: Caller Tracking
A library function or property accessor MAY be annotated `@TrackCaller`: its located run-time errors, and those of the `@TrackCaller` functions it calls, MUST be reported at the location of its own call (code-generation, "Caller-Tracking Functions Take Their Call's Location"). A workspace file using it MUST be `E3002`.

#### Scenario: An unremembered state located at the program's call
- **WHEN** `compose fun Bad() { val s = mutableStateOf(0) }` is declared in `app/main.prism`, `mutableStateOf(0)` starting at line 6, column 29, and `fun main() { val c = composition { Bad() } }` runs
- **THEN** stderr is exactly `panic: state created during composition outside remember` and `  at app/main.prism:6:29`, each followed by a newline, and the exit status is 101

### Requirement: Observable Reads
A library getter returning a borrow MAY be annotated `@ObservableRead` (`E3002` in workspace files): its borrow stays valid until each composition that registered the read has ended a later pass, and moves to new storage when the value changes. `/prism/compose/runtime` MUST declare `public intrinsic fun <T> keepForReaders(value: T, record: Int)`, keeping `value` until each composition reading `record` has ended its next pass, after its releases, or dropping it at once without readers.

#### Scenario: A state's value given to a child without a copy
- **WHEN** `compose fun Label(s: &String) { println("label $s") }` and `compose fun Screen(name: &MutableState<String>) { Label(name.value) }` are declared and `fun main() { val name = mutableStateOf("a" + "b"); val c = composition { Screen(name) }; name.value = "c" + "d"; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `label ab`, `label cd` and `true`, one per line, and the exit status is 0: the write gave the value new storage, so `Label` compared different and ran again, and the old value lived until the pass ended

#### Scenario: A text field showing its state
- **WHEN** a headless app composes `compose fun Echo() { val draft = remember { mutableStateOf("") }; Column { TextField(value = draft.value, onValueChange = { draft.value = it }); Text(draft.value) } }` under `--check-allocations`, and its script is `click textfield`, `type "ab"` and `dump`
- **THEN** the dump shows the text field and the text reading `ab`, and the exit status is 0

#### Scenario: A kept value outlives the write until its readers recompose
- **WHEN** a Rust test of `prism-compose` registers a reader of a record during a pass of a composition, keeps a value with a recording drop entry for that record, records a mark, runs the composition's next pass and records a second mark, then keeps a second value for a record without readers
- **THEN** the first drop is recorded once, between the two marks, and the second at once

### Requirement: Structural Equality of Type Parameters
`/prism/core` MUST declare `public intrinsic fun <T> structurallyEqual(a: &T, b: &T): Bool`, which for each instance compares with `T`'s equality (its `equals` operator, or structural equality, through shares' contents), compares function values by closure code and captures, and is `false` for a type without equality.

#### Scenario: Equality through a type parameter
- **WHEN** `fun <T> same(a: &T, b: &T): Bool = structurallyEqual(a, b)` is declared and `fun main() { println(same(1, 1)); println(same("a" + "b", "ab")); println(same(listOf(1), listOf(2))) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `true` and `false`, one per line, and the exit status is 0

#### Scenario: An equality operator through a type parameter
- **WHEN** `struct P : Copy { val x: Int }`, `operator fun P.equals(other: &P): Bool = x / 10 == other.x / 10` and `fun <T> same(a: &T, b: &T): Bool = structurallyEqual(a, b)` are declared and `fun main() { println(same(P(1), P(5))); println(same(P(1), P(15))) }` runs with `--check-allocations`
- **THEN** stdout is `true` and `false`, one per line, and the exit status is 0: the instance compares with `P`'s `equals`

## MODIFIED Requirements

### Requirement: Library Annotations
The library MAY use six annotations: `@ExplicitGroupsComposable` on a `compose fun` (compose, "Composables With Explicit Groups"), `@Keeper` on a struct, `@DrivesComposition` on a plain function, `@Embedded` on a struct's `val` field ("Embedded Fields"), `@TrackCaller` on a function, an external or an extension property ("Caller Tracking") and `@ObservableRead` on an extension property whose type is a reference ("Observable Reads"). A `@Keeper` struct (`Composition`, `Modifier`) MUST hold the borrows of the arguments of the call returning it (references, "Values Built From Callbacks Hold Them"). Calling a `@DrivesComposition` function in composable code MUST be `E4030`. Only the annotations give these properties.

#### Scenario: A keeper declared by its annotation
- **WHEN** a library test module `/prism/test` declares `@Keeper public struct Holder(private val n: Int)` and `@DrivesComposition public fun hold(content: () -> Unit): Holder = Holder(1)`, and a workspace file importing it and `/prism/compose/runtime` declares `fun consume(s: MutableState<Int>) {}` and `fun main() { val s = mutableStateOf(0); val h = hold { println(s.value) }; consume(s); val k = h }`
- **THEN** the borrow checker emits `E5005` at `s` in `consume(s)`, labelling the content's borrow of `s` and the later use of `h`

#### Scenario: A function that drives compositions
- **WHEN** a library test module `/prism/test` declares `@DrivesComposition public fun drive(): Unit {}`, and a workspace file importing it declares `compose fun Screen() { drive() }` and `fun later() { drive() }`
- **THEN** the type checker emits `E4030` at `drive` in `Screen`, and accepts `later`

## REMOVED Requirements

### Requirement: The State Declarations of the Compose Runtime Module
**Reason**: The state declarations are written in Prism (user direction 2026-10-21); see "The State Library".
**Migration**: `update`'s transform borrows the value (`(&T) -> T`); in-place changes use `mutableStateListOf`.

### Requirement: The Value of a State Is Typed by Its Own Rule
**Reason**: `value` is an ordinary property of the library, typed as any property.
**Migration**: Assigning `value` on a `&State<T>` stays `E4003`, as an extension property without a setter ("The State Library", scenario "Assigning the value of a read-only handle").

### Requirement: Intrinsic Structs
**Reason**: The catalog held only `State` and `MutableState`, now library structs; `intrinsic struct` is removed.
**Migration**: None.

### Requirement: Writable Intrinsic Properties
**Reason**: No writable intrinsic property remains once `MutableState<T>.value` is written in Prism; `intrinsic var` is removed (syntax, "Intrinsic Writable Properties").
**Migration**: None.

### Requirement: Intrinsic Structs Have No Conditional Markers
**Reason**: No intrinsic struct remains; `MutableState<Int>` is not `Copy` because it holds a field that is not.
**Migration**: The scenario "A state of an Int is not Copy" moves to "The State Library" and holds through the struct's fields.

