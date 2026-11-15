# Prism

**Prism** (`.prism`) is a safe, expressive, statically typed programming language designed for high-performance native systems and first-class reactive UI application development.

It combines:
- The **ergonomics and readability of Kotlin** (`fun`, `val`/`var`, `when`, expression bodies, null safety).
- **Memory safety with no memory management in app code, at native speed** (objects shared and counted by the compiler and freed deterministically with their last reference, cycles collected between frames, no tracing garbage collector, no lifetime annotations).
- The **developer velocity of zero-config conventions and instant hot reload**.
- Native, first-class compiler integration for **declarative tree transformations (Compose-style)** via the `compose` keyword and a slot-table runtime.

---

## The Elephant-Goldfish Operating Model via OpenSpec

Prism follows the **Elephant-Goldfish model** (see [Rensin, 2024](https://drensin.medium.com/elephants-goldfish-and-the-new-golden-age-of-software-engineering-c33641a48874)) using [OpenSpec](https://github.com/Fission-AI/openspec):
- **The Elephant (Durable Memory)**: The repository maintains permanent, living architecture specifications in [`openspec/specs/`](openspec/specs).
- **The Goldfish (Ephemeral Execution)**: Tasks are broken down into self-contained work packets in `openspec/changes/<change-name>/` with concrete requirements, scenarios, technical decisions, and testable tasks.

See [`AGENTS.md`](AGENTS.md) for contributor and agent workflow guidelines.

---

## Core Architectural Tenets

### 1. Zero-Config Convention over Configuration & Pure Path Discovery
- No mandatory build configuration files (`build.gradle`, `Cargo.toml`, `CMakeLists.txt`) and **no marker files** (`.prism-root`, `.git`, etc.).
- The filesystem is the package hierarchy:
  - `package foo.bar` $\iff$ file lives in `<workspace_root>/foo/bar/*.prism`.
  - **Zero-Marker Workspace Root Discovery**: Discovered directly by comparing the entry file's filesystem path and its `package` declaration.
  - The files of a package directory share its namespace: a file uses the `package` declarations of its package's other files without an import.
  - Imports are Kotlin's: `import a.b.C`, `import a.b.*`, `import a.b.C as D`, with Kotlin's default imports (`println`, `listOf`).
  - The earlier path forms stay accepted until the old surface is removed: sibling imports (`import doo`) and root-anchored imports with a leading slash (`import /core/fmt`).
- **Default Visibility is `private`**: A declaration without a modifier is visible only within its source file. Modifiers: `package` (package-visible), `internal` (workspace-visible) and `public` (cross-package visible).

### 2. File-as-Compilation-Unit & ABI Stability
- Every `.prism` file is an independent compilation unit for body code generation and artifact caching.
- Package directories form the declaration symbol boundary:
  - Phase 1: Fast declaration extraction (structs, functions, explicit signatures).
  - Phase 2: Function body lowering & typechecking against imported ABI signatures.
- Modifying private symbols or non-generic function bodies produces **zero downstream recompilations**.
- Generic functions record a Monomorphization Hash of their body; downstream files re-monomorphize only when generic bodies change.

### 3. Memory Safety by Automatic Sharing
The model was decided on 2026-11-14 ([`docs/design/memory-model.md`](docs/design/memory-model.md), decision D-004 of [`docs/decision-log.md`](docs/decision-log.md)); the compiler migrates to it in stages.
- **No memory management in app code**: a value is either immutable and copied, or an object that is shared. The compiler counts the references to each object and frees it when the last one goes away, deterministically; a collector that runs between frames frees cycles. Counts are plain, not atomic: objects belong to one thread.
- **Ownership and borrowing stay inside the compiler**, as the analysis that removes counting. There is no tracing garbage collector and no lifetime syntax (`'a`).
- **Implemented today**: the earlier single-owner language. A value has one owner, references (`&T`, `&mut T`) are checked by a borrow checker without lifetime annotations, recursive types use `Heap<T>`, and sharing is written out as `Rc<T>` and `.clone()`. Stage 1 of the migration is in: every share is an object with a 16-byte header (a count word and a type descriptor), released through its descriptor without recursion, and a leak is reported with its type, where it was created and the reference cycle it is part of. `class`, the cycle collector and the removal of the ownership syntax come with the later stages.

### 4. First-Class `compose` Primitives & Hot Reload
- Composable functions are native, declared `@Composable fun` as in Kotlin, with no compiler plugin (`compose fun`, the earlier spelling, means the same until the old surface is removed).
- Recomposition keying, parameter change tracking, and slot-table tree reconciliation are intrinsic to the compiler and runtime.
- State objects (`MutableState<T>`) are ordinary library values that model objects own (`struct CounterModel { val count: MutableState<Int> = mutableStateOf(0) }`); composables take references to them and event callbacks (`onClick: &() -> Unit`), whatever a composable is given outlives it, and `NodeId` is a `Copy` ID.

### 5. Two-Tier Native Execution Engine
- **Tier 1 (Cranelift JIT & Dylib)**: Sub-second compilation (<15ms) directly into memory for instant scripting (`prism run`), unit tests, and function-pointer hot reloading during UI development.
- **Tier 2 (LLVM / Optimized AOT)**: Maximum-throughput optimized native binaries matching C++/Rust speed with whole-program optimization and LTO (`prism build --release`).

---

## What works today

Milestones 1 and 2 are complete (2026-10-19). The bootstrap compiler, written in Rust, checks, formats and runs Prism programs, and runs reactive UI apps written as Jetpack Compose code, in a native window or headless, with hot reload that keeps their state:

- **The language** of [`syntax`](openspec/specs/syntax/spec.md) and [`type-system`](openspec/specs/type-system/spec.md): structs with field defaults and `var` fields writable through any reference, enums with payloads and `when` patterns, nullables, generics, extension functions and properties, closures that own their captures, `Rc<T>` shared references, strings and templates, `Heap<T>` and `List<T>`. Memory is still the single-owner model of before the decision for automatic sharing: one owner per value, checked by a borrow checker without lifetime annotations, and sharing written as `Rc<T>` ([`ownership`](openspec/specs/ownership/spec.md), [`references`](openspec/specs/references/spec.md)); a share is already a counted object with a header and a type descriptor ([`code-generation`](openspec/specs/code-generation/spec.md)).
- **The tools:** `prism check` (with a per-user build cache), `prism fmt`, and `prism run`, which compiles a program with Cranelift in memory and reaches `main` in about 11 ms cold and 2 ms warm on a release build ([`execution`](openspec/specs/execution/spec.md), [`build-cache`](openspec/specs/build-cache/spec.md)); `--check-allocations` checks that every allocation, observation record, group and node is freed, names the type and creation site of each leaked object and the reference cycles among them, and `--frame-stats` reports an app's frame times and allocations.
- **The library** in [`library/`](library): ordinary Prism files in Kotlin's and Compose's packages (`kotlin.io`, `kotlin.collections`, `kotlin.system`, `androidx.compose.runtime`, `androidx.compose.ui`, `androidx.compose.foundation`, `androidx.compose.material3`, and Prism's own under `prism`), which the `prism` executable embeds. Kotlin's default imports need no import (`println`, `listOf`, `map`), like the built-in types and their members (`42.toString()`, `s.length`, `xs.size`); any other name is imported as in Kotlin (`import androidx.compose.material3.Text`), an unresolved one gets help naming its import, and a program compiles only the library files it mentions a name of. The module paths of before the move (`import /prism/core`, `import /prism/compose/ui`) stay accepted ([`standard-library`](openspec/specs/standard-library/spec.md)).
- **Compose:** `@Composable fun`, `remember`, `key`, `mutableStateOf` and `mutableStateListOf` (written in Prism), model objects remembered and passed by reference, callbacks as function references, skipping of composables whose arguments did not change (references compared by address), and a toolkit after Compose's artifacts (`/prism/compose/ui`, `foundation`, `layout`, `material3`: `Column`, `Row`, `Box`, `Text`, `Button`, `Checkbox`, `TextField`, `Surface`, ordered `Modifier` chains, `16.dp`) ([`compose`](openspec/specs/compose/spec.md), [`ui`](openspec/specs/ui/spec.md), [`desktop`](openspec/specs/desktop/spec.md)).
- **Hot reload:** `prism run --watch` applies an edit at the program's next call or the app's next frame; a composable edit keeps every remembered value whose type did not change ([`hot-reload`](openspec/specs/hot-reload/spec.md)).
- **Example apps** under [`examples/apps`](examples/apps): a counter and a todo list, verified by scripted sessions under the allocation check, and a tour of the toolkit in [`examples/demo/ui`](examples/demo/ui/ui.prism). A click of the counter takes 0.003 ms, and toggling an item of a 1,000-item list recomposes in 0.27 ms (median, with inputs 100 ms apart), headless on a release build, with no allocation left behind after any frame ([`example-apps`](openspec/specs/example-apps/spec.md)).

| Counter | Todo | Toolkit tour |
|---|---|---|
| ![The counter after three clicks](docs/images/counter.png) | ![The todo app with three items, the second checked](docs/images/todo.png) | ![The toolkit tour](docs/images/tour.png) |

### Running the examples

The example apps' sources:

- [`examples/apps/counter/main.prism`](examples/apps/counter/main.prism): a button counting its clicks and a reset button, calling the methods of a remembered `CounterModel`, in one file.
- [`examples/apps/todo/`](examples/apps/todo): a todo list split as an app would be: its model objects (`Todo` with `toggle`, a `TodoList` of shared items with `add` and `remove`) and filters in [`model.prism`](examples/apps/todo/model.prism), its screen (adding, checking, filtering and removing items, each row toggling its item with `{ todo.toggle() }`) in [`screen.prism`](examples/apps/todo/screen.prism), and its entry points [`main.prism`](examples/apps/todo/main.prism) and [`large.prism`](examples/apps/todo/large.prism) (1,000 items).
- [`examples/demo/ui/ui.prism`](examples/demo/ui/ui.prism): a tour of the toolkit's components and modifiers.
- [`examples/run/main.prism`](examples/run/main.prism): a plain program without UI, using the language's features.

From the repository root, build the `prism` binary once (Rust stable; macOS for windows):

```bash
cargo build --release -p prism-cli
```

Open an app in a window (close it, or press Cmd+W, to end the run):

```bash
./target/release/prism run examples/apps/counter/main.prism
./target/release/prism run examples/apps/todo/main.prism
./target/release/prism run examples/apps/todo/large.prism
./target/release/prism run examples/demo/ui/ui.prism
```

Hot reload: run under `--watch`, then edit and save `examples/apps/counter/main.prism` (or `examples/apps/todo/screen.prism`); the window updates and keeps its state. Stop with Ctrl-C:

```bash
./target/release/prism run --watch examples/apps/counter/main.prism
```

Headless, driven by an event script, printing the UI tree and checking that nothing leaks:

```bash
./target/release/prism run --headless --check-allocations --events examples/apps/todo/sessions/adding-toggling-and-removing.events examples/apps/todo/main.prism
```

Frame times and allocations of the 1,000-item list:

```bash
./target/release/prism run --frame-stats --headless --events examples/apps/todo/sessions/a-thousand-items-start-and-end-cleanly.events examples/apps/todo/large.prism
```

Plain programs run the same way, for example `./target/release/prism run examples/run/main.prism`. The other commands are `prism check <path>` and `prism fmt <path>`; `prism help` lists them all.

Known limits: no scrolling or lazy lists, no effects, timers or animation, one window at a time, CPU rendering without text shaping (no kerning or ligatures), Tier 1 (JIT) only with no `prism build`, and no traits yet. Model objects are structs whose methods are extension functions (no `class`, no member functions, field types written out), there are no delegated properties (`var count by remember { ... }`), and a cycle of `Rc` shares leaks (the allocation check reports it with its objects' types and creation sites; no cycle collector and no weak references yet). The follow-ups are in [`ROADMAP.md`](ROADMAP.md).

---

## Specifications & Invariants

Implemented behavior is specified in [`openspec/specs/`](openspec/specs). The memory model being migrated to is [`docs/design/memory-model.md`](docs/design/memory-model.md); the other planned subsystems (parallel compilation, the Tier 2 backend) are designed in [`docs/architecture.md`](docs/architecture.md), which also keeps the design notes of the compose engine. The tenets above are the vision; see [`ROADMAP.md`](ROADMAP.md) for what exists today.
- [`system-invariants`](openspec/specs/system-invariants/spec.md): The 6 non-negotiable architectural rules.
- [`package-resolution`](openspec/specs/package-resolution/spec.md): Zero-marker discovery and import resolution.
- [`syntax`](openspec/specs/syntax/spec.md): Concrete grammar, tokens, and language constructs.
- [`type-system`](openspec/specs/type-system/spec.md): Bidirectional typing, Nothing bottom type, and nominal types.
- [`compilation-and-abi`](openspec/specs/compilation-and-abi/spec.md): Phase 1 ABI extraction and deterministic ABI hashing.
- [`diagnostics`](openspec/specs/diagnostics/spec.md): The catalog of compiler error codes.

---

## Bootstrapping Roadmap

Development progress is tracked in [`ROADMAP.md`](ROADMAP.md):
- **Milestone 1** (complete): Rust-based bootstrap compiler (`prismc`) and developer CLI (`prism`).
- **Milestone 2** (complete, 2026-10-19): First-class Jetpack Compose UI engine, reactive tree runtime, and native hot-reload framework.
- **Milestone 3** (current): Self-hosting compiler written in Prism itself.
