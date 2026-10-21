## ADDED Requirements

### Requirement: Intrinsic Structs Have No Conditional Markers
The markers the catalog gives a generic intrinsic struct MUST hold for every type argument, unlike the conditional markers of declared generic structs: `MutableState<Int>` is not `Copy`, although `Int` is.

#### Scenario: A state of an Int is not Copy
- **WHEN** `fun g(s: MutableState<Int>): Int { val a = s; val b = s; return 1 }` is checked
- **THEN** the borrow checker emits `E5001` at the second `s`

## MODIFIED Requirements

### Requirement: Library Annotations
The library MAY use three annotations: `@ExplicitGroupsComposable` on a `compose fun` (compose, "Composables With Explicit Groups"), `@Keeper` on a struct, and `@DrivesComposition` on a function that is not composable. A struct annotated `@Keeper` MUST be a keeper, whose values returned by a call hold the borrows of the call's arguments (references, "Values Built From Callbacks Hold Them"); `Composition` and `Modifier` are keepers. Calling a `@DrivesComposition` function in a composable context MUST be `E4030`. The compiler MUST find these properties only through the annotations.

#### Scenario: A keeper declared by its annotation
- **WHEN** a library test module `/prism/test` declares `@Keeper public struct Holder(private val n: Int)` and `@DrivesComposition public fun hold(content: () -> Unit): Holder = Holder(1)`, and a workspace file importing it and `/prism/compose/runtime` declares `fun consume(s: MutableState<Int>) {}` and `fun main() { val s = mutableStateOf(0); val h = hold { println(s.value) }; consume(s); val k = h }`
- **THEN** the borrow checker emits `E5005` at `s` in `consume(s)`, labelling the content's borrow of `s` and the later use of `h`

#### Scenario: A function that drives compositions
- **WHEN** a library test module `/prism/test` declares `@DrivesComposition public fun drive(): Unit {}`, and a workspace file importing it declares `compose fun Screen() { drive() }` and `fun later() { drive() }`
- **THEN** the type checker emits `E4030` at `drive` in `Screen`, and accepts `later`

### Requirement: Annotation Rules in the Library
In a library module, an annotation of another name, an annotation on a kind of declaration it does not apply to, an annotation written twice on one declaration, and `@DrivesComposition` on a composable MUST be rejected with `E4029`, naming the rule.

#### Scenario: Misused annotations in the library
- **WHEN** a library test module declares `@Stable public fun a(): Int = 1`, `@Keeper public fun b(): Int = 1`, `@ExplicitGroupsComposable public fun c(): Unit {}`, `@Keeper @Keeper public struct D(private val n: Int)` and `@DrivesComposition public compose fun E(): Unit {}`
- **THEN** the type checker emits `E4029` for each of the five

#### Scenario: A default content of a function driving a composition
- **WHEN** a library test module declares `@DrivesComposition public fun drive(content: compose () -> Unit = { }): Unit {}`
- **THEN** the declaration typechecks: the default content is an owned function value, moved like an argument

### Requirement: Externals Take Composable Content
An external MAY take a parameter of composable function type, passed by address and moved like any function value. `/prism/compose/runtime`'s `composition` and `setContent` and `/prism/compose/ui`'s `runApp` MUST give their content to the runtime this way, and the runtime MUST run such content as a composition's root (compose, "Root Content Is Called With the Force Bit").

#### Scenario: Content given to an external
- **WHEN** a library test module declares `private external fun prism_compose_start_composable(content: compose () -> Unit): Int` and `public fun start(content: compose () -> Unit): Int = prism_compose_start_composable(content)`, and its unit is compiled
- **THEN** the external is declared with one address parameter and a 64-bit result, which matches the runtime's entry, and `start` passes it the address of its content, moved

### Requirement: The State Declarations of the Compose Runtime Module
`/prism/compose/runtime` MUST declare, as intrinsics, the structs `State<T>` and `MutableState<T>`, the function `mutableStateOf`, the property `value` of `State<T>` and the writable property `value` of `MutableState<T>`, and the member `update` of `MutableState<T>`; and, in Prism, the composable `SideEffect`, annotated `@ExplicitGroupsComposable`.

#### Scenario: Signatures of the state declarations
- **WHEN** `prism abi` prints the ABI of `/prism/compose/runtime`
- **THEN** it holds `public intrinsic struct State<T>`, `public intrinsic struct MutableState<T>`, `public intrinsic fun <T> mutableStateOf(value: T): MutableState<T>`, `public intrinsic val <T> State<T>.value: T`, `public intrinsic var <T> MutableState<T>.value: T`, `public intrinsic fun <T> MutableState<T>.update(transform: (T) -> T)` and `public compose fun SideEffect(effect: &() -> Unit): Unit`, and no `WeakReference` or `weak`

#### Scenario: State declarations are imported
- **WHEN** a file declaring `import /prism/compose/runtime` declares `compose fun Counter() { val count = remember { mutableStateOf(0) }; SideEffect { } }` and `public fun counter(): MutableState<Int> = mutableStateOf(0)`
- **THEN** it typechecks, and `prism abi` writes the signature of `counter` as `public fun counter(): MutableState<Int>`

### Requirement: Intrinsic Structs
An `intrinsic struct` MUST declare a type whose representation, glue and operations the compiler provides from its catalog, with the catalog's markers. The catalog MUST hold `State` and `MutableState` only. A library declaration naming none of them, or with other type parameters or markers, MUST be `E4029`. No program MUST construct, read a field of or take apart a value of an intrinsic struct: only its intrinsic functions make and use its values.

#### Scenario: An unknown intrinsic struct is rejected
- **WHEN** a library test module declares `public intrinsic struct Window` or `public intrinsic struct Composition`
- **THEN** the type checker emits `E4029` for each, saying that the compiler provides no intrinsic struct of that name

#### Scenario: An intrinsic struct cannot be constructed
- **WHEN** a workspace file declares `fun f() { val s = MutableState<Int>() }` or `fun g(r: MutableState<Int>) { val (h) = r }`
- **THEN** the type checker rejects each, saying that `MutableState` has no constructor and no fields

## REMOVED Requirements

### Requirement: Capture Functions Are Library Declarations
**Reason**: Capture functions served weak captures of states, which are removed (user direction 2026-10-21).
**Migration**: None.

### Requirement: Intrinsic Struct Markers Are Unconditional
**Reason**: Its example, `WeakReference<T> : Copy`, is removed with weak references; the rule stays as "Intrinsic Structs Have No Conditional Markers", which keeps the scenario "A state of an Int is not Copy".
**Migration**: None.

