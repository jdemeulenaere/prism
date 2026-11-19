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
