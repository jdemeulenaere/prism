# Interoperability with Rust and Kotlin

**Status: accepted on 2026-11-14 with one amendment** ([D-008](../decision-log.md)). **Amendment: strings are stored as UTF-8** (surface.md, amendment 2), so a `&str` is lent from any Prism string whose bytes are valid UTF-8, which is every string without a lone surrogate, not only from ASCII text; the "one-byte form is ASCII only" request of sections 2 and 9 is replaced by "a flag for valid UTF-8". Its stage 1 requests are folded into the `object-headers` packet.

**Second amendment (D-013, 2026-11-15): imports name files.** A crate's directory is imported by its path (`import core`, `import /core`), not with Kotlin's `import core.TodoStore` or `import core.*`; the `kotlin-sources` packet (section 8(a), section 10 packet 2) is withdrawn. Read the examples below with that change.

**Designed on 2026-11-14** ([D-006](../decision-log.md), gate 7 of [`north-star.md`](../north-star.md)). Nothing here is implemented. It is designed against the decided [memory model](memory-model.md) and [surface](surface.md); section 9 lists what it asks of the stages still open.

How to read it: claims about other systems carry links, defined at the end. Nothing was measured on Prism. "Cost" means compile-time cost unless it says otherwise.

## The design in brief

1. **A Rust crate in the workspace is a Prism package**, named by its directory. An `import` is the whole declaration of use: no Prism build file, nothing generated in the source tree.
2. **A binding is written once, in Rust.** `#[prism::export]` generates a C shim and a metadata record, and the compiler reads the records from the built library as the package's ABI.
3. **Calls are direct, with no serialization.** Strings are lent; other values are built by the shim as Prism objects.
4. **A Rust value held by Prism is a Prism object**: confined to the UI thread, released deterministically, needing neither `Send` nor `Sync`, free to have `&mut self` methods.
5. **Rust's types say where a callback runs**: in place without `Send`, posted to the UI loop with it.
6. **No unwinding crosses the boundary.** `Result` and panics become Kotlin exceptions; an exception thrown by a Prism callback reaches the Prism caller as itself.
7. **`async fn` is `suspend fun` and a `Stream` is a `Flow`**, polled on the UI loop.
8. **Native, not UniFFI.** One attribute still exports a crate to both, which is also the Kotlin story worth having: one Rust core under a Prism UI and a Kotlin UI.

## Prior art

- **UniFFI.** Scalars cross as C values; strings, records, enums, optionals, sequences and maps are serialized into a `RustBuffer` ([UniFFI lifting]). Objects are `Arc<T>` handles and must be `Send + Sync`, because calls can arrive from any thread ([UniFFI objects]). Every call carries a status struct that receives a serialized `Err`, and panics are caught with `catch_unwind` ([UniFFI calls]). An `async fn` returns a handle that the foreign side polls: "There's no requirement for a Rust event loop" ([UniFFI futures], [UniFFI async]). Foreign code can implement a `Send + Sync` trait ([UniFFI traits]). The macros store metadata as exported `UNIFFI_META_*` symbols that generators read from the built library, and the interface for new generators is declared unstable ([UniFFI metadata]). It puts safety and simplicity before speed ([UniFFI principles]). Taken: metadata in the library, catching everything at the boundary, polled futures. Not taken: buffers, and `Arc` with `Send + Sync` for every object.
- **flutter_rust_bridge** is the closest precedent, a Dart UI over Rust logic, with Dart generated from the Rust source ([frb]). Rust functions run on a thread pool by default and asynchronous ones on a runtime ([frb sync], [frb async]); a `StreamSink<T>` parameter becomes a Dart `Stream` ([frb streams]); a Dart closure reaches Rust as a function returning a future ([frb callbacks]). Taken: Rust is the source; streams and closures are first class. Not taken: the pool by default, which makes every call asynchronous.
- **cxx, swift-bridge and BoltFFI** call directly, without serialization. cxx checks both sides with static assertions ([cxx]) and has no asynchronous functions yet ([cxx async]); swift-bridge lends `&str` as a `RustStr` ([swift-bridge]); BoltFFI passes structs by pointer and reports calls 200 to over 1,000 times faster than UniFFI's, by its own benchmark ([BoltFFI]). Taken: the convention. Not taken: cxx's module declaring both sides. **Diplomat** generates one direction only ([Diplomat]).
- **Crux** keeps a Rust core that does no input or output: a shell in SwiftUI or Compose sends events, performs the effects the core returns as data, and reads a view model, over three byte-oriented calls ([Crux], [Crux shell]). An app may adopt that on this boundary; it is not the model here, because it replaces Compose's state with Elm's.
- **Tauri** passes JSON to commands; synchronous ones run on the main thread, asynchronous ones on the runtime ([Tauri]). Lesson: state where a synchronous function runs.
- **Kotlin/Native** imports C through `cinterop`, with `StableRef` for objects ([K/N C interop]), and exports a C header that is a table of function pointers, with dispose functions for what C holds ([K/N libraries]). Taken: a function table as the runtime's face.
- **JNI** gives each thread its own `JNIEnv` and makes native threads attach ([JNI design], [JNI invocation]). UniFFI's Kotlin bindings go through JNA, which attaches a calling Rust thread on every call, heavy by its own documentation ([UniFFI Gradle]).
- **Dart's `NativeCallable.listener`** can be called from any thread, posts its arguments to its isolate, and returns nothing ([Dart listener]): the model for posted callbacks.
- **Compose over a Rust core** ships today: Element X Android is Compose over the Matrix Rust SDK ([Element X]), and Gobley packages UniFFI for Kotlin Multiplatform ([Gobley]).

## 1. The developer's view

### A crate is a package

```
todos/
  ui/Main.prism      package ui
  core/Cargo.toml    a Rust package: Prism sees the package `core`
  core/src/lib.rs
```

`prism run ui/Main.prism` finds the root from the entry file as today. `import core.TodoStore` resolves to a directory, and a directory with a `Cargo.toml` is a Rust package. Its Cargo name is irrelevant, and every exported item of the crate, whatever its Rust module, is in the one package. A crates.io crate is used through a workspace crate that depends on it. The zero-marker invariant holds: the `Cargo.toml` is Rust's file, and Prism adds none.

### The Rust side

```rust
// core/src/lib.rs
use prism::export;

#[export]
#[derive(Clone)]
pub struct Todo { pub id: i64, pub title: String, pub done: bool }

#[export]
pub enum Filter { All, Active, Done }

#[export]
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("no todo {id}")]
    NotFound { id: i64 },
    #[error("cannot save: {0}")]
    Io(String),
}

pub struct TodoStore { /* a SQLite connection in a RefCell, a watch channel */ }

#[export]
impl TodoStore {
    pub fn open(path: &str) -> Result<TodoStore, StoreError> { … }
    pub fn todos(&self, filter: Filter) -> Vec<Todo> { … }
    pub fn add(&self, title: &str) -> Result<Todo, StoreError> { … }
    pub fn toggle(&self, id: i64) -> Result<(), StoreError> { … }
    /// Every new list.
    pub fn changes(&self) -> impl Stream<Item = Vec<Todo>> { … }
    /// Uploads on tokio's threads, which call `on_progress`.
    pub async fn sync(&self, on_progress: impl Fn(f32) + Send + 'static) -> Result<i32, StoreError> { … }
    pub fn set_clock(&self, clock: Box<dyn Clock>) { … }
}

#[export]
pub trait Clock { fn now_millis(&self) -> i64; }
```

### What Prism sees

Nobody writes this; `prism bindings core` prints it.

```kotlin
package core

data class Todo(val id: Long, val title: String, val done: Boolean)
enum class Filter { All, Active, Done }
sealed class StoreError : Exception() {
    class NotFound(val id: Long) : StoreError()
    class Io(val value: String) : StoreError()
}
class TodoStore {
    companion object { fun open(path: String): TodoStore }
    fun todos(filter: Filter): List<Todo>
    fun add(title: String): Todo
    fun toggle(id: Long)
    fun changes(): Flow<List<Todo>>
    suspend fun sync(onProgress: (Float) -> Unit): Int
    fun setClock(clock: Clock)
}
interface Clock { fun nowMillis(): Long }
```

The rules:

| Rust | Prism |
|---|---|
| `fn` | a top-level function; `snake_case` becomes `camelCase` |
| a struct with public fields | a data class of `val` properties |
| an enum without data; an enum with data | an enum class; a sealed class whose variants keep their names |
| a type with an exported `impl` | a class; `new` is its constructor, other associated functions are companion functions |
| `&self`, `&mut self` | a method; `self` by value is rejected, since Prism shares objects |
| `Result<T, E>` | returns `T`, throws `E`; an enum used as `E` extends `Exception`, with `Display` as its message |
| `Option<T>`, `Vec<T>`, `HashMap<K, V>`, `HashSet<T>` | `T?`, `List<T>`, `Map<K, V>`, `Set<T>` |
| `Vec<u8>`, `&[u8]` | `ByteString` |
| `impl Fn(A) -> R`, `Box<dyn Fn(A) -> R>` | `(A) -> R` |
| an exported trait; `Box<dyn Trait>` | an interface; any object implementing it |
| `async fn`; `impl Stream<Item = T>` | `suspend fun`; `Flow<T>` |

Integers map by width (`i32` is `Int`, `i64` and `usize` are `Long`); unsigned types wait for Kotlin's, and `char` is rejected because a Kotlin `Char` is a UTF-16 unit. Any other type is an error at the attribute, in cargo's output.

### The Prism side

```kotlin
// ui/Main.prism
package ui

import core.*   // and the Compose imports

@Composable
fun TodoScreen(store: TodoStore) {
    val todos by remember { store.changes() }.collectAsState(initial = store.todos(Filter.All))
    var draft by remember { mutableStateOf("") }
    var message by remember { mutableStateOf<String?>(null) }
    var progress by remember { mutableStateOf(0f) }
    val scope = rememberCoroutineScope()

    Column {
        Row {
            TextField(value = draft, onValueChange = { draft = it })
            Button(onClick = {
                try {
                    store.add(draft)
                    draft = ""
                } catch (e: StoreError) {
                    message = e.message
                }
            }) { Text("Add") }
            Button(onClick = {
                scope.launch { message = "Synced ${store.sync { progress = it }} items" }
            }) { Text("Sync") }
        }
        LazyColumn {
            items(todos, key = { it.id }) { todo ->
                TodoRow(todo, onToggle = { store.toggle(todo.id) })
            }
        }
    }
}

fun main() = application {
    val store = remember { TodoStore.open("todos.db") }
    Window(onCloseRequest = ::exitApplication, title = "Todos") { TodoScreen(store) }
}
```

All of it is Kotlin a Compose developer already writes:

- **A lambda** goes where Rust takes a closure. `sync`'s callback is `Send`, so tokio's threads may call it; each call runs later on the UI thread, which is why `progress = it` is safe.
- **An interface** is implemented as usual: `store.setClock(object : Clock { override fun nowMillis() = testTime })`.
- **An `async fn`** is called in a coroutine. Cancelling the coroutine drops the Rust future, which is Rust's cancellation.
- **A stream** is a cold `Flow`: each `collect` calls the Rust function and polls its stream, and `collectAsState` puts the values in Compose state.
- **A Rust error** is caught by type; a panic is a `RustPanicException`.

One rule of Rust's shows through. While a `&mut self` method runs, or an `async fn` taking `&self` is pending, the object is borrowed, and a conflicting call throws `IllegalStateException`. So a listener receives the new value instead of reading it back, and a type with asynchronous methods keeps to `&self`, as `TodoStore` does.

### Rust hosts Prism

Cargo drives, and the Prism root is a directory of the binary's package:

```rust
// app/build.rs
fn main() {
    prism_build::Build::new("prism")                       // the root: prism/ui/Main.prism
        .rust_package("core", todo_core::PRISM_BINDINGS)   // its binding record
        .compile();
}

// app/src/main.rs
#[prism::import(package = "ui")]
extern "Prism" {
    fn todo_window(store: TodoStore);
    fn show_banner(text: &str);
}

fn main() {
    let app = prism::App::new(prism::embedded!());
    let ui = app.handle();
    std::thread::spawn(move || {
        wait_for_update();
        ui.post(|| show_banner("An update is ready"));
    });
    app.run(|| todo_window(TodoStore::open("todos.db").expect("the store opens")));
}
```

`todo_window` and `show_banner` are ordinary top-level Prism functions (`fun todoWindow(store: TodoStore)` calls `application { … }`). `prism-build` checks each import against the Prism file's ABI and fails the cargo build when they differ. `run` starts the Prism thread and runs its closure there. An import may be called only on that thread (elsewhere it panics); `handle().post` reaches it from any thread. In a debug build the binary carries the JIT and Prism code hot-reloads under `cargo run`; a release build links ahead-of-time code.

## 2. The mechanism

### Where bindings come from

**Decision: the Rust attribute is the only source.** For each item `#[prism::export]` emits:

- a shim, `unsafe extern "C" fn`, that converts the arguments, calls the item inside `catch_unwind`, and converts the result;
- a metadata record, a static byte string in a `prism_meta` section. It is assembled by constant evaluation from trait constants, so type aliases and paths are resolved by `rustc`, never by the macro. It holds the item's Prism name and signature, the shim's symbol, and for a type its size, its alignment and each field's `offset_of!`, as `rustc` laid it out.

The compiler reads the records from the built library with an object-file reader, without loading it: `prism check` never runs foreign code. The records, sorted and canonical, are the package's **binding record**, its Phase 1 ABI.

Why: one author, no drift, and a signature cannot disagree with its shim. Cost: none per file, since reading a record is reading an ABI and a foreign call compiles as any other; the first check after a Rust edit waits for cargo (section 5).

Rejected:

- **`external` declarations in Prism checked against the metadata** (cxx's shape): every item written twice, for no information.
- **Parsing the Rust source** (flutter_rust_bridge): no build before a check, but the generator must imitate `rustc` on aliases, macros and `cfg`.
- **Generating `.prism` files** into the tree: a build artifact among sources.

`external fun` stays what it is: the bundled library's private door to the runtime, checked against the runtime's table (`E6005`). Apps never write it.

### The call convention

**Decision: direct C calls.** Scalars pass by value and objects by pointer, borrowed for the call. The result is written through a pointer passed first, and the C return value is the thrown exception or null. A foreign function has a function-table slot like any function, so a rebuilt library is linked by filling slots.

A shim reaches the runtime only through a **runtime table**, a versioned struct of function pointers the library receives when it is loaded (allocate, retain, release, make a string, build a list, post to the loop). The library never links the runtime, so one convention serves the JIT, an ahead-of-time app and a Rust host.

Why not buffers: the runtime is Rust, so the shim can build Prism objects itself. A buffer would add a second copy, and a decoder compiled by Prism for every type.

### How each value crosses

| Value | To Rust | To Prism | Owner afterwards |
|---|---|---|---|
| Numbers, `Boolean` | by value | by value | none |
| `String` | `&str` lent from the Prism string when its bytes are UTF-8 as stored, else transcoded into a buffer for the call; a `String` parameter copies | a new Prism string, one copy | each side keeps its own |
| Struct, data enum | the shim reads the object's fields and builds the Rust value | the shim allocates the object and writes its fields | each side owns its copy |
| Plain enum | its ordinal | its ordinal, mapped to the entry | none |
| `Option<T>` | null, or a flag and a value for a primitive | the same | as `T` |
| `Vec<T>`, map, set | copied; primitive elements in one block | built through the runtime table | each side owns its copy |
| Bytes | `&[u8]` lent from an immutable `ByteString` | a `ByteString` adopting the `Vec<u8>`, no copy | the `ByteString` frees the buffer with Rust's function |
| Rust object | a pointer to the value inside its Prism object | a Prism object allocated around the value | Prism; the last release runs `Drop` |
| Lambda, interface | a handle holding one reference | a function value whose environment is a Rust object | the holder; dropping a handle releases its reference |

**Records are converted, not wrapped.** A Rust struct becomes a real data class instance whose properties are read without a call, because composables read properties on every pass. The object's layout and type descriptor (equality, hash, `toString`) are emitted by the macro; the compiler takes offsets from the metadata, so they cannot disagree, and generates `copy` and `componentN` itself. Such objects are immutable and acyclic, so their descriptors say "never trace". Types are defined on the Rust side only: a class declared in Prism reaches Rust as a lambda, as an implementation of an exported trait, or as an opaque `prism::Object`.

**A Rust object lives inside a Prism object.** One allocation holds the header, a borrow word and the Rust value. Deterministic release gives `Drop` its exact moment, with no finalizer and no `dispose()`. The borrow word makes `&mut self` sound: a second use during an exclusive one throws, and a panic in an exclusive use poisons the object, as a `Mutex` does. A function returning `Rc<T>` or `Arc<T>` gives the same class holding the share, for objects Rust also keeps.

**Only immutable data is lent.** A `&str` or `&[u8]` points into a Prism object for the call. The caller holds a reference, the bytes never change, and the borrow ends with the call, so `rustc` rejects keeping it. Lists and arrays are copied, because a callback could grow a list while Rust reads its buffer.

What this needs from strings: UTF-8 storage with a flag saying the bytes are valid UTF-8, which is false only for a string holding a lone surrogate. [`surface.md`](surface.md) stores strings that way, so nearly every string is lent without a copy; a string with a lone surrogate is transcoded for the call. **Built** by `strings-as-objects`: the runtime table's `string_from_utf8`, `string_from_utf16`, `string_utf8` (the bytes lent, or null for a string holding a lone surrogate, the bit 31 of its byte length) and `string_to_utf8` (a copy with U+FFFD), table version 2.

What this needs from `Vec<T>` and collections (D14 of `kotlin-collections`): `ArrayList<T>` stores its elements in a runtime `WordArray` with its `#[repr(C)]` field layout (`ArrayListContents`: `storage: WordArray`, `length: Int`, `modifications: Int`, pinned against `prism dump-layout`) exposed in `prism-object`, and `prism-runtime` provides `WordArray`/`IntArray` allocation and copy entries plus `array_list_refill` over `ArrayListContents`. So a Rust shim builds or reads a `List<T>` (`ArrayList<T>`) directly over uniform words without any generic instance: `Vec<T>` crosses element by element (`List<Int>` shifts with no allocation; `Vec<i64>`/`Vec<f64>` box until wide immediates or `primitive-arrays`' `IntArray`/`LongArray`/`DoubleArray` block copy). Exposing the collection-builder and map/set entries through `RuntimeTable` waits for `rust-data-and-errors`.

## 3. Threads

Prism objects are confined to one thread and their counts are not atomic. Rust code runs anywhere.

1. **A foreign call runs on the calling thread, synchronously.** A Rust function that blocks, blocks the UI. Why: lent arguments cannot leave the thread, and a hidden hop would make every call suspending and every argument a copy. A function that must block says so: `#[prism::export(background)]` runs it on a pool and gives Prism a `suspend fun`; its arguments and result must be `Send`, which `rustc` checks. Under `prism run`, a foreign call that holds the UI thread longer than a frame is reported by name.
2. **Handles to Prism values are `!Send`.** `prism::Object`, a lambda's handle and a trait proxy cannot move to another thread, so no count is touched off its thread; `rustc` enforces it. For `impl Fn(A) + Send`, the macro passes another kind of handle.
3. **A `Send` callback is posted.** It holds an index into a table on the Prism thread, never a pointer. Calling it moves its arguments, as Rust values, into the UI loop's queue and wakes the loop, which converts them and calls the lambda. It returns `Unit`, since waiting for the UI thread risks a deadlock. A trait with `Send + Sync` supertraits gets the same proxy, UniFFI's shape for foreign traits.
4. **Dropping a `Send` handle on a Rust thread** posts a release of its index. If the loop is gone, the message dies with the queue.
5. **Rust objects need no `Send` or `Sync`**, since only the Prism thread calls them. The metadata records whether a type is `Send`: only then may the object be transferred to another isolate.
6. **Futures are polled on the UI loop.** The shim of an `async fn` returns a future object, and a library function awaits it: it polls, and the waker, which any thread may call, posts "poll again". The future needs no `Send` and may borrow `&self`; it holds a reference to its object and a shared borrow until it finishes or is dropped. With the `tokio` feature each poll enters a shared runtime's context, as `async-compat` does ([async-compat]), so sockets and timers work while tokio's threads do the waiting. Heavy work is spawned onto the runtime by the Rust code, as in any tokio program.

The loop gains one primitive, a thread-safe post with a wake-up, which coroutines and isolates need too; the frame loop already has the wake-up for hot reload.

## 4. Errors and panics

**Invariant: nothing unwinds across the boundary, in either direction.** Generated code has no landing pads, and a panic leaving an `extern "C"` function aborts the process ([Nomicon unwinding]).

- **`Err(e)`** is converted by the shim into an exception object and returned as thrown. An exported error enum is a sealed subclass of `Exception`; `String`, `anyhow::Error` and `Box<dyn Error>` become `RustException(message)`.
- **A panic** is caught by the shim's `catch_unwind` and thrown as `RustPanicException` with its message and location, recoverable as gate 2 requires of an error in an event handler. A crate built with `panic = "abort"` cannot offer this; the metadata records it and `prism run` warns.
- **An exception in a Prism callback called from Rust** returns to the proxy as a value. If the callback's Rust type returns `Result<R, E>` with `E: From<prism::Exception>`, Rust gets an `Err` holding the exception, and when that error leaves the exported function the shim rethrows the same object. Otherwise the proxy unwinds Rust's frames with the exception as the panic payload, destructors run, and the outer shim rethrows it. Either way `catch (e: MyException)` around the Rust call catches what the callback threw.
- **An exception in a posted callback** has no Rust caller. It goes to the loop's handler for uncaught exceptions, like one thrown by a click handler.

This fits the candidate convention (every function may throw, the caller tests one word): a foreign call is tested like any other, and "may throw" stays out of binding hashes.

## 5. Building and running

**`prism run`.** When an import resolves to a Rust package:

1. The session computes the crate's fingerprint: the files of its last dep-info list ([Cargo dep-info]), `Cargo.toml`, `Cargo.lock`, and the toolchain and runtime-table versions. If it matches the build cache, cargo is not started; the cost is a few `stat` calls.
2. Otherwise it writes an **umbrella crate** in the cache, a generated `Cargo.toml` that depends by path on every Rust package the program imports and builds one `cdylib`, and runs `cargo build`. One library means one copy of `std` and of shared dependencies, and a type shared by two crates is one type. Cargo's errors are shown as they are.
3. It reads the binding record, checks the Prism files against it, loads the library, hands it the runtime table, and fills the slots. A library whose record hash is not the one the Prism code was checked against is refused.

**Compilation avoidance.** Each item of a binding record has its own hash, covering its signature and the definitions of the types it names. An importing file's key includes the hashes of the items it mentions, as for names from Prism files. So a Rust body edit rebuilds the library and recompiles no Prism file, and a new method on `TodoStore` rechecks only the files that mention `TodoStore`. Cost: a hash per item when the record is read.

**Hot reload.** A Prism edit reloads as today; callbacks held by Rust follow, because function values call through slots. A watch session also watches the crate's files, and on a Rust edit rebuilds in the background while the program runs on. If the Prism files still check against the new record it **restarts the program** in a fresh process, with compiled Prism code from the cache; if not, it reports the errors and keeps the old program. Why not swap the library in place: Rust has no stable layouts, the old library's statics and threads stay live, and objects made by old code would meet new code. Compose state is lost on a Rust edit and kept on a Prism edit.

**`prism build`.** The same umbrella library is built with the release profile and placed beside the executable (in `Frameworks/` of a macOS bundle), which hands it the runtime table at startup. Later, a single file: the umbrella as a static library that also contains the runtime crates, which the table allows without changing a binding.

**A Rust-hosted app.** Cargo builds and links. `prism-build`, the compiler as a library, runs in `build.rs`: it takes the binding record from the exporting crate (a build dependency, which is why exports live in a library crate), checks the `extern "Prism"` imports, compiles the Prism root to an object file and tells cargo to link it. The runtime crates are ordinary dependencies, so the result is one binary.

## 6. Safety

With no `unsafe` written by the user, on either side:

- **A call cannot disagree with its callee.** Shim, record and layout come from one expansion that `rustc` compiled; the Prism side is read from the record; the load checks the record's hash and the table's version.
- **Memory is sound.** Lent strings outlive the call and cannot be kept. Results have one owner. A Rust value is dropped exactly once, on the Prism thread. `&mut` is exclusive, by the borrow word.
- **Threads are sound.** No count is touched off its thread, by `!Send`; what crosses to the loop is a `Send` Rust value.
- **Failures are exceptions**, never undefined behaviour: `Err`, panics, re-entrant use.

What can still break:

- **`unsafe` inside the crate** or its dependencies: Rust's guarantee, not Prism's.
- **Leaks through Rust.** A Rust object that keeps a Prism lambda capturing that object is a cycle the collector cannot trace; Kotlin/Native had this limit with Objective-C ([prior art](studies/prior-art.md), section 5), and UniFFI warns of it ([UniFFI traits]). The leak report names the Rust type holding each live handle; the cure is Kotlin's own, removing the listener in `onDispose`.
- **A frozen UI**, from a blocking function or a lock held across a call back into Prism.
- **An abort**: `panic = "abort"`, a stack overflow in Rust, `std::process::exit`.
- **A poisoned object**, after a panic midway through `&mut self`: sound, but unusable.

## 7. UniFFI or native

**Decision: native.**

On UniFFI, Prism would be one more binding generator. Gain: existing UniFFI crates work unmodified. Costs: every string, record and list is serialized and parsed; objects must be `Arc`, `Send + Sync` and without `&mut self`, rules made for collected callers on arbitrary threads that confined objects do not need; a callback that returns a value must block a Rust thread on the UI loop; the generator interface is unstable; and the lifting code would be compiled by Prism for every type, on the edit loop.

Native costs a macro crate and its conversions, about the size of a UniFFI generator, and puts all conversion code in `rustc`'s build. It gives lent strings, real data classes, `!Send` objects with `&mut self`, and exceptions that keep their identity.

UniFFI's gain is kept in two ways:

- **`#[prism::export(uniffi)]`** also applies UniFFI's attribute and checks UniFFI's subset at compile time. One annotated core then serves Prism natively and Kotlin, Swift and Python through UniFFI.
- **A UniFFI consumer** that reads `UNIFFI_META_*` and calls the scaffolding, for crates nobody can annotate, is sound and slower: an optional last packet, built on demand.

## 8. Kotlin

Nothing in Prism is bent for any of these.

- **(c) A Rust core shared by a Prism UI and a Kotlin UI: do it, first for value.** This is how Compose apps use Rust today, and `export(uniffi)` gives it: the Android app keeps Compose and UniFFI, and the desktop app is Prism over the same crate. Cost: S, plus a CI job that generates the Kotlin bindings.
- **(a) A pure-logic Kotlin subset as Prism source: do it, cheaply.** With D-005 and surface.md, plain Kotlin (classes, collections, `kotlin.*`, no JVM) is already close to Prism. The packet accepts `.kt` files as sources of a package, so one directory can be a Kotlin Multiplatform `commonMain` source set and a Prism package. Such files are written to the common subset, not taken unchanged from anywhere: they respect surface.md's differences (a written type on what other files use, sealed subtypes in one file). Cost: S, for the extension and a diagnostic naming the unsupported construct.
- **(b) A Kotlin/Native library behind the boundary: not now.** Its exported header has manual dispose calls and strings copied as `char*`, and it brings a second runtime with its own collector and threads into the process. A generator from that header is L; cycles across the two heaps would never be freed, and what it reaches (Kotlin outside the subset of (a)) is small. The binding record is not specific to Rust, so the door stays open.
- **(d) Prism inside a JVM or Android app through JNI: no.** It needs Prism on Android, which no gate asks for, a surface shared with the host's views, and per-thread JNI attachment.

Order: (a) with the surface packets, (c) when the Rust boundary has objects and callbacks.

## 9. Requests to planned work

**Stage 1, the object header and runtime entry points.**

1. The header and the type descriptor are `#[repr(C)]` types in a crate with no dependencies, with a version number: count word first, descriptor pointer second, payload at offset 16 and aligned to 16. **Built** by `object-headers`: the crate is `prism-object` (`ObjectHeader`, `TypeDescriptor`, `Location`, `RuntimeTable`, `OBJECT_LAYOUT_VERSION`).
2. A descriptor may live in any loaded library, not only in compiled Prism units. Its entries (drop, equality, hash, text, trace) are C function pointers, and it has a flag for "never trace". **Built** by `object-headers`: the runtime reads a descriptor's fields and calls its entries, and never asks where it lives; the flag is bit 0 of `flags` (`NO_CYCLE_FLAG`). The hash and text words are reserved until stage 3.
3. Allocate, retain and release are entries of the runtime table, callable from Rust on the owning thread. In development builds they check the thread. **Built** by `object-headers`: `prism_rt_runtime_table()` returns the table (`allocate`, `retain`, `release`, `hold`, `unhold`, with `RUNTIME_TABLE_VERSION`); the thread is checked under `--check-allocations`, where an object's owner can be looked up.
4. A function value stays callable from C with `(result, environment, arguments)`, and promoting a frame-built environment to a stored one is a runtime entry. **Follow-up** for stage 2, with shared function values: the first half holds today, and the promotion entry is appended to the table there (`ROADMAP.md`).
5. The leak report treats handles held by foreign code as roots and prints their label. **Built** by `object-headers`: a reference taken with the table's `hold` entry is recorded with its label until `unhold`, and the report lists them (`references held by foreign code`).
6. The JIT's symbol lookup stops assuming that the three runtime tables are the only externals. **Follow-up** for `rust-packages`, whose loaded library is its only consumer (`ROADMAP.md`).

**Stage 3, strings and collections.**

1. A string is one immutable block of UTF-8 with a flag for "valid UTF-8" (false only with a lone surrogate). Entries: from UTF-8, to UTF-8 with a caller's buffer, from UTF-16. **Built** by `strings-as-objects` (`RuntimeTable` version 2).
2. Lists, maps and sets can be built and iterated over uniform words without a generic instance. **Partially built** by `kotlin-collections` (D14): `prism-object` defines `ArrayContents` and `ArrayListContents` (pinned against `ArrayList`'s layout), and `prism-runtime` provides `WordArray`/`IntArray` allocation/copy and `array_list_refill` over words; exposing list/map/set builders on `RuntimeTable` waits for `rust-data-and-errors`.
3. `ByteString` (kotlinx.io's immutable bytes, [ByteString]) exists and can own a foreign buffer with its free function.

**The error convention.**

1. An exception is an ordinary object that Rust can hold and rethrow.
2. The convention has a C form at foreign boundaries: the thrown object as the return value, converted to the internal slot in the call sequence.
3. Every function may throw. If "throws" became part of signatures instead, it would enter the binding record.

**Isolates and coroutines.**

1. A thread-safe post to an isolate's loop, with a wake-up.
2. `suspendCancellableCoroutine` in the library, so awaiting a Rust future and collecting a stream are library code.
3. The rule for what may cross between isolates admits foreign objects flagged `Send`.

**`prism build`.**

1. It emits object files with an export table and no `main`, for Rust hosts.
2. Foreign functions are reached through slots filled at startup, and the runtime through the table, so a library works unchanged whether loaded or linked.

## 10. The plan

Packets in order; the Rust ones start after stage 3.

| # | Packet | Size | After it |
|---|---|---|---|
| 1 | `foreign-object-abi`: the header and descriptor crate, the runtime table, foreign descriptors in the leak report. With stage 1. **Built as part of `object-headers`** (`prism-object`, `prism_rt_runtime_table`, `hold` and `unhold`). | S | A Rust test allocates an object through the table; a leak names it |
| 2 | `kotlin-sources`: `.kt` files accepted in a package, with the subset diagnostic. | S | One model file compiles with `kotlinc` and with Prism |
| 3 | `rust-packages`: the `prism` and macro crates for functions over numbers, `Boolean` and `String`; metadata, binding records and their hashes; the umbrella build and its cache; restart on a Rust edit. | L | `prism run` calls `greet(name)` in a crate; a body edit recompiles no Prism file |
| 4 | `rust-data-and-errors`: structs, enums, `Option`, collections, `ByteString`, `Result`, panics. | M | A Rust error caught by type; a panic in a click handler leaves the app running |
| 5 | `rust-objects-and-callbacks`: classes with the borrow word, lambdas, traits as interfaces, the handle table, posted callbacks. | M | The todo app with its model and persistence in Rust |
| 6 | `rust-async`: `async fn`, streams, `background`, the tokio feature. With phase 3's coroutines. | M | A chat app whose tokio client streams messages into Compose state |
| 7 | `uniffi-compatible-exports`: `export(uniffi)` and the shared-core example. | S | One crate under a Prism UI and under generated Kotlin bindings |
| 8 | `rust-hosted-apps`: `prism-build`, `prism::App`, `extern "Prism"` imports. With `prism build`'s object output. | M | `cargo run` on a Rust binary that opens a Prism window, with hot reload |
| 9 | `rust-in-prism-build`: the release library beside the executable. With `prism build`. | S | Gate 7's reference app as a packaged app |
| 10 | `uniffi-consumer`: optional, on demand. | M | An unmodified UniFFI crate imported |

**Tests.**

- **A fixture crate**, `examples/rust/interop`, exports an `echo` of every type, a callback of every shape and an object with each kind of receiver. The fixture suite builds it once per run in the repository's `target/` and runs `.prism` fixtures against it under `--check-allocations`, which also counts live Rust objects and handles: zero at exit.
- **The reference apps**, `examples/rust/todo` and later a chat app, with headless sessions.
- **Rejections**, as `trybuild` tests: a `!Send` handle sent to a thread, `self` by value, an unsupported type.
- **A generator** writes random signatures as a Rust crate and a Prism program that round-trips values, run with gate 2's fuzzers under a sanitizer.
- **Threads and errors**: callbacks posted from many threads, handles dropped off-thread, a future woken after its coroutine was cancelled, and each path of section 4.
- **The build**: no cargo process when nothing changed; no Prism unit recompiled after a Rust body edit (`--explain-cache`); a stale library refused.
- **`compile_timing`**: a file with 1,000 foreign calls and a binding record of 1,000 items, both linear.

## 11. The five decisions I am least sure of

1. **Native rather than UniFFI (section 7).** It gives up existing UniFFI crates until packet 10 exists, and Prism maintains a macro crate for good. Reverse it if the conversions cost as much to maintain as the generator they replace.
2. **Foreign calls run on the UI thread unless marked `background` (section 3).** It is the fast and simple rule, and the one that lets a careless crate freeze the app; flutter_rust_bridge chose the pool. If apps freeze despite the report of slow calls, the default flips for functions that take no lent argument.
3. **Record layouts and descriptors emitted by the Rust macro (section 2).** Property reads are free and no conversion code is on the edit loop, but every user crate is tied to the descriptor's format, so a format change means rebuilding crates. The alternative is constructors and getters called through a table the Prism compiler fills.
4. ~~Strings: lending `&str` only when the text is ASCII.~~ Resolved by the owner: strings are stored as UTF-8, so every string without a lone surrogate is lent.
5. **`&mut self` behind a run-time borrow word (section 2).** Business logic stays ordinary Rust, at the price of one new way to throw (`IllegalStateException` on re-entrant use). UniFFI's rule, `&self` only with the author's own locks, moves the same failure into Rust as a panic or a deadlock.

## Sources

[UniFFI lifting]: https://mozilla.github.io/uniffi-rs/latest/internals/lifting_and_lowering.html
[UniFFI objects]: https://mozilla.github.io/uniffi-rs/latest/internals/object_references.html
[UniFFI calls]: https://mozilla.github.io/uniffi-rs/latest/internals/rust_calls.html
[UniFFI async]: https://mozilla.github.io/uniffi-rs/latest/internals/async-overview.html
[UniFFI futures]: https://mozilla.github.io/uniffi-rs/latest/futures.html
[UniFFI traits]: https://mozilla.github.io/uniffi-rs/latest/foreign_traits.html
[UniFFI metadata]: https://mozilla.github.io/uniffi-rs/latest/internals/bindings_ir.html
[UniFFI principles]: https://mozilla.github.io/uniffi-rs/latest/internals/design_principles.html
[UniFFI Gradle]: https://mozilla.github.io/uniffi-rs/latest/kotlin/gradle.html
[frb]: https://cjycode.com/flutter_rust_bridge/
[frb sync]: https://cjycode.com/flutter_rust_bridge/guides/concurrency/sync-rust
[frb async]: https://cjycode.com/flutter_rust_bridge/guides/concurrency/async-rust
[frb streams]: https://cjycode.com/flutter_rust_bridge/guides/types/translatable/stream
[frb callbacks]: https://cjycode.com/flutter_rust_bridge/guides/direction/rust-call-dart
[cxx]: https://cxx.rs/
[cxx async]: https://cxx.rs/async.html
[swift-bridge]: https://github.com/chinedufn/swift-bridge
[BoltFFI]: https://docs.rs/crate/boltffi/latest/source/README.md
[Diplomat]: https://rust-diplomat.github.io/diplomat/
[Crux]: https://redbadger.github.io/crux/
[Crux shell]: https://redbadger.github.io/crux/part-1/shell.html
[Tauri]: https://v2.tauri.app/develop/calling-rust/
[K/N C interop]: https://kotlinlang.org/docs/native-c-interop.html
[K/N libraries]: https://kotlinlang.org/docs/native-dynamic-libraries.html
[JNI design]: https://docs.oracle.com/en/java/javase/21/docs/specs/jni/design.html
[JNI invocation]: https://docs.oracle.com/en/java/javase/21/docs/specs/jni/invocation.html
[Dart listener]: https://api.dart.dev/dart-ffi/NativeCallable/NativeCallable.listener.html
[Element X]: https://github.com/element-hq/element-x-android
[Gobley]: https://github.com/gobley/gobley
[CPython UTF-8]: https://docs.python.org/3/c-api/unicode.html
[async-compat]: https://docs.rs/async-compat/latest/async_compat/
[Nomicon unwinding]: https://doc.rust-lang.org/nomicon/ffi.html
[Cargo dep-info]: https://doc.rust-lang.org/cargo/reference/build-cache.html
[ByteString]: https://kotlinlang.org/api/kotlinx-io/kotlinx-io-bytestring/kotlinx.io.bytestring/-byte-string/
