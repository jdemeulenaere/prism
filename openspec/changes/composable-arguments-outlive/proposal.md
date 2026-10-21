# Proposal: composable-arguments-outlive

## Why

C9 (`docs/milestone-2-review-notes.md`, "C9: composable arguments outlive their composable", agreed by the user on 2026-10-21: "let's go with this one. Please plan for it, implement it and adapt the examples accordingly") replaces the machinery that made callbacks work in composables (`attached` handles, weak captures of states, `capture` functions, state versions in kept borrows, comparable-lambda identity blocks) with one rule. The user: "I really just want the compiler to have some kind of understanding that in a `compose fun`, any `remember { }` variable or any parameter passed to your `compose fun` will/should outlive that function composable, allowing us to just pass references (of mutable or immutable objects, it doesn't matter) around", "lambda references like `onClick: &() -> Unit`", and "I don't want to do the hack with the 'weak ticket' for `MutableState`".

Today `onClick = { todo.toggle() }` in a row is `E5007` (an attached closure cannot hold the borrow `todo`), so rows forward identifiers to callbacks on a holder, states are captured through generational weak handles, and every borrowed argument carries a version word.

This is the fifth C9 packet, after `struct-field-defaults`, `mutable-fields-through-references`, `shared-references` and `writable-extension-properties`. `library-state` (the state as plain Prism) and `examples-with-model-objects` follow it.

## What Changes

- **Whatever is passed to a composable outlives it** (user direction 2026-10-21). The caller guarantees it at each reference argument, by where the argument comes from, and the callee may keep, capture and pass on its reference parameters freely:
  - a **durable place** (a remembered value, a top-level value, a shared-reference parameter of the caller, and paths from them through `val` fields, list elements and boxes, never through a `var` field) is passed as a plain pointer, for free;
  - a place reached through an **`Rc`** after its last non-durable step makes the composition keep a share of that `Rc` while the call's group lives (one count increment, none when it is the same share as last pass);
  - a **temporary** (`"Count: $n"`, `CounterModel()`, a lambda literal) or a **whole owned local** (a `val`, a by-value parameter) is moved into the composition at the call, kept by the group open at the call until the call runs again, and released at the end of that pass;
  - anything else (an element of a list held by a `var` field or a state, a field of an owned local, a borrow returned by a call, a part of a `&mut` parameter) is the new compile error `E4037`, whose help names `Rc`, passing the containing object, a copy or `remember`.
- **Callbacks are function references** (user direction 2026-10-21: "`onClick: &() -> Unit`"): a composable's callback parameter has type `&() -> Unit`; a closure given to it is a temporary kept by the composition; references are `Copy`, so one callback is forwarded to several children and captured by other callbacks. Calls go straight through the reference.
- **Kept closures capture what outlives them**: `Copy` paths of `val` fields are copied, durable places captured as plain pointers, paths through an `Rc` as shares, owned locals moved in; anything else is `E4037`. So `{ todo.toggle() }` in a row captures a pointer to the row's `todo`.
- **Skipping compares references by address** (user direction 2026-10-21): no version words, no state versions. A closure rebuilt with equal captures keeps its kept place, so its children skip. A remembered value computed again (changed keys, a reset by a reload) gets new storage, so every child given it reruns; the old value is released at the end of the pass.
- **Lambdas written in composable bodies are composition temporaries, and modifiers hold their callbacks**: a closure literal in a composable body given to a function-reference parameter of any callee, plain ones included (`Modifier.clickable { model.inc() }`), is kept by the group open at the call; `Modifier` is a keeper whose value holds the borrows of the callbacks it names, so `clickable`, `toggleable` and `Modifier.layout` stay plain functions, as in Compose, and a modifier cannot be remembered or stored in a state with its callback (`E5008`, `E5007`).
- **Compositions hold their content**: `composition`, `setContent` and `runApp` take their content by value; a closure given there owns its environment and may hold borrows, which the composition then holds (`E5006`, `E5008` as today when it outlives them; `E5007` when it is stored where borrows are not tracked).
- **Removed** (user direction 2026-10-21): `attached` (modifier, function-type flag, coercions, registration temporaries, `E5010`), weak captures, `capture fun`, `WeakReference`, `weak()` and `get()`, version words, `state version`, the comparable-lambda identity blocks and the descriptors' fifth word, and the receiving-site lambda comparison of `comparable-borrowing-lambdas`. `E5010` is retired.
- **The examples keep running**: `attached` callbacks become `&` references; the todo app keeps `MutableState<List<Rc<Todo>>>` items and passes its holder to the screen (a state's value is not durable); the reference counter shares its state through an `Rc`.
- **Not in scope**: `MutableState` as plain Prism (`library-state`), the examples' model objects and README (`examples-with-model-objects`), keeping composable content lambdas (`content: compose () -> Unit` stays by value and not keepable), by-value parameters kept by the callee.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `references`: arguments of composables outlive them; durable places; kept closures' captures; compositions holding their content's borrows; the weak-capture, attached and registration rules removed.
- `compose`: kept arguments, temporaries, shares and lambdas in the caller's group; comparison by address; remembered values computed again; restart and reload soundness; content of compositions; versions, weak references, handler registrations and comparable lambdas removed.
- `type-system`: callback parameters as function references; `attached` function types removed.
- `ownership`: built-in `Copy` types without `attached`.
- `syntax`: the `attached` and `capture` modifiers removed.
- `typed-tree`: argument keep kinds and capture kinds recorded; weak captures and attach coercions removed.
- `mir`: composable calls keeping temporaries and shares; versions, weak captures, registrations, plain views and comparable lambdas removed.
- `code-generation`: no version words; function references as pointers; kept temporaries and shares in slots; attached handles, weak words, kept-lambda records removed.
- `standard-library`: `@Keeper` and `@DrivesComposition` without `attached`; capture functions and `WeakReference` removed; composable modifier factories.
- `ui`: callback parameters as function references; composable `clickable`, `toggleable` and `Modifier.layout`; handler misuse.
- `compilation-and-abi`, `formatting`, `execution`, `hot-reload`, `example-apps`: `attached` and `capture` removed; examples adapted.

## Impact

- `crates/prism-ast`, `prism-parser`, `prism-formatter`, `prism-abi`: `ParameterKind::Attached`, `capture fun` and their ABI text removed.
- `crates/prism-typed-tree` (`Type::Fn`'s attached flag, `CoercionKind::{Attach, PlainView}`, `CaptureMode::Weak` removed; `ArgumentKeep`, `CaptureMode::{Pointer, Share}` added), `crates/prism-typechecker` (new `durability.rs`; `captures.rs`; `checker.rs` coercions; `E4037`).
- `crates/prism-mir` (`Rvalue::{Attach, Handle, PlainView}`, registration locals, version locals, `CaptureIdentity` removed; keep operations added), `crates/prism-borrowck` (`escapes.rs` without attached and weak rules; keepers holding content borrows), `crates/prism-compose-transform` (`identity.rs` replaced by the typed tree's keep kinds; `stability.rs`, `rewrite.rs`, `restart.rs`).
- `crates/prism-compose` (`handlers.rs` becomes kept temporaries and handler registrations by reference; `state.rs` without versions and weak upgrades; entry points), `crates/prism-ui` (registrations), `crates/prism-runtime` (`function_value.rs`: four-word descriptors), `crates/prism-codegen` (`unit.rs`, `glue.rs`, `lower.rs`, `contract.rs`).
- `library/prism/compose/{runtime,ui,foundation,material3,layout}.prism`; `examples/apps/{counter,todo}`, `examples/demo/ui/ui.prism`, `examples/run/{main.prism,compose/counter.prism}`, their sessions.
- `openspec/specs/diagnostics/spec.md` (`E4037` added; `E5010` retired; `E4017`, `E4028`, `E4029`, `E5006`, `E5007`, `E5008` texts); many fixtures; compile-timing shapes `durable-arguments` and `kept-callbacks` replacing `borrowed-arguments`, `comparable-lambdas`, `weak-captures`, `shared-handlers` and `plain-registrations`.
