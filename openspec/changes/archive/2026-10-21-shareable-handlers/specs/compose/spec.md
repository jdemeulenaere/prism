## MODIFIED Requirements

### Requirement: Parameters That Can Be Kept
A parameter, the receiver and context parameters included, MUST be keepable when its type is `Copy` and holds no borrow, by declared markers alone (a type parameter only when bounded by `Copy`), when it is a shared borrow `&T`, or a nullable of one, of any type, or when it is an `escaping` or `attached` non-composable function type, or a nullable of one. An `escaping` function value MUST be kept only when its closure captures nothing or owns only `Copy` captures and weak handles; an `attached` one MUST always be kept, as its handle.

#### Scenario: Which composables are skippable
- **WHEN** `prism dump-mir --composed` runs on a file declaring `struct Point : Copy { val x: Int }` and the composables `A(n: Int, p: Point)`, `B(s: String)`, `C(r: &Int)`, `D(content: compose () -> Unit)`, `<T> E(x: T)`, `<T : Copy> F(x: T)`, `G(onClick: escaping () -> Unit)`, `H(): Int`, `I(s: &State<Int>, m: &MutableState<String>)`, `J(onClick: attached () -> Unit)`, `K(s: MutableState<Int>)`, `L(s: (&String)?, p: &Point)` and `M(r: &mut Int)`
- **THEN** the headers of `A`, `C`, `F`, `G`, `I`, `J` and `L` are marked `skippable`, and those of the others are not

#### Scenario: A handler owning a String kept by its handle
- **WHEN** `compose fun Plus(onClick: attached () -> Unit) { println("plus") }` and `compose fun Screen(tick: &State<Int>) { println("screen ${tick.value}"); val s = "a" + "b"; Plus(onClick = { println(s) }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1`, `plus` and `true`, one per line, and the exit status is 0: the rebuilt handler owns a `String`, so it is never equal to the old one and gets a new handle, which `Plus` keeps

### Requirement: Release Order at the End of a Pass
At the end of a pass, the runtime MUST release what the pass removed, forgot or replaced, in the order it was removed, forgotten or replaced. A removed group's subtree MUST be released children before parents, the last child first. Within a group, its node MUST be released first, then the handlers the group owns, then its restart function, then its slots last to first, each with the handlers it owns.

#### Scenario: Release order of a removed subtree
- **WHEN** a Rust test removes a restart group holding two slots, a handler and a restart function, whose child is a node group holding one slot, a handler and a node, all with recording drop entries
- **THEN** they are released in the order: the child's node, the child's handler, the child's slot, the group's handler, its restart function, its second slot, then its first slot

### Requirement: Disposing a Composition Releases Everything
Disposing a composition MUST remove every group it holds and release them, with the handlers they own, as the end of a pass does. It MUST then release its root content, a function value or a handler it owns, and its applier, and make its handle stale.

#### Scenario: Disposing a composition frees what it holds
- **WHEN** `fun Greeting(k: Int, name: String) { startRestartGroup(k, 3); println("hello " + name); endRestartGroup(k) { c -> Greeting(c, name.clone()) } }` is declared (a closure never gives away what it captures, so the restart function clones the name it owns), and `fun main() { val c = startComposition { k -> Greeting(k, "a" + "b") }; disposeComposition(c) }` runs with `--check-allocations` and `import /prism/composer`
- **THEN** stdout is `hello ab`, and the program exits with status 0: the restart function and the string it owns are freed

#### Scenario: Disposing a composition frees the handlers of its groups
- **WHEN** `compose fun Plus(onClick: attached () -> Unit) { }` is declared and `fun main() { val c = composition { val label = "a" + "b"; Plus(onClick = { println(label) }) } }` runs with `--check-allocations`
- **THEN** stdout is empty, and the exit status is 0: dropping `c` released the handler, whose environment owns the string, which the content's group owned, and the content, which `c` owned

### Requirement: Side Effects Run After Their Pass
`SideEffect(effect)`, whose `effect` is an `attached` parameter, MUST be a composable that queues `effect` each time a pass runs the call. After the pass ends and has released what it removed, the queued effects MUST run in the order they were queued, outside composition and as handlers of the composition, and the queue MUST then keep nothing; an effect belongs to the group that made it, as any handler. An effect's writes MUST be recomposed by the next pass.

#### Scenario: Side effects run after composition
- **WHEN** `compose fun Log(n: Int) { println("compose $n"); SideEffect { println("effect $n") } }` and `fun main() { val c = composition { Log(1); Log(2) }; println("after") }` run with `--check-allocations`
- **THEN** stdout is `compose 1`, `compose 2`, `effect 1`, `effect 2` and `after`, one per line, and the exit status is 0

#### Scenario: A side effect may write state
- **WHEN** `compose fun Mark(seen: &MutableState<Int>, n: &State<Int>) { println("mark ${n.value}"); SideEffect { seen.value = 1 } }` is declared and `fun main() { val seen = mutableStateOf(0); val n = mutableStateOf(0); val c = composition { Mark(seen, n) }; println(seen.value); println(c.recompose()) }` runs
- **THEN** stdout is `mark 0`, `1` and `false`: `Mark` does not read `seen`, so the write invalidates nothing

### Requirement: Composition Misuse Is a Runtime Error
Misusing the composition protocol MUST end the program with the runtime error `composition misuse: <detail>`, which writes no location (execution, "Runtime Errors End the Program"). The details are `composer used outside its pass` and `stale composition handle` ("Handles Are Validated"), `composition operation during a pass` ("One Pass at a Time"), those of "Groups Are Balanced" and "Slots Belong to an Open Group", `no slot to read`, for a read that must find a slot and finds none, and `content kept by another composition` ("Compositions Own Their Content").

#### Scenario: Reading a slot that is not there
- **WHEN** a Rust test calls the entry point that reads a word slot where the cursor is at no slot
- **THEN** the runtime error `composition misuse: no slot to read` ends the test's child process with status 101

## ADDED Requirements

### Requirement: Handlers Belong to the Group That Made Them
During a pass, an attached value registered for a call MUST belong to the innermost group open at the call, or to the `remember` slot whose calculation is running. It MUST stay valid while that group or slot stays in its composition, also while the group is skipped, and MUST be released at the end of the pass that removes the group or forgets the slot, as "Release Order at the End of a Pass" says.

#### Scenario: A removed branch releases its handler
- **WHEN** `struct Note(val text: String)`, `operator mut fun Note.drop() { println("drop ${text}") }`, `compose fun Plus(onClick: attached () -> Unit) { println("plus") }` and `compose fun Screen(show: &State<Bool>) { if (show.value) { val n = Note("a" + "b"); Plus(onClick = { println(n.text) }) } }` are declared and `fun main() { val show = mutableStateOf(true); val c = composition { Screen(show) }; show.value = false; println(c.recompose()); println("after") }` runs with `--check-allocations`
- **THEN** stdout is `plus`, `drop ab`, `true` and `after`, one per line, and the exit status is 0: the handler, which owns the note, is released at the end of the pass that removed its branch

#### Scenario: A scope restarted alone calls a handler its skipped parent made
- **WHEN** `compose fun Show(t: &State<Int>, onShow: attached () -> Unit) { println("show ${t.value}"); onShow() }` and `compose fun Pair(n: Int, t: &State<Int>) { println("pair"); Show(t) { println("handler $n") } }` are declared and `fun main() { val t = mutableStateOf(0); val c = composition { Pair(1, t) }; t.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `pair`, `show 0`, `handler 1`, `show 1`, `handler 1` and `true`, one per line, and the exit status is 0: `Show` restarts alone from its kept handle, which `Pair`'s group still owns

#### Scenario: A remember calculated again releases its last calculation's handlers
- **WHEN** `struct Note(val text: String)`, `operator mut fun Note.drop() { println("drop ${text}") }`, `fun deliver(f: attached () -> Unit) { }` and `compose fun Screen(k: &State<Int>) { val key = k.value; val x = remember(key) { val n = Note("n$key"); deliver { println(n.text) }; key }; println("x $x") }` are declared and `fun main() { val k = mutableStateOf(0); val c = composition { Screen(k) }; k.value = 1; println(c.recompose()); k.value = 2; println(c.recompose()); println("end") }` runs with `--check-allocations`
- **THEN** stdout is `x 0`, `x 1`, `drop n0`, `true`, `x 2`, `drop n1`, `true`, `end` and `drop n2`, one per line, and the exit status is 0: each new key forgets the slot's last value, and the handler its calculation made is released at the end of that pass

### Requirement: An Equal Handler Keeps Its Handle
When a group runs again, its registrations MUST be matched in order with those of its previous run. A registration whose match has the same closure code and equal captures, all of them `Copy` or weak handles, MUST give the matched handle and discard the new value; any other MUST give a new handle, and the unmatched or replaced handles MUST be released at the end of the pass.

#### Scenario: A handler rebuilt with equal captures keeps its handle
- **WHEN** `compose fun Plus(onClick: attached () -> Unit) { println("plus") }` and `compose fun Screen(tick: &State<Int>) { println("screen ${tick.value}"); val n = tick.value / 10; Plus(onClick = { println(n) }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1` and `true`, one per line: the rebuilt handler is the same handle, so `Plus` skips

#### Scenario: A handler rebuilt with other captures gets a new handle
- **WHEN** the composables of "A handler rebuilt with equal captures keeps its handle" are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 10; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 10`, `plus` and `true`, one per line, and the exit status is 0

### Requirement: Handlers Made Outside a Pass End With Their Temporary
Outside a pass, a registration MUST belong to the temporary that holds it (references, "Handlers Made Outside Composable Code Last Until the End of Their Statement") and MUST be released when that temporary ends, unless a composition took it as its content by then.

#### Scenario: A handler made for a plain call is released after it
- **WHEN** a Rust test of `prism-compose` registers a handler with a recording drop entry outside a pass, calls it twice through its handle and ends its temporary
- **THEN** the handler runs twice and its drop entry is recorded once, when the temporary ends

### Requirement: Compositions Own Their Content
Content given to `composition`, `setContent` or `runApp` MUST belong to that composition until it is disposed or its content is replaced, after the pass that replaces it. Giving a composition content that another composition owns MUST be the misuse `content kept by another composition`.

#### Scenario: Content outlives the call that made it
- **WHEN** `fun show(): Composition = composition { println("shown") }` is declared and `fun main() { val c = show(); c.setContent { println("next") }; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `shown`, `next` and `false`, one per line, and the exit status is 0

#### Scenario: One content given to two compositions
- **WHEN** `fun two(content: attached compose () -> Unit) { val a = composition(content); val b = composition(content) }` is declared and `fun main() { two { println("x") } }` runs
- **THEN** stdout is `x`, and the program ends with `panic: composition misuse: content kept by another composition` and status 101

### Requirement: Calling a Handler
Calling an attached value MUST run the closure it was made from with the call's arguments and the captures it was made with, in any context: in a handler, a side effect, a measure policy, plain code or a composable during a pass, where what it does follows the pass's rules. Calling a handle whose entry was released MUST end the program with the runtime error `stale handler`, at the call.

#### Scenario: A handler called during composition
- **WHEN** `compose fun Notify(n: Int, onShown: attached (Int) -> Unit) { onShown(n) }` is declared and `fun main() { val c = composition { Notify(3) { println("shown $it") } } }` runs with `--check-allocations`
- **THEN** stdout is `shown 3`, and the exit status is 0

#### Scenario: A handler writing a state during composition
- **WHEN** `compose fun Notify(onShown: attached () -> Unit) { onShown() }` is declared and `fun main() { val s = mutableStateOf(0); val c = composition { Notify { s.value = 1 } } }` runs
- **THEN** stderr is `panic: state written during composition` and the location of `s.value = 1`, and the exit status is 101

#### Scenario: A released handler called
- **WHEN** a Rust test of `prism-compose` registers a handler for a call outside a pass, releases its temporary, and calls the entry point that gives the handler's function for the handle
- **THEN** the entry point reports the runtime error `stale handler`

### Requirement: Handler Operations Take Constant Time
Registering a handler MUST take time proportional to its captures, and copying, comparing, calling and releasing one constant time. Once its buffers have grown, a pass whose groups make handlers equal to their previous run's MUST allocate and free nothing for them, whatever the size of their environments.

#### Scenario: Rebuilding equal handlers allocates nothing
- **WHEN** `crates/prism-compose/tests/allocations.rs` composes 1,000 restart groups that each register a handler whose environment holds two `Copy` words, then runs 100 passes that recompose the root, every handler rebuilt equal
- **THEN** the counting allocator of the test records no allocation and no free during the last 98 passes
