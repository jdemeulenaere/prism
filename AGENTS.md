# Prism Agent Guidelines (The Elephant & Goldfish Operating Manual)

Welcome to the **Prism** language repository. This document serves as the primary onboarding directive for AI agents and human contributors.

---

## 1. The Core Philosophy: The Elephant & Goldfish Model via OpenSpec
This project strictly follows the **Elephant-Goldfish model** (see [Rensin, 2024](https://drensin.medium.com/elephants-goldfish-and-the-new-golden-age-of-software-engineering-c33641a48874)) using [OpenSpec](https://github.com/Fission-AI/openspec):
- **The Elephant (Durable Memory)**: All architectural invariants, grammar specifications, decisions, and roadmaps are permanently documented in [`openspec/specs/`](openspec/specs). When starting a task, **always consult the Elephant specs** to ensure alignment.
- **The Goldfish (Ephemeral Execution)**: Tasks are proposed and executed via [`openspec/changes/<change-name>/`](openspec/changes) work packets:
  - `proposal.md`: Motivation and scope boundary.
  - `design.md`: Technical approach, trade-offs, and design decisions (eliminates separate ADR drift).
  - `tasks.md`: Atomic, test-driven checklist.
  - `specs/`: Delta specifications with concrete scenarios (WHEN/THEN).
  - Once verified, the change is archived to `openspec/changes/archive/` and its delta specs merge into `openspec/specs/`.
- **Change packet or plain fix?** Not every change needs a change packet:
  - **Plain fix** (no change packet): the code is wrong and the spec already states, or obviously implies, the correct behaviour. Crashes always count. Commit the fix with a regression test that runs real `.prism` source (not a hand-built AST), named after the spec scenario it protects. If the spec was silent on that case, add the missing scenario to the main spec in the same commit; that pins down existing intent rather than changing behaviour.
  - **OpenSpec change**: the fix needs a decision someone could reasonably disagree with. That covers new semantics, a grammar rule, a new or reassigned error code (beyond taking the next free code for a new error kind, per [`diagnostics`](openspec/specs/diagnostics/spec.md)), changing an existing scenario, or an architectural choice.
  - Quick test: if you'd want to review the *design* before seeing code, propose a change; if you'd only want to review the *diff*, make a plain fix.
- **OpenSpec Workflows / Slash Commands**:
  - `/opsx-propose "change-name"`: Creates and populates the change packet.
  - `/opsx-apply`: Executes the tasks against the spec.
  - `/opsx-archive`: Merges deltas and archives the change.
  - `/opsx-sync`: Syncs delta specs from a change into main specs without archiving.
  - `/opsx-explore`: Interactive thinking partner for clarifying ideas before drafting specs.
  - `/opsx-update`: Revises existing planning artifacts to reconcile changes.
  - Claude Code uses a colon instead of a dash (`/opsx:propose`, `/opsx:apply`, ...); its skills and commands live in `.claude/`, while `.agents/` holds the Antigravity copies. Refresh both with `openspec update`; to change which tools are generated, run `openspec init --tools claude,antigravity`.

---

## 2. Architectural Invariants (Non-Negotiable)

Every code, grammar, or compiler change must uphold these. The normative text, with scenarios, is [`openspec/specs/system-invariants/spec.md`](openspec/specs/system-invariants/spec.md); keep this list as a one-line summary of it.

1. **Single-file compilation units with explicit export boundaries**: each `.prism` file compiles independently and is a module: it sees the declarations of another file only through an import of that file, whether or not they share a directory (user, 2026-11-15). Default visibility is `private`; `package` is visible within the package directory, `internal` within one root (the workspace, or the bundled library), `public` across packages. `public`, `internal` and `package` declarations must declare explicit parameter and return types, except that a block body without a return type returns `Unit` (user, 2026-10-20).
2. **Zero build files, zero marker files**: the workspace root comes from matching a file's path to its `package` declaration. A file's dependencies are the files its import lines name, so the build graph is read from the files themselves: root-anchored imports use a leading slash (`import /core/fmt`), sibling imports a plain name (`import doo`). Nothing is imported by default, by directory or by declaration name, and a file that nothing imports is never read. The one input a file does not name is the members of the built-in types (`toString()`, `length`, `size`), which the library's two member files declare for every workspace file.
3. **Deterministic hermetic builds and compilation avoidance**: a file's artifact depends only on its content, its direct imports' ABI hashes, the compiler version and the target. Phase 1 extracts ABI hashes, Phase 2 checks bodies; editing a non-generic body causes zero downstream recompilation.
4. **Kotlin-like syntax without ambiguity**: `fun`, `val`/`var`, `struct`, `enum`, `when`, `if` and `T?`, parsed deterministically.
5. **Memory safety by automatic sharing**: no memory management in app code. Immutable values are copied; objects are shared, counted by the compiler and freed with their last reference, cycles by a collector that runs between frames. Ownership and borrowing are the compiler's analysis for removing counts. No tracing GC, no lifetime annotations (D-004; migrating in stages, [`docs/design/memory-model.md`](docs/design/memory-model.md): until the last stage, the `ownership` and `references` specs describe what is implemented).
6. **First-class compose and hot reload**: composable functions are native, declared `@Composable fun` as in Kotlin (`compose fun`, the earlier spelling, means the same until the old surface is removed); state objects (`MutableState<T>`) are ordinary library values owned like any value, whose observation the compose runtime keeps, and the compiler knows nothing of state (user, 2026-10-21); `NodeId` is a `Copy` ID; the Tier 1 JIT swaps composable bodies while keeping UI state.

In code comments and diagnostics, cite an invariant by name ("the zero-marker invariant"), not by number.

---

## 3. Key Reference Documents ("The Elephant")

What is implemented and what is planned live in different places. Never treat a planned design as a description of the code.

- **Implemented behavior: [`openspec/specs/`](openspec/specs)**, the source of truth for what the compiler does today. Read the `spec.md` of the area you touch. The `rationale.md` beside it records why past decisions were made: read it only when researching why a decision was made.
  - [`package-resolution`](openspec/specs/package-resolution/spec.md): workspace root discovery without marker files, the two import forms (`import /a/b`, `import b`), a file as a module, only imported files read, the reserved root `prism`.
  - [`syntax`](openspec/specs/syntax/spec.md): tokens, grammar and the concrete form of every construct (type tests `is`/`!is`, casts `as`/`as?`, lambda parameter types `{ x: Int -> }`, the literal suffixes `L` and `f` and the infix bit functions `a shl b` among them).
  - [`type-system`](openspec/specs/type-system/spec.md): type checking: nominal types, the six number types (`Byte`, `Short`, a 32-bit `Int`, `Long`, `Float`, `Double`) with literals typed from what is expected (an expression of literals computed in `Int` and widened to a `Long`), mixed operands by rank, conversions by name (`toLong()`) and the infix bit functions, inference, conversions, the names a file's imports give (two imports giving one name, members of a type needing its file imported, `E4014`), visibility (`internal` included; a type the file may not name hides its fields), smart casts for nullability, `Any` and the box coercion to it (a string's word is its reference), type tests and casts (`E4039`) to and from classes and interfaces, subtyping between them and `is` facts, overloading of functions, extensions and constructors by parameter types with each argument checked once (`E4041`), the file's own candidates before its imports'.
  - [`compilation-and-abi`](openspec/specs/compilation-and-abi/spec.md): the two-phase pipeline: ABI extraction and hashes, compilation avoidance by direct imports' ABI hashes, the member files as inputs of every workspace file, overloads as entries ordered by their parameter types, generic records, instance planning.
  - [`ownership`](openspec/specs/ownership/spec.md): single-owner values: `Copy`/`Clone`, moves, `Rc<T>`, drop and clone hooks, words (`Any`) owned and cloned like shares.
  - [`patterns`](openspec/specs/patterns/spec.md): `when` patterns, destructuring declarations, exhaustiveness, the facts a branch gives, `when (val x = e)`.
  - [`loops`](openspec/specs/loops/spec.md): `while`, `do`/`while`, `for`, `break` and `continue`.
  - [`collections`](openspec/specs/collections/spec.md): the built-in `List<T>`: construction, members, elements, iteration.
  - [`strings`](openspec/specs/strings/spec.md): Kotlin's `String`: one shared immutable object of UTF-16 units (length, `s[i]`, `Char` as one unit, lone surrogates and the joining of halves), ordering and hash codes, `===` as `==`, positions in bounded time, the size limit, and `kotlin.text` by family under `/prism/text/`.
  - [`vararg-parameters`](openspec/specs/vararg-parameters/spec.md): `vararg` parameters and spread arguments.
  - [`references`](openspec/specs/references/spec.md): borrows: where they are made, exclusivity, captures, elision, field guards, what composables keep.
  - [`classes`](openspec/specs/classes/spec.md): Kotlin's `class`: a primary constructor with `val`, `var` and plain parameters, properties stored or computed (`field`, `private set`), initializers and `init` blocks in Kotlin's order, member functions, nested classes and member visibility (`E4007`, an extension on the class seeing no private member); instances as shared objects (consuming a class value takes a share, so `E5001`, `E4017`, `E4028` and `E4037` never name one), `var` properties writable through any reference, identity equality with `===` and `!==`, the members of `Any`; the initialization pass (`E4042`), which zeroes an object whose construction can raise before its last property is written, and the checked early read (`uninitialized property`); members without a written type usable in their file only (`E4043`, its help quoting the line to write); declaration rules (`E4044`); what strings and lists in an object still require; the study programs' model classes as fixtures. Secondary constructors (`this(...)`, `super(...)`, one overload set per class) and overloaded members (keys and symbols with parameter types only where a name is overloaded) are `class-constructors-and-overloads`'.
  - [`inheritance`](openspec/specs/inheritance/spec.md): interfaces (default bodies, private helpers, super-interfaces), `open` and `abstract` classes, `override` (`E4046`) and `final override`, abstract members implemented (`E4047`), `protected`, `super` and `super<T>`, construction across a hierarchy and the early read, overrides of `Any`'s members, subclasses of other files' classes, what within a file is called without dispatch; supertype lists checked (`E4045`); object expressions as anonymous final classes whose captures are properties, `fun interface` and SAM conversion. Generic interfaces and classes: one compiled body over words, overrides in the introducer's form behind thunks, objects and SAM conversions of generic interfaces.
  - [`extension-functions`](openspec/specs/extension-functions/spec.md): methods as extension functions, overloaded on their parameter types, extension properties, context parameters.
  - [`operators`](openspec/specs/operators/spec.md): `operator fun` conventions: arithmetic, comparison, indexing, `invoke`, iteration; operator functions overload on their operands; `compareTo` and `contains` as members of classes and interfaces (`generic-classes`).
  - [`generics`](openspec/specs/generics/spec.md): type parameters, bounds, type-argument inference, instances; with `generic-classes`, classes and interfaces compiled once over words, bounds that are types, `out`/`in` and `*`.
  - [`typed-tree`](openspec/specs/typed-tree/spec.md): the type checker's output (box and unbox coercions and type tests included) and `prism dump-typed-tree`.
  - [`mir`](openspec/specs/mir/spec.md): the control-flow graph of each body (box, unbox and type-test rvalues included; no error edges: a call's result is never written over a held value), the compose transform's output, `prism dump-mir`.
  - [`code-generation`](openspec/specs/code-generation/spec.md): the Tier 1 Cranelift backend: layouts (an `Int` is 4 bytes), calls (externals pass each number at its width), glue, closures, object headers and type descriptors (`prism-object`), the uniform word (immediates, boxes, tests and casts in place), type ids and the runtime's registry of them, the object entry points and the runtime table, the runtime's pool allocator, symbols that carry parameter types for overloaded names only, the dump commands; raised errors: shadow frames that record what a body holds across a raise site, the protected call (an aarch64 trampoline, Mach-O and ELF) through which every Rust call of generated code goes, runtime entries that raise last, glue and accessors calling user code through it; class ids, the tables around a class's descriptor (display, class table, directory of interface tables), virtual and interface calls, the adapters of `Any`'s overrides, base cells for subclasses of other units' classes.
  - [`execution`](openspec/specs/execution/spec.md): what `prism run` does: entry point, output, arithmetic (integers wrap, `/ 0` is `division by zero`, `Float` text), runtime errors raised to the nearest boundary and releasing what their frames hold, as a `return` would (`main`, status 101; what stays fatal; injection with `--inject-error`; the frame check of checked runs), freeing values (objects destroyed one at a time), the allocation check and its leak report (types, creation sites, cycles), words (`Any`: `==`, `hashCode()`, `toString()`, class-cast errors, box counts), options.
  - [`standard-library`](openspec/specs/standard-library/spec.md): the bundled `library/prism` in small files (one component or concept each, at most 200 lines) under Compose's module split, each imported by its path (`/prism/core`, `/prism/collections/map`, `/prism/compose/material3/button`); its member files (the number conversions in `/prism/core/conversions`, the bit functions in `/prism/core/bits`; `Comparable<in T>` and `Comparator<in T>` in `/prism/core/comparable` and `/prism/core/comparator`); how to read a scenario that names a module of before the split ("Scenarios Written Before the Library Was Split"); `external` and `intrinsic` declarations, library annotations, `Any`'s members.
  - [`compose`](openspec/specs/compose/spec.md): composables: groups, `remember`, state, skipping, restart scopes, the composition runtime; a pass whose composable raises keeps what it composed and gives the error to its driver.
  - [`ui`](openspec/specs/ui/spec.md): the toolkit: modifiers, layout, nodes, input, `runApp` (an error in an event handler, a composable, a side effect or a measurement is reported and the app goes on), headless runs and event scripts.
  - [`hot-reload`](openspec/specs/hot-reload/spec.md): `prism run --watch`: the files a session watches (the program's and the targets of its unresolved imports, nothing else of their directories), what a reload compiles, applies and keeps; an object is released by the descriptor it was made with, type ids survive reloads, and an object of a changed type fails the new type's tests; each overload has its own slot, and a name that becomes overloaded is named anew, which the reload says. Members and constructors of classes are reloaded like functions; a reload that changes a class's layout (its fingerprint covers each stored property's name, mutability, offset and type) runs `main` again in a fresh program, an app's event script going on after it, and so does one that changes a class's tables (a supertype, an overridable member, an override, a filler's convention); an override's body is swapped; a run that ends with an uncaught error waits for changes.
  - [`desktop`](openspec/specs/desktop/spec.md): apps in a native window: lifecycle, rasterization, text, input.
  - [`example-apps`](openspec/specs/example-apps/spec.md): the reference apps under `examples/`, their sessions and targets.
  - [`build-cache`](openspec/specs/build-cache/spec.md): the content-addressed cache behind `prism check` and `prism run`: check keys over a file's content and its direct imports' ABI hashes, unit entries that hold their file's summary, and one library entry for the units of a program's library files.
  - [`formatting`](openspec/specs/formatting/spec.md): `prism fmt`: the Kotlin conventions with the author's line breaks kept (a trailing comma keeps a list broken), comments kept, idempotency.
  - [`diagnostics`](openspec/specs/diagnostics/spec.md): the catalog of every compiler error code; a change that adds an error adds its code here.
  - [`system-invariants`](openspec/specs/system-invariants/spec.md): the 6 invariants, normative; design constraints that also cover subsystems not built yet (the memory one, "Memory Safety by Automatic Sharing", states the target of D-004).
- **Planned design: [`docs/architecture.md`](docs/architecture.md)**: parallel Phase 2 compilation, Tier 2, and the rest of the memory model (typed handles for graphs); its compose section is implemented and keeps the engine's design notes, with what lies beyond Milestone 2. A change that implements an item moves its requirements into `openspec/specs/` as delta specs and removes them from this document.
- **Progress: [`docs/north-star.md`](docs/north-star.md)** is the plan (mandate, gates, phases, status log); [`ROADMAP.md`](ROADMAP.md) is the backlog of follow-ups. [`README.md`](README.md) is the high-level vision.
- **History: `openspec/changes/archive/`**: completed change packets. Historical only and never authoritative: their delta specs and task lists are snapshots that may since have been superseded. Do not read them for current behavior. Consult them only when a spec's `rationale.md` does not say why a past decision was made.

---

## 4. Current Milestone & Focus
- **Milestone 1** (complete): Minimal Viable Bootstrap Compiler in Rust (`prismc` / `prism` CLI).
- **Milestone 2** (complete, 2026-10-19): First-class Jetpack Compose UI engine, reactive tree runtime, and native hot-reload framework. Its decision table, [`docs/decisions-for-review.md`](docs/decisions-for-review.md), is frozen history.
- **Current focus (owner mandate, 2026-11-14): production readiness.** The plan, its gates and its status are in [`docs/north-star.md`](docs/north-star.md); read it first. Major decisions are in [`docs/decision-log.md`](docs/decision-log.md). Self-hosting (the former Milestone 3) is no longer a goal; the language server and ahead-of-time builds stay.
- **The memory model is being migrated** to automatic sharing ([`docs/design/memory-model.md`](docs/design/memory-model.md), stages 0 to 7). Do not extend the ownership, borrowing, field-guard, keeper or outlives machinery unless that is your task; new features target the model of the design.

When writing or reviewing code, always ensure existing tests pass and new language features include executable test fixtures.

Naming: spell out new identifiers in full words (`Statement`, not `Stmt`); don't abbreviate for brevity's sake. Existing abbreviated names (`Expr`, `BlockExpr`, ...) stay until a change deliberately renames them.

---

## 5. Design Principles (from the user)

These weigh on every design decision, alongside the invariants of §2:

- **Compile speed is a primary criterion.** Stay as close to Kotlin and Jetpack Compose as possible, but when an inference or analysis would be expensive (global or cross-argument inference, super-linear or unbounded passes, per-instance re-checking), prefer a slightly more verbose explicit form. Every `design.md` states each decision's compile-time cost, and new stages get shapes in `crates/prism-cli/tests/compile_timing.rs` (see `openspec/config.yaml`).
- **Follow Jetpack Compose.** UI code mirrors Compose's APIs, parameter names, order and defaults, and its module split, as directories of small files named after Compose's own source files (`/prism/compose/{runtime,ui,foundation,layout,material3}/...`: `button`, `text`, `column`, `padding`). Document any deviation with its reason in the `ui` spec.
- **No composed modifiers.** Modifiers are plain data elements whose state lives in UI nodes, as in Compose's `Modifier.Node`. Never add an equivalent of the deprecated `Modifier.composed { }`, or any modifier that composes or remembers.
- **A file imports the files it depends on (2026-11-15).** A file's dependencies are exactly its import lines, so the build graph is read from the files themselves: no implicit visibility between files of a directory, no default imports, no index of names. Do not add a feature that makes a file depend on something its text does not name.
- **Small files (2026-11-15).** The file is the compilation unit, and builds are fast because units are small and independent. Keep library and example files to one component or concept, never grow a monolithic file, and treat the compiler's per-file cost as a cost to drive down.
- **Prefer the best long-term design.** Prism is unreleased, so breaking changes are fine when they lead to a better design.

---

## 6. Working Practices

[`docs/agent-workflow.md`](docs/agent-workflow.md) is the playbook for running several changes, alone or with subagents: the propose, implement, then review-and-archive loop (the fresh reviewer step finds real bugs); reconciling a packet with the main specs before applying it; sharing one checkout between agents; measuring on an idle machine; keeping `target/` small; and testing in real windows when it adds coverage, deliberately rather than with repeated unannounced launches on the user's screen. Subagents start from [`docs/agent-brief.md`](docs/agent-brief.md). Decisions go in each change's `design.md`; only major ones get an entry in [`docs/decision-log.md`](docs/decision-log.md).
