# Prism for Kotlin Developers

> **This guide describes the target language** (the design in [`../design/surface.md`](../design/surface.md), 2026-11-14), not what today's compiler accepts.

Prism is Kotlin's language with Jetpack Compose's toolkit, compiled to native code. Write the Kotlin you would write for Compose Desktop: classes, data classes, sealed interfaces, generics, null safety and smart casts, lambdas, extensions, delegates (`by remember { mutableStateOf(0) }`), coroutines and flows. Compose's functions have the same names, parameters and defaults, and the same imports (`androidx.compose.…`, `androidx.lifecycle.…`, `kotlinx.coroutines.…`).

This page lists only what differs.

## Files and commands

- Source files end in `.prism`. There is no Gradle and no build file.
- A file's folder must match its package: `package app.ui` lives in `…/app/ui/`. The folder that contains `app` is the project; nothing marks it.
- `prism run app/Main.prism` runs that file's `main`. `prism check <path>` reports errors. `prism fmt <path>` formats in Kotlin's style and keeps your line breaks.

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

You need no type for a function with a block body (it returns `Unit`), a property initialized with a literal (`val retries = 3`), an `override`, anything `private`, or anything used only in its own file. If you forget one, the error at the use tells you the type to write.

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

`String.format` accepts `%d`, `%s`, `%f` and widths. The only libraries are the bundled ones: Kotlin's standard library, coroutines, Compose, lifecycle's `ViewModel` and navigation.

## 3. One thread

All your code runs on the UI thread. `Dispatchers.Default`, `IO` and `Main` are the same loop: `withContext(Dispatchers.IO) { … }` and `flowOn(…)` are accepted and switch nothing, so you can leave them. `delay` and the library's network, file and image calls suspend without blocking. A long computation does block frames: split it with `yield()`.

## 4. No reflection and no code generators

- No `::class.java`, and no listing of members or annotations. `Foo::class` is only a key with a `simpleName`. Function references work as in Kotlin: `::exitApplication`, `viewModel::add`, `Post::id`.
- No kapt, KSP, Hilt, Room or Parcelize. Pass dependencies to constructors.
- Annotations such as `@OptIn`, `@Stable`, `@Immutable`, `@Preview`, `@JvmInline` and `@Suppress` are accepted and ignored. Leave them in.
- In a custom delegate, `property: KProperty<*>` has `name` and nothing else.

## 5. Classes

- **Sealed types.** Declare the subclasses in the same file as the sealed class or interface.
- **Constructors.** While an object is being created, in property initializers and `init` blocks, you may read the properties already initialized and call inherited members such as `viewModelScope`. Until the last property is initialized you may not call the class's own methods, pass `this`, or write a lambda that uses the class's members. So put `init { … }` blocks after the properties, declare a property such as `val results = query.map { search(it) }` last, and write `private val size = computeSize()` as `private val size by lazy { computeSize() }`.
- **Not supported.** Class delegation (`class A(b: B) : I by b`): write the forwarding methods. A named class inside a function: declare it `private` in the file. Also `contract { }`, `provideDelegate` and `expect`/`actual`.

## 6. Generics

- When the compiler asks for a type argument, write it: `buildList<String> { … }`, `emptyList<Post>()`.
- `out` and `in` are for declarations (`interface Source<out T>`). At a use (`MutableList<out T>`), add a type parameter or write `*`.
- A `List<Int>` is not a `List<Any>`; the same holds for the other number types, `Boolean` and `Char`. Convert it: `ints.map<Int, Any> { it }`.

## The same as Kotlin, in case you wonder

- `Int` has 32 bits and wraps; `Long`, `Float` and `Double` exist, with `1L` and `1f`.
- Declarations are public by default. `internal` means the project.
- `==` compares contents and `===` identity. For a data class whose properties are all `val`, `===` gives the same answer as `==`.
- `return` in a lambda follows Kotlin: plain `return` only inside inline functions such as `forEach`, `return@label` elsewhere.
- Errors are Kotlin's exceptions. One that escapes an event handler is reported, and the app keeps running.
- Close resources with `use { }`, `onDispose` and `onCleared`. There are no finalizers.

## Porting a Kotlin file

1. Copy each `.kt` file to a `.prism` file in the folder of its package.
2. Keep the imports. Replace those of `java.*`, `android.*` and third-party libraries (section 2).
3. Run `prism check`. Add the types it asks for (section 1), and reorder subclasses, properties and `init` blocks where it asks (section 5).
4. Run `prism run` on the file that has `main`.
