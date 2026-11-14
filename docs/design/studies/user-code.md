# User Code Under the Memory-Model Hypothesis

**Study of 2026-11-14 for [`../memory-model.md`](../memory-model.md).** It tests the hypothesis (automatic sharing) from the seat of a Kotlin/Compose developer: six programs written twice, their divergences measured, and the twelve open questions attacked with code such a developer writes without thinking. The samples are in [`user-code-samples/`](user-code-samples).

## 1. Six programs, twice

Each program is an idiomatic Kotlin original (`<name>.kt`: hoisted state, ViewModels, `by` delegates, `StateFlow`, `LaunchedEffect`, `LazyColumn`, sealed interfaces, data classes, collection operators) and its Prism port under the hypothesis (`<name>.prism`). The originals target Compose Desktop, with the androidx ViewModel and Navigation libraries and Coil's `AsyncImage`. A port keeps today's Prism spelling where one exists (`compose fun`, `Bool`, `runApp`) and uses Kotlin's syntax for everything Prism lacks.

`line-diff.py` counts the differing lines: for each changed block of a line diff, the larger of its two sides, over the Kotlin body lines (no blank, comment, `package` or `import` lines; indentation ignored). The middle columns give the lines that stop differing when Prism accepts that one Kotlin spelling, and the last column what remains when it accepts all five.

| Pair | Kotlin body lines | Differing as written | `@Composable` | `Boolean` | `Float`, `Long` | `++` | `const` | With all five |
|---|---|---|---|---|---|---|---|---|
| counter | 41 | 7 (17.1%) | 4 | 0 | 0 | 1 | 0 | 2 (4.9%) |
| todo | 136 | 23 (16.9%) | 13 | 2 | 4 | 2 | 0 | 2 (1.5%) |
| settings | 189 | 27 (14.3%) | 8 | 15 | 1 | 0 | 1 | 2 (1.1%) |
| feed | 212 | 23 (10.8%) | 15 | 1 | 0 | 1 | 0 | 6 (2.8%) |
| chat | 195 | 30 (15.4%) | 11 | 0 | 7 | 2 | 2 | 7 (3.6%) |
| calc (not UI) | 167 | 6 (3.6%) | 0 | 1 | 0 | 5 | 0 | 0 (0.0%) |
| all | 940 | 116 (12.3%) | 51 | 19 | 12 | 11 | 3 | 19 (2.0%) |

A line with two causes is in neither column: one signature in the chat has both `@Composable` and `Boolean`.

What was checked: `calc.kt` compiles and runs with kotlinc 2.4.0. The five Compose originals pass kotlinc's parser but were not type-checked, since no Compose libraries are on this machine. The ports are designs and do not compile. Every claim about today's Prism was probed on `target/release/prism`.

**The memory model costs 3 lines out of 940, and no port contains memory-management syntax.** There is no `&`, `Rc`, `.clone()`, `weak` or marker; today's todo example carries them on 15 of its 119 code lines. Patterns that today's binary rejects port unchanged: a model captured by two lambdas (`E4017`), a model given to two children (`E5001`), `val n = user.name` (`E4017`), a stored lambda capturing a `var` (`E4028`). The 3 lines are the thread dispatchers (question 5). Everything else is spelling.

### Divergences

| Cause | Lines | Reason and recommendation |
|---|---|---|
| `compose fun` for `@Composable fun` | 51 | Kotlin's annotation has its own line, and the longer keyword pushes three signatures past 100 columns. Accept `@Composable` as the spelling of the native modifier. |
| `Bool` for `Boolean` | 19 | Rename. |
| no `Float`, no `Long` | 12 | `weight(1f)`, ids and times (`1000L`). Question 6. |
| no `++` | 11 | Deliberate today, but Kotlin code is full of `pos++`. Accept `++` and `--`. |
| no `const` | 3 | Accept the modifier. |
| `runApp` for `application { Window { } }` | 10 | Two lines in each `main`. Follow Compose Desktop's entry point. |
| `@OptIn(ExperimentalMaterial3Api::class)` | 4 | Dropped by the feed and chat ports: nothing to opt into. Keep. |
| dispatchers | 3 | Feed and chat. Question 5. |
| `System.currentTimeMillis()` | 2 | Chat. There is no JVM library; the port uses Kotlin's common `Clock.System`. Keep. |

The last four rows are the 19 lines that remain.

Three effects the pairs do not show:

- **Imports.** The Kotlin files have 191 import lines and the ports 46. Counted, every UI pair fails (27% overall). The gate's script must skip `package` and `import` lines.
- **The formatter.** `prism fmt` joins every argument list that fits in 100 columns, where Kotlin style keeps a list broken when it ends with a trailing comma. Run on the UI halves of the ports (patched just enough to parse), it rewrites 13 lines into 3. The counter then measures 36.6%, and still 26.8% with every spelling accepted; the feed 12.7%. Either `prism fmt` keeps a list broken when its author wrote the trailing comma, or the gate compares tokens rather than lines.
- **Visibility.** Each pair is one file. Split as real apps are, every declaration used from another file needs `package` or `public` and an explicit return type (the export-boundary invariant) where Kotlin writes nothing: about one more differing line per shared top-level declaration.

### What the ports need that Prism lacks

Letters name the programs: **C**ounter, **T**odo, **S**ettings, **F**eed, c**H**at, calc (**X**). The items were probed on today's binary or searched for in `library/`.

Language (phase 2), in priority order:

1. **Classes** (T S F H X): primary constructors, properties with initializers, methods and `init` in the body, private members, computed properties (`val x: T get() = …`), `private set`, and **delegated properties** (`by`) for locals and members (also C).
2. **Interfaces and single inheritance** from abstract or open classes (`: ViewModel()`, `: Exception(message)`), `override`; **sealed interfaces** with nested data classes and `data object`; `is`, `as?` and **smart casts** (today `if (s != null) s.length` is `E4006`); `when (val state = …)` (T S F H X).
3. **Data classes**: `copy`, structural `equals`, `hashCode` and `toString`, destructuring (S F H X). **Enum classes** with constructor properties, methods and `entries` (T). Today's `enum` is a sum type with another syntax; it should become `sealed` plus `enum class`.
4. **Collections as shared objects**: `MutableList`, `Map`, `MutableMap`, `Set`, `Pair` and `to`, `List(n) { }`; the operators `filter` (not consuming), `map`, `flatMap`, `firstOrNull`, `lastOrNull`, `first`, `min`, `max`, `sum`, `sorted`, `sortedByDescending`, `groupingBy().eachCount()`, `toList`, `toSet`, `removeAll { }`, `random`, `lastIndex`, `keys`, `+`, `joinToString()` without a transform; generic bounds such as `Comparable` (T F H X).
5. **Strings and characters**: `trim`, `isBlank`, `isEmpty`, `isNotBlank`, `substring`, `substringBefore`, `substringAfter`, `padStart`, `repeat`, `getOrNull`, `ifEmpty`, `toDoubleOrNull`, `isDigit`, `isLetter`, `isWhitespace`, string comparison, `Regex` (T S F H X).
6. **Exceptions**: `throw` as an expression, `try`/`catch`/`finally` as an expression, exception classes and the standard ones (F X).
7. **Function values**: bound references (`viewModel::add`; T S F H), destructuring lambda parameters, scope functions, and **`inline` functions**: composable calls inside `forEach { }` and `?.let { }` (`E4008` today), and Kotlin's `return` (T F H X).
8. **Coroutines**: `suspend`, `launch`, `delay`, `withContext`, scopes and cancellation; `Flow`, `flow { }`, `collect`, `StateFlow`, `MutableStateFlow`, `update` (F H).
9. **Numbers and small syntax**: `Long`, `Float`, `++`, `const`, `object` declarations, `Random`, `Clock`, `sqrt`, `pow`.

Toolkit (phase 3):

- Runtime: `LaunchedEffect`, `collectAsState`, `mutableIntStateOf`, composition locals with `MaterialTheme(colorScheme) { }`, dark and light schemes, the full typography.
- Lists and scrolling: `LazyColumn` with keyed `items`, `rememberLazyListState`, `animateScrollToItem`, `verticalScroll`.
- Material: `Scaffold`, `TopAppBar`, `Card`, `OutlinedTextField` (label, placeholder, supporting text, error, keyboard options), `OutlinedButton`, `TextButton`, `IconButton`, `Icon` and `Icons`, `FilterChip`, `Switch`, `AlertDialog`, `HorizontalDivider`, `CircularProgressIndicator`, `PullToRefreshBox`.
- Architecture: `ViewModel`, `viewModelScope`, `viewModel { }`; `NavHost`, `rememberNavController`, routes with arguments; `AsyncImage` with loading and caching; `application { Window { } }`.

## 2. Attacks on the twelve questions

### 1. Mutable value types

```kotlin
data class Todo(val id: Int, val title: String, var done: Boolean = false)
val first = todos[0]
first.done = true        // Kotlin: todos[0].done is now true
```

If a type with a `var` is a value, `first` is a copy and the list never changes, silently. If it is a shared object, this is Kotlin. Nothing in the six programs needs a mutable value: every `var` property sits in a class meant to be shared (`TodoItem`, the view models, `Parser`), and every data class is all-`val` and changed with `copy`.

**Recommendation:** none in the app-facing language. A `class` or `data class` with any `var` is always shared, and storing all-`val` data inline stays an invisible choice of the compiler. Today's `struct` with `var` fields may survive inside the library, never in a toolkit signature.

### 2. Collections

```kotlin
private val _todos = mutableStateListOf<TodoItem>()
val todos: List<TodoItem> = _todos               // the read-only view, stored once
fun run(line: String, variables: MutableMap<String, Double>) { … variables[name] = value }
```

With copy-on-write values, `todos` freezes an empty snapshot and the screen never updates, and `run` fills a copy its caller never sees (Swift needs `inout` there). Both are silent.

**Recommendation:** Kotlin's semantics exactly. Mutable collections are shared objects, and `List<T>` is a read-only interface onto the same object. `SnapshotStateList` implements it, so interfaces (question 10) are a prerequisite. Maps and sets keep insertion order, as Kotlin's do: `chat.kt` relies on it to order equal counts.

```kotlin
for (todo in _todos) if (todo.done) _todos.remove(todo)
```

Kotlin throws `ConcurrentModificationException`, from `ArrayList` and `SnapshotStateList` alike. Today's Prism rejects the loop (`E5003`). Under the hypothesis the choices are:

- walk by index, which silently skips the element after each removal;
- iterate a snapshot, which works, but no longer sees an in-place `list[i] = x` made during the loop, as Kotlin does, and makes every mutation pay a uniqueness check;
- fail fast, as Kotlin.

**Recommendation:** fail fast. A modification count per mutable collection is compared at each step and raises Kotlin's exception, which is recoverable (question 11). This is identical to Kotlin on every program, and developers already write `removeAll { it.done }`, as `todo.kt` does. Elements are shared or copied when read, so the loop variable stays valid whatever happens to the list.

### 3. Captured `var` locals

```kotlin
var showInfo by remember { mutableStateOf(false) }      // a delegate: the lambda shares the state object
var total = 0
cart.forEach { total += it.price }                      // runs in place
var attempts = 0
retryButton.onClick = { attempts++ }                    // stored
```

Rejecting the stored case (today's `E4028`) is a rule to learn, and capturing a copy is silently wrong.

**Recommendation:** Kotlin's own scheme. A `var` captured by a lambda lives in a counted cell, unless every lambda capturing it is passed directly to a parameter of an `inline` function, whose body is expanded in place. `inline` is declared, so it is already in the ABI and nothing is inferred across files. The cost is one allocation per such variable each time its scope is entered. The six programs allocate none: their captured variables are all delegates.

`inline` also gives `return` its Kotlin meaning. Today a `return` inside a lambda leaves the lambda, so `xs.forEach { if (it > 1) return }` silently keeps looping where Kotlin leaves the function.

### 4. Cycles

Idiomatic Compose code creates cycles in five shapes:

```kotlin
// a. A coroutine and its owner (feed.kt, chat.kt): ViewModel -> scope -> job -> lambda -> this
init { viewModelScope.launch { repository.incomingMessages().collect { _messages.add(it) } } }
// b. State holding a callback into its holder (MVI states, Circuit's eventSink)
_uiState.value = FeedUiState.Error(message, onRetry = { refresh() })
// c. Parent links
class Comment(val parent: Comment?) { val replies = mutableListOf<Comment>() }
// d. Listeners: ViewModel -> socket -> listener -> ViewModel
socket.addListener { message -> _messages.add(message) }
// e. Navigation (feed.kt): NavController -> graph -> destination lambda -> navController
composable("feed") { FeedScreen(viewModel, onPostClick = { navController.navigate("post/${it.id}") }) }
```

- **(a) Coroutine scopes need neither `weak` nor a collector.** The cycle has an owner with a lifecycle. The view-model store clears the model when its back-stack entry or window goes, which cancels `viewModelScope`; cancellation destroys the suspended frames and releases what they captured. `LaunchedEffect` and `rememberCoroutineScope` end the same way, and a finished coroutine frees itself. The library must cancel from the lifecycle call, never from a destructor, which cannot run while the job holds the model. A hand-made scope that is never cancelled leaks in Prism and keeps running in Kotlin, so a leak report is the right answer.
- **(e) Navigation needs `weak` inside the library only.** Every Navigation Compose app has this cycle. `NavHost` must clear the graph when it leaves the composition; app code is unchanged. A model that keeps the controller adds a cycle through its back-stack entry, which popping the entry breaks.
- **(d) Listeners: the report is acceptable.** Kotlin developers already unregister (`awaitClose`, `onDispose`), because on the JVM a source that outlives the screen leaks too.
- **(b) and (c) need a collector.** No lifecycle breaks them and nothing in the code marks them. `weak` here is Swift's `[weak self]`, exactly the memory-management syntax gate 1 forbids, and (b) leaks one model per visit of a screen.

`weak` plus a report satisfies gate 2 as worded for all five, and the six programs need no `weak` at all. It does not satisfy gate 1 for (b) and (c).

**Recommendation:** build per-type trace glue from the start; the leak report needs it anyway to say which object holds which. Ship the report first, then the between-frames collector (trial deletion from objects whose count fell without reaching zero) before the blind porting test. All-`val` data cannot form a cycle, so only types that reach a `var`, a collection, a state or a function value are candidates. A program without frames, like `calc`, needs the collector triggered by allocation as well.

### 5. Threads and asynchronous code

```kotlin
override suspend fun loadPosts(): List<Post> = withContext(Dispatchers.IO) { delay(800); requests++; … }
}.flowOn(Dispatchers.Default)
```

Under the hypothesis as written there is no shared-memory dispatcher, and the ports delete both (the 3 lines). A block that must really leave the thread becomes an isolate, and `requests++` is then a mutable object captured by a background block: a compile error no Kotlin developer has met. It is the rule Kotlin/Native's first memory model imposed, with frozen objects, before JetBrains replaced it. Atomic counts over shared memory would instead make a data race on a collection memory-unsafe, which gate 2 forbids.

**Recommendation:** follow Kotlin/JS and Kotlin/Wasm, where the same source already runs on one thread. `Dispatchers.Default`, `IO` and `Main` are the UI event loop; `withContext` and `flowOn` are accepted and switch nothing; the library's own I/O (network, files, image decoding) is asynchronous inside the runtime and returns values. CPU-heavy work goes through an explicit isolate API that takes and returns immutable values. No line differs, and I/O-bound apps meet no rule.

### 6. Integer overflow

```kotlin
var hash = 7
for (c in name) hash = hash * 31 + c.code      // wraps on purpose
```

Today this ends the program once the name is long enough (`panic: integer overflow in '*'`). Wrapping at 64 bits gives no error but other numbers than Kotlin's: hashes, colours, persisted ids.

**Recommendation:** Kotlin's types. A 32-bit `Int` and a 64-bit `Long`, both wrapping, and `Float`, which Compose's signatures use everywhere. There is no check per operation, and 12 differing lines disappear.

### 7. Destruction

Kotlin has no destructors. Its programs release things with `use { }`, `onDispose`, `onCleared` and `awaitClose`, and none of the six wants more. A destructor in app code adds hazards without removing a line: it never runs in the unsubscription case (shape d, where the subscription holds the object), and it can store `this`. Freeing itself must not surprise either:

```kotlin
class Node(val value: Int, val next: Node?)    // a million nodes, then: head = null
```

Recursive drop glue runs out of stack. Today's binary builds the same chain with `Heap` and ends with `panic: stack overflow` when it is dropped, on a program that is correct in Kotlin.

**Recommendation:** freeing is iterative: objects whose count reaches zero go on a queue that the runtime drains, and a collection finishes its change before any removed element is torn down. The destruction hook is library-only, for native resources (files, images, compositions), and runs once. App code uses Kotlin's lifecycle APIs. This narrows item 6 of the hypothesis.

### 8. How much analysis

The samples show where counts would be paid:

- Models, items and lambdas go down three to five composable calls. Borrowed parameters make that free, and the composition takes a share only when it stores a changed argument.
- `evaluate(expr.left, variables)` passes a `val` property of a borrowed object, which nothing can reassign under the callee. Lending it means the evaluator counts nothing.
- `Expr.Binary('+', left, term())` is the last use of `left`: a move.

**Recommendation:** those three (borrowed parameters, borrows of `val` paths, last-use moves), all local; no loop hoisting or uniqueness analysis until a profile asks. Lambdas built in composables should be memoized by their captures, as strong skipping does, so a recomposition whose captures are unchanged allocates nothing.

### 9. Equality and skipping

| Parameter in the samples | Compose on the JVM (strong skipping) | Hypothesis |
|---|---|---|
| `Message`, `Post`, `SettingsUiState` (all-`val`, stable) | `==` | `==` |
| `TodoItem`, the view models | identity | identity |
| `List<Post>` | unstable: `===` | identity |
| `{ viewModel.toggle(todo) }`, `viewModel::add` | memoized by captures; references define `equals` | code and captures |
| `FeedUiState.Success(posts: List<Post>, …)` | unstable because of its list: `===` | a value: `==` |

The recompositions are the same except for the last row, where Prism also skips when an equal copy arrives. It never recomposes more than the JVM. `==` must try identity first on shared fields, or an unchanged state of 10,000 posts costs a deep comparison per pass. Two traps are Compose's own and port unchanged: a getter that builds a new list (`visibleTodos`) defeats skipping, and a plain `var` property never redraws.

**Recommendation:** Kotlin's `==` (structural for data classes, identity for classes, a user's `equals` honoured) and Compose's skipping as in the table. `===` on an all-`val` data class means `==`, since nothing else can tell two equal ones apart.

### 10. Interfaces and dynamic dispatch

Five of the six programs need them: `PostsRepository` and its fake, the sealed `Expr` and `FeedUiState`, `: ViewModel()`, `: Exception(message)`, and `List` over `SnapshotStateList`. Interfaces alone would still change every `class X : ViewModel()` line.

**Recommendation:** Kotlin's class model: interfaces with default methods, single inheritance from abstract or open classes, sealed hierarchies with exhaustive `when`. Dispatch goes through the type descriptor that the object header already has. Tables are emitted per class, linear in program size, with no whole-program devirtualization.

### 11. Errors

```kotlin
onClick = { viewModel.remove(viewModel.todos[selectedIndex]) }   // a stale index
```

Kotlin throws `IndexOutOfBoundsException`: on Android the process ends, and Compose Desktop's default handler shows a dialog and closes the window. Today's Prism prints `panic: list index 3 out of range for size 1` and exits with status 101. Checked errors or result types would be a rule, a mark at every call.

**Recommendation:** Kotlin's unchecked exceptions, caught at the toolkit's boundaries.

- The handler unwinds and releases its locals. The event dispatcher reports the exception with its stack (an overlay in development mode), and the app continues with whatever the handler changed before it threw. An app may install a handler that ends the process instead.
- An exception in a composable abandons the pass, keeps the previous tree and leaves the scope invalid.
- Exceptions are needed regardless: `calc.kt` throws and catches in five places, `feed.kt` catches `IOException`, and coroutine cancellation is an exception.
- To stay out of the ABI hash, every function uses one convention (an error flag beside the result), so a body that starts throwing changes nothing downstream. Never infer "cannot throw" across files. The cost is a branch per call, and cleanup code only in frames that own counts.

### 12. The migration, seen from user code

The pairs and `line-diff.py` can gate the migration from its first stage: put the `.kt` beside each reference app and fail CI above the threshold. The probes that fail to compile today (a shared model, a field read, a stored capture, a removal in a loop) become run fixtures that assert Kotlin's output. Toolkit signatures change last (`&() -> Unit` to `() -> Unit`, `todo: &Todo` to `todo: Todo`), once classes and shared lambdas exist.

## 3. Verdict

**The hypothesis reaches gate 1 for these six programs; today's surface syntax does not.** As written, five of the six pairs exceed 10% (12.3% overall). The memory model accounts for 3 of the 116 differing lines, and no port needs memory-management syntax or would meet a compile error about owners, borrows, moves or lifetimes. With Kotlin's spelling accepted for `@Composable`, `Boolean`, `Float` and `Long`, `++` and `const`, every pair is under 5% (2.0% overall), provided the script skips imports and the formatter respects trailing commas.

What must change in the hypothesis:

1. **Cycles (item 7).** `weak` is a library tool, not the answer for app code. Build trace glue and the leak report first, plan the collector, and require libraries to break their own cycles when a lifecycle ends.
2. **Threads (item 8).** Keep isolates as an explicit API, and make Kotlin's dispatchers the single-threaded event loop, as Kotlin/Wasm does.
3. **Destruction (item 6).** Library-only hooks, and iterative freeing.
4. **Values (item 2).** State that the visible rule is Kotlin's: any `var` makes a shared object. Drop mutable value types from app code.
5. **Collections (item 3).** Add that `List` is an interface over the same object, and that iteration fails fast with Kotlin's exception.
6. **Additions.** Exceptions as the error model, caught at the dispatcher; Kotlin's `Int`, `Long` and `Float`; `inline` as the declared way a lambda runs in place; skipping that compares values with `==` and memoizes lambdas.

Three places a Kotlin developer would still be surprised:

1. **Background work.** `withContext(Dispatchers.Default) { sortHugeList() }` blocks frames, and a block sent to an isolate cannot touch a model.
2. **Cyclic garbage.** Until the collector exists, natural code (shapes b and c) is reported as a leak whose only fix is `weak`. With it, such objects are freed between frames rather than at their last reference.
3. **Identity of immutable data.** `===` on two equal all-`val` data values is true, and an equal copy of a state skips where the JVM would recompose.

Outside the memory model, two more will be met first: declarations are private to their file by default, and the JVM library (`System`, `java.*`) is absent.
