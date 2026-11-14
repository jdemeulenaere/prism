# Proposal: object-headers

## Why

Stage 1 of the memory-model migration ([D-004](../../../docs/decision-log.md), [`docs/design/memory-model.md`](../../../docs/design/memory-model.md), [`docs/design/studies/migration.md`](../../../docs/design/studies/migration.md) section 3). In the target every class instance, string, collection and stored closure is an object with a 16-byte header: a count word and a pointer to a static type descriptor. Stage 2 (`class`, shared function values) cannot start before that header exists, and the cycle collector cannot be built before objects can be traced.

Today's `Rc<T>` has the count alone, one word before the contents, and its drop glue is chosen statically. So:

- code that does not know the static type cannot release a share (the compose runtime needs a record per kept type, and writes the count word itself in `keep_share`);
- every unit that drops an `Rc<T>` generates the drop glue of `T` and of everything `T` reaches;
- dropping a long chain of shares ends in `panic: stack overflow`;
- a leak is reported as `allocation check: allocations still live at exit: 1 (16 bytes)`, with no type, no place and no hint that it is a cycle (gate 2 of [`docs/north-star.md`](../../../docs/north-star.md) asks for the leaked type and where it was created);
- nothing gives foreign code a way to hold a Prism object without knowing its layout, or to make one (gate 7, [D-006 and D-008](../../../docs/decision-log.md); [`docs/design/interop.md`](../../../docs/design/interop.md) section 9 lists what it asks of this stage).

This change puts the target's header and descriptor under today's `Rc<T>`. The language does not change.

## What Changes

- **Every share allocation is an object.** A 16-byte header sits right before the contents: the count word, then the address of a type descriptor of the contents' type. An `Rc<T>` value is still the contents' address, so every read through a share is unchanged. An object costs 8 bytes more than a share does today.
- **The count word's layout is fixed now**, with the bits later stages need: the count in bits 16 to 62; flags for static objects that are never freed, weak references, a shared-immutable state and "being destroyed"; four bits for the cycle collector; the sign bit kept free.
- **Type descriptors generalize slot type records.** One record format describes a type for the compose runtime's slots and for object headers: size, alignment, drop entry, trace entry, equality entry, reserved hash, text and method-table words, name, 256-bit fingerprint. A unit defines one per type it constructs a share of, keeps or remembers, named `<unit>#type(<type>)` (was `<unit>#slot-type(<type>)`).
- **Release goes through the object's descriptor.** No `Rc` type has drop glue of its own any more: dropping a share calls the runtime, which at zero runs the drop entry of the descriptor in the header and frees the size it gives. A unit that only passes, clones or drops shares of a type generates no glue for its contents.
- **Destruction never nests.** An object whose last share goes away while another object is being destroyed is destroyed right after it, in order. Dropping a chain of a million shares uses constant stack. **BREAKING** for the order of drop hooks of nested shared values (holder first, then what it held, level by level) and for shares dropped inside a hook of a shared value.
- **Trace entries.** A descriptor's trace entry enumerates the shares a value holds (fields, the current variant's payloads, nullables, boxes, list elements). It is what the leak report walks and what the cycle collector will walk.
- **Leak reports name types, places and cycles.** Under `--check-allocations`, after the line of live allocations: each leaked object's type and where it was created (the call of a `@TrackCaller` function such as `mutableStateOf` counts as the place), and the reference cycles among them, as a path of objects that hold each other.
- **Hot reload.** An object made before a reload keeps its descriptor and is released by the glue of its own layout, whatever code drops it and whatever the reload did to its type.
- **Retain and release are runtime entry points**, so the other runtime crates hold objects without knowing the header. The compose runtime stops writing count words.
- **What Rust interoperability asks of this stage** (requests 1, 2, 3 and 5 of `interop.md`; this packet replaces its `foreign-object-abi` packet). The header, the descriptor and the creation-site record become `#[repr(C)]` types of a new crate with no dependency and a version number, `prism-object`. A descriptor may be defined by any loaded library. A versioned **runtime table** gives foreign code `allocate`, `retain`, `release`, `hold` and `unhold`; under `--check-allocations` its entries check that an object is used on the thread that made it. References that foreign code holds are listed in the leak report with their label. Nothing is loaded and no binding is generated here: Rust tests play the library.
- **References are multiples of 16**, which keeps a uniform word for generic code possible (an object pointer, null, or an immediate with its low bit set); the design shows that the descriptor's entries and the entry points can be defined over such words.
- **The memory invariant changes with D-004**: `system-invariants`' "Pure Zero-Cost Memory Safety" becomes "Memory Safety by Automatic Sharing".

Not in scope: `class` and any syntax; closure environments, strings and lists as objects (stages 2 and 3); the cycle collector; weak references; the count optimizer; tracing through closure environments (a cycle through a callback is listed as a leaked object, not yet as a cycle); bindings, loading a Rust library, the uniform word itself. Two of interop's requests are follow-ups: promoting an environment as a runtime entry (stage 2, with shared function values) and a symbol lookup beyond the three runtime tables (interop's `rust-packages`).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `code-generation`: the object header and count word, the layout crate, type descriptors (replacing slot type records' format and name) and who may define them, allocation and release of shares through the runtime, trace glue, the object entry points and the runtime table.
- `execution`: destruction that never nests and its order; leak reports with types, creation sites, foreign objects, references held by foreign code and cycles; the thread check of the runtime table's entries.
- `hot-reload`: type descriptors stay mapped; an object is released by the descriptor it was made with.
- `compose`: a slot's type is a type descriptor; the runtime counts kept shares through the runtime's entry points.
- `system-invariants`: the memory invariant (D-004), and one clause of a scenario of the compose invariant that it contradicts.

## Impact

- A new crate, `crates/prism-object` (the layout's types, constants and versions; no dependency), listed in the root `Cargo.toml`.
- `crates/prism-runtime`: a new `object.rs` (`prism_rt_object_allocate`, `_retain`, `_release`, `_release_at`, the destruction queue, the object table and report of the allocation check, the runtime table and `prism_rt_runtime_table`), `functions.rs` (four entry points), `allocation.rs` (`finish_tracking` appends the object report), `output.rs` (`start` clears the destruction state). The allocator itself is untouched: objects are allocated and freed through `prism_rt_allocate` and `prism_rt_free`.
- `crates/prism-codegen`: `glue.rs` (share glue removed, `GlueKind::Trace`), `unit.rs` (descriptors replace `slot_type_record`), `lower.rs` (`RcAllocate`, drops of shares).
- `crates/prism-compose`: `slot.rs` (`SlotType` is the runtime's `TypeDescriptor`), `composer.rs` (`keep_share`).
- Tests: the stderr snapshot of one fixture (`execution/a-cycle-is-reported-as-a-leak`), five tests of `crates/prism-cli/tests/run_cli_tests.rs` that name `#slot-type(` or `#drop(Rc<`; about twenty-five new fixtures and Rust tests; two `compile_timing` shapes and one `share_timing` program.
- Documents at apply: `AGENTS.md` §2 item 5 and `openspec/config.yaml`'s context line (the invariant's summary), `docs/design/memory-model.md`'s stage table.
- No change to the language, the type checker, the borrow checker, the MIR, the ABI hash, type fingerprints or slot contracts.
