# Calling Rust from Prism

Prism programs can call Rust crates directly, with no Prism build file, no hand-written FFI declarations, and no `unsafe` code on either side. Place a Rust crate in a folder of your workspace, mark the functions you want to expose with `#[prism::export]`, and import the folder from Prism just like a `.prism` file.

> **Scope of this page.** This page describes what today's compiler implements (`rust-packages` — top-level functions over numbers, `Boolean`, `String` and `Unit`). Structs, enums, `Result`, collections, Rust objects, callbacks and `async` are planned in follow-up packets; see [What is coming next](#what-is-coming-next) and [`../design/interop.md`](../design/interop.md).

## Quick start

The runnable example lives in [`examples/rust/greet/`](../../examples/rust/greet/):

```text
greet/
  core/
    Cargo.toml
    src/lib.rs
  ui/
    main.prism
```

### 1. The Rust crate

Add a dependency on the `prism` crate in `core/Cargo.toml`:

```toml
[package]
name = "greet-core"
version = "0.1.0"
edition = "2021"
publish = false

[dependencies]
prism = { path = "../../../../crates/prism-rust" }
```

Mark each exported `pub fn` with `#[prism::export]` in `core/src/lib.rs` (or any submodule of the crate):

```rust
#[prism::export]
pub fn greet(name: &str) -> String {
    format!("Hello, {name}!")
}

#[prism::export]
pub fn count_characters(text: &str) -> usize {
    text.chars().count()
}

#[prism::export]
pub fn fibonacci(n: i32) -> i64 {
    let (mut previous, mut current) = (0i64, 1i64);
    for _ in 0..n {
        (previous, current) = (current, previous.wrapping_add(current));
    }
    previous
}

#[prism::export]
pub fn user_name(id: i32) -> String {
    match id {
        1 => "Ada".to_string(),
        2 => "Grace".to_string(),
        _ => panic!("no such user: {id}"),
    }
}
```

### 2. The Prism file

Import the crate directory by path — root-anchored (`import /core`) or sibling (`import core`) — and call the exported functions directly:

```kotlin
package ui

import /core
import /prism/core

fun main() {
    println(greet("Ada"))
    println(countCharacters("héllo ✓"))
    println(fibonacci(50))
    println(userName(2))
}
```

Run it:

```bash
prism run examples/rust/greet/ui/main.prism
```

Output:

```text
Hello, Ada!
7
12586269025
Grace
```

## How crate imports work

- **A folder with a `Cargo.toml` is a module.** When an import path has no matching `.prism` file and names a directory containing `Cargo.toml`, Prism treats that directory as a Rust module.
- **A `.prism` file of the same name wins.** If `core.prism` exists beside `core/`, `import /core` resolves to `core.prism` and the crate is not built.
- **One module per crate.** Every `#[prism::export]` function in the crate — whichever Rust `mod` defines it — appears in that one Prism module. A crate's Cargo name (`greet-core`) need not match its import path, though two crates imported by one program must declare distinct Cargo package and crate names (colliding names report `E1011`).
- **No Prism build files.** `Cargo.toml` is Rust's own manifest; Prism adds no configuration file and writes no generated file into your workspace.
- **Using crates.io dependencies.** Add third-party crates to your workspace crate's `Cargo.toml` and export the functions your Prism code calls.

## Inspecting bindings with `prism bindings`

Run `prism bindings <directory>` to see the exact `public fun` declarations Prism sees for a crate, sorted by name:

```bash
prism bindings examples/rust/greet/core
```

```kotlin
public fun countCharacters(text: String): Long
public fun fibonacci(n: Int): Long
public fun greet(name: String): String
public fun userName(id: Int): String
```

Function and parameter names convert from Rust `snake_case` to Prism `camelCase`, with leading underscores stripped (`_unused_value` becomes `unusedValue`, a wildcard `_` parameter becomes `p0`, `p1`, …). Two exported functions that map to the same Prism name, or a name that is a Prism keyword, are reported as `E1011` at the import.

## Supported types

| Rust type | Prism type | Direction | Notes |
|---|---|---|---|
| `i8` | `Byte` | parameter, result | passed by value |
| `i16` | `Short` | parameter, result | passed by value |
| `i32` | `Int` | parameter, result | passed by value |
| `i64` | `Long` | parameter, result | passed by value |
| `isize`, `usize` | `Long` | parameter, result | range-checked at the boundary; out-of-range values raise `RustPanicException` (for example `-1 is not a usize`) |
| `f32` | `Float` | parameter, result | passed by value |
| `f64` | `Double` | parameter, result | passed by value |
| `bool` | `Boolean` | parameter, result | passed as a byte |
| `&str` | `String` | parameter only | lent directly from the Prism string when valid UTF-8 |
| `String` | `String` | parameter, result | copied across the boundary |
| `()` (or omitted return type) | `Unit` | result only | |

`#[prism::export]` resolves types through Rust traits during `rustc` compilation, so type aliases and imported paths work automatically. An unsupported type (such as `Vec<String>`, `u32`, `char`, or `&str` as a return type) is a Rust compile error pointing at the type in cargo's output, which `prism check` and `prism run` display verbatim alongside `E1011` at the `import`.

Only top-level `pub fn` items are accepted today: private functions, methods (`self`), `async fn`, `unsafe fn`, `extern` functions, generic functions, and variadic functions are rejected at the attribute.

## Strings and `&str` lending

Prefer `&str` over `String` for read-only string parameters:

- **Zero-copy lending.** Prism stores ordinary strings as immutable UTF-8 objects. When a Prism `String` contains no lone UTF-16 surrogates, a `&str` parameter points directly into the Prism string's bytes for the duration of the call — no copy, no heap allocation, and no reference-count traffic.
- **Lone surrogates stay sound.** Because Prism `String` follows Kotlin's UTF-16 indexing, a string can hold a lone surrogate (such as `'\uD800'.toString()`). For such a string, the shim copies the text with `U+FFFD` in place of each lone surrogate before handing `&str` to Rust, so invalid UTF-8 never reaches `&str`.
- **Borrow safety.** The `&str` lifetime is bounded by the call; `rustc` rejects keeping it past the return.
- **Owned strings.** A `String` parameter copies the text into a Rust `String`; a `String` result allocates a new Prism `String` (one copy).
- **Length semantics.** Prism's `s.length` counts UTF-16 code units (like Kotlin), whereas Rust's `text.len()` counts UTF-8 bytes and `text.chars().count()` counts Unicode scalar values.

## Panics and error handling

Nothing unwinds across the Rust/Prism boundary:

- Each exported shim wraps the call in `std::panic::catch_unwind`, drops all Rust locals in the shim, and raises a Prism run-time error at the Prism call site:
  ```text
  panic: RustPanicException: no such user: 99
    at ui/main.prism:14:13
  ```
- `&str` and `String` panic payloads keep their message; any other payload is reported as `Box<dyn Any>`. Rust's default stderr panic output is suppressed inside exported shims.
- **In `main`**, an uncaught panic releases every frame's Prism values and exits with status `101`.
- **Under `runApp`** (an event handler, composable, side effect, or measure policy), the panic is reported with `  uncaught in an event handler` (or the corresponding boundary) and the app keeps running.
- **`panic = "unwind"` is required.** A library compiled with `panic = "abort"` cannot catch panics and is refused before execution with `E6006`.

## Building, caching, and compilation avoidance

- **One umbrella library.** When a program imports one or more Rust crates, Prism generates a single umbrella `cdylib` crate in the build cache (`<cache>/rust/`, or the directory named by `PRISM_RUST_BUILD`; the default cache directory is used even when `PRISM_CACHE=off`) that depends by path on every imported crate and compiles it with `opt-level = 1`. Nothing is written into your workspace.
- **Offline first.** Prism runs `cargo build --offline` first and retries without `--offline` only if cargo reports a missing dependency.
- **No cargo when unchanged.** Each umbrella crate records a fingerprint of its dep-info files, each crate's `Cargo.toml`, `Cargo.lock` (if present), toolchain files, record format version, and runtime table version. When everything matches, `cargo` is not started at all.
- **`prism check` never runs foreign code.** The compiler reads binding records directly from the built library's `prism_meta` section without calling `dlopen`.
- **Per-item ABI hashing.** Each exported function has its own signature hash, and a Prism file's check key includes only the hashes of the Rust functions whose names appear in that file:
  - Changing a Rust function's body rebuilds the Rust library and rechecks or recompiles **zero** Prism files.
  - Exporting a new Rust function rechecks **zero** Prism files that do not mention its name.
  - Changing an exported function's signature rechecks only the Prism files that name it.
- **Load-time verification.** Before linking, `prism run` loads the library, passes it the runtime table, and checks its table version, object layout version, record format version, unwind support, and every exported record's bytes against what Prism checked (`E6006` on mismatch).
- **Zero cost when unused.** Programs that import no Rust crate start no cargo process, load no foreign library, and pay no launch overhead.

## Hot reload with `prism run --watch`

`prism run --watch` watches the source files from each imported crate's last dep-info together with its `Cargo.toml` (and `Cargo.lock` if present). Unimported files in the crate folder are ignored, and unchanged saves do nothing.

- **Editing Prism files** beside an unchanged Rust crate hot-reloads in-process as usual — Compose state is kept and cargo does not run.
- **Editing a Rust file** rebuilds the umbrella library on a background thread while the running program keeps running.
  - If the build succeeds and the Prism files still check against the new binding records, the session prints `watch: rebuilt the Rust library; restarting` and restarts the program in a fresh process, taking every unchanged Prism unit straight from the build cache. (A loaded `cdylib` is never swapped in place, so old statics and layouts cannot mix with new code; UI state is reset on a Rust edit.)
  - If the Rust build fails (`E1011`) or a changed signature breaks a Prism file, the session prints the errors and keeps the old program running. Once you fix the Rust code or update the Prism call site, the session rebuilds if needed and restarts cleanly.
- **Broken crate at startup.** If a crate fails to build when `--watch` starts, the session prints the error, watches the crate's `Cargo.toml` and `src/` files, and starts the program as soon as the crate compiles.

## What is coming next

The full interop roadmap is in [`../design/interop.md`](../design/interop.md):

- **`rust-data-and-errors`**: exported structs as Prism `data class`es, enums as `enum class` / `sealed class`, `Option<T>`, `Vec<T>`, `HashMap`, `HashSet`, `ByteString`, and `Result<T, E>` mapped to catchable Prism exceptions (along with `RustPanicException` as an exception class).
- **`rust-objects-and-callbacks`**: stateful Rust objects (`#[prism::export] impl`) with `&self` / `&mut self`, lambdas as Rust closures, exported traits as Prism interfaces, and `Send` callbacks posted to the UI loop.
- **`rust-async`**: `async fn` as `suspend fun`, `Stream` as `Flow`, and `#[prism::export(background)]` for blocking work.
- **Packaging and hosting**: `#[prism::export(uniffi)]` for sharing one Rust core across Prism and Kotlin/Swift/Python, Rust-hosted apps (`prism-build`), and release AOT bundles (`prism build`).
