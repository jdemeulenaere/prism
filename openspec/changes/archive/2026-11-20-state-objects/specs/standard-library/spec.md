## MODIFIED Requirements

### Requirement: The State Library
`/prism/compose/runtime` MUST declare in Prism, over the compose runtime's observation entry points and with no declaration the compiler knows, the interfaces `State<out T>`, `MutableState<T>`, `SnapshotMutableState<T>` and `SnapshotMutationPolicy<T>`, the class behind them, `mutableStateOf`, the three policies, the class `SnapshotStateList<T> : MutableList<T>`, `mutableStateListOf` and `SideEffect`, in files named after Compose's (`state`, `snapshot_mutation_policy`, `snapshot_state_list`); only `remember`, `key` and `currentComposer` stay intrinsic.

#### Scenario: Signatures of the state library
- **WHEN** `prism abi` prints the ABI of `/prism/compose/runtime/state` and of `/prism/compose/runtime/snapshot_state_list`
- **THEN** they hold `public interface State<out T>` with `val value: T`, `public interface MutableState<T> : State<T>` with `var value: T`, `@TrackCaller public fun <T> mutableStateOf(value: T): MutableState<T>`, its overload taking a `SnapshotMutationPolicy<T>`, `public class SnapshotStateList<T> : MutableList<T>` and `@TrackCaller public fun <T> mutableStateListOf(vararg elements: T): SnapshotStateList<T>`, no struct, no `@ObservableRead`, no `@Embedded` and no `intrinsic` state declaration

#### Scenario: A program's own state type beside the library's
- **WHEN** a file that does not import `/prism/compose/runtime` declares `class MutableState<T>(var v: T)` and `fun main() { val s = MutableState(1); s.v = 2; println(s.v) }`
- **THEN** it runs and prints `2`: nothing in the compiler names the library's state types

#### Scenario: State declarations are imported
- **WHEN** a file declaring `import /prism/compose/runtime` declares `compose fun Counter() { val count = remember { mutableStateOf(0) }; SideEffect { } }` and `public fun counter(): MutableState<Int> = mutableStateOf(0)`
- **THEN** it typechecks, and `prism abi` writes the signature of `counter` as `public fun counter(): MutableState<Int>`

#### Scenario: Assigning the value of a read-only handle
- **WHEN** `fun f(s: State<Int>) { s.value = 1 }` is checked
- **THEN** the type checker emits `E4003`, saying that `value` cannot be assigned

#### Scenario: A state of an Int is not Copy
- **WHEN** `fun g(s: MutableState<Int>): Int { val a = s; val b = s; return 1 }` is checked
- **THEN** it typechecks: `a` and `b` are two more references to the one state, which is neither copied nor moved

#### Scenario: No state member is compiled for a program
- **WHEN** `prism check --explain-cache` runs on `examples/apps/counter/main.prism` and `examples/apps/todo/main.prism`
- **THEN** no `instantiate` line names a member of `State`, `MutableState` or `SnapshotStateList`; the lines that name the state library are `mutableStateOf` and `mutableStateListOf`, one per type argument

### Requirement: Library Annotations
The library MAY use nine annotations: `@ExplicitGroupsComposable` on a `compose fun`, `@Keeper` on a struct, `@DrivesComposition`, `@Asserts` and `@TrueForNull` on a function, `@Embedded` on a `val` field, `@TrackCaller` on a function, external or property, a member function or a member property of a class or an interface included, `@ObservableRead` on a property lending a reference, and `@IterationList` on one member function of a final class. An `@IterationList` member MUST be final, have a body, no parameters and no type parameters, not be composable, and have a written return type that is an `ArrayList`; any other use, a second one in a class, or one on anything but a member of a final class MUST be `E4029`. A `for` loop over an object of the class, through the class or any interface it implements, MUST call that member once, when the loop starts, and walk the `ArrayList` it gives in place of the class's iterator (compose, "A Loop Over a State List Walks Its List"). A `@Keeper` struct MUST hold the borrows of the arguments of the call returning it; calling a `@DrivesComposition` function in composable code MUST be `E4030`. A member that tracks its caller MUST receive its call's location through every call of it, a call through a class or an interface table included: `@TrackCaller` on a member marks the function, or the getter and the setter of a property, that the declaration introduces (the first declaration of it in its hierarchy), and every override of a marked member tracks its caller, whatever it writes, its default accessors included; a mark on an override of a member that does not track its caller changes nothing.

#### Scenario: A keeper declared by its annotation
- **WHEN** a library test module `/prism/test` declares `@Keeper public struct Holder(private val n: Int)` and `@DrivesComposition public fun hold(content: () -> Unit): Holder = Holder(1)`, and a workspace file importing it declares `struct Counter(val n: Int, val name: String)`, `fun consume(s: Counter) {}` and `fun main() { val s = Counter(0, "c"); val h = hold { println(s.name) }; consume(s); val k = h }`
- **THEN** the borrow checker emits `E5005` at `s` in `consume(s)`, labelling the content's borrow of `s` and the later use of `h`

#### Scenario: A function that drives compositions
- **WHEN** a library test module `/prism/test` declares `@DrivesComposition public fun drive(): Unit {}`, and a workspace file importing it declares `compose fun Screen() { drive() }` and `fun later() { drive() }`
- **THEN** the type checker emits `E4030` at `drive` in `Screen`, and accepts `later`

#### Scenario: Iteration list misused in the library
- **WHEN** a library test module declares `@IterationList` on a top-level function, on a member of an open class, on a member with a parameter, on a member returning a `List<Int>`, on a member of an interface, or on two members of one class
- **THEN** the type checker emits `E4029` for each, naming the rule
