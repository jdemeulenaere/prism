## MODIFIED Requirements

### Requirement: The Library's Files
The bundled library MUST be `core`, `system` and `composer` of `library/prism/` and the files of `core`, `text`, `collections` and `compose/{runtime,ui,foundation,layout,material3}` (including `core/exceptions`, `core/preconditions`, `core/k_property` and `core/lazy`), named in lower case with `_` between words. A file's module path MUST be its path, which an import names (`import /prism/compose/material3/button`).

#### Scenario: A screen with the library's imports
- **WHEN** a file declares `import /prism/compose/layout/column`, `import /prism/compose/layout/padding`, `import /prism/compose/material3/text`, `import /prism/compose/ui/dp`, `import /prism/compose/ui/modifier`, `import /prism/compose/ui/run_app` and `fun main() { runApp { Column(modifier = Modifier.padding(8.dp)) { Text("a") } } }`, and runs with `--headless --check-allocations` and the script `dump`
- **THEN** the dump holds a `column #1` line with `padding(8)` and a `text #2` line showing `"a"`, stderr is empty and the exit status is 0

#### Scenario: The files of each directory
- **WHEN** `library_tests.rs` lists the bundled files by directory
- **THEN** `core` holds `primitives`, `equality`, `pair`, `exceptions`, `preconditions`, `k_property` and `lazy` among its files; `collections` holds the member files `iterator`, `iterable`, `collection`, `list`, `set` and `maps`, the implementation files `array_list`, `hash_map`, `linked_hash_map`, `hash_set`, `empty` and `vararg_list`, a file per constructor family (`list_of`, `mutable_list_of`, `set_of`, `map_of`) and a file per operator or family of operators; and the `compose` directories hold the files they held before, `measurable` and `placeable` declaring interfaces and classes

#### Scenario: A former module is not a file
- **WHEN** a file declares `import /prism/collections` and `fun main() { val xs = listOf(1) }`
- **THEN** resolution fails with `FileNotFound` (`E1002`), whose help lists the files of the library directory `prism/collections` as the imports to choose from, `import /prism/collections/list_of` among them

### Requirement: The State Library
`/prism/compose/runtime` MUST declare in Prism, over observation entry points with no compiler-known declaration, `State<out T>`, `MutableState<T>`, `SnapshotMutableState<T>`, `SnapshotMutationPolicy<T>`, their class, `mutableStateOf`, `State.getValue`, `MutableState.setValue`, the 3 policies, `SnapshotStateList<T> : MutableList<T>`, `mutableStateListOf`, `SideEffect` in `state`, `snapshot_mutation_policy`, `snapshot_state_list`; only `remember`, `key` and `currentComposer` stay intrinsic.

#### Scenario: Signatures of the state library
- **WHEN** `prism abi` prints the ABI of `/prism/compose/runtime/state` and of `/prism/compose/runtime/snapshot_state_list`
- **THEN** they hold `public interface State<out T>` with `val value: T`, `public interface MutableState<T> : State<T>` with `var value: T`, `@TrackCaller public fun <T> mutableStateOf(value: T): MutableState<T>`, its overload taking a `SnapshotMutationPolicy<T>`, `public inline operator fun <T> State<T>.getValue`, `@TrackCaller public inline operator fun <T> MutableState<T>.setValue`, `public class SnapshotStateList<T> : MutableList<T>` and `@TrackCaller public fun <T> mutableStateListOf(vararg elements: T): SnapshotStateList<T>`, no struct, no `@ObservableRead`, no `@Embedded` and no `intrinsic` state declaration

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
- **THEN** no `instantiate` line names a member of `State`, `MutableState` or `SnapshotStateList`; the lines that name the state library are `mutableStateOf`, `mutableStateListOf`, `State.getValue` and `MutableState.setValue`, one per type argument

## ADDED Requirements

### Requirement: The Property Reflection Interface
`/prism/core/k_property` MUST declare `public interface KProperty<out V> { public val name: String }`, under 200 lines, imported explicitly when user code names `KProperty`.

#### Scenario: KProperty is imported to write a custom delegate
- **WHEN** a file imports `/prism/core/k_property` and declares `operator fun getValue(thisRef: Any?, property: KProperty<*>): String = property.name`
- **THEN** it compiles and `property.name` returns the delegated property's name

### Requirement: Lazy Initialization
`/prism/core/lazy` MUST declare `public interface Lazy<out T> { public val value: T; public fun isInitialized(): Boolean }`, `public fun <T> lazy(initializer: () -> T): Lazy<T>` and `public operator fun <T> Lazy<T>.getValue(thisRef: Any?, property: KProperty<*>): T = value`. Single-threaded `lazy` MUST run `initializer` at most once on first read, cache `null` results, release `initializer` once initialized, and leave the lazy uninitialized to retry if `initializer` throws.

#### Scenario: Lazy runs once, caches null, releases captures and retries on throw
- **WHEN** a program uses `val x by lazy { ... }` for a computed value, a `null` value of `String?`, a lambda capturing an object, and an initializer that throws on its first call and succeeds on its second, run under `--check-allocations`
- **THEN** each matches Kotlin's `UnsafeLazyImpl` output, `isInitialized()` flips from `false` to `true`, `null` does not re-run the initializer, captured objects are freed once initialized, and the throwing lazy retries cleanly
