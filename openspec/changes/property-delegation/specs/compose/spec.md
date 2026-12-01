## MODIFIED Requirements

### Requirement: The Compose Runtime Module
`/prism/compose/runtime` MUST declare `Composition`, `composition`, `setContent`, `recompose`, `dump`, `remember`, `key`, `currentComposer`, `RecomposeScope`, `currentRecomposeScope`, `invalidate`, `State`, `MutableState`, `SnapshotMutableState`, `mutableStateOf`, `State.getValue`, `MutableState.setValue`, `SnapshotMutationPolicy` (3 policies), `SnapshotStateList`, `mutableStateListOf`, `SideEffect`. A file MUST use them only after importing their files, and a file that does not MAY declare any of those names as its own.

#### Scenario: Compose primitives are imported
- **WHEN** a file declaring `import /prism/compose/runtime` declares `compose fun Counter() { val id = remember { 7 }; val s = currentRecomposeScope() }` and `fun main() { val c = composition { Counter() } }`, and the same declarations are checked without the import
- **THEN** the first typechecks, `remember` and `currentRecomposeScope` resolve to `/prism/compose/runtime`, and `prism run` exits with status 0; the second is rejected with `E4001` for `remember`, `currentRecomposeScope` and `composition`, each with help naming `import /prism/compose/runtime`

#### Scenario: A file's own `key`
- **WHEN** a file declares `fun key(n: Int): Int = n` and `fun f(): Int = key(3)`
- **THEN** it typechecks, and the call resolves to the file's own `key`

#### Scenario: A file's own mutableStateOf
- **WHEN** a file declares `fun mutableStateOf(n: Int): Int = n + 1` and `fun main() { println(mutableStateOf(1)) }`
- **THEN** it runs and prints `2`: the call resolves to the file's own `mutableStateOf`

## ADDED Requirements

### Requirement: State Properties Delegate With by
`/prism/compose/runtime/state` MUST declare Compose's two delegate extensions verbatim: `public inline operator fun <T> State<T>.getValue(thisObj: Any?, property: KProperty<*>): T = value` and `@TrackCaller public inline operator fun <T> MutableState<T>.setValue(thisObj: Any?, property: KProperty<*>, value: T) { this.value = value }`.

#### Scenario: Composable counter with delegated remembered state
- **WHEN** `@Composable fun Counter() { var count by remember { mutableStateOf(0) }; println("count $count") }` runs with a callback incrementing `count += 1` under `--check-allocations`
- **THEN** updating `count` invalidates and recomposes `Counter`, showing the updated value with zero leaks
