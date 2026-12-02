# Compose Specification

## Purpose
Compose is Prism's native support for declarative UI. This capability covers the composition runtime that composable code runs on: compositions and their passes, the slot table of keyed groups and typed slots, deferred removals, restart scopes and invalidation, node groups and the applier that owns nodes, the validation of handles and the errors for misuse, the composer protocol of `/prism/composer`, text dumps, and the runtime's costs. The language side (the `compose fun` transform, `remember`, state handles) is added to this capability by later changes.

## Requirements

### Requirement: The Composition Runtime Is a UI-Agnostic Crate
The composition runtime MUST be the crate `prism-compose`, which depends on no crate but `prism-runtime` and knows nothing about UI. Generated code MUST reach it only through its `extern "C"` entry points, named `prism_compose_*` and listed with their machine signatures in one table.

#### Scenario: Every entry point is listed once
- **WHEN** `cargo test -p prism-compose` runs
- **THEN** a test checks that every `extern "C"` function the crate's sources define is listed exactly once in its table, with a non-null address, and that the crate's manifest has no dependency but `prism-runtime`

### Requirement: Compose Entry Points Are Checked Like Runtime Entry Points
The JIT MUST resolve the compose entry points by symbol, as it resolves the runtime's functions. The backend MUST find every external that names one in the compose table, and MUST compare its machine signature with the table's as for the runtime's functions (code-generation, "Externals Match the Runtime").

#### Scenario: A compose entry point declared with the wrong signature
- **WHEN** a library test module declares `external fun prism_compose_recompose(composition: Double): Bool` and a program calls it
- **THEN** compiling the program reports `E6005`, saying that the entry point `prism_compose_recompose` takes `i64` where the declaration passes `f64`

#### Scenario: The protocol module's externals match the entry points
- **WHEN** `cargo test -p prism-cli --test library_tests` compiles every bundled module
- **THEN** every external of `/prism/composer` is found among the compose entry points with the same machine signature

### Requirement: The Runtime Runs Program Code Only Through Function Values
The runtime MUST run program code only by calling function values through their descriptors' slots, and by calling the drop and equality entries that slot types and descriptors name. It MUST NOT keep a code address of its own, so a function value it holds always runs the code its slot holds when it is called.

#### Scenario: A restart function reaches its closure's current code
- **WHEN** a Rust test keeps a restart function whose descriptor names a slot, points that slot at other code between two passes, and invalidates the scope
- **THEN** the second pass runs the other code

### Requirement: Starting a Composition Composes It Once
Starting a composition MUST create a composition that owns the given content function, run one pass that composes the content as the body of the composition's root restart group, and return the composition's handle. The content MUST be called with the composer of that pass.

#### Scenario: Starting a composition composes its content once
- **WHEN** `import /prism/composer` and `fun main() { val c = startComposition { k -> println("composed") }; println(recomposeComposition(c)); disposeComposition(c) }` run with `--check-allocations`
- **THEN** stdout is `composed` and `false`, each followed by a newline, and the exit status is 0

### Requirement: Recomposing Runs a Pass Only When a Scope Is Invalid
Recomposing a composition MUST run a pass when at least one of its scopes is invalid, and return `true`. Otherwise it MUST run nothing and return `false`. A pass MUST recompose the invalid scopes ("Invalid Scopes Recompose in Tree Order"), then release what it removed, forgot or replaced ("Removals Are Deferred to the End of the Pass"), and then end.

#### Scenario: A remembered value survives recomposition
- **WHEN** `fun main() { val c = startComposition { k -> val n = rememberInt(k, 0) { println("computed"); 7 }; println(n) }; invalidate(rootScope(c)); println(recomposeComposition(c)); invalidate(rootScope(c)); println(recomposeComposition(c)); disposeComposition(c) }` runs with `import /prism/composer`
- **THEN** stdout is `computed`, `7`, `7`, `true`, `7` and `true`, one per line: the calculation runs once

### Requirement: Setting the Content Recomposes the Root
Setting a composition's content MUST replace its root content function, invalidate its root scope and run a pass. The old content MUST be released at the end of that pass.

#### Scenario: New content recomposes the root
- **WHEN** `import /prism/composer` and `fun main() { val c = startComposition { k -> println(1) }; setCompositionContent(c) { k -> println(2) }; println(recomposeComposition(c)); disposeComposition(c) }` run
- **THEN** stdout is `1`, `2` and `false`, one per line

### Requirement: Groups Have a Kind and a Key
Each group MUST have a key, a 64-bit integer, and a kind: restart, replaceable, movable or node. A movable group MUST also have a data key, a second 64-bit integer. A group MUST hold its parent, its ordered children and its ordered slots, and a node group its node.

#### Scenario: Group kinds in a dump
- **WHEN** a composition's content starts a restart, a replaceable, a movable and a node group, each inside the previous one, and is dumped
- **THEN** the dump shows the four groups nested in that order, each with its kind and key, and the movable group with its data key

### Requirement: Starting a Group Reuses a Matching Old Sibling
Starting a group MUST reuse the first old child of the current group that has not been visited in this pass and has the same kind and key, and for a movable group the same data key, so that equal keys match in order. When none matches, it MUST create a new group. A reused group MUST keep its slots, children and node, and take its new position among its siblings.

#### Scenario: Reordered movable groups keep their slots
- **WHEN** `import /prism/composer`, `fun Item(k: Int, id: Int) { startMovableGroup(k, 1, id); val n = rememberInt(k, 0) { println("computed $id"); id * 10 }; endGroup(k) }` and `fun Items(k: Int, order: Int) { if (order == 0) { Item(k, 1); Item(k, 2); Item(k, 3) } else { Item(k, 3); Item(k, 1); Item(k, 2) } }` are declared, and `main` starts a composition of `{ k -> Items(k, 0) }`, sets its content to `{ k -> Items(k, 1) }`, prints its dump and disposes it
- **THEN** `computed 1`, `computed 2` and `computed 3` are each printed once, before the dump, and the dump lists the movable groups with data keys 3, 1 and 2, in that order, holding the words 30, 10 and 20

#### Scenario: Equal keys match in order
- **WHEN** `fun Cell(k: Int, n: Int) { startGroup(k, 5); val v = rememberInt(k, 0) { println("cell $n"); n }; endGroup(k) }` is declared, and a composition of `{ k -> Cell(k, 1); Cell(k, 2) }` gets the content `{ k -> Cell(k, 1); Cell(k, 2); Cell(k, 3) }`
- **THEN** stdout is `cell 1`, `cell 2` and `cell 3`: the first two groups are reused in order and only the third is created

### Requirement: Unvisited Children Are Removed When Their Group Ends
When a group ends, each of its old children not visited in this pass MUST be removed, with everything below it.

#### Scenario: Branches get their own groups
- **WHEN** `fun View(k: Int, on: Bool) { if (on) { startGroup(k, 1); val a = rememberInt(k, 0) { println("on"); 1 }; endGroup(k) } else { startGroup(k, 2); val b = rememberInt(k, 0) { println("off"); 2 }; endGroup(k) } }` is declared, and a composition of `{ k -> View(k, true) }` gets the content `{ k -> View(k, false) }` and then `{ k -> View(k, true) }`
- **THEN** stdout is `on`, `off` and `on`: each switch removes the other branch's group with its slot, and creates the new branch's group

### Requirement: Slots Are Read and Written in Order
A group's slots MUST be read and written in order by a cursor that starts at its first slot when the group starts, and every read or write that finds or puts a slot MUST move the cursor past it. When a group ends, its slots after the cursor MUST be forgotten.

#### Scenario: Slots past the cursor are forgotten
- **WHEN** `fun Pair(k: Int, both: Bool) { startGroup(k, 1); val a = rememberInt(k, 0) { 1 }; if (both) { val b = rememberInt(k, 0) { 2 } }; endGroup(k) }` is declared, and a composition of `{ k -> Pair(k, true) }` gets the content `{ k -> Pair(k, false) }` and is dumped
- **THEN** the dump shows the group `replaceable 1` holding the one slot `word 0 = 1`

### Requirement: Slots Record Their Value's Type
A slot MUST hold one value together with its slot type, a type descriptor (`code-generation`): the value's size, alignment, drop entry, equality entry and type fingerprint. A read with a slot type whose fingerprint differs from the slot's MUST find no slot, and a write there MUST forget the old slot and put the new value in its place. A word slot MUST hold a 64-bit value and a type tag, and MUST match only a read with the same tag.

#### Scenario: A slot of another type is recreated
- **WHEN** `fun Value(k: Int, tag: Int) { startGroup(k, 1); val v = rememberInt(k, tag) { println("tag $tag"); tag }; endGroup(k) }` is declared, and a composition of `{ k -> Value(k, 1) }` gets the content `{ k -> Value(k, 2) }`
- **THEN** stdout is `tag 1` and `tag 2`, and a dump taken afterwards shows the group holding only `word 2 = 2`

### Requirement: Keys Are Not Trusted for Memory Safety
The runtime MUST NOT rely on group keys for memory safety. A group matched by mistake, as after an edit under hot reload, MUST only ever give back values of the slot type the reader asks for, and a matched node group MUST only ever give back a node of the kind it is started with.

#### Scenario: A typed slot read with another slot type
- **WHEN** a Rust test stores a value of a 16-byte slot type with a recording drop entry, and the next pass reads the same position with an 8-byte slot type of another fingerprint and writes a value there
- **THEN** the read finds no slot, the old value is dropped once at the end of that pass, and the next pass reads the 8-byte value

### Requirement: Remembering a Value
Remembering a value MUST return the value of the slot at the cursor when that slot has the requested type, without running the calculation. Otherwise it MUST run the calculation, store its result in a new slot at the cursor, and return it.

#### Scenario: A calculation runs only for a new slot
- **WHEN** a composition's content prints `rememberInt(k, 0) { println("calc"); 4 }` and is recomposed through its root scope twice
- **THEN** stdout is `calc` followed by `4` three times

### Requirement: Comparing a Value With a Slot
Comparing a value with a slot MUST return `false` when the slot at the cursor has the value's type and its equality entry finds the two values equal, and then release the new value. Otherwise it MUST store the new value at the cursor, forgetting any old slot there, and return `true`. A slot type without an equality entry MUST compare as always changed. No value MUST be cloned to compare it.

#### Scenario: Comparing a value stores it
- **WHEN** `fun main() { val c = startComposition { k -> println(changedInt(k, 0, 1)) }; setCompositionContent(c) { k -> println(changedInt(k, 0, 1)) }; setCompositionContent(c) { k -> println(changedInt(k, 0, 2)) }; disposeComposition(c) }` runs with `import /prism/composer`
- **THEN** stdout is `true`, `false` and `true`, one per line

### Requirement: Removals Are Deferred to the End of the Pass
Removing a group, forgetting a slot, and replacing a restart function or a composition's content MUST NOT release anything until the pass ends. Every slot address and every value the runtime gives out during a pass MUST stay valid until the pass ends.

#### Scenario: A removed group's slots are released after the pass
- **WHEN** a Rust test's content stops starting a group whose slot has a recording drop entry, and records a mark after the group's parent has ended
- **THEN** the drop is recorded after the mark, once the pass's last body has returned

### Requirement: Release Order at the End of a Pass
At the end of a pass, the runtime MUST release what the pass removed, forgot or replaced, in the order it was removed, forgotten or replaced. A removed group's subtree MUST be released children before parents, the last child first. Within a group, its node MUST be released first, then the handler registrations the group owns, then its restart function, then its slots and the values it keeps for its calls together, last to first.

#### Scenario: Release order of a removed subtree
- **WHEN** a Rust test removes a restart group holding two slots, then a closure it keeps and registers, and a restart function, whose child is a node group holding one slot, then a closure it keeps and registers, and a node, all with recording drop entries
- **THEN** they are released in the order: the child's node, the child's kept closure (its registration, which owns nothing, before it), the child's slot, the group's restart function, its kept closure, its second slot, then its first slot

### Requirement: Restart Groups Keep a Restart Function
A restart group MUST be a restart scope, and so MUST a composition's root group. Ending a restart group MUST take a restart function, an owned function value of type `(Int) -> Unit`, which the group keeps until it next ends, when the new one replaces it. The runtime MUST NOT interpret the change words that composables pass each other.

#### Scenario: An invalidated scope recomposes alone
- **WHEN** `fun Ticker(k: Int) { startRestartGroup(k, 20); val first = changedInt(k, 0, 1); println("ticker"); if (first) { invalidate(currentScope(k)) }; endRestartGroup(k) { c -> Ticker(c) } }` is declared, and `main` starts a composition of `{ k -> println("root"); Ticker(k) }` and prints `recomposeComposition(c)` twice
- **THEN** stdout is `root`, `ticker`, `ticker`, `true` and `false`, one per line

### Requirement: Recomposing a Scope Alone
Recomposing a scope MUST call its restart function, or the root content for the root scope, with the current pass's composer, in a position where the first group it starts is matched against the scope's group alone. Groups it starts after that one MUST be new siblings after it, and the scope's group MUST be removed if it starts no group there.

#### Scenario: A restart function that starts another key
- **WHEN** a Rust test's restart function starts a group with another key than its scope's group
- **THEN** the old group is removed at the end of the pass, and the new group takes its place among its siblings

#### Scenario: A scope below a skipped scope recomposes alone
- **WHEN** `fun Child(k: Int, root: Int, name: String) { startRestartGroup(k, 2); val n = rememberInt(k, 0) { println("computed"); 5 }; println("child $name $n"); if (changedInt(k, 0, 1)) { invalidate(currentScope(k)); invalidate(root) }; endRestartGroup(k) { c -> Child(c, root, name.clone()) } }` and `fun Parent(k: Int, root: Int) { startRestartGroup(k, 1); if (skipping(k)) { skipToGroupEnd(k) } else { println("parent"); Child(k, root, "a" + "b") }; endRestartGroup(k) { c -> Parent(c, root) } }` are declared, and `main` starts a composition of `{ k -> println("root"); Parent(k, currentScope(k)) }`, prints `recomposeComposition(c)` and the dump, and disposes it, with `--check-allocations`
- **THEN** stdout is `root`, `parent`, `computed`, `child ab 5`, `root`, `child ab 5` and `true`, then the dump: the second pass skips `Parent`, and recomposing the child alone reuses its group, its slots and its restart function's string, which is freed once

### Requirement: The Current Scope
The current scope of a composer MUST be the innermost restart group open in it, or the composition's root scope when none is open. A scope MUST be named by a 64-bit generational handle.

#### Scenario: The root is the current scope outside restart groups
- **WHEN** a composition's content prints `currentScope(k) == rootScope(c)` for the composition `c`
- **THEN** it prints `true`

### Requirement: Skipping a Restart Group's Body
While the innermost open group is a restart group, `skipping` MUST be `true` exactly when that group existed before the pass and its scope is not invalid, and `false` otherwise. Skipping to the group's end MUST keep the group's remaining slots, children and nodes as they are.

#### Scenario: Equal arguments skip a restart scope
- **WHEN** `fun Label(k: Int, n: Int) { startRestartGroup(k, 10); if (changedInt(k, 0, n) || !skipping(k)) { println("label $n") } else { skipToGroupEnd(k) }; endRestartGroup(k) { c -> Label(c, n) } }` is declared, and `main` starts a composition of `{ k -> println("root"); Label(k, 1) }`, invalidates its root scope and recomposes it
- **THEN** stdout is `root`, `label 1` and `root`: the second pass skips `Label`'s body

### Requirement: Invalidating a Scope
Invalidating a scope MUST mark it invalid in constant time. Invalidating a scope whose group was removed, or a handle that names no scope, MUST do nothing. A scope invalidated during a pass MUST be recomposed by the next pass.

#### Scenario: Invalidating a stale scope does nothing
- **WHEN** `fun main() { val c = startComposition { k -> }; val s = rootScope(c); disposeComposition(c); invalidate(s); invalidate(12345) }` runs with `import /prism/composer`
- **THEN** the program prints nothing and exits with status 0

### Requirement: Invalid Scopes Recompose in Tree Order
A pass MUST recompose its invalid scopes in tree order as of the pass's start, parents before their descendants, each at most once. A scope that its parent's recomposition has already composed MUST NOT be recomposed again, and a scope whose group the pass removed MUST NOT be recomposed.

#### Scenario: Parents recompose before their children
- **WHEN** `fun Child(k: Int, parent: Int) { startRestartGroup(k, 2); val first = changedInt(k, 0, 1); println("child"); if (first) { invalidate(currentScope(k)); invalidate(parent) }; endRestartGroup(k) { c -> Child(c, parent) } }` and `fun Parent(k: Int) { startRestartGroup(k, 1); println("parent"); Child(k, currentScope(k)); endRestartGroup(k) { c -> Parent(c) } }` are declared, and a composition of `{ k -> Parent(k) }` is recomposed once
- **THEN** stdout is `parent`, `child`, `parent` and `child`: the second pass recomposes the parent, which composes the child, and the child is not recomposed again

#### Scenario: A scope removed by its parent is not recomposed
- **WHEN** `fun Child(k: Int) { startRestartGroup(k, 2); val first = changedInt(k, 0, 1); println("child"); if (first) { invalidate(currentScope(k)) }; endRestartGroup(k) { c -> Child(c) } }` and `fun Screen(k: Int, show: Bool) { println("screen $show"); if (show) { Child(k) } }` are declared, and a composition of `{ k -> Screen(k, true) }` gets the content `{ k -> Screen(k, false) }` and is then recomposed
- **THEN** stdout is `screen true`, `child` and `screen false`, and the recomposition returns `false`

#### Scenario: A scope inside a removed group is not recomposed
- **WHEN** the scenario above's `Screen` wraps `Child(k)` in `startGroup(k, 9)` and a node group, and the same `main` runs and then prints the dump
- **THEN** stdout is `screen true`, `child`, `screen false` and `false`, then a dump holding only `root` and `nodes`: removing the outer group removes the scope below it from the pass

### Requirement: Node Groups Own Nodes Through an Applier
A composition MUST have an applier, which creates, places, removes and releases the nodes of its node groups. A node group MUST create its node, of the kind it is started with, through the applier the first time it is composed, and reuse that node while it is matched. A matched node group started with another kind MUST create a new node, and the old one MUST be released at the end of the pass.

#### Scenario: Removed node groups remove their nodes after the pass
- **WHEN** a Rust test with a recording applier stops starting a node group
- **THEN** the applier records the node's removal and release after the pass's last body has returned, and no other node is placed again

### Requirement: Nodes Follow Their Groups
Each node MUST be a child of the node of the nearest enclosing node group, or of the applier's root node when there is none, and nodes MUST be ordered among their siblings as their groups are. Placing and moving nodes MUST happen during composition. The node of a removed group MUST be removed from its parent at the end of the pass, and nodes MUST be released children before parents.

#### Scenario: Moved node groups move their nodes
- **WHEN** `fun Item(k: Int, id: Int) { startMovableGroup(k, 1, id); val node = startNodeGroup(k, 2, id); endGroup(k); endGroup(k) }` is declared, and a composition emitting `Item` for 1, 2 and 3 is set to emit them for 3, 1 and 2 and dumped
- **THEN** the node tree lists the same three node numbers as before, now in the order of kinds 3, 1 and 2, and no node was created on the second pass

### Requirement: The Node Tree Applier
A composition started through the entry points MUST use the built-in node tree applier, which keeps each node's kind and children and nothing else. It MUST number nodes from 1 in the order it creates them, never reusing a number.

#### Scenario: Node numbers are not reused
- **WHEN** a composition creates a node group, then a pass removes it and another pass creates a node group again
- **THEN** a dump after the third pass shows the new node as `#2`

### Requirement: Disposing a Composition Releases Everything
Disposing a composition MUST remove every group it holds and release them, with the values they keep and the handler registrations they own, as the end of a pass does. It MUST then release its root content, a function value it owns, and its applier, and make its handle stale.

#### Scenario: Disposing a composition frees what it holds
- **WHEN** `fun Greeting(k: Int, name: String) { startRestartGroup(k, 3); println("hello " + name); endRestartGroup(k) { c -> Greeting(c, name.clone()) } }` is declared (a closure never gives away what it captures, so the restart function clones the name it owns), and `fun main() { val c = startComposition { k -> Greeting(k, "a" + "b") }; disposeComposition(c) }` runs with `--check-allocations` and `import /prism/composer`
- **THEN** stdout is `hello ab`, and the program exits with status 0: the restart function and the string it owns are freed

#### Scenario: Disposing a composition frees the handlers of its groups
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { }` is declared and `fun main() { val c = composition { val label = "a" + "b"; Plus(onClick = { println(label) }) } }` runs with `--check-allocations`
- **THEN** stdout is empty, and the exit status is 0: dropping `c` released the closure, whose environment owns the string, which the content's group kept, and the content, which `c` owned

### Requirement: Handles Are Validated
Every entry point MUST validate the handles it is given in constant time. A composer MUST be valid only during the pass that passed it. Compositions and scopes MUST be 64-bit generational handles of a 32-bit index and a 32-bit generation, and an index whose generation reaches its maximum MUST be retired, never reused.

#### Scenario: A composer used after its pass
- **WHEN** `fun Label(k: Int) { startRestartGroup(k, 1); if (changedInt(k, 0, 1)) { invalidate(currentScope(k)) }; endRestartGroup(k) { c -> Label(k) } }` is declared, its restart function calling `Label` with the composer it captured instead of `c`, and `fun main() { val c = startComposition { k -> Label(k) }; recomposeComposition(c) }` runs
- **THEN** the program ends with `panic: composition misuse: composer used outside its pass` and status 101

#### Scenario: Disposing a composition twice
- **WHEN** `fun main() { val c = startComposition { k -> }; disposeComposition(c); disposeComposition(c) }` runs
- **THEN** the program ends with `panic: composition misuse: stale composition handle` and status 101

#### Scenario: A composition used after it is disposed
- **WHEN** `fun main() { val c = startComposition { k -> }; disposeComposition(c); recomposeComposition(c) }` runs, or the last call is `setCompositionContent(c) { k -> }`, `invalidate(rootScope(c))` or `print(dumpComposition(c))`
- **THEN** each form ends with `panic: composition misuse: stale composition handle` and status 101

### Requirement: Composition Misuse Is a Runtime Error
Misusing the composition protocol MUST end the program with the runtime error `composition misuse: <detail>`, with no location (execution, "Runtime Errors End the Program"). The details are `composer used outside its pass` and `stale composition handle` ("Handles Are Validated"), `no slot to read`, for a read that must find a slot and finds none, and those of "One Pass at a Time", "Groups Are Balanced", "Slots Belong to an Open Group" and "Compositions Own Their Content".

#### Scenario: Reading a slot that is not there
- **WHEN** a Rust test calls the entry point that reads a word slot where the cursor is at no slot
- **THEN** the runtime error `composition misuse: no slot to read` ends the test's child process with status 101

### Requirement: Slots Belong to an Open Group
A slot operation MUST read or write the slots of the innermost group open in the composer, or of the root group in the root content. A restart function that reads or writes a slot before it starts a group has no group of its own open, and the operation MUST be the misuse `slot outside a group`.

#### Scenario: A slot read before a restart function's group
- **WHEN** a Rust test's restart function asks whether a word slot is at the cursor before it starts its group, and its scope is recomposed
- **THEN** the operation fails with the misuse `slot outside a group`

#### Scenario: A remembered value read before a restart function's group
- **WHEN** `fun Label(k: Int) { startRestartGroup(k, 1); if (changedInt(k, 0, 1)) { invalidate(currentScope(k)) }; endRestartGroup(k) { c -> val n = rememberInt(c, 0) { 1 }; Label(c) } }` is declared, and `fun main() { val c = startComposition { k -> Label(k) }; recomposeComposition(c) }` runs
- **THEN** the program ends with `panic: composition misuse: slot outside a group` and status 101

### Requirement: Groups Are Balanced
Ending a group when none is open in the current scope MUST be the misuse `end of a group that was not started`. `endGroup` closing a restart group, or `endRestartGroup` closing a group of another kind, MUST be the misuse `group ended with the wrong kind`. A content or restart function returning without an error while a group it started is open MUST be the misuse `group left open`.

#### Scenario: Ending a group that was not started
- **WHEN** `fun main() { val c = startComposition { k -> endGroup(k) } }` runs
- **THEN** stderr is exactly `panic: composition misuse: end of a group that was not started` and a newline, and the exit status is 101

#### Scenario: A group left open
- **WHEN** `fun main() { val c = startComposition { k -> startGroup(k, 1) } }` runs
- **THEN** the program ends with `panic: composition misuse: group left open` and status 101

#### Scenario: A group ended with the wrong kind
- **WHEN** `fun main() { val c = startComposition { k -> startRestartGroup(k, 1); endGroup(k) } }` runs, or its content is `{ k -> startGroup(k, 1); endRestartGroup(k) { c -> } }`
- **THEN** each form ends with `panic: composition misuse: group ended with the wrong kind` and status 101

### Requirement: One Pass at a Time
A thread MUST run at most one pass at a time. Starting, recomposing, setting the content of or disposing any composition while a pass runs on the thread MUST end the program with `composition misuse: composition operation during a pass`.

#### Scenario: A composition operation during a pass
- **WHEN** `fun main() { val c = startComposition { k -> }; setCompositionContent(c) { k -> println(recomposeComposition(c)) } }` runs
- **THEN** the program ends with `panic: composition misuse: composition operation during a pass` and status 101

#### Scenario: Starting or disposing a composition during a pass
- **WHEN** a composition's new content, set by `setCompositionContent`, starts another composition, or disposes its own composition
- **THEN** each form ends with `panic: composition misuse: composition operation during a pass` and status 101

### Requirement: Dumping a Composition
Dumping a composition MUST give its group tree as text, one line per group and per slot, each indented by two spaces per level of depth, starting with the line `root`. A group's line MUST be `restart <key>`, `replaceable <key>`, `movable <key> (<data key>)` or `node <key> #<node> kind <kind>`, followed by ` invalid` for an invalid restart scope. A group's slots MUST follow its line, one level deeper and before its children: `word <tag> = <value>` or `slot <type name>`.

#### Scenario: A dump of groups, slots and nodes
- **WHEN** `fun main() { val c = startComposition { k -> startRestartGroup(k, 10); val n = rememberInt(k, 0) { 3 }; startGroup(k, 20); val node = startNodeGroup(k, 30, 5); endGroup(k); endGroup(k); endRestartGroup(k) { c -> } }; print(dumpComposition(c)); disposeComposition(c) }` runs
- **THEN** stdout is exactly the lines `root`, `  restart 10`, `    word 0 = 3`, `    replaceable 20`, `      node 30 #1 kind 5`, `nodes` and `  #1 kind 5`

### Requirement: Dumping the Node Tree
A composition's dump MUST end with its applier's own dump. The node tree applier's dump MUST be a line `nodes`, then one line `#<node> kind <kind>` per node, in tree order, indented by two spaces per level below its root node.

#### Scenario: Nested nodes in a dump
- **WHEN** a composition's content starts a node group of kind 1 holding node groups of kinds 2 and 3, and is dumped
- **THEN** the dump ends with the lines `nodes`, `  #1 kind 1`, `    #2 kind 2` and `    #3 kind 3`

### Requirement: The Composer Protocol Module
The bundled library module `/prism/composer` MUST declare the composer protocol for code written by hand in the form composables are lowered to. Composers, compositions, scopes and group keys MUST be `Long` words there. Each public function MUST behave as the requirement it names describes, through a private external of the compose runtime.

#### Scenario: The protocol module is imported
- **WHEN** a file without imports declares `fun main() { val c = startComposition { k -> } }`
- **THEN** the type checker emits `E4001` for `startComposition`, and the file runs once it declares `import /prism/composer` and disposes `c`

### Requirement: Composition Functions of the Protocol
`/prism/composer` MUST declare `startComposition(content: escaping (Long) -> Unit): Long`, `setCompositionContent(composition: Long, content: escaping (Long) -> Unit)`, `recomposeComposition(composition: Long): Bool`, `disposeComposition(composition: Long)`, `rootScope(composition: Long): Long` and `dumpComposition(composition: Long): String`.

#### Scenario: The root scope of a composition
- **WHEN** a program prints `rootScope(c) == rootScope(c)` for a started composition `c`, invalidates it and recomposes
- **THEN** it prints `true`, and the recomposition runs the root content again and returns `true`

### Requirement: Group Functions of the Protocol
`/prism/composer` MUST declare `startGroup(composer: Long, key: Long)`, `startMovableGroup(composer: Long, key: Long, dataKey: Long)`, `startRestartGroup(composer: Long, key: Long)`, `startNodeGroup(composer: Long, key: Long, kind: Int): Long`, which returns the group's node, `endGroup(composer: Long)`, which ends replaceable, movable and node groups, and `endRestartGroup(composer: Long, restart: escaping (Long) -> Unit)`.

#### Scenario: A node group returns its node
- **WHEN** a content prints the result of `startNodeGroup(k, 1, 7)` on two passes
- **THEN** it prints the same number twice

### Requirement: Scope Functions of the Protocol
`/prism/composer` MUST declare `skipping(composer: Long): Bool`, `skipToGroupEnd(composer: Long)`, `currentScope(composer: Long): Long` and `invalidate(scope: Long)`.

#### Scenario: Skipping is false on the first pass
- **WHEN** a content starts a restart group and prints `skipping(k)` in it, and is recomposed through its root scope
- **THEN** it prints `false` and then `true`

### Requirement: Slot Functions of the Protocol
`/prism/composer` MUST declare `rememberInt(composer: Long, typeTag: Int, calc: () -> Int): Int`, which remembers a word slot of tag `typeTag`, and `changedInt(composer: Long, typeTag: Int, value: Int): Bool`, which compares `value` with a word slot of tag `typeTag`.

#### Scenario: Two tags at two positions
- **WHEN** a group remembers `rememberInt(k, 1) { 10 }` and then `rememberInt(k, 2) { 20 }`, and is recomposed
- **THEN** both values are returned again without running either calculation, and the dump shows `word 1 = 10` and `word 2 = 20`

### Requirement: Composition Operations Take Constant Time
Starting and ending a group, reading, writing and comparing a slot, and invalidating a scope MUST each take amortized constant time in the size of the composition. A pass MUST take time proportional to the bodies it runs and the groups and slots it visits, removes and releases, plus O(k log k · d) to order its k invalid scopes in a tree of depth d.

#### Scenario: Recomposing one scope does not depend on the composition's size
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-compose --test runtime_timing -- --ignored --nocapture` recomposes one invalid leaf scope in compositions of 1,000, 10,000 and 100,000 groups
- **THEN** the median time of that pass grows by less than a factor of 2 from the smallest composition to the largest, and so does the first composition's time per group

### Requirement: Steady-State Passes Allocate Nothing
Once its buffers have grown to fit the composition, a pass that creates no group and no slot MUST allocate and free no memory that the runtime owns.

#### Scenario: A steady-state pass allocates nothing
- **WHEN** `crates/prism-compose/tests/allocations.rs` composes 1,000 restart groups holding a word slot each, then runs 100 passes that each recompose the root, with every child skipping, and one invalid leaf scope
- **THEN** the counting allocator of the test records no allocation and no free during the last 98 passes

### Requirement: Composables Run in a Composition
`composition(content)` MUST start a composition whose root content is the composable function value `content`, compose it once, and return an owned `Composition`. Every composable that the content calls, directly or through composable lambdas, MUST run during that pass with the composition's composer.

#### Scenario: A composable runs in a composition
- **WHEN** `compose fun Hello(n: Int) { println("hello $n") }` and `fun main() { val c = composition { Hello(1) } }` run with `--check-allocations`
- **THEN** stdout is `hello 1` and a newline, and the exit status is 0

#### Scenario: A trailing composable lambda runs
- **WHEN** `compose fun Column(content: compose () -> Unit) { println("column"); content() }`, `compose fun Text(n: Int) { println("text $n") }` and `fun main() { val c = composition { Column { Text(1); Text(2) } } }` run
- **THEN** stdout is `column`, `text 1` and `text 2`, one per line

### Requirement: Root Content Is Called With the Force Bit
When the compose runtime runs a composition's root and its content is composable content given to it by `composition`, `setContent` or `runApp`, it MUST call that content with the composition's composer and one change word holding only the force bit, so that the content runs even when it is a restartable composable whose scope is valid.

#### Scenario: A composable function as root content
- **WHEN** `compose fun Screen() { println("screen") }` and `fun main() { val c = composition(Screen); c.setContent(Screen) }` run with `--check-allocations`
- **THEN** stdout is `screen` twice, and the exit status is 0

### Requirement: Compositions Are Owned Values
`Composition` MUST be neither `Copy` nor `Clone`. It MUST be a library struct of `/prism/compose/runtime` over a private handle, so no program constructs or takes one apart, and its drop hook MUST dispose it: every group it holds is removed and released, with its kept and remembered values, and its root content is released. Dropping a composition while a pass runs MUST be the misuse `composition operation during a pass` (compose, "One Pass at a Time").

#### Scenario: Dropping a composition frees everything
- **WHEN** `compose fun Plus(onClick: escaping () -> Unit) { println("plus") }` and `fun main() { val c = composition { val a = 1; val b = 2; Plus(onClick = { println(a + b) }) } }` run with `--check-allocations`
- **THEN** stdout is `plus`, and the program exits with status 0: the handler, the copy of it that `Plus` keeps and the root content are freed when `c` is dropped

#### Scenario: A composition is not copied
- **WHEN** `fun main() { val c = composition { }; val d = c; val e = c }` is checked
- **THEN** the borrow checker reports `E5001` for the second use of `c`

#### Scenario: A composition cannot be forged
- **WHEN** a file importing `/prism/compose/runtime` declares `fun forge(): Composition = Composition(1)` and `fun open(c: &Composition): Int { val (handle) = c; return handle }`
- **THEN** the type checker emits `E4007` for the construction and for `handle`, each naming the private field `handle` of `prism/compose/runtime`

### Requirement: Setting the Content and Recomposing
`c.setContent(content)` MUST replace the composition's root content and recompose its root. `c.recompose()` MUST recompose the composition's invalid scopes and return `true` when any ran, and `false` without running anything otherwise.

#### Scenario: New content recomposes a composition's root
- **WHEN** `fun main() { val c = composition { println(1) }; c.setContent { println(2) }; println(c.recompose()) }` runs
- **THEN** stdout is `1`, `2` and `false`, one per line

### Requirement: Dumping a Composition From Prism
`c.dump()` MUST return the composition's text dump (compose, "Dumping a Composition"). A kept parameter's or remembered value's slot MUST be shown with the name of its type.

#### Scenario: A dump of a composable
- **WHEN** `compose fun Badge(n: Int) { }` and `fun main() { val c = composition { Badge(7) }; print(c.dump()) }` run
- **THEN** stdout is the line `root`, a `replaceable` line one level deeper for the content lambda, a `restart` line below it for `Badge`, the line `slot Int` below that, and the line `nodes`

### Requirement: Composition Operations Are Rejected in Composable Contexts
Calling a function annotated `@DrivesComposition` (`composition`, `setContent` and `recompose` of `/prism/compose/runtime`, and `runApp` of `/prism/compose/ui`) in a composable context MUST be rejected with `E4030` (`CompositionInComposable`), at the call, with a note that compositions are started and driven outside composition. In a non-composable closure written inside a composable, such calls MUST be accepted.

#### Scenario: Starting a composition inside a composable
- **WHEN** `compose fun Screen(c: &Composition) { val d = composition { }; c.recompose() }` is checked
- **THEN** the type checker emits `E4030` at `composition` and at `recompose`

#### Scenario: A handler may start a composition
- **WHEN** `fun later(f: () -> Unit) { f() }` and `compose fun Screen() { later { val d = composition { } } }` are checked
- **THEN** the file typechecks

### Requirement: Composition Functions Reached Through Function Values
A `@DrivesComposition` function called during a pass through a function value, which the type checker does not follow, MUST end the program with the misuse `composition operation during a pass`; `runApp` MUST do so before it opens any window.

#### Scenario: A composition function called through a function value
- **WHEN** `compose fun Screen(start: (compose () -> Unit) -> Composition) { println("screen"); val d = start { } }` and `fun main() { val c = composition { Screen(composition) } }` run, or `runApp` is given likewise to a composable that calls it, headless
- **THEN** stdout is `screen`, and the program ends with `panic: composition misuse: composition operation during a pass` and status 101

### Requirement: A Composable Body Runs in One Group
Each call of a composable MUST run its body in one group of the current composition: a restart group when the composable is skippable ("Every Restartable Composable Can Skip"), and a replaceable group otherwise. A call MUST NOT add a group of its own, so calls of one composable among the same siblings match their groups in order.

#### Scenario: Calls of one composable match in order
- **WHEN** `compose fun Leaf() { }`, `compose fun Tree(s: String) { Leaf(); Leaf() }` and `fun main() { val c = composition { Tree("a") }; print(c.dump()) }` run
- **THEN** the dump shows, below the content lambda's group, a `restart` group for `Tree`, which is skippable, holding the slot `slot String` of its kept argument and two `restart` groups with the same key

### Requirement: Composables With Explicit Groups
A composable annotated `@ExplicitGroupsComposable` MUST start no group of its own, keep no parameter, never skip and be no restart scope: its body runs in its caller's group, at the call's position. Outside closures, its body MUST make no composable call inside a branch, a loop, the right operand of `&&` or `||`, the fallback of `?:`, a safe call or a `when` with composable tests, or after a `return` taken in one of those, and MUST NOT call `remember` or `key` (`E4029`).

#### Scenario: A side effect adds no group
- **WHEN** `compose fun Log(n: Int) { SideEffect { println("effect $n") } }` and `fun main() { val c = composition { Log(1) }; print(c.dump()) }` run with `--check-allocations`
- **THEN** stdout is `effect 1`, then the dump, in which `Log`'s `restart` group holds one `slot Int`, the slot `() -> Unit` of the effect closure it keeps for the call (`composable-arguments-outlive`), and no group

#### Scenario: A side effect never skips
- **WHEN** `compose fun Log(n: Int, tick: Int) { println("log $tick"); SideEffect { println("effect $n") } }`, `fun screen(t: Int): compose () -> Unit = { Log(1, t) }` and `fun main() { val c = composition(screen(1)); c.setContent(screen(2)) }` run with `--check-allocations`
- **THEN** stdout is `log 1`, `effect 1`, `log 2` and `effect 1`: on the second pass the effect, which captures only an equal `Int`, is queued again, since `SideEffect` never skips

#### Scenario: Grouped code in a body with explicit groups rejected
- **WHEN** a library test module declares `compose fun Leaf() {}`, `@ExplicitGroupsComposable compose fun A(on: Bool) { if (on) { Leaf() } }` and `@ExplicitGroupsComposable compose fun B() { val n = remember { 1 } }`, or `@ExplicitGroupsComposable compose fun C(on: Bool) { if (on) { return }; Leaf() }`
- **THEN** the type checker emits `E4029` at the call of `Leaf` in `A`, at `remember` in `B` and at the call of `Leaf` in `C`, saying that a composable with explicit groups composes only outside branches and loops, and remembers nothing

### Requirement: Group Keys Come From Declarations and Source Structure
A group key MUST be a 64-bit hash of the enclosing top-level declaration's path and of the path in the source structure from it to the group: a composable body by its declaration path alone, a composable lambda by the call it is an argument of, and a region by its construct and its ordinal among sibling constructs of the same kind. Keys MUST NOT depend on byte offsets, lines or columns.

#### Scenario: Unrelated edits keep keys
- **WHEN** `prism dump-mir --composed` runs on a file declaring `compose fun Text(n: Int) { }`, `compose fun Button(n: Int) { }`, `compose fun Column(content: compose () -> Unit) { content() }` and `compose fun Counter(on: Bool) { if (on) { Column { Text(1) } } }`, and again after a comment is added above `Counter`, the argument of `Text` is changed to `2`, and a call `Button(0)` is inserted before the `Column` call
- **THEN** the keys of `Counter`'s body group, of its `if` branch's group and of its content lambda's group are the same in both dumps

### Requirement: Conditional and Repeated Composable Code Runs in Its Own Groups
A branch of an `if` or `when`, the right operand of `&&` or `||`, the fallback of `?:`, the part of a safe call after its test, and a loop, around all its iterations, MUST run in a replaceable group of its own when it contains a composable call outside closures. Leaving such a region by any path, `return`, `break` and `continue` included, MUST end its group.

#### Scenario: Branches of a composable get their own groups
- **WHEN** `compose fun V(on: Bool) { if (on) { val a = remember { println("on"); 1 } } else { val b = remember { println("off"); 2 } } }`, `fun screen(on: Bool): compose () -> Unit = { V(on) }` and `fun main() { val c = composition(screen(true)); c.setContent(screen(false)); c.setContent(screen(true)) }` run
- **THEN** stdout is `on`, `off` and `on`: each switch removes the other branch's group with its slot

#### Scenario: A loop gets its own group
- **WHEN** `compose fun Rows(n: Int) { for (i in 1..n) { val r = remember { println("row $i"); i } }; val after = remember { println("after"); 0 } }`, `fun screen(n: Int): compose () -> Unit = { Rows(n) }` and `fun main() { val c = composition(screen(2)); c.setContent(screen(3)); c.setContent(screen(1)); print(c.dump()) }` run
- **THEN** stdout starts with `row 1`, `row 2`, `after` and `row 3`, and the dump shows `Rows`'s group with two slots, its kept `n` and `after`, and below them the loop's group with one slot

#### Scenario: An early return ends its groups
- **WHEN** `compose fun Leaf() { }`, `compose fun E(stop: Bool) { if (stop) { Leaf(); return }; Leaf() }`, `fun screen(stop: Bool): compose () -> Unit = { E(stop) }` and `fun main() { val c = composition(screen(true)); c.setContent(screen(false)); println("done") }` run
- **THEN** stdout is `done`, and the exit status is 0

### Requirement: A When With Composable Tests Runs in Its Own Group
A `when` whose patterns or guards contain a composable call outside closures MUST run, as a whole, in a replaceable group of its own around its tests and its branches' groups, so that which tests ran never changes how the calls after the `when` match their groups.

#### Scenario: Composable tests of a when run in its group
- **WHEN** `compose fun Inner(n: Int) { println("inner $n") }`, `compose fun Check(n: Int, limit: Int): Bool { Inner(n); return n > limit }`, `compose fun Pick(limit: Int) { when { Check(1, limit) -> println("first"); Check(2, limit) -> println("second"); else -> println("none") }; val last = Check(3, limit) }`, `fun screen(limit: Int): compose () -> Unit = { Pick(limit) }` and `fun main() { val c = composition(screen(0)); println("--"); c.setContent(screen(1)); print(c.dump()) }` run
- **THEN** after `--`, stdout is `inner 2` and `second`, and the dump shows `Pick`'s group holding the `when`'s group, with the two groups of `Check` that the second pass ran, and after it the group of the last `Check`

### Requirement: Calls in a Loop With a Continue Run in Call-Site Groups
In a loop that a `continue` targets, each composable call and each `remember` made directly in the loop's group, outside its branches' and inner loops' groups, MUST run in a replaceable group of its own, keyed by its ordinal among them in the loop. Calls at different call sites MUST NOT match each other's groups or slots. `key` calls MUST NOT get such a group, so keyed items still reorder across iterations.

#### Scenario: A continue keeps calls apart
- **WHEN** `compose fun Inner(n: Int) { println("inner $n") }`, `compose fun Outer(skip: Int) { for (i in 0..1) { val a = remember { 100 + i }; Inner(1); if (i == skip) { continue }; val b = remember { println("remember $i"); 200 + i }; Inner(2); println("$i $a $b") } }`, `fun screen(skip: Int): compose () -> Unit = { Outer(skip) }` and `fun main() { val c = composition(screen(0)); println("--"); c.setContent(screen(5)) }` run
- **THEN** after `--`, stdout is `0 100 201`, `remember 1`, `inner 2` and `1 101 201`: each `remember` and each call of `Inner` matches only the groups of its own call site, in order, so no value moves from one call site to another and no call trusts change bits given at another

### Requirement: Remembering With Keys
`remember(key1, calculation)`, `remember(key1, key2, calculation)` and `remember(key1, key2, key3, calculation)` MUST keep each key in a slot before the value, and MUST run `calculation` again, forgetting the old value, when any key differs from the kept one by `==`. Each key MUST be of a `Copy` type without borrows: `E4021` for a key that is not `Copy`, `E4022` for one holding a borrow.

#### Scenario: A changed key recomputes
- **WHEN** `compose fun K(n: Int, label: String) { val v = remember(n) { println("calc $n"); n * 10 }; println(v) }`, `fun screen(n: Int): compose () -> Unit = { K(n, "x") }` and `fun main() { val c = composition(screen(1)); c.setContent(screen(1)); c.setContent(screen(2)); print(c.dump()) }` run
- **THEN** stdout starts with `calc 1`, `10`, `calc 2` and `20`: the second content gives `K` equal arguments, and it skips; and the dump shows `K`'s restart group holding the slots `slot Int` and `slot String` of its kept arguments, then exactly `slot Int` for the key and `slot Int` for the value

#### Scenario: Keys that cannot be kept rejected
- **WHEN** `compose fun K(s: String, r: (&Int)?) { val a = remember(s) { 1 }; val b = remember(r) { 2 } }` is checked
- **THEN** the type checker reports `E4021` for `s` and `E4022` for `r`

#### Scenario: A borrowed key is copied out
- **WHEN** `compose fun K(r: &Int) { val a = remember(r) { 1 } }` is checked
- **THEN** it typechecks: the key is the `Int` copied out of `r`, as for any argument of a type parameter (references, "Copy-Out From References")

### Requirement: Keyed Groups
`key(value) { content }` MUST compose `content` in a movable group identified by its own key and by the `Int` `value`, so that keyed groups reordered among their siblings keep their groups, slots and nodes.

#### Scenario: Reordered keyed items keep state
- **WHEN** `compose fun Row(id: Int) { val v = remember { println("computed $id"); id * 10 }; println("row $id $v") }`, `compose fun Rows(order: Int) { for (i in 1..3) { val id = if (order == 0) i else (i + 1) % 3 + 1; key(id) { Row(id) } } }`, `fun screen(order: Int): compose () -> Unit = { Rows(order) }` and `fun main() { val c = composition(screen(0)); c.setContent(screen(1)); print(c.dump()) }` run
- **THEN** each `computed` line is printed once, the `row` lines only on the first pass, and the dump lists the movable groups with data keys 3, 1 and 2, in that order

#### Scenario: A key of another type rejected
- **WHEN** `compose fun R(name: String) { key(name) { } }` is checked
- **THEN** the type checker reports an argument type mismatch (`E4004`)

### Requirement: Parameters That Can Be Kept
A parameter, receiver and context ones included, MUST be keepable when its type is `Copy` without borrows by declared markers (a type parameter only if bounded by `Copy`), a `String`, an enum class, a class, interface, object or data class type, a function type (composable or not; non-inline parameters), each kept as a reference to it, or a shared reference `&T` to any non-function type, each also nullable. A `&mut` reference, an inline parameter of an `inline fun`, and any other single-owner struct or enum MUST NOT be keepable. A kept value of an interface type, `Any` or `Any?`, and a closure's captured value of one, MUST be compared by identity, except that a string, a function value, and a box of a number compare by value.

#### Scenario: Which composables are skippable
- **WHEN** `prism dump-mir --composed` runs on a file declaring `struct Point : Copy { val x: Int }`, `class Model(val n: Int)`, `enum class Mode { On, Off }` and the composables `A(n: Int, p: Point)`, `B(s: String)`, `C(r: &Int)`, `D(content: compose () -> Unit)`, `<T> E(x: T)`, `<T : Copy> F(x: T)`, `G(onClick: () -> Unit)`, `H(): Int`, `I(s: State<Int>, m: MutableState<String>)`, `J(onClick: () -> Unit)`, `K(s: MutableState<Int>)`, `L(s: (&String)?, p: &Point)`, `M(r: &mut Int)` and `N(m: Model, mode: Mode?)`
- **THEN** the headers of `A`, `B`, `C`, `D`, `F`, `G`, `I`, `J`, `K`, `L`, `N` are marked `skippable`, and those of `E`, `H` and `M` are not: function values and composable content are keepable by share

#### Scenario: An interface parameter is kept and compared by its object
- **WHEN** `interface Named { val name: String }`, `interface Holder<out T> { val item: T }`, classes implementing them and the composables `ShowNamed(x: Named)`, `ShowHolder(x: Holder<Int>)`, `ShowAny(x: Any?)` and `ShowList(x: List<Int>)`, each printing its argument, are called by a `Screen` that reads a state, first with one object each, then again after the state is written, then with other objects, with `--check-allocations`
- **THEN** the four run on the first pass, skip on the second, where only `Screen` runs, and run on the third; the exit status is 0: a value of an interface type is a word, kept by a share of its object and compared by identity

#### Scenario: A kept word is compared by identity
- **WHEN** a composition reads a state `t` and calls `ShowList(x: List<Int>)` with one list while `t < 2` and a new `listOf(1, 2)` on every later pass, `ShowAny(x: Any?)` with `"ab"`, then `"a" + "b"`, then a `Long` of the same value on the third and fourth passes, and `ShowAny(t > 0)`, each printing its argument
- **THEN** the second pass runs only `ShowAny(true)`, the third runs `ShowList` and `ShowAny` with the `Long`, and the fourth runs only `ShowList`: a kept value of an interface type, `Any` or `Any?` is compared by identity, as Compose's strong skipping compares a value of an unstable type, except a string and a box of a number, compared by value; an immediate is its value

#### Scenario: A handler owning a String kept by its handle
- **WHEN** `compose fun Plus(onClick: () -> Unit) { println("plus") }` and `compose fun Screen(tick: State<Int>) { println("screen ${tick.value}"); val s = "a" + "b"; Plus(onClick = { println(s) }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1` and `true`, one per line, and the exit status is 0: the rebuilt closure holds a string equal to the kept one's, so it is equal to the kept closure, which stays, and `Plus` is skipped

#### Scenario: A plain function parameter makes a composable skippable
- **WHEN** `prism dump-mir --composed` runs on a file declaring the composables `N(f: () -> Int)`, `O(f: (() -> Int)?)`, `P(f: compose () -> Int)`, `Q(n: Int, f: (Int) -> Bool)` and `R(f: () -> Int)`
- **THEN** the headers of `N`, `O`, `P`, `Q` and `R` are all marked `skippable`, since every function value is kept by a share and compared by its word and captures

#### Scenario: A string parameter is kept and compared with ==
- **WHEN** `compose fun Label(text: String) { println("label $text") }` and `compose fun Screen(n: MutableState<Int>) { println("screen"); Label("n is ${n.value / 10}") }` are declared and `fun main() { val n = mutableStateOf(1); val c = composition { Screen(n) }; n.value = 2; c.recompose(); n.value = 10; c.recompose() }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `label n is 0`, `screen`, `screen` and `label n is 1`, one per line, and the exit status is 0: the second pass gives an equal string and `Label` is skipped

### Requirement: Callers Say What They Know of Each Argument
A call of a composable MUST tell the callee, for each argument, that it is static (a constant, a top-level `val`'s value, or a borrow of one or of its `val` fields), that it forwards a caller's parameter (or a borrow of a borrowed parameter's whole referent) with what the caller knows of it, that it is different (a temporary or owned local moved into the composition and not kept), or that it is uncertain. A callee MUST trust static and same arguments without comparing them.

#### Scenario: A forwarded unchanged parameter is not compared again
- **WHEN** `compose fun Inner(n: Int) { println("inner") }`, `compose fun Outer(n: Int, s: String) { Inner(n) }`, `fun screen(s: String): compose () -> Unit = { Outer(5, s.clone()) }` and `fun main() { val c = composition(screen("a")); c.setContent(screen("b")) }` run
- **THEN** stdout is `inner` once: `Outer` runs again for its changed `String`, and passes `n` to `Inner` as static

#### Scenario: An element of a top-level list chosen by an index is compared
- **WHEN** `val Items: List<String> = listOf("a", "b")`, `compose fun Show(s: &String) { println("show $s") }`, `compose fun Pick(i: Int) { println("pick $i"); Show(Items[i]) }` and `compose fun Screen(i: &State<Int>) { Pick(i.value) }` are declared and `fun main() { val i = mutableStateOf(0); val c = composition { Screen(i) }; i.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `pick 0`, `show a`, `pick 1`, `show b` and `true`, one per line, and the exit status is 0: a borrow of a top-level value is static only when it names the value or a field of it, since an index may change between passes

### Requirement: A Mutably Borrowed Local Forwards Nothing
A local that is borrowed mutably, by a borrow or a closure, or assigned anything but a copy of a parameter, a constant or a top-level value, MUST NOT count as forwarding what it copied from then on: an argument read from it is uncertain.

#### Scenario: A value written through a borrow is not forwarded
- **WHEN** `compose fun Inner(n: Int) { println("inner $n") }`, `compose fun Outer(n: Int, m: Int) { var x = n; val r = &mut x; *r = m; Inner(x) }`, `fun screen(m: Int): compose () -> Unit = { Outer(5, m) }` and `fun main() { val c = composition(screen(1)); c.setContent(screen(2)) }` run
- **THEN** stdout is `inner 1` and `inner 2`: a local borrowed mutably is no longer known as a copy of `n`, so its argument is uncertain and compared

### Requirement: Every Restartable Composable Can Skip
A composable returning `Unit` with only keepable parameters MUST be skippable. It MUST keep its arguments in its group's slots (`Copy` values by copy, strings by reference, references by address) and skip its body when each is the same as the kept one (by `==`, by address, or by its caller's bits) and its scope is valid, cloning no contents and comparing none but the text of two distinct strings.

#### Scenario: Equal arguments skip the body
- **WHEN** `compose fun Badge(n: Int) { println("badge") }`, `fun screen(): compose () -> Unit = { Badge(1) }` and `fun main() { val c = composition(screen()); c.setContent(screen()) }` run
- **THEN** `badge` is printed only on the first composition

#### Scenario: Changed arguments run the body
- **WHEN** `compose fun Badge(n: Int) { println("badge $n") }`, `fun screen(n: Int): compose () -> Unit = { Badge(n) }` and `fun main() { val c = composition(screen(1)); c.setContent(screen(1)); c.setContent(screen(2)) }` run
- **THEN** stdout is `badge 1` and `badge 2`

#### Scenario: Handler capturing a Copy value is stable
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { println("plus") }`, `fun screen(id: Int): compose () -> Unit = { Plus(onClick = { println(id) }) }` and `fun main() { val c = composition(screen(1)); c.setContent(screen(1)); c.setContent(screen(2)) }` run
- **THEN** `plus` is printed twice: the second pass builds a closure equal to the kept one, which keeps its address, and the third one with another capture

#### Scenario: Handler capturing a state handle is stable
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { println("plus") }` and `compose fun Screen(count: &MutableState<Int>, tick: &State<Int>) { println("screen ${tick.value}"); Plus(onClick = { count.value += 1 }) }` are declared and `fun main() { val count = mutableStateOf(0); val tick = mutableStateOf(0); val c = composition { Screen(count, tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1` and `true`: the closure rebuilt with a pointer to the same `count` equals the kept one, so `Plus` skips

#### Scenario: A handler owning a String is never kept
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { println("plus") }`, `fun screen(): compose () -> Unit = { val s = "a" + "b"; Plus(onClick = { println(s) }) }` and `fun main() { val c = composition(screen()); c.setContent(screen()) }` run with `--check-allocations`
- **THEN** `plus` is printed once, and the exit status is 0: the second pass builds a closure whose captured string equals the kept one's, so the closures are equal and `Plus` is skipped

#### Scenario: String parameters are always changed
- **WHEN** `compose fun Title(s: String) { println("title") }`, `fun screen(): compose () -> Unit = { Title("a") }` and `fun main() { val c = composition(screen()); c.setContent(screen()) }` run
- **THEN** `title` is printed once: a `String` parameter is kept and the second pass gives an equal string

#### Scenario: A handler copying a field of a borrowed parameter is stable
- **WHEN** `struct Item { val id: Int, val title: String }`, `compose fun Plus(onClick: &() -> Unit) { println("plus") }` and `compose fun ItemRow(item: &Item, tick: &State<Int>) { println("row ${tick.value}"); Plus(onClick = { println(item.id) }) }` are declared and `fun main() { val item = Item(1, "a" + "b"); val tick = mutableStateOf(0); val c = composition { ItemRow(item, tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `row 0`, `plus`, `row 1` and `true`, and the exit status is 0: the closure holds only a copy of `item.id`, so the rebuilt closure equals the kept one and `Plus` skips

#### Scenario: A borrowed state is compared by identity
- **WHEN** `compose fun Label(s: &State<Int>) { println("label ${s.value}") }` and `compose fun Screen(a: &State<Int>, b: &State<Int>, pick: &State<Int>) { println("screen ${pick.value}"); Label(if (pick.value > 1) b else a) }` are declared and `fun main() { val a = mutableStateOf(1); val b = mutableStateOf(2); val pick = mutableStateOf(0); val c = composition { Screen(a, b, pick) }; pick.value = 1; println(c.recompose()); pick.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `label 1`, `screen 1`, `true`, `screen 2`, `label 2` and `true`, one per line: `Label` skips while it is given the same state, and runs when it is given another

#### Scenario: A list's rows skip until the list changes
- **WHEN** `compose fun Row(s: &String) { println("row $s") }` and `compose fun Rows(items: &SnapshotStateList<Rc<String>>, tick: &State<Int>) { println("rows ${tick.value}"); for (s in items) { Row(s) } }` are declared and `fun main() { val items = mutableStateListOf(Rc("a"), Rc("b")); val tick = mutableStateOf(0); val c = composition { Rows(items, tick) }; tick.value = 1; println(c.recompose()); items.add(Rc("c")); println(c.recompose()); tick.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `rows 0`, `row a`, `row b`, `rows 1`, `true`, `rows 1`, `row c`, `true`, `rows 2` and `true`, one per line, and the exit status is 0: each row keeps a share of its item and skips while it is given the same one, so the append runs only the new row

### Requirement: Restart Scopes Recompose Alone
A skippable composable MUST be a restart scope, except in a call that runs it in a replaceable group. When its scope is invalid, a pass MUST recompose it alone, from its kept arguments, without running its callers. A composable that is not skippable, a call run in a replaceable group, and a composable lambda MUST NOT be a restart scope: invalidating the current scope inside one invalidates the nearest restart scope enclosing it.

#### Scenario: Only invalidated scopes recompose
- **WHEN** `compose fun Child(n: Int) { val s = currentRecomposeScope(); val first = remember { if (n == 1) { s.invalidate() }; 0 }; println("child $n") }`, `compose fun Parent() { println("parent"); Child(1); Child(2) }` and `fun main() { val c = composition { Parent() }; println(c.recompose()); println(c.recompose()) }` run
- **THEN** stdout is `parent`, `child 1`, `child 2`, `child 1`, `true` and `false`, one per line

#### Scenario: A composable that is not skippable recomposes its caller
- **WHEN** `struct Title { val text: String }`, `compose fun Label(t: Title) { val s = currentRecomposeScope(); val first = remember { s.invalidate(); 0 }; println(t.text) }`, `compose fun Screen() { println("screen"); Label(Title("a")) }` and `fun main() { val c = composition { Screen() }; println(c.recompose()) }` run
- **THEN** stdout is `screen`, `a`, `screen`, `a` and `true`

### Requirement: The Current Recompose Scope
`currentRecomposeScope()` MUST be a composable returning a `RecomposeScope`, a `Copy` handle of the innermost restart scope being composed, or of the composition's root scope when there is none. `s.invalidate()` MUST invalidate that scope, so that the next pass recomposes it, and do nothing when the scope has left its composition.

#### Scenario: The root scope outside restart scopes
- **WHEN** `fun main() { val c = composition { val s = currentRecomposeScope(); val first = remember { s.invalidate(); 0 }; println("root") }; println(c.recompose()); println(c.recompose()) }` runs
- **THEN** stdout is `root`, `root`, `true` and `false`: the content lambda is not a restart scope, so its current scope is the root's

### Requirement: Composable Lambdas
A composable closure MUST run its body in a replaceable group keyed by the call it is an argument of, or, when it is not an argument, by its ordinal among the closure values of its region. A call of a composable function value MUST pass the caller's composer and what it knows of each argument.

#### Scenario: A content lambda's invalidation recomposes its author
- **WHEN** `compose fun Column(content: compose () -> Unit) { content() }`, `compose fun Screen() { println("screen"); Column { val s = currentRecomposeScope(); val first = remember { s.invalidate(); 0 }; println("content") } }` and `fun main() { val c = composition { Screen() }; println(c.recompose()) }` run
- **THEN** stdout is `screen`, `content`, `screen`, `content` and `true`

#### Scenario: A composable lambda with a parameter
- **WHEN** `compose fun Each(n: Int, item: compose (Int) -> Unit) { for (i in 1..n) { item(i) } }` and `fun main() { val c = composition { Each(2) { i -> println("item $i") } } }` run
- **THEN** stdout is `item 1` and `item 2`

#### Scenario: A composable receiver lambda runs
- **WHEN** `struct ColumnScope : Copy { val depth: Int }`, `compose fun ColumnScope.Item(n: Int) { println("item $n at depth $depth") }`, `compose fun Column(content: compose ColumnScope.() -> Unit) { val scope = ColumnScope(1); scope.content() }` and `fun main() { val c = composition { Column { Item(1); Item(2) } } }` run
- **THEN** stdout is `item 1 at depth 1` and `item 2 at depth 1`: the lambda's receiver is its first parameter, before the composer and its change word

### Requirement: Kept Values Are Released With Their Group
The kept arguments of a skippable composable, the values its group keeps for its calls and the values of `remember` MUST be released with the slot that holds them: when their group is removed, when a changed key forgets them, or when the composition is disposed, after the pass ends.

#### Scenario: A removed branch releases its kept handler
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { }`, `fun screen(show: Bool): compose () -> Unit = { if (show) { val a = 1; val b = 2; Plus(onClick = { println(a + b) }) } }` and `fun main() { val c = composition(screen(true)); c.setContent(screen(false)); print(c.dump()) }` run with `--check-allocations`
- **THEN** the dump shows the content lambda's group with no group below it, and the program exits with status 0

### Requirement: Reading the Kept Slots of a Restarted Scope
While a restart function runs and before it starts a group, the runtime MUST give generated code the address of slot `i` of the scope's group when that slot holds the requested slot type. Reading a slot that is missing or of another type, or reading outside a restart, MUST be the misuse `no slot to read`.

#### Scenario: A restart reads its kept slots
- **WHEN** a Rust test keeps two word-sized slots in a restart group, invalidates its scope, and its restart function reads slot 1 and then slot 0 before starting a group
- **THEN** it reads the second value and then the first, and reading slot 2 is the misuse `no slot to read`

### Requirement: The Compose Transform Takes Linear Time
The compose transform MUST visit each composable body once, before instances are built, after one scan of the body's assignments, and its time MUST be proportional to the body's size: one key per group, one decision per parameter type, and one classification per assignment of a reference and per argument.

#### Scenario: Composable bodies scale linearly
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` runs the compose shapes, `borrowed-arguments` included, at their three sizes
- **THEN** the time of each shape grows roughly linearly with its size

### Requirement: Creating a State
`mutableStateOf(value)`, a library function, MUST create an object of the library's state class holding `value` as a word, with a new observation record of the compose runtime that the object releases when it is destroyed, and return it as a `MutableState<T>`. The runtime MUST hold no counted reference to the object, and the object none to a reader.

#### Scenario: A state of a list
- **WHEN** `data class Todo(val title: String)` and `fun main() { val todos = mutableStateOf(listOf(Todo("a"))); println(todos.value.size) }` run with `--check-allocations`
- **THEN** stdout is `1`, and the exit status is 0

#### Scenario: A state read by a composition and dropped first
- **WHEN** `compose fun Show(s: State<Int>) { println("show ${s.value}") }` is declared and `fun main() { val c = composition { val s = remember { mutableStateOf(1) }; Show(s) }; println("done") }` runs with `--check-allocations`
- **THEN** stdout is `show 1` and `done`, and the exit status is 0: the composition frees the state with its slot, and the state its record

### Requirement: Reading a Copy Value
For a `Copy` `T`, `s.value` MUST read a copy of the state's value through the getter, in any context, ending the getter's access once the copy is made.

#### Scenario: Reading a counter outside composition
- **WHEN** `fun main() { val count = mutableStateOf(41); val n = count.value + 1; println(n) }` runs
- **THEN** stdout is `42`

### Requirement: Reads During a Pass Register Their Scope
A read of a state during a pass (`s.value`, or a borrow of it) MUST register the innermost restart scope of the pass as a reader of the state, whether the read is in a composable, a content lambda or a plain function called from composition. A read outside a pass MUST register nothing.

#### Scenario: A counter write recomposes only its reader
- **WHEN** `compose fun Label(count: &State<Int>) { println("label ${count.value}") }`, `compose fun Title(n: Int) { println("title $n") }` and `compose fun Screen(count: &State<Int>) { println("screen"); Title(1); Label(count) }` are declared and `fun main() { val count = mutableStateOf(0); val c = composition { Screen(count) }; val onClick = { count.value += 1 }; onClick(); println(c.recompose()); println(c.recompose()) }` runs
- **THEN** stdout is `screen`, `title 1`, `label 0`, `label 1`, `true` and `false`, one per line

#### Scenario: A read in a plain function registers the calling scope
- **WHEN** `fun describe(s: &State<Int>): String = "n = ${s.value}"`, `compose fun Show(s: &State<Int>) { println(describe(s)) }` and `compose fun Root(s: &State<Int>) { println("root"); Show(s) }` are declared and `fun main() { val count = mutableStateOf(0); val c = composition { Root(count) }; count.value = 1; println(c.recompose()) }` runs
- **THEN** stdout is `root`, `n = 0`, `n = 1` and `true`, one per line

#### Scenario: A read inside a content lambda invalidates the lambda's author
- **WHEN** `compose fun Column(content: compose () -> Unit) { content() }` and `compose fun Counter(c: &State<Int>) { println("counter"); Column { println("count ${c.value}") } }` are declared and `fun main() { val n = mutableStateOf(0); val c = composition { Counter(n) }; n.value = 1; println(c.recompose()) }` runs
- **THEN** stdout is `counter`, `count 0`, `counter`, `count 1` and `true`, one per line

#### Scenario: Reads outside composition register nothing
- **WHEN** `compose fun Quiet() { println("quiet") }` and `fun main() { val count = mutableStateOf(0); val c = composition { Quiet() }; println(count.value); count.value = 5; println(c.recompose()) }` run
- **THEN** stdout is `quiet`, `0` and `false`, one per line

### Requirement: Writes Invalidate the Readers
A write of a state (`value =`, a compound assignment, `update`, or a change of a state list) MUST invalidate every scope registered as a reader of the state, so that the next pass recomposes them, and MUST then forget those registrations. A scope that has left its composition MUST be skipped.

#### Scenario: Two readers of one state
- **WHEN** `compose fun A(s: &State<Int>) { println("a ${s.value}") }` and `compose fun B(s: &State<Int>) { println("b ${s.value}") }` are declared and `fun main() { val s = mutableStateOf(0); val c = composition { A(s); B(s) }; s.value = 1; println(c.recompose()); s.value = 2; println(c.recompose()) }` runs
- **THEN** stdout is `a 0`, `b 0`, `a 1`, `b 1`, `true`, `a 2`, `b 2` and `true`, one per line

#### Scenario: Adding to a list state recomposes its reader
- **WHEN** `compose fun Count(s: &SnapshotStateList<Int>) { println("count ${s.size}") }` is declared and `fun main() { val s = mutableStateListOf(1); val c = composition { Count(s) }; s.add(2); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `count 1`, `count 2` and `true`, one per line, and the exit status is 0

### Requirement: Equal Value Writes Invalidate Nothing
A `value =` write, or a compound assignment, whose new value the state's policy finds equivalent to the held one (`==` by default, Kotlin's boxed equality for a `Float` or a `Double`) MUST keep the old value, release the new one and invalidate nothing. A change of a state list MUST always invalidate, except an `addAll`, `remove`, `removeAll` or `retainAll` that changes nothing.

#### Scenario: An equal write recomposes nothing
- **WHEN** `compose fun Show(n: State<Int>, s: State<String>) { println("show ${n.value} ${s.value}") }` is declared and `fun main() { val n = mutableStateOf(1); val s = mutableStateOf("a" + "b"); val c = composition { Show(n, s) }; n.value = 1; s.value = "a" + "b"; n.value += 0; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `show 1 ab` and `false`, and the exit status is 0

### Requirement: Kept Numbers Compare as Kotlin's Boxed Values
A `Float` or `Double` that the runtime keeps and compares (a state's value, a `remember` key, a kept parameter) MUST compare as Kotlin compares boxed values: NaN equals NaN, and `0.0` differs from `-0.0`. A typed `a == b` between two such numbers MUST stay IEEE. For a kept parameter this deviates from Compose, whose `changed(Double)` skips from `0.0` to `-0.0` (`rationale.md`).

#### Scenario: Kept numbers compare as Kotlin's boxed values
- **WHEN** a program prints `nan == nan` and `0.0 == -0.0` for `Double` and `Float`, sets a read `mutableStateOf(nan)` to NaN, then to `0.0`, then to `-0.0`, recomposing after each, uses NaN, NaN, `0.0` and `-0.0` as one `remember` key in turn, and passes the same four values to a composable with a kept `Double` parameter and one with a `Float` one, under `--check-allocations`
- **THEN** it prints `false` and `true` twice; the second write recomposes nothing and the next two recompose the reader; the key's calculation runs for NaN once, then for `0.0` and for `-0.0`; and each composable runs for NaN once, then for `0.0` and for `-0.0`

### Requirement: State Writes During a Pass Are Runtime Errors
A write of a state or a change of a state list, run while a pass runs on the thread, MUST raise the runtime error `state written during composition`. A write of a state's `value` MUST be located at the program's write, which `MutableState`'s setter, marked `@TrackCaller`, passes to every implementation (standard-library, "Library Annotations"). A change of a state list is a member of `MutableList`, which does not track its caller, and MUST be located at the check in `/prism/compose/runtime/snapshot_state_list.prism`.

#### Scenario: A plain function writes during composition
- **WHEN** `fun reset(s: MutableState<Int>) { s.value = 0 }` and `compose fun Bad(s: MutableState<Int>) { reset(s) }` are declared and `fun main() { val s = mutableStateOf(1); val c = composition { Bad(s) } }` runs
- **THEN** stderr is `IllegalStateException: state written during composition` and `  at main.prism:` followed by the line and column of `s.value = 0`, and the exit status is 101

#### Scenario: A state list changed during a pass
- **WHEN** `compose fun Bad(s: SnapshotStateList<Int>) { s.remove(1) }` (or `addAll`, `removeAll`, `retainAll`) is composed over `mutableStateListOf(1, 2)`
- **THEN** stderr is `IllegalStateException: state written during composition` at the check in `snapshot_state_list.prism`, the list is unchanged, and the exit status is 101

### Requirement: State Created During a Pass Outside Remember Is a Runtime Error
Creating a state while a pass runs, outside a `remember` calculation and outside a top-level value's initializer, MUST raise the runtime error `state created during composition outside remember`, at the call of `mutableStateOf`.

#### Scenario: A plain function creates state during composition
- **WHEN** `fun make(): MutableState<Int> = mutableStateOf(0)` and `compose fun Bad() { val s = make() }` are declared and `fun main() { val c = composition { Bad() } }` runs
- **THEN** stderr is `IllegalStateException: state created during composition outside remember` and the location of `mutableStateOf(0)`, and the exit status is 101

### Requirement: Side Effects Run After Their Pass
`SideEffect(effect)`, whose `effect` is a function reference (`&() -> Unit`), MUST be a composable that queues `effect` each time a pass runs the call. After the pass ends and has released what it removed, the queued effects MUST run in the order they were queued, outside composition and as handlers of the composition, and the queue MUST then keep nothing; a closure given as an effect is kept by the group open at the call. An effect's writes MUST be recomposed by the next pass.

#### Scenario: Side effects run after composition
- **WHEN** `compose fun Log(n: Int) { println("compose $n"); SideEffect { println("effect $n") } }` and `fun main() { val c = composition { Log(1); Log(2) }; println("after") }` run with `--check-allocations`
- **THEN** stdout is `compose 1`, `compose 2`, `effect 1`, `effect 2` and `after`, one per line, and the exit status is 0

#### Scenario: A side effect may write state
- **WHEN** `compose fun Mark(seen: &MutableState<Int>, n: &State<Int>) { println("mark ${n.value}"); SideEffect { seen.value = 1 } }` is declared and `fun main() { val seen = mutableStateOf(0); val n = mutableStateOf(0); val c = composition { Mark(seen, n) }; println(seen.value); println(c.recompose()) }` runs
- **THEN** stdout is `mark 0`, `1` and `false`: `Mark` does not read `seen`, so the write invalidates nothing

### Requirement: State Operations Take Constant Time
Creating, reading and writing a state MUST take amortized constant time in the size of the composition and the number of observation records, plus time proportional to the readers a write invalidates and to the equality test of the value. A reader MUST be registered at most once per record however often it reads it, and the registrations of scopes that left their composition MUST NOT grow without bound.

#### Scenario: Many readers of one state
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-compose --test runtime_timing -- --ignored --nocapture` composes 1,000, 10,000 and 100,000 restart scopes that each read one state ten times per pass, writes it and recomposes
- **THEN** the median time of a read grows by less than a factor of 2 from the smallest composition to the largest, and each scope is registered once

#### Scenario: Steady-state reads allocate nothing
- **WHEN** `crates/prism-compose/tests/allocations.rs` recomposes 1,000 restart scopes that each read one state, 100 times, without writing it
- **THEN** the counting allocator records no allocation and no free during the last 98 passes

### Requirement: A Reload Recomposes the Scopes of Affected Composables
Applying a reload MUST mark invalid, in every live composition of the program thread, the nearest restart scope enclosing each group of an affected composable body, or the composition's root when no restart scope encloses it. A composable body, function or closure, MUST be affected when its code is in a unit the reload defines, or when its file imports a reloaded file, directly or through other files.

#### Scenario: Editing a composable body recomposes it with its state
- **WHEN** the counter screen, run headless under `--watch` with `--check-allocations`, gets the script `click "+"` three times, `edit main.prism main.prism.v2`, where `main.prism.v2` changes `Text("Count: ${c.value}")` to `Text("Clicks: ${c.value}")`, and `dump`
- **THEN** the dump holds `text #2 16,16 72x20 "Clicks: 3"`: the scope reran the new body, the count survived, and the text node is the one created first

#### Scenario: Editing a helper of another file recomposes its callers
- **WHEN** a headless app run under `--watch` has a `Screen` composable in `app/main.prism` that shows `Text(label(2))`, where `lib/labels.prism` declares `public fun label(n: Int): String = "n = $n"`, and the script is `edit lib/labels.prism lib/labels.prism.v2`, which makes it return `"value $n"`, then `dump`
- **THEN** the dump holds a text node reading `value 2`, although no composable's code was compiled again

### Requirement: Recomposition After a Reload Skips Unchanged Children
The pass after a reload MUST run each invalidated scope's body. A skippable composable it calls whose arguments did not change and whose own scope is not invalid MUST skip, as in any pass. In that pass, every argument a skippable composable keeps, borrowed identities included, MUST be compared with the kept one even when its change bits say same or static, since the call site may be new code passing another value: one whose argument changed MUST run its body with the new arguments and keep them.

#### Scenario: A sibling in an unaffected file skips
- **WHEN** a headless app run under `--watch` has a `Screen` in `app/main.prism` that calls `Badge(1)`, a skippable composable of `lib/badge.prism` that prints `badge`, and the script edits `app/main.prism` to change another text of `Screen`
- **THEN** `badge` is printed once, on the first composition, and not after the reload

#### Scenario: An edited argument reaches a skippable composable of another file
- **WHEN** a headless app run under `--watch` has a `Screen` in `app/main.prism` that calls `Label(5)`, a skippable composable of `lib/label.prism` showing `n = $n`, and the script dumps, edits the call to `Label(6)` and dumps again
- **THEN** the second dump holds the text node reading `n = 6`, although the constant's change bits are static

#### Scenario: Arguments forwarded in another order are compared after a reload
- **WHEN** a headless app run under `--watch` has `compose fun Outer(a: Int, b: Int) { Inner(a, b) }` in `app/main.prism`, `Inner` a skippable composable of `lib/inner.prism` showing `a = $a b = $b`, called as `Outer(c.value, 2)` with `c` at `1`, and the script edits the body of `Outer` to `Inner(b, a)`, dumps, clicks a button adding 10 to `c` and dumps
- **THEN** the dumps read `a = 2 b = 1` and then `a = 2 b = 11`

#### Scenario: An edited top-level value reaches a composable that borrows it
- **WHEN** a headless app run under `--watch` has `val Greeting: String = "hello"` and a `Screen` in `app/main.prism` that calls `Label(Greeting)`, where `compose fun Label(text: &String) { Text(text) }` is in `lib/label.prism`, and the script dumps, edits the initializer of `Greeting` to `"hi"` and dumps again
- **THEN** the first dump holds a text node reading `hello`, and the second one reading `hi`: the edited value has new storage, so `Label`'s kept identity differs

### Requirement: State Whose Type Is Unchanged Survives a Reload
A group whose key matches after a reload MUST keep its slots. A remembered value, a state included, whose type fingerprint is unchanged MUST keep its value, even when its calculation was edited.

#### Scenario: Editing a remember calculation keeps the value
- **WHEN** the counter screen, run headless under `--watch`, gets the script `click "+"` twice, then an edit of `remember { mutableStateOf(0) }` to `remember { mutableStateOf(10) }`, then `dump`
- **THEN** the dump holds the text node reading `Count: 2`

### Requirement: State Whose Type Changed Is Reset
After a reload, a slot whose type fingerprint differs from the type the new code reads MUST be discarded at the end of the pass, dropping its value and the states it owns, and the new code MUST compute its value again. Every other slot MUST keep its value. A remembered value's slot MUST be fingerprinted by its type as written, the interface and every type argument included, so that `MutableList<Int>` and `MutableList<String>`, the same word, are different slot types.

#### Scenario: Changing a remembered type resets that state only
- **WHEN** `compose fun Screen() { Column { Counter(); Likes() } }` runs headless under `--watch` and `--check-allocations`, `Likes` remembering its own `mutableStateOf(0)` shown as `Likes: <n>` with a `like` button, the script clicks `+` twice and `like` once, edits `Counter`'s state to `remember { mutableStateOf("") }` shown as `Name: ${c.value}`, and dumps
- **THEN** the dump shows `Name: ` and `Likes: 1`, and the session exits with status 0: the old state was freed

#### Scenario: Changing a remembered list's type argument resets it
- **WHEN** a headless app run under `--watch` shows `First: ${items.firstOrNull() ?: 0} of ${n.value}` for `val items = remember { mutableListOf<Int>() }` and a remembered `mutableStateOf(0)`, a button adding `7` and incrementing the state, the script clicks it, dumps, edits the list to `remember { mutableListOf<String>() }` shown with `?: "none"`, a button adding `"x"`, dumps, clicks and dumps
- **THEN** the dumps show `First: 7 of 1`, `First: none of 1` and `First: x of 2`: the list was reset and the state kept; and stderr notes that the captures of the `remember` calculation and of the handler changed, since their types name the list's type argument

### Requirement: Inserted Composable Calls Keep Their Siblings' State
After a reload that adds a composable call, the new call MUST create its groups, and its siblings MUST keep their groups, slots and nodes wherever their keys match.

#### Scenario: Adding a composable call
- **WHEN** the counter screen, run headless under `--watch`, gets the script `click "+"` three times, then an edit that declares `compose fun Hint() { Text("Tip: press +") }` and calls `Hint()` between the `Text` and the `Button`, then `dump`
- **THEN** the dump shows `Count: 3` as node `#2`, then a new text node reading `Tip: press +`, then the button as node `#3`

### Requirement: A Scope Whose Composable's Signature Changed Recomposes From Its Parent
When a reload changes the parameter types of a skippable composable, the restart scopes of its old code MUST not be restarted by their old restart functions. Each MUST be recomposed by the nearest enclosing scope whose restart function is current, and its own kept arguments and remembered values MUST be reset, while its child groups keep their state. A retired scope whose group is started during the pass in which the reload was applied MUST be reset when it starts.

#### Scenario: A composable whose parameters changed restarts with the new code
- **WHEN** a headless app run under `--watch` shows `Label(c)`, where `compose fun Label(count: &State<Int>) { Text("n = ${count.value}") }` reads the state itself, the script clicks `+` three times, edits `Label` to `compose fun Label(count: &State<Int>, times: Int)` showing `count.value * times` and the call to `Label(c, 10)`, dumps, clicks `+` and dumps again
- **THEN** the first dump shows `n = 30` and the second `n = 40`: the scope restarted by the click runs the new `Label` with its new arguments

#### Scenario: A scope whose signature changed during a pass is reset
- **WHEN** a plain composition's root reads a state and calls `Wrapper(Name("w"))`, where `struct Name { val text: String }` makes `compose fun Wrapper(s: Name)` a non-skippable composable, which calls `Label(5)`, where `compose fun Label(n: Int)` remembers `1` and `2` and prints them, and the program, run under `--watch` with `after line 4: edit main.prism main.prism.v2`, writes the state and recomposes twice; the edit makes `Label(n: Int, times: Int)` remember `10` and `20` and print `label 2: $n $times $a $b`, and `Wrapper` call `Label(5, 2)`; line 4 is printed by the root during the first recompose
- **THEN** that recompose prints `label 2: 5 2 10 20`: the new `Label` started the old scope's group during the pass in which the reload was applied, reset its slots, and read no slot the old code wrote

### Requirement: A Reload During a Pass Is Handled When the Pass Ends
A reload applied while a pass runs, as one applied at a function entry inside a plain composition can be, MUST invalidate its scopes when that pass ends, so that they recompose in the next pass.

#### Scenario: A plain composition recomposes reloaded scopes at its next recompose
- **WHEN** `compose fun Show() { println("show 1") }` and `fun main() { val c = composition { Show() }; println("ready"); println(c.recompose()) }` run under `--watch` with the edit script `after line 2: edit main.prism main.prism.v2`, where `Show` prints `show 2`
- **THEN** stdout holds `show 1`, `ready`, `show 2` and `true`

### Requirement: Finding the Scopes of a Reload Takes Linear Time
Finding the scopes a reload invalidates MUST take time linear in the live groups of the program thread's compositions plus the affected bodies, and MUST add no work to passes without a reload.

#### Scenario: Invalidating after a reload in a large composition
- **WHEN** a Rust test of `prism-compose` applies reloads naming one affected body to compositions of 1,000, 10,000 and 100,000 groups
- **THEN** the time to find and invalidate their scopes grows roughly linearly with the groups

### Requirement: Remembering Owned Values in a Composable
`remember(calculation)` MUST be a composable that runs `calculation` the first time its position in its group is composed and keeps the result in a slot. On every later pass it MUST give, without running `calculation`, a copy of the kept value when its type is `Copy`, and otherwise a shared borrow of it. The slot MUST drop the value when it is released. The type MUST hold no borrow, and `calculation` MUST NOT be a composable context.

#### Scenario: Remembered value survives recomposition
- **WHEN** `compose fun C(label: String) { val id = remember { println("computed"); 7 }; println(label + id.toString()) }`, `fun screen(label: String): compose () -> Unit = { C(label) }` and `fun main() { val c = composition(screen("x")); c.setContent(screen("y")); c.setContent(screen("z")) }` run
- **THEN** stdout is `computed`, `x7`, `y7` and `z7`, one per line: each content gives `C` another string, so it runs again, and keeps its remembered value

#### Scenario: Remembering a non-Copy value
- **WHEN** `compose fun Leaf() { }`, `compose fun C(label: String) { val s = remember { println("computed"); "a" + "b" }; Leaf(); println(s.length) }`, `fun screen(label: String): compose () -> Unit = { C(label) }` and `fun main() { val c = composition(screen("x")); c.setContent(screen("y")) }` run with `--check-allocations`
- **THEN** stdout is `computed`, `2` and `2`, one per line, and the exit status is 0: `s` borrows the kept `String`, past the call of `Leaf`, and the slot frees it when the composition is disposed

#### Scenario: Remembering a value that holds a borrow rejected
- **WHEN** `compose fun C(r: &Int) { val s = remember<&Int> { r } }` is checked
- **THEN** the type checker reports a borrow in a type argument (`E4022`); without the type argument, `remember { r }` remembers a copy of the `Int`

#### Scenario: Remembered state survives recomposition
- **WHEN** `compose fun Counter(tick: &State<Int>) { val clicks = remember { println("created"); mutableStateOf(7) }; println("tick ${tick.value} clicks ${clicks.value}") }` is declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Counter(tick) }; tick.value += 1; println(c.recompose()) }` runs
- **THEN** stdout is `created`, `tick 0 clicks 7`, `tick 1 clicks 7` and `true`, one per line

#### Scenario: Forgotten state frees its value
- **WHEN** `compose fun Item(n: Int) { val label = remember(n) { mutableStateOf("item $n") }; println(label.value) }` and `fun screen(n: Int): compose () -> Unit = { Item(n) }` are declared and `fun main() { val c = composition(screen(1)); c.setContent(screen(2)); print(c.dump()) }` runs with `--check-allocations`
- **THEN** stdout starts with `item 1` and `item 2`, the dump shows `Item`'s group ending with the slot `slot MutableState<String>`, and the exit status is 0

#### Scenario: A removed group frees its state
- **WHEN** `compose fun Child() { val s = remember { mutableStateOf("a" + "b") }; println(s.value) }` and `compose fun Parent(show: &State<Bool>) { if (show.value) { Child() } }` are declared and `fun main() { val show = mutableStateOf(true); val c = composition { Parent(show) }; show.value = false; println(c.recompose()); print(c.dump()) }` runs with `--check-allocations`
- **THEN** stdout is `ab`, `true` and a dump with no group for `Child`, and the exit status is 0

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

### Requirement: Hooks of Values a Composition Releases Run After the Pass
A remembered or kept value with a drop hook that a pass releases MUST run its hook when the pass releases it, after the pass has ended, in the release order. Such hooks run outside composition, as handlers do. A state's value is an object and has no hook of its own.

#### Scenario: A remembered value's hook runs when its group leaves
- **WHEN** `struct Noisy { val name: String }`, `operator mut fun Noisy.drop() { println("drop " + name) }`, `val Visible: MutableState<Boolean> = mutableStateOf(true)` and `compose fun Kept() { val n = remember { Noisy("kept") }; println("composed " + n.name) }` are declared, and `fun main() { val c = composition { if (Visible.value) { Kept() } }; Visible.value = false; c.recompose(); println("done") }` runs with `--check-allocations`
- **THEN** it prints `composed kept`, `drop kept` and `done`, and exits with status 0

#### Scenario: A state's value runs its hook when its cell is freed
- **WHEN** with that `Noisy`, `compose fun Held() { val s = remember { mutableStateOf(Noisy("held")) }; println("composed") }` is checked
- **THEN** the type checker emits `E4048` at `mutableStateOf`: a struct, with or without a hook, is not a state's value

### Requirement: Hooks Run During a Pass Follow the Pass's Rules
A hook that runs while a pass runs, for a value dropped in a composable body or in a function it calls, MUST obey the rules of the pass: writing a state there MUST end the program with `state written during composition`, located at the write in the hook.

#### Scenario: A hook writing state during composition
- **WHEN** `val Count: MutableState<Int> = mutableStateOf(0)`, `struct Bump { val n: Int }`, `operator mut fun Bump.drop() { Count.value += n }` and `compose fun Content() { val b = Bump(1) }` are declared, and `fun main() { val c = composition { Content() } }` runs
- **THEN** stderr is `IllegalStateException: state written during composition` and the location of `Count.value += n` in the hook, and the exit status is 101

### Requirement: Kept Arguments Are Compared by Address
A skippable composable MUST keep each reference argument as its address, with no version, each `Copy` argument by value, and each `String` or function value by share, and a call MUST skip when each argument is the same as the kept one: equal by `==` for a `Copy` value, a string, or a function value (after an identity word fast path), and equal by address for a reference unless the caller says it is different, which it MUST say for a temporary or owned local, other than a string, that it moved into the composition and did not keep.

#### Scenario: A forwarded callback skips
- **WHEN** `compose fun Plus(onClick: () -> Unit) { println("plus") }` and `compose fun Screen(tick: MutableState<Int>, onClick: () -> Unit) { println("screen ${tick.value}"); Plus(onClick) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) { println("x") } }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1` and `true`, one per line, and the exit status is 0

#### Scenario: A lambda rebuilt with equal captures skips its callee
- **WHEN** `compose fun Plus(onClick: () -> Unit) { println("plus") }` and `compose fun Screen(tick: MutableState<Int>) { println("screen ${tick.value}"); val n = tick.value / 10; Plus(onClick = { println(n) }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()); tick.value = 10; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1`, `true`, `screen 10`, `plus` and `true`, one per line, and the exit status is 0: the equal closure keeps its kept object, and the one with another capture replaces it

#### Scenario: A moved temporary always reruns its callee
- **WHEN** `struct Tag { val n: Int }`, `compose fun Label(t: &Tag) { println("label ${t.n}") }` and `compose fun Screen(tick: MutableState<Int>) { println("screen ${tick.value}"); Label(Tag(1)) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `label 1`, `screen 1`, `label 1` and `true`, one per line, and the exit status is 0

#### Scenario: An equal string temporary skips its callee
- **WHEN** `compose fun Label(s: &String) { println("label $s") }` and `compose fun Screen(tick: MutableState<Int>) { println("screen ${tick.value}"); Label("a" + "b") }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `label ab`, `screen 1` and `true`, one per line, and the exit status is 0: the new string equals the kept one, which keeps its place, and the new one is released

### Requirement: The Group of a Call Keeps What the Call Is Given
What a call moves into the composition, and the shares kept for it, MUST belong to the group open at the call, matched by position with the group's previous run. A matched closure with the same code and equal captures (pointers by address, `Copy` values and strings by `==`, shares by allocation), or a matched `Copy` or string temporary equal by `==`, MUST stay kept and the new value be dropped. A replaced or unmatched value MUST be released at the end of the pass; a kept value MUST NOT move while kept.

#### Scenario: A removed branch releases what it was given
- **WHEN** `struct Note(val text: String)`, `operator mut fun Note.drop() { println("drop ${text}") }`, `compose fun Plus(onClick: &() -> Unit) { println("plus") }` and `compose fun Screen(show: &MutableState<Bool>) { if (show.value) { val n = Note("a" + "b"); Plus(onClick = { println(n.text) }) } }` are declared and `fun main() { val show = mutableStateOf(true); val c = composition { Screen(show) }; show.value = false; println(c.recompose()); println("after") }` runs with `--check-allocations`
- **THEN** stdout is `plus`, `drop ab`, `true` and `after`, one per line, and the exit status is 0: the closure, which owns the note, is released at the end of the pass that removed its branch

#### Scenario: A scope restarted alone calls a callback its skipped parent made
- **WHEN** `compose fun Show(t: &MutableState<Int>, onShow: &() -> Unit) { println("show ${t.value}"); onShow() }` and `compose fun Pair(n: Int, t: &MutableState<Int>) { println("pair"); Show(t) { println("callback $n") } }` are declared and `fun main() { val t = mutableStateOf(0); val c = composition { Pair(1, t) }; t.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `pair`, `show 0`, `callback 1`, `show 1`, `callback 1` and `true`, one per line, and the exit status is 0: `Show` restarts alone and calls the closure `Pair`'s group still keeps

### Requirement: A Remembered Value Computed Again Has New Storage
A remembered value computed again, because its keys changed or because a reload reset it, MUST be put in new storage, and the old value MUST be released at the end of the pass, so that every reference to it differs by address from the new one.

#### Scenario: A remembered value replaced by its key is passed again by its parent
- **WHEN** `struct Pick { val id: Int }`, `compose fun Show(p: &Pick) { println("show ${p.id}") }` and `compose fun Screen(k: &MutableState<Int>) { val key = k.value; val p = remember(key) { Pick(key) }; println("screen"); Show(p) }` are declared and `fun main() { val k = mutableStateOf(1); val c = composition { Screen(k) }; k.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `show 1`, `screen`, `show 2` and `true`, one per line, and the exit status is 0

#### Scenario: A remembered value reset by a reload is passed again by its parent
- **WHEN** a watch session runs, headless under `--check-allocations`, `struct Pick { val id: Int }`, `compose fun Show(p: &Pick) { println("show ${p.id}") }`, `compose fun Screen() { val p = remember { Pick(1) }; println("screen"); Show(p) }` and `fun main() { runApp(width = 100, height = 100) { Screen() } }`, and its event script replaces the file by one where `Pick` also has `val name: String` and the calculation is `Pick(2, "b")`, then dumps
- **THEN** stdout is `screen`, `show 1`, `screen`, `show 2` and the dump, and the exit status is 0: the reset value is in new storage, `Show` is given its new address and runs again in the same pass, and the old value is freed at the end of that pass

### Requirement: A Scope Restarted Alone Finds Its Arguments Alive
A restart scope recomposed alone MUST be called with the arguments it kept, and each kept reference MUST point at a live value of its type: a change that releases or moves what it points at MUST happen in a pass that runs or removes an enclosing scope first, which passes the composable new arguments or removes it, and releases the old value only at the end of that pass.

#### Scenario: A composable restarts alone from a durable argument
- **WHEN** `compose fun Show(s: &String, n: &MutableState<Int>) { println("show $s ${n.value}") }` and `compose fun Screen(n: &MutableState<Int>) { val s = remember { "a" + "b" }; println("screen"); Show(s, n) }` are declared and `fun main() { val n = mutableStateOf(0); val c = composition { Screen(n) }; n.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `show ab 0`, `show ab 1` and `true`, one per line, and the exit status is 0

#### Scenario: A shared item kept while its list changes
- **WHEN** `compose fun Show(s: &String, n: &MutableState<Int>) { println("show $s ${n.value}") }` and `compose fun Screen(items: &SnapshotStateList<Rc<String>>, n: &MutableState<Int>) { println("screen ${items.size}"); if (items.size > 0) { Show(items[0], n) } }` are declared and `fun main() { val items = mutableStateListOf(Rc("a" + "b")); val n = mutableStateOf(0); val c = composition { Screen(items, n) }; items.add(Rc("c" + "d")); n.value = 1; println(c.recompose()); items.removeAt(0); n.value = 2; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 1`, `show ab 0`, `screen 2`, `show ab 1`, `true`, `screen 1`, `show cd 2` and `true`, one per line, and the exit status is 0: `Show` keeps a share of its item whatever the list becomes, and its parent runs first and passes it another share

#### Scenario: A borrow of a removed remembered value is never restarted
- **WHEN** `compose fun Show(s: &String, n: &MutableState<Int>) { println("show $s ${n.value}") }` and `compose fun Screen(on: &MutableState<Bool>, n: &MutableState<Int>) { println("screen"); if (on.value) { val s = remember { "a" + "b" }; Show(s, n) } }` are declared and `fun main() { val on = mutableStateOf(true); val n = mutableStateOf(0); val c = composition { Screen(on, n) }; on.value = false; n.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `show ab 0`, `screen` and `true`, one per line, and the exit status is 0

### Requirement: Compositions Own the Content They Are Given
Content given to `composition`, `setContent` or `runApp` MUST be moved into that composition and belong to it until it is disposed or its content is replaced, after the pass that replaces it. Content is a function value like any other: giving one value to two compositions MUST be a use after move (`E5001`).

#### Scenario: Content outlives the call that made it
- **WHEN** `fun show(): Composition = composition { println("shown") }` is declared and `fun main() { val c = show(); c.setContent { println("next") }; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `shown`, `next` and `false`, one per line, and the exit status is 0

#### Scenario: One content given to two compositions
- **WHEN** `fun two(content: compose () -> Unit) { val a = composition(content); val b = composition(content) }` is checked
- **THEN** the borrow checker emits `E5001` at the second `content`

### Requirement: Kept Values Cost Constant Work
Keeping, comparing and releasing a kept temporary, closure or share MUST take time proportional to its captures or constant time, and calling a kept closure through its reference MUST be one indirect call. Once its buffers have grown, a pass whose groups rebuild closures equal to their previous run's MUST allocate and free nothing for them.

#### Scenario: Rebuilding equal closures allocates nothing
- **WHEN** `crates/prism-compose/tests/allocations.rs` composes 1,000 restart groups that each keep a closure whose environment holds two `Copy` words, then runs 100 passes that recompose the root, every closure rebuilt equal
- **THEN** the counting allocator of the test records no allocation and no free during the last 98 passes

### Requirement: Writing a State's Value
`s.value = v` on a `MutableState<T>` MUST call the state's setter, a member, which stores `v` in the object and releases the value it replaces, unless the state's policy finds them equivalent. A compound assignment `s.value op= e` MUST read through the getter, compute `value op e` and write the result through the setter, evaluating `s` once.

#### Scenario: Compound assignment through a handle
- **WHEN** `fun main() { val count = mutableStateOf(1); count.value += 2; count.value *= 5; println(count.value) }` runs
- **THEN** stdout is `15`

#### Scenario: Writing a string drops the old one
- **WHEN** `fun main() { val name = mutableStateOf("a" + "b"); name.value = "c" + "d"; println(name.value) }` runs with `--check-allocations`
- **THEN** stdout is `cd`, and the exit status is 0

#### Scenario: Writing through a shared borrow
- **WHEN** `fun reset(s: MutableState<Int>) { s.value = 0 }` is declared and `fun main() { val count = mutableStateOf(5); reset(count); println(count.value) }` runs
- **THEN** stdout is `0`: the parameter is a reference to the state, as in Kotlin, where it was a borrow

#### Scenario: Compound assignment of a String state
- **WHEN** `fun main() { val s = mutableStateOf("a"); s.value += "x"; println(s.value) }` runs with `--check-allocations`
- **THEN** stdout is `ax`, and the exit status is 0

#### Scenario: A borrowing closure stored in a state rejected
- **WHEN** `fun f(s: MutableState<() -> Int>, r: &String) { s.value = { r.length + 1 } }` is checked
- **THEN** the type checker emits `E4048` at `MutableState<() -> Int>`: a function type is no type argument of a class until function values are shared

#### Scenario: A handler stored in a state owns its captures
- **WHEN** `fun main() { val n = 2; val s = mutableStateOf({ 0 }); s.value = { n * 3 } }` is checked
- **THEN** the type checker emits `E4048` at `mutableStateOf`, whose help says that a function value is not an object until function values are shared

### Requirement: State Lists
`mutableStateListOf(vararg elements)` MUST create a `SnapshotStateList<T>`, a class implementing `MutableList<T>`: every read member (`size`, `isEmpty`, `get`, `contains`, `indexOf`, `iterator()`, `toList()`) MUST register the current restart scope as a state read does, and every change (`add`, `addAll`, `remove`, `removeAt`, `removeAll`, `retainAll`, `removeRange`, `clear`, `set`) MUST invalidate its readers and be `state written during composition` while a pass runs. As in Compose, a call that leaves the list as it was (`addAll` of nothing, `remove` of an absent element, `removeAll` or `retainAll` that removes nothing, `set` of an element equal to the one held) MUST change nothing and invalidate nothing, and `toString()` MUST register no read. Compose's `SnapshotStateListTests` and the state tests of its `SnapshotTests` that need no snapshot, no thread and no member Prism's lists do not have MUST hold, each as a case named after its test, expecting what the Kotlin test asserts.

#### Scenario: Compose's state list tests
- **WHEN** each test of Compose's `SnapshotStateListTests` that reaches what Prism's `MutableList` has (creation, `size`, `contains`, `containsAll`, `get` in and out of bounds, `isEmpty`, iteration, `remove()` through an iterator, `lastIndexOf`, `indexOf`, `add`, `remove`, `removeAll`, `removeAt`, `retainAll`, `set`, `reverse`, `sort`, `toString` and the reads it registers, the same value written, `forEach`) runs as a program
- **THEN** each prints what the Kotlin test asserts, and raises where it asserts an exception

#### Scenario: A change that leaves a state list as it was
- **WHEN** a loop over `mutableStateListOf(1, 2, 3)`, which a composition reads, calls `addAll(listOf<Int>())`, `addAll(1, listOf<Int>())` and `removeRange(2, 2)` at its first element, and `main` then calls `removeRange(1, 0)`
- **THEN** the loop prints every element without `ConcurrentModificationException`, `recompose()` gives `false`, and `removeRange(1, 0)` raises `IllegalArgumentException`, as Java's `subList` range check does

#### Scenario: Compose's state tests
- **WHEN** the mutable state tests of Compose's `SnapshotTests` that need no snapshot (creation, a read and a write outside a snapshot, a write of the held value under `referentialEqualityPolicy` and `neverEqualPolicy`, `toString` and the reads it registers) run as programs
- **THEN** each prints what the Kotlin test asserts

#### Scenario: Adding to a state list recomposes its reader
- **WHEN** `compose fun Count(s: SnapshotStateList<Int>) { println("count ${s.size}") }` is declared and `fun main() { val s = mutableStateListOf(1); val c = composition { Count(s) }; s.add(2); println(c.recompose()); s.removeAt(0); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `count 1`, `count 2`, `true`, `count 1` and `true`, one per line, and the exit status is 0

#### Scenario: A collection operator reads a state list
- **WHEN** a file importing `/prism/collections/count` declares `compose fun Evens(s: SnapshotStateList<Int>) { println("evens ${s.count { it % 2 == 0 }}") }` and `fun main() { val s = mutableStateListOf(1, 2); val c = composition { Evens(s) }; s.add(4); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `evens 1`, `evens 2` and `true`, one per line, and the exit status is 0

#### Scenario: A state list changed while it is iterated
- **WHEN** `fun main() { val s = mutableStateListOf(1, 2, 3); for (x in s) { if (x == 1) s.add(4) } }` runs
- **THEN** stderr starts with `ConcurrentModificationException`, and the exit status is 101

#### Scenario: Removing through the iterator tells the readers
- **WHEN** `compose fun Count(s: SnapshotStateList<Int>) { println("count ${s.size}") }` is declared and `main` composes it over `mutableStateListOf(1, 2, 3)`, removes the even elements through `s.iterator()`'s `remove()` and prints what `recompose` returns
- **THEN** stdout is `count 3`, `count 2` and `true`, one per line

### Requirement: State List Elements Are Indexed
A `SnapshotStateList<T>`'s `get` and `set` MUST be `MutableList`'s operators, so that `list[i]` reads an element and `list[i] = v` replaces one, through any reference to the list.

#### Scenario: A state list element written by index
- **WHEN** `compose fun First(s: SnapshotStateList<Int>) { println("first ${s[0]}") }` is declared and `fun main() { val s = mutableStateListOf(1, 2); val c = composition { First(s) }; s[0] = 5; s[1] += 1; println(c.recompose()); println(s[1]) }` runs with `--check-allocations`
- **THEN** stdout is `first 1`, `first 5`, `true` and `3`, one per line, and the exit status is 0

### Requirement: Composables Are Spelled @Composable
A function, function type, lambda or getter marked `@Composable` MUST be composable exactly as one marked `compose` is. One flag reaches the type checker, the ABI, the compose transform and every dump, so a file MUST compile to the same code, with the same group keys, and print the same dumps in either spelling. `E4008` MUST name `@Composable`.

#### Scenario: A screen written with Kotlin's annotation
- **WHEN** a program declares `@Composable fun Greeting(name: &State<String>) { println("Hello ${name.value}") }`, `@Composable fun Frame(content: @Composable () -> Unit) { println("frame"); content() }` and `@Composable fun Screen(name: &State<String>) { Frame { Greeting(name) } }`, and `main` composes `Screen` in a composition, writes `"Grace"` to the state holding `"Ada"` and prints what `recompose` returns
- **THEN** stdout is `frame`, `Hello Ada`, `Hello Grace` and `true`, and the exit status is 0 under `--check-allocations`: only `Greeting` runs again

#### Scenario: The two spellings compile alike
- **WHEN** two files differ only in spelling, one written with `@Composable fun`, `@Composable () -> Unit`, `@Composable RowScope.() -> Unit` and `Boolean`, the other with `compose fun`, `compose () -> Unit`, `compose RowScope.() -> Unit` and `Bool`
- **THEN** their ABI hashes are equal, and `prism dump-typed-tree`, `prism dump-mir` and `prism dump-mir --composed` print the same text for both

#### Scenario: A composable called outside a composable context
- **WHEN** `@Composable fun A() { }` and `fun f() { A() }` are checked
- **THEN** the type checker emits `E4008` at `A()`, saying that a composable function is called inside a `@Composable` function or lambda, with help saying to mark the caller `@Composable`

### Requirement: Composable Getters
A `val` extension property's getter MAY be marked `@Composable` (`val Theme.accent: Int @Composable get() = ...`). Its body MUST be a composable context, and a read of the property MUST be a composable call: `E4008` outside a composable context, and inside one a call with a group of its own, as a call of a composable function returning a value.

#### Scenario: A composable getter remembers
- **WHEN** a program declares `struct Theme : Copy { val base: Int }`, `val Theme.accent: Int @Composable get() = remember { println("computed"); base * 2 }`, `@Composable fun Show(theme: Theme, tick: &State<Int>) { val accent = theme.accent; println("$accent ${tick.value}") }`, and `main` composes `Show(Theme(21), tick)`, writes `tick` and recomposes
- **THEN** stdout is `computed`, `42 0`, `42 1` and `true`: the getter's remembered value is kept by the read's group

#### Scenario: A composable getter read outside a composable rejected
- **WHEN** `struct Theme : Copy { val base: Int }`, `val Theme.accent: Int @Composable get() = base` and `fun f(t: Theme): Int = t.accent` are checked
- **THEN** the type checker emits `E4008` at `t.accent`

### Requirement: Lambdas Marked @Composable
A lambda written `@Composable { ... }` MUST be composable whatever is expected of it. With no expected type its type is `@Composable () -> R`, `R` being its body's type; against a composable function type it is checked as an unmarked lambda is; against a function type that is not composable it MUST be a type mismatch, as a composable function value is.

#### Scenario: A lambda marked composable without an expected type
- **WHEN** `@Composable fun Item() { }` and `@Composable fun Screen() { val content = @Composable { Item() }; content() }` are checked
- **THEN** the file typechecks: `content` has the type `@Composable () -> Unit`, and its body may call `Item`

#### Scenario: A lambda marked composable where a plain function is expected
- **WHEN** `fun later(f: () -> Unit) { }` and `fun g() { later(@Composable { }) }` are checked
- **THEN** the type checker emits `E4004`, naming the types `() -> Unit` and `@Composable () -> Unit`

### Requirement: Kept Shares Are Counted Through the Runtime
The compose runtime MUST take the shares it keeps, and give them up, only through the runtime's retain and release entry points and the drop entries of slot types (`code-generation`, "Retain and Release Are Runtime Entry Points"). It MUST NOT read or write an object's header, so that the layout of objects is known to generated code and to `prism-runtime` alone.

#### Scenario: A kept share is released through its descriptor
- **WHEN** a Rust test of `prism-compose` allocates an object with a recording drop entry through `prism_rt_object_allocate`, keeps a share of it for a group in a pass, with a slot type whose drop entry is `prism_rt_object_release_at`, releases its own reference and disposes the composition
- **THEN** the drop entry has not run before the disposal and has run exactly once after it

### Requirement: Scenarios Written Before the Words Were Long
A requirement or scenario of these specifications written before `numeric-tower` that gives the type `Int` to a composer, a composition, a scope, a group or data key, a change word, a node or handler id, an observation record or a caller location MUST be read with `Long` for that type, and a dump it quotes with `Long` for such a word. A value given to the protocol that is a program's own number, such as `startMovableGroup`'s data key, is converted with `toLong()`.

#### Scenario: A scenario annotating a composer as Int
- **WHEN** a scenario written before `numeric-tower` declares `fun Child(k: Int)` that calls `changedInt(k, 0, 1)`, or `compose fun C(): Int = currentComposer()`
- **THEN** its fixture declares `fun Child(k: Long)`, or `compose fun C(): Long = currentComposer()`, and its snapshots show the composer as a `Long`

### Requirement: A Pass Ends at the Scope That Raises
When the content or the restart function of a scope returns an error, the pass MUST close every group the scope left open as if the rest of its body had been skipped: what the pass composed in those groups stays, and what the error skipped keeps the children, slots, nodes and handlers it had, or has none in a first composition. The pass MUST then end as any pass does and release what it removed.

#### Scenario: A recomposed scope that raises keeps what it had
- **WHEN** a Rust test composes a scope whose body starts a group with three children, each remembering a value, then invalidates the scope and recomposes it with a restart function that composes the first child anew and returns an error before the second
- **THEN** the pass ends without a misuse, the group holds the three children in order, the first with its new value and the other two with the values, slots and nodes of the first composition, and no group stays open

#### Scenario: A first composition that raises keeps what it composed
- **WHEN** a Rust test starts a composition whose content starts a restart group, composes one child with a node and returns an error
- **THEN** the composition holds the root, the group and the child with its node, the group has no restart function, and disposing the composition under the allocation check reports nothing live

#### Scenario: An error inside a remember calculation
- **WHEN** a Rust test recomposes a scope whose body opens a `remember` window for a missing slot and returns an error before writing it
- **THEN** the window is closed, the slot stays missing, and a later pass that runs the calculation to its end stores the value

### Requirement: A Pass Stops at Its First Error
A pass MUST stop at the first scope that raises. The invalid scopes it had not reached MUST stay invalid for the next pass, and the side effects it queued MUST NOT run. The scope that raised MUST NOT be left invalid: it is recomposed when a state it read, its parent or a reload invalidates it. The reads it made before the error MUST stay registered.

#### Scenario: The scopes after the one that raised wait for the next pass
- **WHEN** a Rust test invalidates three sibling scopes, the second of which returns an error, and recomposes twice
- **THEN** the first pass recomposes the first scope and calls the second, the second pass recomposes the third and does not call the second, and a write of a state the second read before its error makes a third pass call it again

#### Scenario: Side effects of a pass that raised do not run
- **WHEN** `fun zero(): Int = 0`, `compose fun First() { SideEffect { println("effect") } }`, `compose fun Second() { println(1 / zero()) }` and `fun main() { val c = composition { First(); Second() } }` run with `--check-allocations`
- **THEN** stdout is empty, stderr holds only the division's error, and the exit status is 101

### Requirement: The Driver of a Pass Gets Its Error
Starting a composition, setting its content and recomposing it MUST give the error of a pass that raised to their caller, after the pass ended: the library's `composition`, `setContent` and `recompose` raise it where they were called. A composition whose first pass raised under `composition` MUST be disposed before the error is raised.

#### Scenario: A composable that raises in a composition started by main
- **WHEN** `fun zero(): Int = 0`, `compose fun Bad() { val s = remember { "a" + "b" }; println(1 / zero()) }` and `fun main() { val t = "c" + "d"; val c = composition { Bad() }; println("lost") }` run with `--check-allocations`
- **THEN** stdout is empty, stderr holds only `ArithmeticException: / by zero` and the location of `1 / zero()`, and the exit status is 101: the composition was disposed, and neither a composition nor an allocation is reported live

#### Scenario: A recomposition that raises
- **WHEN** `val Count: MutableState<Int> = mutableStateOf(0)`, `compose fun Screen() { println(10 / (1 - Count.value)) }` and `fun main() { val c = composition { Screen() }; Count.value = 1; println(c.recompose()); println("lost") }` run with `--check-allocations`
- **THEN** stdout is `10`, stderr holds only `ArithmeticException: / by zero` and the location of the division, and the exit status is 101: `main`, on its way out, dropped the composition

### Requirement: A Scope That Never Ended Recomposes With Its Enclosing Scope
A restart scope that raised before it first ended has no restart function. Invalidating it MUST invalidate the nearest enclosing scope that has one, the root's content at the latest.

#### Scenario: A state read by a scope that raised in its first composition
- **WHEN** a Rust test composes a parent scope whose body composes a child restart group that reads a state and returns an error, and then writes the state
- **THEN** the next pass recomposes the parent, which composes the child again

### Requirement: A Side Effect That Raises
A side effect that returns an error MUST end the run of its pass's side effects, those queued after it not being run, and its error MUST be given to the pass's driver as a composable's is.

#### Scenario: The first of two effects raises
- **WHEN** `fun zero(): Int = 0`, `compose fun Log() { SideEffect { println(1 / zero()) }; SideEffect { println("second") } }` and `fun main() { val c = composition { Log() }; println("lost") }` run with `--check-allocations`
- **THEN** stdout is empty, stderr holds only the division's error, and the exit status is 101

### Requirement: Objects and Enum Values Are Kept
A composable parameter of a class, interface, object or data class type, or its nullable, MUST be kept by a share of the argument, and the call MUST skip when the new argument is the same object, or, for a data class all of whose constructor properties are `val`, when it is `==` to the kept one. An enum class parameter MUST be kept as its value and compared by it.

#### Scenario: A model passed again, an equal copy and a changed one
- **WHEN** `data class Row(val id: Int, val title: String)`, `class Item(var n: Int)` and the composables `ShowRow(row: Row)` and `ShowItem(item: Item)`, each printing its name, are composed with a `Row` and an `Item`, then recomposed with the same objects, then with `row.copy()` and an `Item` of the same `n`, then with `row.copy(title = "b")`, with `--check-allocations`
- **THEN** both run on the first pass, both skip on the second, `ShowRow` skips and `ShowItem` runs on the third, and `ShowRow` runs on the fourth; the exit status is 0

#### Scenario: An enum parameter
- **WHEN** `enum class Filter { All, Done }` and a composable `Chip(f: Filter)` printing `chip` are composed with `Filter.All`, then with `Filter.All`, then with `Filter.Done`
- **THEN** `chip` is printed on the first and third passes only

### Requirement: State Objects Are Shared Objects
`State<out T>` and `MutableState<T> : State<T>` MUST be interfaces of the library, implemented by one class, so a state is a reference to a shared object: usable after it was assigned, passed or captured, storable in a property of a class or a data class and in a collection, and a `MutableState<T>` MUST be usable where a `State<T>` is expected. `==` of two states MUST be true only for the same object.

#### Scenario: A state held twice
- **WHEN** `fun main() { val s = mutableStateOf(1); val t = s; t.value = 2; println(s.value); println(s == t); println(s == mutableStateOf(2)) }` runs with `--check-allocations`
- **THEN** stdout is `2`, `true` and `false`, one per line, and the exit status is 0

#### Scenario: A state held by a class in a list
- **WHEN** `class Todo(val title: String) { val done: MutableState<Boolean> = mutableStateOf(false) }` is declared and `fun main() { val todos = listOf(Todo("a"), Todo("b")); todos[1].done.value = true; println(todos[0].done.value); println(todos[1].done.value) }` runs with `--check-allocations`
- **THEN** stdout is `false` and `true`, one per line, and the exit status is 0

#### Scenario: A mutable state read as a state
- **WHEN** `fun show(s: State<Int>): String = "n = ${s.value}"` is declared and `fun main() { val s = mutableStateOf(3); println(show(s)) }` runs
- **THEN** stdout is `n = 3`

#### Scenario: A read-only state is not written
- **WHEN** `fun f(s: State<Int>) { s.value = 1 }` is checked
- **THEN** the type checker emits `E4003`: `value` of `State` is a `val`

#### Scenario: Assigning a state moves it
- **WHEN** `fun main() { val s = mutableStateOf(1); val t = s; t.value = 2; println(s.value); println(s == t) }` runs (an `E5001` before states were objects; the name is kept)
- **THEN** stdout is `2` and `true`: `t` is another reference to the same state

#### Scenario: States compare by identity
- **WHEN** `fun main() { val a = mutableStateOf(1); val b = mutableStateOf(1); println(a == b); println(a == a) }` runs
- **THEN** stdout is `false` and `true`

#### Scenario: A state held by a struct in a list
- **WHEN** a class `Todo(val title: String, val done: MutableState<Bool>)` is held twice in a `listOf`, and `main` writes `todos[1].done.value = true` and prints both states
- **THEN** stdout is `false` and `true`

#### Scenario: Updating a counter
- **WHEN** `fun main() { val count = mutableStateOf(4); count.value = count.value * count.value; println(count.value) }` runs (the update `MutableState.update` gave before it left the library)
- **THEN** stdout is `16`

### Requirement: A Kept Lambda Captures a State by Sharing
A lambda that a composition keeps, or that a program stores, MUST capture a state it names by sharing the object, whether the state is remembered, a local of a plain function, a parameter or a property; a write through the lambda MUST be seen by every other holder, and the state MUST be freed with its last holder.

#### Scenario: A remembered state written by a kept handler
- **WHEN** a headless app composes `compose fun Counter() { val count = remember { mutableStateOf(0) }; Button(onClick = { count.value += 1 }) { Text("Count: ${count.value}") } }` under `--check-allocations` with the script `click "Count: 0"`, `click "Count: 1"` and `dump`
- **THEN** the dump shows the text `Count: 2`, and the exit status is 0

#### Scenario: A state of a frame captured by a lambda that outlives it
- **WHEN** `fun counter(): () -> Int { val n = mutableStateOf(0); return { n.value += 1; n.value } }` is declared and `fun main() { val next = counter(); next(); println(next()) }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0

### Requirement: A State's Value Is Given by Its Getter
`s.value` MUST call the state's getter, a member, which registers the read and returns the value: a copy of a number, a `Boolean` or an enum entry, and another reference to a string or an object. The value read MUST stay valid whatever is written to the state afterwards, and no read MUST open an access to the state.

#### Scenario: A value read before a write
- **WHEN** `fun main() { val name = mutableStateOf("a" + "b"); val before = name.value; name.value = "c" + "d"; println(before); println(name.value) }` runs with `--check-allocations`
- **THEN** stdout is `ab` and `cd`, one per line, and the exit status is 0

#### Scenario: Safe navigation through a nullable state's value
- **WHEN** `fun main() { val name = mutableStateOf<String?>("a" + "b"); println(name.value?.length ?: 0); name.value = null; println(name.value?.length ?: 0) }` runs with `--check-allocations`
- **THEN** stdout is `2` and `0`, one per line, and the exit status is 0

#### Scenario: One state written through two parameters
- **WHEN** `fun f(a: MutableState<List<Int>>, b: MutableState<List<Int>>) { val items = a.value; b.value = listOf(); println(items.size) }` is declared and `fun main() { val s = mutableStateOf(listOf(1)); f(s, s); println(s.value.size) }` runs with `--check-allocations`
- **THEN** stdout is `1` and `0`, one per line, and the exit status is 0

#### Scenario: A borrowed value keeps its state borrowed
- **WHEN** `fun take(s: MutableState<List<Int>>) { s.value = listOf() }` is declared and `val s = mutableStateOf(listOf(1)); val items = s.value; take(s); println(items.size); println(s.value.size)` runs (an `E5005` while the getter lent a borrow; the name is kept)
- **THEN** stdout is `1` and `0`: `items` is a share of the old list

#### Scenario: A conflicting write while the value is borrowed
- **WHEN** `fun f(a: MutableState<List<Int>>, b: MutableState<List<Int>>) { val items = a.value; b.value = listOf(); println(items.size) }` is called with one state twice
- **THEN** stdout is `1`, as in Kotlin, where the run-time error `field accessed while borrowed` was raised before

#### Scenario: Moving a state's value out rejected
- **WHEN** `compose fun C(s: State<String>) { take(s.value) }` passes the value to `fun take(t: String)`, and `main` composes it and prints `composed`
- **THEN** the program compiles and prints `composed`: a read gives a share (an error before; the name is kept)

#### Scenario: Iterating a list state in a composable
- **WHEN** `compose fun Todos(todos: State<List<Todo>>)` prints `count ${todos.value.size}` and each title in a `for` over `todos.value`, composed over two items
- **THEN** stdout is `count 2`, `a` and `b`

#### Scenario: Changing a list state in place rejected
- **WHEN** `fun add(todos: MutableState<List<Int>>) { todos.value.add(1) }` is checked
- **THEN** it is `E4006`: a `List` is read-only and has no `add`, as in Kotlin

### Requirement: A State's Value Has a Word Form
The type argument of `State`, `MutableState` and `SnapshotStateList` MUST have a word form, as for any generic class: a number, a `Boolean`, a `String`, an enum class, a class, a data class, an interface, a collection or a function type, each also nullable. A struct MUST be `E4048` with help naming a data class.

#### Scenario: A struct as a state's value rejected
- **WHEN** `struct Point { val x: Int }` and `fun main() { val p = mutableStateOf(Point(1)) }` are checked
- **THEN** the type checker emits `E4048` at `mutableStateOf`, with help suggesting a data class

#### Scenario: A function as a state's value waits for shared function values
- **WHEN** `fun main() { val s = mutableStateOf({ 0 }) }` is checked
- **THEN** the file typechecks: function values are shared, so a function is a state's value like any object

#### Scenario: A function as a state's value
- **WHEN** `fun main() { val s = mutableStateOf({ 0 }); s.value = { 7 }; println(s.value()) }` runs with `--check-allocations`
- **THEN** stdout is `7`, and the exit status is 0

#### Scenario: A data class as a state's value
- **WHEN** `data class Point(val x: Int)` is declared and `fun main() { val p = mutableStateOf(Point(1)); p.value = p.value.copy(x = 2); println(p.value.x) }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0

#### Scenario: A replaced value's hook reads and writes its state
- **WHEN** a top-level `MutableState<Item>` holds a struct `Item` with a drop hook that reads and writes the state
- **THEN** the program is `E4048`: a state's value is an object, and a struct with a hook is none

### Requirement: Mutation Policies
`mutableStateOf(value, policy)` MUST create a state whose writes `policy` compares, a `SnapshotMutationPolicy<T>` with `equivalent(a, b)`; `mutableStateOf(value)` MUST use `structuralEqualityPolicy()` (`==`). `referentialEqualityPolicy()` MUST compare by `===` and `neverEqualPolicy()` MUST find no two values equivalent, as Compose's do. A write of a value the policy finds equivalent to the held one MUST change nothing and invalidate nothing.

#### Scenario: The three policies
- **WHEN** `data class P(val x: Int)` and `compose fun Show(s: State<P>) { println("show ${s.value.x}") }` are declared, and `main` composes `Show` once for each of `mutableStateOf(P(1))`, `mutableStateOf(P(1), referentialEqualityPolicy<P>())` and `mutableStateOf(P(1), neverEqualPolicy<P>())`, writes `P(1)` to each and prints what each composition's `recompose` returns
- **THEN** after the three `show 1` lines it prints `false`, then `show 1` and `true`, then `show 1` and `true`

### Requirement: Scenarios Written Before States Were Objects
A scenario of any spec written before this requirement MUST be read with a state as a shared object: `&State<T>`, `&MutableState<T>` and `&SnapshotStateList<T>` as the same types without `&`, a struct as a state's value as a data class of the same properties, `&s.value` and `s.value.clone()` as `s.value`, and `s.update(f)` as `s.value = f(s.value)`. A scenario that expects an ownership or borrow error about a state or its value is superseded by the requirements above.

#### Scenario: An older scenario read today
- **WHEN** a scenario declares `compose fun Label(count: &State<Int>) { println("label ${count.value}") }` and gives it a `MutableState<Int>`
- **THEN** its fixture declares `compose fun Label(count: State<Int>)`, and the scenario's expected output is unchanged

### Requirement: A Loop Over a State List Walks Its List
A `for` loop over a `SnapshotStateList<T>`, through the class or an interface, a collection operator's loop included, MUST make no iterator and call no interface member per element. It MUST register the read once, when the loop starts, and do what Compose's `StateListIterator` does: test each step against the size the list had when the loop started, raise `ConcurrentModificationException` from the step after a structural change, and read each element from the list.

#### Scenario: A loop over a state list ends as Compose's iterator does
- **WHEN** a loop over `mutableStateListOf(1, 2, 3)` adds an element during its last iteration, and a loop over `mutableStateListOf(1, 2, 3, 4)` removes its last two elements during its second
- **THEN** the first loop ends after `3` without an error, in a `for` over the class, over a `MutableList` parameter and in `count { }`, where the same edit of an `ArrayList` raises `ConcurrentModificationException`; and the second raises `ConcurrentModificationException`, at the loop, where the same edit of an `ArrayList` ends the loop after `2` without an error, as Kotlin's iterator does

#### Scenario: A composable looping over a state list recomposes when it changes
- **WHEN** `compose fun Sum(s: SnapshotStateList<Int>)` sums `s` with a `for` loop and `compose fun Odds(s: SnapshotStateList<Int>)` prints `s.count { it % 2 == 1 }`, each is composed over `mutableStateListOf(1, 2)`, and `main` adds `3`, sets `s[0] = 10` and recomposes each after each change, then once more
- **THEN** stdout is `sum 3`, `odds 1`, `sum 6`, `true`, `odds 2`, `true`, `sum 15`, `true`, `odds 1`, `true` and `false`, one per line, and the run reports no leak

### Requirement: Collections Are Kept by Identity
A composable parameter of a collection type MUST be keepable: the composition keeps a share of the argument, and the call skips when the new argument is the same object (`===`), as Compose's strong skipping does for a type it cannot prove stable. A different object with equal contents MUST NOT skip; a collection changed in place MUST NOT invalidate its readers unless it is a state list.

#### Scenario: The same list skips, an equal one does not
- **WHEN** `@Composable fun Names(names: List<String>) { println("names ${names.size}") }` is composed with a list `a`, then recomposed with `a`, with `a.toList()`, and with `a` after `a` (a `MutableList`) was given an element
- **THEN** `Names` runs on the first pass, skips on the second, runs on the third, and skips on the fourth

### Requirement: Composable Calls Inside Try Are Rejected
A call to a `@Composable` function or read of a `@Composable` getter inside the `try` block of a `try` expression MUST be rejected with `E4008`, with help saying to compute the value outside or catch in a non-composable function.

#### Scenario: Composable call in try block rejected
- **WHEN** `@Composable fun Screen() { try { Text("x") } catch (e: Exception) { } }` is checked
- **THEN** the type checker emits `E4008` at the call of `Text` with help advising to catch outside composable code

### Requirement: State Properties Delegate With by
`/prism/compose/runtime/state` MUST declare Compose's two delegate extensions verbatim: `public inline operator fun <T> State<T>.getValue(thisObj: Any?, property: KProperty<*>): T = value` and `@TrackCaller public inline operator fun <T> MutableState<T>.setValue(thisObj: Any?, property: KProperty<*>, value: T) { this.value = value }`.

#### Scenario: Composable counter with delegated remembered state
- **WHEN** `@Composable fun Counter() { var count by remember { mutableStateOf(0) }; println("count $count") }` runs with a callback incrementing `count += 1` under `--check-allocations`
- **THEN** updating `count` invalidates and recomposes `Counter`, showing the updated value with zero leaks

### Requirement: A Lambda Argument Is Compared Before It Is Kept
A lambda that is an argument of a composable call or of a modifier in a composable body MUST be built in the frame and given to the composer with its slot. When the object kept there has the same descriptor and equal captures, the kept object MUST be the argument and nothing MUST be allocated; otherwise the candidate MUST be promoted and kept, and the old object released at the end of the pass.

#### Scenario: An unchanged lambda is the same object across passes
- **WHEN** `compose fun Plus(onClick: () -> Unit) { println("plus") }` and `compose fun Screen(tick: State<Int>) { println("screen ${tick.value}"); val s = "a" + "b"; Plus(onClick = { println(s) }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1` and `true`, one per line, the second pass allocates nothing for the lambda, and the exit status is 0

### Requirement: A Function Parameter Is Keepable
A parameter of function type, nullable or not, MUST be keepable: kept by a share and compared by its word, then as function values compare (`function-values`). A composable whose other parameters are keepable MUST be skippable whatever callbacks it takes. Composable content (`@Composable () -> Unit`) MUST be kept the same way.

#### Scenario: A callback parameter does not prevent skipping
- **WHEN** `prism dump-mir --composed` runs on a file declaring the composables `R(f: () -> Int)`, `O(f: (() -> Int)?)` and `Q(n: Int, f: (Int) -> Bool)`
- **THEN** the headers of the three are marked `skippable`

#### Scenario: A row with a callback is skipped and its button still works
- **WHEN** a headless app composes `compose fun Row(onPick: () -> Unit) { println("row"); Button(onClick = { onPick() }) { Text("x") } }` under a parent that reads a state and passes one `onPick` on every pass, the state is written, and the script clicks the button
- **THEN** `row` is printed once, and the click runs `onPick`

### Requirement: A Handler Entry Owns What It Calls
A registration of a handler (a click, a toggle, a text change, a measure policy, a side effect) MUST own a share of its function value and release it with the registration. Two registrations MUST match when their function values are one word, so a node whose callback did not change keeps its registration.

#### Scenario: A handler outlives the pass that registered it
- **WHEN** a headless app composes `compose fun Screen() { val c = remember { mutableStateOf(0) }; Column { Box(modifier = Modifier.size(20.dp).clickable { c.value += 1 }) { }; Text("${c.value}") } }` under `--check-allocations`, and its script is `click 5 5`, `click 5 5` and `dump`
- **THEN** the dump holds a text node reading `2`, nothing is live at exit, and the exit status is 0
