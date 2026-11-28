# Prism for Kotlin Developers

> **This guide describes the target language** (the design in [`../design/surface.md`](../design/surface.md), 2026-11-14), not what today's compiler accepts.

Prism is Kotlin's language with Jetpack Compose's toolkit, compiled to native code. Write the Kotlin you would write for Compose Desktop: classes, data classes, sealed interfaces, generics, null safety and smart casts, lambdas, extensions, delegates (`by remember { mutableStateOf(0) }`), exceptions, coroutines and flows. Compose's functions have the same names, parameters and defaults. What differs is how a file names what it uses: a Prism file imports files, by path (below).

This page lists only what differs.

## Files and commands

- Source files end in `.prism`; a `.kt` file that follows this page is accepted too. There is no Gradle and no build file.
- A file's folder must match its package: `package app.ui` lives in `…/app/ui/`. The folder that contains `app` is the project; nothing marks it.
- `prism run app/Main.prism` runs that file's `main`. `prism check <path>` reports errors. `prism fmt <path>` formats in Kotlin's style and keeps your line breaks.
- A file imports the files it uses, one name each: a library file by its path (`import /prism/compose/material3/button`), a file of the project by its path from the project folder (`import /app/ui/theme`), a file of the same folder by its name (`import model`). Files of one folder can share a line, one name per file: `import /prism/compose/material3/{button, text}`. The library's files are named after Compose's own source files, one component each. A file sees nothing it does not import: not another file of its folder, and not `println` (`import /prism/core`). Only the built-in types and their members need no import (`Int`, `String`, `List`, `xs.size`). When a name is missing, the error gives the import line to add, and `prism fmt` keeps the lines sorted. There is no `import a.b.C`, no `*` and no `as`.

```kotlin
import /prism/compose/layout/column
import /prism/compose/layout/padding
import /prism/compose/material3/button
import /prism/compose/material3/text
import /prism/compose/runtime/remember
import /prism/compose/runtime/state
import /prism/compose/ui/dp
import /prism/compose/ui/modifier
import model
```

```kotlin
fun main() = application {
    Window(onCloseRequest = ::exitApplication, title = "Todo") {
        MaterialTheme { TodoScreen() }
    }
}
```

## 1. Write the type of what other files use

Inside one file, types are inferred as in Kotlin. A function or property that **another file** uses must have its type in its declaration:

```kotlin
val Purple80: Color = Color(0xFFD0BCFF)              // not: val Purple80 = Color(…)

class TodoItem(val title: String) {
    var done: Boolean by mutableStateOf(false)       // not: var done by mutableStateOf(false)
}

fun refresh(): Job = viewModelScope.launch { load() }   // not: fun refresh() = …
```

You need no type for a function with a block body (it returns `Unit`), a property initialized with a literal (`val retries = 3`), an `override`, anything `private` or unmarked at top level, or a member used only in its own file. If you forget one, the error gives the text to write.

## 2. No JVM and no Android

`java.*`, `javax.*`, `android.*` and `System.*` do not exist. Use Kotlin's own library.

| Instead of | Write |
|---|---|
| `System.currentTimeMillis()` | `Clock.System.now().toEpochMilliseconds()` from `kotlin.time` |
| `java.io.IOException`, `java.io.File` | `kotlinx.io.IOException`, `kotlinx.io.files` |
| `java.util.Random` | `kotlin.random.Random` |
| `Thread`, `synchronized`, `@Volatile`, atomics | plain code (see section 3) |
| `R.string.title`, `stringResource(…)` | a string in code |
| Coil's `AsyncImage` | `prism.compose.image.AsyncImage`, with the same parameters |

`String.format` accepts `%d`, `%s`, `%f` and widths. The only Kotlin libraries are the bundled ones: the standard library, coroutines, Compose, lifecycle's `ViewModel` and navigation. For anything else, use a Rust crate (section 7).

## 3. One thread

All your code runs on the UI thread. `Dispatchers.Default`, `IO` and `Main` are the same loop, so `withContext(Dispatchers.IO) { … }` and `flowOn(…)` switch nothing: leave them in. `delay` and the library's network, file and image calls suspend without blocking. A long computation does block frames: split it with `yield()`.

## 4. No reflection and no code generators

- No `::class.java`, and no listing of members or annotations. `Foo::class` is only a key with a `simpleName`. Function references (`::exitApplication`, `viewModel::add`, `Post::id`) work as in Kotlin.
- No kapt, KSP, Hilt, Room or Parcelize. Pass dependencies to constructors.
- Annotations such as `@OptIn`, `@Stable`, `@Immutable`, `@Preview`, `@JvmInline` and `@Suppress` are accepted and ignored. Leave them in.
- A delegate's `KProperty<*>` has `name` and nothing else.

## 5. Classes

- **A class is Kotlin's.** `class Todo(val id: Int, var title: String, done: Boolean = false) { ... }` with properties, initializers, `init` blocks, member functions, getters and setters, `private set`, nested classes. An object is shared by every variable, property, list and lambda that holds it, and `==` calls `equals`, which is identity unless the class overrides it.
- **Write the type of a member another file uses.** `val items = mutableStateListOf<Todo>()` is fine inside its file; another file reading `model.items` asks for `val items: SnapshotStateList<Todo> = ...`, and the error quotes that line. A literal's type counts as written (`var count = 0`).
- **A string is Kotlin's.** One immutable object shared by every variable, property, list, lambda and composable that holds it: `val t = todo.title`, `listOf(s, s)`, `Text(todo.title)` and `val a: Any = s` need no `.clone()`. Its length and indices count UTF-16 units, `s[i]` is a unit, and `==`, `compareTo` and `hashCode()` are Kotlin's. `===` on two values typed `String` is an error that says to write `==`: a string has no identity Prism lets code test. Kotlin's members (`length`, `compareTo`, `hashCode`, `toString`) need no import; the rest of `kotlin.text` is imported by family, one line each: `import /prism/text/substring` (`substring`, `take`, `drop`), `index_of`, `starts_with`, `substring_before`, `trim`, `is_blank`, `case`, `replace`, `pad` (`repeat`, `padStart`), `get_or_null` (`first`, `lastIndex`, `indices`), `to_number` and `char` (`isWhitespace`). A missing one is an error that names its file. Not yet: `split` and `lines`, `StringBuilder`, `format` and `Regex`, and `isNullOrEmpty()`.
- **Lists in an object, until they are objects themselves.** Read them in place (`for (x in model.items)`); to take one out, write `.clone()`, and declare a list that changes as a `var` property. The compiler says so where it matters.
- **Inheritance is Kotlin's.** `open` and `abstract` classes, `interface` with default methods, `override`, `final override`, `protected`, `super.f()` and `super<I>.f()`, and the members of `Any` (`equals`, `hashCode`, `toString`) overridden like any other. An override called while the superclass is constructed sees the subclass's properties unset, as in Kotlin: a number reads 0, an object property throws `UninitializedPropertyAccessException`.
- **`is`, `as` and smart casts work on objects.** `if (s is Circle) s.radius`, `x as Named`, `x as? Shape`, through `&&`, `return` and casts, as in Kotlin. An `open` property, an `override` that is still open, and a property of an interface are not smart cast, since a subclass may give them a getter: read the property into a `val` first.
- **Object expressions and `fun interface` are Kotlin's.** `object : Listener { override fun onClick() { ... } }`, `object { val x = 1 }`, `fun interface Transform { fun apply(n: Int): Int }` with `Transform { it + 1 }`, `Transform(f)` and a lambda passed where a `Transform` is expected. An object keeps what its members use as a lambda that is stored keeps it: an object is shared, a number copied. It cannot capture a `var` local yet, since it would not see later writes: hold the value in an object (`class Counter { var n = 0 }`) and capture that. An object that the object it captures holds (a listener stored in its button) is a cycle, which `--check-allocations` reports until the collector of cycles lands.
- **A model is a `data class`.** `data class Todo(val id: Int, val title: String, val done: Boolean = false)` has Kotlin's `equals`, `hashCode()`, `toString()` (`Todo(id=1, title=a, done=false)`), `copy(done = true)` and `component1()`..., to the character and the hash, from another file too; `val (id, title) = todo`, `for ((author, n) in counts)` and `{ (author, n) -> }` destructure it, with `_` and written types. It is an object, shared like any. Two differences: `===` on a data class whose properties are all `val` is an error that says to write `==` (such a value may later be stored inline; through `Any` or a type parameter `===` is identity), and a property's type must be one an `Any` can hold or a `Copy` struct: a `List` property waits for the collections to become objects, and a function type for shared function values; until then hold them in a class. A composable whose parameter is a class keeps it and skips when the same object comes again, or, for a data class of `val`s, an equal one, as Compose does. `struct` and the `enum` with payloads are Prism's earlier forms, kept for old code: write `data class`, `enum class` and `sealed interface`.
- **An alternative is an `enum class`.** `enum class TodoFilter(val label: String) { All("All"), Active("Active"), Done("Done"); fun shows(item: TodoItem): Boolean = when (this) { All -> true; Active -> !item.done; Done -> item.done } }` has Kotlin's `name`, `ordinal`, `toString()`, `compareTo` and `<`, `entries`, `valueOf` (an unknown name reports Kotlin's `IllegalArgumentException: No enum constant ...`), `==` and `===`, and a `when` over it must name every entry, as a statement too. An entry is its ordinal, and in an `Any`, a list, a map key or a type parameter it takes no allocation; the entries' properties are made together on the first read of one. One difference: an entry's `hashCode()` is the hash of its qualified name (`"app.TodoFilter.All".hashCode()`), the same in every run, where the JVM's is its identity, different in each, so no Kotlin program can depend on its value. Not yet: entries with bodies, an enum class implementing an interface, a nested enum class, a property of the class's body without a written type, and a body property's initializer reading `name`, `ordinal` or a member; each is an error that says what to write instead.
- **Objects are Kotlin's.** `object Registry { ... }`, `data object Loading : UiState` (its text is `Loading`, its hash that of `"app.UiState.Loading"`), and `companion object` (`Todo.create(1)`, `Todo.MAX`, and `Modifier` as a value for `modifier: Modifier = Modifier`). An object is made on its first use; its members are read in place. Two differences: a plain object prints as every class does (`main::Registry@1f2e`), and one whose initializer threw is made again at its next use, where the JVM fails with `NoClassDefFoundError`; reading an object during its own initialization (two objects whose initializers read each other) is an error that names it, where the JVM reads a field not set yet.
- **Sealed types and `when` are Kotlin's.** `sealed interface FeedUiState { data object Loading : FeedUiState; data class Success(...) : FeedUiState }`, and a `when` with `is`, `!is`, `in` and `!in` conditions, objects and values, several per branch, guards (`is Success if state.isRefreshing ->`), smart casts in the branch, `when (val s = ...)`, and Kotlin's exhaustiveness: a `when` over a sealed type or an enum class must cover it, as a statement too, and the error names what is missing (`is Expr.Call`, `Color.Blue`). Declare a sealed type's subtypes in its file. A `when` over a `Boolean` used as a statement need not cover both values.
- **Not yet.** `by`, `typealias` (write the type it stands for), and a destructuring lambda parameter with a written type (`{ (a, b): Pair<Int, Int> -> }`: write the entries' types, `{ (a: Int, b: Int) -> }`). A data class that holds itself through a `var` and is printed, hashed or compared ends the program with `stack overflow`, as an overflow inside glue does, where the JVM throws a `StackOverflowError` a handler could catch. Under `--watch`, adding or removing an override, a supertype or an open member, or changing an enum class's entries, runs `main` again; editing a body or an entry's arguments does not.
- **Overloads and secondary constructors** are Kotlin's: members of one name chosen by their arguments (a member that accepts the call before any extension), `constructor(...) : this(...)` and, without a primary constructor, `: super(...)`. Not yet: a class inheriting `f(Int)` from one supertype and `f(String)` from another that each declare `f` once, or `f(Int)` from one that overloads `f` and from one that does not (`E4046`, "not supported yet": declare the same overloads in both, or rename one), an extension declared on a superclass called on a subclass's value, and `return` in a constructor body. An `override` needs the import of the file that declares what it overrides (`E4014` names it).
- **Not supported.** Class delegation (`class A(b: B) : I by b`): write the forwarding methods. A named class inside a function: declare it `private` in the file. Also `contract { }`, `provideDelegate` and `expect`/`actual`.

## 6. Generics

- When the compiler asks for a type argument, write it: `buildList<String> { … }`, `emptyList<Post>()`. It asks more often than Kotlin for an argument of an overloaded function, when the overloads give that argument different types.
- `out` and `in` are for declarations (`interface Source<out T>`). At a use (`MutableList<out T>`), add a type parameter or write `*`. `@UnsafeVariance` is honoured on a whole declared type (`element: @UnsafeVariance E`), not on a part of one (`Box<@UnsafeVariance E>`).
- Generic classes and interfaces are Kotlin's (`class Box<T>(var value: T)`, `interface Source<out T>`, `Box<*>`, bounds such as `<T : Comparable<T>>`, object expressions and lambdas implementing `Comparator<Money>`), compiled once, so a type argument is something an `Any` holds: a number, a `Boolean`, a `Char`, a `String`, a class, an interface or the nullable of one. A struct, a list, a function type or `Unit` is not one yet: write a class or a `fun interface`.
- In a member's declared types, a class's type parameter stands as itself, nullable, or inside another class or interface type: `class Button<T>(val onClick: (T) -> Unit)`, a `List<T>` property and a `vararg` parameter of `T` are not supported yet; declare an extension function, or take a `fun interface` over `T`.
- A generic function whose body alone gives an unbounded `T` to a class asks for `<T : Any?>`, which is valid Kotlin.
- A test checks a class's arguments only when they are `*` or implied by the operand (`x is Box<*>`; `s is Cell<Int>` for `s: Source<Int>`); a cast checks the class only, and a wrong argument fails at the read.
- Type parameters on member functions (`fun <R> map(...)` inside a class) and `where` clauses are not supported yet: declare an extension function.
- A property declared with a class's type parameter cannot be overridden at a concrete type yet (`override val value: Int` over `open val value: T`): give the value through the superclass's constructor, or override an open function that returns it.
- A lambda converted to a generic `fun interface` takes its type arguments from what is written (`Comparator<Int> { a, b -> a - b }`), the expected type, or its own parameter types (`Comparator { a: Int, b: Int -> a - b }`); Kotlin also infers them from the lambda's body.
- Read before it is set, a property of type `T` is null in the class's own code, as in Kotlin; where it meets a non-null type outside, the program stops with a class cast error where Kotlin throws a `NullPointerException`, there or later.
- Numbers and strings are not `Comparable` yet (`<` compares them directly; a function bounded by `Comparable<T>` takes classes), and `Comparator<in T>` accepts an assignment Kotlin's invariant one rejects (a `Comparator<Any>` as a `Comparator<String>`). `compareTo` and `contains` may be members, and an override of an operator member is an operator, as in Kotlin.
- A `Long` or `Double` given to a member declared with a type parameter is boxed, also on a direct call of an override written at `Long`: a cost, not a difference in what runs.

## 7. Using a Rust crate

> For what today's compiler already supports — exporting functions over numbers, `Boolean` and `String`, `&str` lending, `prism bindings`, panics and `--watch` restarts — see [Calling Rust from Prism](calling-rust.md).

A folder with a `Cargo.toml` is a package named after the folder. Mark what the app uses with `#[prism::export]` and import the folder like a file (`import core`); `prism run` builds the crate.

```rust
// core/src/lib.rs
#[prism::export]
impl TodoStore {
    pub fn open(path: &str) -> Result<TodoStore, StoreError> { … }
}
```

```kotlin
import core

val store = TodoStore.open("todos.db")     // throws StoreError
```

`prism bindings core` prints what you see: a struct as a data class, an enum as an enum or sealed class, a trait as an interface, `Option<T>` as `T?`, `Vec<T>` as `List<T>`, a closure as a lambda, `async fn` as `suspend fun`, a `Stream` as a `Flow`. A Rust function runs on the UI thread unless it is exported with `#[prism::export(background)]`, which makes it a `suspend fun`. Use a crates.io crate through a crate of your own.

## 8. Numbers

`Byte`, `Short`, `Int`, `Long`, `Float` and `Double` compute, convert, wrap and print as in Kotlin. What is missing or differs today:

- **Not yet:** unsigned types (`UInt`, `1u`), the companion constants (`Int.MAX_VALUE`: write the number), `LongRange` and `CharRange`, `downTo` and `step` (a `for` runs over an `Int` range, `a..b` or `a..<b`), and `c += 1` or `c++` on a `Char` (write `c = c + 1`).
- **Rejected where Kotlin accepts:** a bit function of literals given to a `Long` (`val m: Long = 1 shl 40`): write `1L shl 40`, which is what you meant, since Kotlin computes `1 shl 40` in `Int` (256).
- **Accepted where Kotlin 2 rejects:** an integer literal compared with a `Long` (`x == 0`), the literal `-9223372036854775808`, and a call `f(3)` between `f(Short)` and `f(Long)`, which takes the `Long`.
- **`==` of structures and lists compares `Float` and `Double` parts as numbers**, so NaN differs from itself and `0.0` equals `-0.0` inside a `List<Double>` (`contains`, `indexOf`) or a struct, where Kotlin's `equals` says the opposite. A data class compares them as Kotlin does, and through `Any` the two languages agree.

## 9. Run-time errors

A run-time error (a division by zero, an index out of range, a failed `as`, a stack overflow, a property read before it is initialized, a state written during composition) is raised like a Kotlin exception: it leaves every function between the error and the nearest boundary, and each one releases what it held, as a `return` would. Nothing in your code catches it yet: `throw`, `try`, `catch`, `finally` and the exception classes come with the next language packet. The boundaries are:

- **`main`.** The error is reported as `panic: <message>` and `  at <file>:<line>:<column>`, and the program ends with status 101.
- **An event handler, a composable, a side effect or a measure policy under `runApp`.** The error is reported the same way, with a third line naming where it was caught (`  uncaught in an event handler`, `a composable`, `a side effect`, `a measurement`), and the app keeps running. What the handler did before the error stays done. A composable that raised keeps what it showed before, and is recomposed when a state it read changes. When the app's `main` returns, the run exits with status 101, so a scripted headless run still fails.

Some errors still end the program where they happen, with the same report and status 101 and no cleanup: one escaping a drop hook, a clone hook, an `equals` operator, or an override of `equals`, `hashCode` or `toString` that the runtime calls (comparing lists, printing an `Any`); a stack overflow inside such code or while the frames of an earlier overflow are released; running out of memory; a misuse of the composition protocol; and internal errors. Under `--watch`, a run that ends with an error waits for the next change.

## The same as Kotlin, in case you wonder

- `Int` has 32 bits and wraps; `Long`, `Float` and `Double` exist, with `1L` and `1f`.
- A top-level declaration is private to its file unless you mark it: `internal` for the whole project, `public` across packages. A class's members are as visible as the class, as in Kotlin.
- Smart casts follow Kotlin's rules, and also reach a `val` property of a class of another module. Three cases ask for a second test or a `val` where Kotlin does not: a `var` that a lambda assigns is never smart cast, even before the lambda is created; what a `do`/`while` body learns does not hold after the loop; and `x == y` with a non-null `y` does not make `x` non-null. A smart cast that cannot be made is reported where the variable is read as non-null, which includes `val t = s`: `t` takes the non-null type.
- Functions, extensions and constructors overload on their parameter types, and the most specific one is called, as in Kotlin; a lambda's parameters may write their types (`{ x: Int -> x + 1 }`).
- Strings, generics and constructors behave as in Kotlin, except that a property read before it is initialized throws `UninitializedPropertyAccessException` where Kotlin would give `null`.
- `==` compares contents and `===` identity, except that `===` is an error on a value typed `String` or a data class whose properties are all `val`: write `==`.
- Errors are Kotlin's exceptions. One that nothing catches in an event handler or a composable is reported, and the app keeps running (section 9).
- There are no finalizers: close resources with `use { }`, `onDispose` and `onCleared`.
- State is Compose's: `State<T>`, `MutableState<T>` and `mutableStateOf` with its three mutation policies, and `SnapshotStateList<T>` as a `MutableList<T>`. A state is an object: `remember`, a lambda and a class share it, and a composable takes `State<Int>`. Without snapshots, a write or a change of a state list during composition is an error (`state written during composition`), a policy passed as an argument names its type (`neverEqualPolicy<Int>()`), and `derivedStateOf`, the primitive states and `SnapshotStateMap` are not there yet.

## Porting a Kotlin file

1. Copy each `.kt` file to a `.prism` file in the folder of its package.
2. Rewrite the imports. A Prism file imports the files it uses, by path: `import /prism/compose/material3/button` for a library file, `import model` for a file beside it, and `import /prism/compose/material3/{button, text}` for several files of one folder. Nothing is visible without an import, not even another file of the same folder, and there are no default imports (`import /prism/core` for `println`).
3. Run `prism check`. Add the types it asks for (section 1), and move sealed subclasses into their parent's file (section 5).
4. Run `prism run` on the file that has `main`.
