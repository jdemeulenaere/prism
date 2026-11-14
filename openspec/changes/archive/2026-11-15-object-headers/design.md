# Design: object-headers

## Context

See `proposal.md`. Stage 1 of the migration of [D-004](../../../docs/decision-log.md): the target's object header and type descriptor, under today's `Rc<T>`. The sources are [`docs/design/memory-model.md`](../../../docs/design/memory-model.md) ("Objects have a 16-byte header"), [`docs/design/studies/migration.md`](../../../docs/design/studies/migration.md) (section 2, "Objects and descriptors", "Glue and hooks", "Hot reload and the build cache"; section 3, stage 1) and [`docs/design/studies/prior-art.md`](../../../docs/design/studies/prior-art.md) (sections 5 and 8, answers 4, 7 and 10 of (c)). Every decision here is the owner's (D-003); none was taken by the user.

**Revision (2026-11-14, same day).** The packet was first committed as `337bd3df`. The orchestrator then folded four of the interop design's requests into it and asked that a uniform word for generic code stay possible. That added the crate `prism-object` (D3), the runtime table, the thread check and held references (D12, D9), the guarantee that a reference is a multiple of 16 (D1), and D15; six requirements and a task group. No earlier decision changed.

**Baseline.** The main specs and the code as of `a1185f8d` (2026-11-14), which accepted [`docs/design/interop.md`](../../../docs/design/interop.md) (D-008). Its section 9 lists six requests to this stage; requests 1, 2, 3 and 5 are folded into this packet, which replaces that design's separate `foreign-object-abi` packet, and requests 4 and 6 are follow-ups (D12). The representation of generic code is under study (D-007, "Open"): the owner is about to decide that generic code is compiled once over a uniform word; D15 shows that nothing here forecloses it. Another agent is replacing the allocator inside `crates/prism-runtime` at the same time (the packet `pool-allocator`, stage 0); `prism_rt_allocate` and `prism_rt_free` keep their signatures, and this design calls nothing else of `allocation.rs` but `finish_tracking`, `start_tracking` and the `CHECKING` flag. Its pool serves requests aligned to at most 16 from 16-byte size classes, and under the allocation check it fills freed memory and keeps it in a quarantine, so a release of an object that was already freed shows as `freed memory was written`. The implementer re-reads that file first (task 1.1).

**Reconciliation (apply, 2026-11-14).** Re-read at `ca7d2781`, after `pool-allocator`, `kotlin-spellings` and `kotlin-format` landed (the first two implemented and under review, not archived yet) and `uniform-words` was proposed on top of this packet.

- **The specs.** Every MODIFIED block was compared with the main text by script (the requirement's body against the main one, line by line): each differs from main only where this packet means it to, and keeps every scenario. No ADDED requirement exists in main. One block moved: `system-invariants`' "First-Class Compose Primitives and Native Hot Reload" is also modified by `kotlin-spellings` (its first sentence now names `@Composable fun`), which archives before this packet; the block here is re-based on that text and changes only the clause of "State owned by data". If the order were reversed, `kotlin-spellings`' block would have to take this packet's clause. `kotlin-spellings`' other deltas and `pool-allocator`'s (ADDED requirements only) touch no requirement this packet modifies.
- **Spellings.** Dumps and diagnostics print `Boolean` and `@Composable`; `Bool` and `compose fun` are still accepted in source, so the scenarios of this packet that write `compose fun` run as written, and a descriptor of a `Bool` is named `<unit>#type(Boolean)`. No scenario of this packet names a type whose printed spelling changed.
- **The allocator.** `prism_rt_allocate(size, alignment)` and `prism_rt_free(pointer, size, alignment)` kept their signatures. A request of at most 1,024 bytes aligned to at most 16 comes from the per-thread pool, whose blocks are all aligned to 16 (`pool::BLOCK_ALIGNMENT`); any other request goes to the system allocator with the alignment asked for. `prism_rt_object_allocate` asks for `max(16, alignment)`, so the allocation, and with it the reference at offset 16, is a multiple of 16 on both paths: D1's guarantee holds by the request, not by luck of the platform's `malloc`. The size classes are 16 bytes apart up to 256, so an object of `16 + size` bytes takes a block of `16 + size` rounded up to 16 where a share took `8 + size` rounded up: the block is 16 bytes larger when the contents' size modulo 16 is 1 to 8 (an `Rc<Int>`: a 16-byte block before, 32 now) and the same otherwise, 8 bytes on average, as D1 says. The check's map and its leak line still count the bytes asked for (24 for a one-word object), as the scenarios state.
- **The allocation check.** It now fills fresh memory with `0xAA` and freed memory with `0xDD`, and keeps freed blocks in a quarantine; `finish_tracking` gives up to three lines (the finish report and held accesses, the live allocations, `freed memory was written`). The object report goes after the line of live allocations and before the line of a write to freed memory, and runs before the quarantine is emptied, since it calls trace entries of live objects only. A queued object (D7) is not freed yet, so threading the queue through its count word does not write freed memory; a release of an object that was already freed does, and is reported. `allocation.rs` also has a second flag, `INSTRUMENTED` (allocations tracked or counted); the object table reads `CHECKING` through an accessor, as planned.
- **Order of work.** `pool-allocator`'s reviewer is still in `crates/prism-runtime` (`pool.rs`, the quarantine). Until its archive commit, this apply creates `object.rs` and the entries of `functions.rs` and `lib.rs`, and edits nothing of `pool.rs` or `allocation.rs`; the groups that touch the check (6, 7.2, 7.3, and the clearing of the object table in `start_tracking`) come after it, so groups 3, 4 and 5 land before group 6 as planned and the fixtures of 4.5 that need the report's lines are blessed in group 6.
- **Functions the tasks name.** All exist under the names given: `slot_type`, `kept_type`, `slot_type_record`, `caller_location`, `lower_named`, `lower_glue` (`unit.rs`); `allocate_share`, `clone_share_inline`, `drop_share`, `clone_share`, `free_share`, `share_allocation`, `needs_glue`, `parts`, `begin_element_loop` (`glue.rs`); `BuiltinFunction::RcAllocate`, `BodyLowering::caller_location`, the `TerminatorKind::Drop` arm (`lower.rs`); `Composer::keep_share`; `finish_tracking`, `start_tracking`, `report_check_failure`, `test_lock`; `clear_accesses` in `start` (`output.rs`); the five tests of `run_cli_tests.rs`; `entry_points` (`externals.rs`); the six `compile_timing` shapes.
- **Checked again after the two archives.** `kotlin-spellings` was archived during this apply (`419830c7`) and `pool-allocator` after it (`28daf003`); the comparison by script was run again after each: every MODIFIED block still differs from the main text only where this packet means it to, the block of the compose invariant now matches main's first sentence, and no ADDED requirement exists in main. The groups that touch the allocation check (6, 7.2 and 7.3) were committed after the second archive.
- **`uniform-words`** (proposed at `e88fe45c`) takes this packet as given and names `UnitContext::type_descriptor`, `OBJECT_LAYOUT_VERSION`, `RUNTIME_TABLE_VERSION`, the `object-descriptors` and `traced-fields` shapes and the flag load in `prism_rt_object_allocate`; those names are kept.

Current state, read from the code:

- **A share.** `Rc<T>` is one pointer to the contents of an allocation whose count word sits right before them (`share_allocation`, `allocate_share` in `crates/prism-codegen/src/glue.rs`). A clone is four instructions in place (`clone_share_inline`). A drop calls the unit's own `<unit>#drop(Rc<T>)` (`drop_share`), which decrements and, at zero, calls `<unit>#drop(T)` directly and frees with a size it knows statically. So every unit that drops a share of `T` generates both functions, and the glue of everything `T` reaches.
- **Slot type records.** `SlotType` (`crates/prism-compose/src/slot.rs`) is 80 bytes: fingerprint, size, alignment, drop entry, equality entry, name. `UnitContext::slot_type_record` (`crates/prism-codegen/src/unit.rs`) defines one per kept or remembered type on first use, in two variants: `<unit>#slot-type(<type>)` with equality glue and `<unit>#kept-type(<type>)` without.
- **The compose runtime knows the share's layout.** `Composer::keep_share` (`crates/prism-compose/src/composer.rs`) increments the word before the contents itself.
- **Leaks.** `finish_tracking` (`crates/prism-runtime/src/allocation.rs`) prints one line, the number of live allocations and their bytes.
- **Depth.** Drop glue recurses and checks the stack, so a chain of a million shares ends in `panic: stack overflow` (checked with today's binary).
- **Hot reload.** Every channel between code of two versions carries a type fingerprint (slot contracts, top-level value records, slot type records), so an object of a changed type never reaches code compiled for the new definition, and glue is local to units, so old frames drop with old glue. Nothing in the object itself says how to drop it.

## Goals / Non-Goals

**Goals:**
- The header and descriptor of the target, exactly, so that stages 2 to 6 and the cycle collector add no word and move no bit.
- Release that needs no static type, and that cannot overflow the stack.
- Leak reports good enough for gate 2: the type, the place, the cycle.
- No regression in the cost of a share taken and dropped; a bounded, measured cost per object created and destroyed.
- Less generated code than today, not more.
- What Rust interoperability asks of this stage: the layout as a crate of its own, descriptors that any library can define, a runtime table with the object entry points, and foreign holders in the leak report.
- Nothing that forecloses generic code over a uniform word.

**Non-Goals:**
- Any change to the language, the type checker, the borrow checker, the MIR or the ABI.
- Closure environments, strings, lists and boxes as objects (stages 2 and 3). They stay plain allocations, anonymous in the leak report.
- Tracing through closure environments (D8), the cycle collector, weak references, shared-immutable objects: bits and entries are reserved, nothing is built.
- Inlining the release fast path, or any removal of counts (stage 5).
- Bindings, the `prism` support crate, loading a library and handing it the table (interop's later packets). This packet builds what they stand on and tests it from Rust tests.
- The uniform word itself (D15).

## Decisions

### D1. An object is its contents preceded by a 16-byte header; a reference is the contents' address

```
allocation:  [padding] [count word] [descriptor] [contents ...]
                        -16          -8           ^ the Rc<T> value
```

The header is two 8-byte words right before the contents: the count word at minus 16, the address of a type descriptor of the contents' type at minus 8. The allocation is aligned to `max(16, alignment of T)` and its size is `max(16, alignment) + size of T`; every type has an alignment of at most 8 today, so there is no padding, the contents are at offset 16 of a 16-aligned allocation and the size is `16 + size`. The descriptor word never changes while the object lives.

So a reference is always a non-zero multiple of 16. `docs/design/interop.md` asks for it (a Rust value aligned to 16 can be an object's contents), and so does a uniform word (D15: the low bits of a word tell an object from an immediate). It costs nothing: the pool's size classes are 16 bytes apart and the system allocator aligns to 16 already.

The reference stays the contents' address, as today, so "reads through a share are those of a box" still holds: field offsets, the conversion of an `Rc<T>` to a `&T`, patterns and equality need no new case. That is also what stages 2 to 6 need, since a class is lowered as a share of a struct and judged by the machinery that handles `Rc<struct>`.

**Run-time cost.** 16 bytes per object, 8 more than a share today (which already has the count word). 3,000 objects cost 24 KB more.

Rejected:
- **A reference to the header, fields at plus 16** (Swift, Lean): every dereference, every lending of a share as `&T` and every `Heap`-shaped path would need its own case, for nothing: negative offsets cost the same.
- **The count alone, the descriptor in each reference** (a fat reference): doubles every field that holds an object.
- **A 32-bit descriptor index next to a 32-bit count**: saves 8 bytes but needs a table that every JIT module registers into and that hot reload must version, and a 32-bit count can overflow (D2).
- **The descriptor first, the count next to the contents** (keeping today's minus 8): no measurable difference; the design documents say "a count word and a pointer to a type descriptor", in that order.

### D2. The count word: the count in bits 16 to 62, flags below, the sign bit free

| Bits | Meaning | In this change |
|---|---|---|
| 63 | zero | reserved: a later stage can send "not a plain thread-local count" to a slow path with one sign test |
| 16 to 62 | the number of references | one reference is `1 << 16` = 65536 |
| 8 to 15 | zero | reserved |
| 4 to 7 | the cycle collector's marks: two colour bits, "in the candidate buffer", "can be in no cycle" | reserved, zero |
| 3 | being destroyed | set, with a count of one, while the drop entry runs (D7) |
| 2 | immutable and shared between threads | reserved, zero |
| 1 | a weak reference to the object exists | reserved, zero |
| 0 | static: never destroyed, never freed | honoured by the runtime; no static object is made yet |

Taking a reference adds 65536; giving one up subtracts it and tests `word < 65536`, one unsigned comparison that ignores the flags. A flag is never changed by counting.

Why each reservation, so that later stages do not reopen the layout:

- **Static objects** (string literals and empty collections in stage 3) start with a count of 2^46, the word `0x4000000000000001`. Counting on them needs no test: 2^46 unbalanced releases cannot happen. If a count bug did bring one to zero, the destroy path sees bit 0 and leaves it alone. This is the "count of 2^62" of the migration study, with the flag added so that the leak report and the collector can recognise a static object without an address test.
- **Weak references** are a library class for caches and observers (`memory-model.md`, point 8), so they are rare: one bit, and a side table keyed by address that destruction clears when the bit is set. No weak count is needed in the header, and an object's memory is still freed when its last reference goes.
- **Shared immutable** (prior art, (a) 8 and (c) 5): bit 2 names the state; bit 63 is kept free so that, if such objects need atomic or immortal counts, release finds them by making its one comparison signed. Nothing here decides between those designs.
- **The collector** (Bacon and Rajan's trial deletion, prior art section 8) needs a colour and a "buffered" mark per object, and a release path that can test "buffered or acyclic" on the word it has already loaded: bits 4 to 7.
- **Being destroyed** makes a retain and release pair during an object's own destruction harmless: the word holds a count of one meanwhile, so the pair does not reach zero again. No Prism source can do that today (a hook gets a borrow of the contents, never a share); a class destructor that sees `this` (stage 2) and foreign code can. A count other than one when the drop entry returns is a reference that escaped; this change only asserts it in debug builds of the runtime, and the stage that makes it reachable turns it into an error.

The count cannot overflow: 2^47 references need 2^50 bytes of memory to be held in.

Rejected:
- **The count in the low bits, flags above**: taking a reference adds 1, which reads better, but the zero test then needs a mask, and a count bug (an underflow) would corrupt flags instead of landing in the reserved sign bit.
- **A 32-bit count and 32 bits of flags**, counted with 32-bit loads and stores: 2^32 references to one object fit in 32 GiB, so the count would need an overflow test on every retain to keep gate 2 ("no memory unsafety reachable from Prism source").
- **Swift's encoding** (the stored count is one less, so the decrement itself underflows into the sign bit): saves one comparison per release and makes "a fresh object has a count word of zero" a trap for every reader of this code. The out-of-line release (D6) makes the saving invisible.
- **A weak count in the header** (Rust's `Rc`): 8 more bytes per object, or a narrower strong count, for a feature most objects never use.

**Compile-time cost.** None: two constants.

### D3. The type descriptor: one record format for object headers and for slots

`TypeDescriptor` is a `#[repr(C)]` struct of the new crate `prism-object` (below), 112 bytes aligned to 8:

| Offset | Field | |
|---|---|---|
| 0 | `size` | of a value of the type: an object's contents, or a slot's value |
| 8 | `alignment` (32 bits) | |
| 12 | `flags` (32 bits) | bit 0: no value of the type can be part of a reference cycle, so nothing needs to trace it; the other bits zero, reserved (variable-size objects, "its drop runs a destructor") |
| 16 | `drop` | `fn(value)`: drops a value in place, hooks included, without freeing the memory that holds it; null when the type needs no drop |
| 24 | `trace` | `fn(value, visit, context)`: D8; null when the type can hold no share |
| 32 | `equals` | `fn(left, right) -> u8`: the type's `==`; null when the defining unit needs none (D4) |
| 40 | `hash` | reserved, null (maps and sets, stage 3) |
| 48 | `text` | reserved, null (`toString` in shared instances) |
| 56 | `methods` | reserved, null (interface method tables) |
| 64, 72 | `name`, `name_length` | the type as dumps and reports print it (`main::Todo`) |
| 80 | `fingerprint` | the 256-bit type fingerprint of `hot-reload` |

What destruction reads (size, alignment, drop) and what the collector will read (trace) share the first cache line with the entries of dynamic dispatch; the name and the fingerprint, read by dumps and by matching after a reload, are in the second.

It generalizes `SlotType`: the same fields, four more words for entries and a flags word. `prism-compose` uses it as its slot type (`pub use prism_runtime::TypeDescriptor as SlotType`), so a slot's type and an object's type are one concept, and `SlotType::matches` (same record, or same fingerprint, size and alignment) becomes the one rule for "the same type in two loads of a module".

Generated code sets bit 0 of the flags exactly for a type that can hold neither a share nor a function value. It is not the same as a null trace entry: a struct that holds a closure has no trace entry in this stage (D8) and can very well be in a cycle through it. The collector will skip flagged objects, and a foreign library can flag its own types (`interop.md` asks for a "never trace" flag).

**The layout is a crate of its own, `crates/prism-object`** (interop request 1). It depends on nothing and holds only `#[repr(C)]` types, constants and pointer arithmetic: `ObjectHeader` (the count word, then the descriptor's address), the count word's constants (D2), `TypeDescriptor`, `Location` (a creation site: file, line, column; today's `prism_runtime::CallerLocation`, which becomes a re-export), `RuntimeTable` (D12), and two version numbers. `OBJECT_LAYOUT_VERSION`, 1, changes whenever the header, the count word or an existing field of the descriptor changes; `RUNTIME_TABLE_VERSION`, 1, rises with each entry appended to the table. `prism-runtime` depends on it and on nothing else, so it stays linkable into ahead-of-time executables; what allocates, counts and destroys stays in `prism-runtime` (`object.rs`). A foreign library depends on `prism-object` alone, and never links the runtime.

**Every entry that takes a value takes the address of a value of the descriptor's type**: drop, trace and equality today, hash and text when they get their signatures. No entry takes a value in registers, a header or a count. For an object, the address of its contents is its reference, so an entry of the descriptor in an object's header is called with the reference itself. D15 relies on this.

A descriptor describes a *type's values*. The header of an `Rc<T>` object points at the descriptor of `T`; a slot that holds an `Rc<T>` has the descriptor of `Rc<T>` (8 bytes, whose drop entry is `prism_rt_object_release_at`).

The record can grow at its end in later stages (a supertype link, say) without moving a field. Stage 2's environments fit as they are: an environment object's descriptor has the size and alignment of the environment's layout, the name of its closure, a fingerprint over its captures, the captures' drop as its drop entry (today's `#drop-environment` without the free), today's `#equals-environment` as its equality entry (it already takes two addresses for an allocated environment) and the captures' trace.

Rejected:
- **The layout types inside `prism-runtime`** (this packet's first draft): a Rust crate whose macro emits descriptors would have to link the whole runtime, or copy the struct and hope it matches.
- **Keeping `SlotType` and adding a second record for objects**: two formats for one thing, and stage 4 (compose keeps objects by sharing) would have to merge them.
- **The fingerprint first, as in `SlotType`**: it would push the drop entry to the second cache line of every destruction.
- **A table of offsets instead of a trace function**: D8.
- **Hash and text entries implemented now**: nothing calls them before stage 3; their signatures are decided there.

**Compile-time cost.** 112 bytes of data and at most four relocations per record, against 80 and three today. One more crate in the workspace, of a few hundred lines with no dependency: it builds first and in parallel with the front end.

### D4. A unit defines one descriptor per type it needs, with the entries its own code needs

`UnitContext` gets `type_descriptor(ty, entries)`, replacing `slot_type`, `kept_type` and `slot_type_record`. It declares the data `<unit>#type(<type>)` on first use and records the union of the entries asked for: drop and trace for the contents of a share the unit constructs; drop and equality for a type its composed MIR keeps or remembers; drop alone for a value kept for readers. The records are defined once, after the unit's bodies are lowered and before its glue is, in order of their symbols, so a unit has one record per type whatever asked for it, and the output is deterministic.

Records stay local to their unit (`Linkage::Local`), like glue: a unit's code depends only on its own MIR and its imports' ABIs. Two units that construct shares of one type have two records, equal by fingerprint.

A unit that only passes, clones or drops shares of a type defines no descriptor and, since release goes through the object's header (D6), no drop glue of the contents. Checked on today's compiler: for `lib/user.prism` constructing an `Rc<User>` and `app/main.prism` cloning and dropping it, `app/main` generates `#drop(Rc<lib/user::User>)` and `#drop(lib/user::User)` today and will generate neither; `lib/user` generates no glue today and will generate `#drop(lib/user::User)`.

The symbol changes from `#slot-type(` to `#type(`: three spec scenarios and four assertions of `run_cli_tests.rs` name it.

Rejected:
- **One exported descriptor per type, defined by the unit that declares the type**: fewer records and glue once per program, but a unit's data would depend on another unit's data (a new kind of link and reload dependency), and instances of generic types have no declaring unit. It becomes attractive in stage 6, when descriptors of classes must be complete anyway; the matching rule already allows it.
- **Complete descriptors now** (always an equality entry): equality glue for every constructed type, used by nothing. The `kept-type` variant exists today for exactly that reason.
- **Three records per type** (object, slot, kept), defined on first use as today: simpler to write, but "the descriptor of `T` in this unit" would mean three things.

**Compile-time cost.** Per unit: one record per type constructed in a share, kept or remembered (before: per type kept or remembered). Drop glue of `T` moves from every unit that drops an `Rc<T>` to every unit that constructs one, and the per-type `#drop(Rc<T>)` functions disappear, so programs that construct in few places and drop in many generate less code. New: one trace function per constructed type that can hold a share (D8).

### D5. Shares are allocated by `prism_rt_object_allocate(descriptor, site)`

Constructing a share evaluates its argument, calls `prism_rt_object_allocate` with the address of the contents' descriptor and of a caller location record, and moves the value into the object it returns. The runtime reads the size and alignment from the descriptor, allocates through `prism_rt_allocate`, writes the count word (65536) and the descriptor word, and, under the allocation check, records the object with its site (D9). Generated code never writes a header; it only adds to and subtracts from count words.

The site is the record `UnitContext::caller_location` already builds for `@TrackCaller` calls (file, line, column; `prism_object::Location`). A foreign library passes a `Location` of its own source, or null. In a body annotated `@TrackCaller` the construction passes the location the body received, as its run-time errors already do (`BodyLowering::caller_location`), so a state made by `mutableStateOf(0)` is reported at the program's call and not inside `library/prism/compose/runtime.prism`.

**Run-time cost.** The call takes two addresses where it took two constants; the runtime does two loads and one more store than today's inline write of the count. Without the check the site is ignored. Measured with the destruction path, below.

**Compile-time cost.** One call per construction, as today, and one location record (24 bytes) per construction site, shared per line and column.

Rejected:
- **Writing the header in generated code and telling the runtime the site only under the check**: generated code would differ with a run option, which would then have to enter the build cache's keys, or every construction would make two calls.
- **Finding the site from the return address**: needs an address-to-location table per unit, which nothing else needs (runtime errors pass their location).
- **The site in the header**: 8 more bytes in every object of every run, for a development report. The migration study puts it in the check's side table.

### D6. Retain in place, release through the runtime; no share type has glue of its own

- A clone stays in place (`clone_share_inline`): load the count word at minus 16, add 65536, store.
- A drop calls the runtime: `prism_rt_object_release(reference)`, or `prism_rt_object_release_at(place)` where glue takes a value's address. `UnitContext::glue(GlueKind::Drop, Rc<T>)` gives `Glue::Runtime("prism_rt_object_release_at")`, as a `String`'s drop glue is `prism_rt_string_drop`; so struct, enum, nullable, list and environment glue, slot type records and top-level value registrations drop shares with no new case. A body that drops a share held in a variable passes the reference to `prism_rt_object_release` instead of spilling it.
- `drop_share`, `free_share`, `share_allocation` and the per-type `#drop(Rc<T>)` functions are deleted.

`prism_rt_object_release` subtracts 65536, stores, returns when the word is still at least 65536, and otherwise destroys the object (D7).

**Run-time cost.** For a share that is not the last, the callee does what today's glue does without its stack check. Measured on the reference machine with a Rust model of both shapes (20 million iterations, best of 9, the machine 89% idle; the model was a scratch file and is not kept): a share taken and dropped costs 1.03 ns in today's shape (the place's address passed to a per-type function) and 0.76 ns in the new one (the reference passed to the release entry). `share_timing.rs` must confirm on generated code that the pair stays within 0.2 ns of today's (1.11 ns in the migration study).

**Compile-time cost.** One call per drop site, as today; fewer functions per unit.

Rejected:
- **Decrement and test in place at every drop, a cold call at zero**: the fastest pair (0.3 to 0.5 ns in the migration study), at five more instructions and two more blocks per drop site, in the stage (`clif`) that is already the largest part of a build. The 1,000-item typing frame would gain 0.6 µs of 1.2 ms. Stage 5 owns that trade, with numbers; it needs no change of layout or runtime.
- **Keeping `#drop(Rc<T>)` and calling the runtime at zero**: keeps a function per share type per unit, and a second way to reach destruction.

### D7. Destruction goes through the header's descriptor and never nests

`destroy(object)`, reached only from the release entry when a count reaches zero:

1. A static object (bit 0) is left alone.
2. If an object is already being destroyed on this thread, the object is appended to the thread's queue and the call returns. The queue is threaded through the count words of the queued objects, which are dead, so queueing allocates nothing and cannot fail.
3. Otherwise, in a loop: set the count word to "one reference, being destroyed"; call the descriptor's drop entry on the contents when it has one (the type's drop glue: its hook, then its parts); free `max(16, alignment) + size` bytes at the allocation's start, both read from the descriptor; take the next object from the queue, until it is empty.

So at most one object is being destroyed per thread, whatever the hooks do, and the stack used by dropping a chain of shares does not depend on its length. The queue is first in, first out, and is empty again before the release that started the destruction returns: a destructor never runs later than the statement that dropped the last reference.

What changes for programs (each checked on today's compiler, which prints the first of each pair):

- A chain of a million shares: `panic: stack overflow` becomes a clean exit.
- Shared values that hold shared values are destroyed level by level: for `a` holding `b` and `c`, and `b` holding `d`, hooks print `a b d c` today and `a b c d` after. The holder is still first, and what one object held is still destroyed in the order of its fields.
- A share dropped inside a hook of a shared value (or in a function that hook calls) is destroyed after that value, not at once: `drop temp, hook, drop inner` becomes `hook, drop temp, drop inner`. A hook of a value that is not in an `Rc` is unchanged, because no object is being destroyed while it runs.

No existing fixture is expected to change: the two fixtures that both declare a hook and share values (`code-generation/shares-in-a-generic-body`, `execution/shares-held-by-a-list-and-a-closure`) share one object each. The first full test run of task group 4 confirms it.

The third change is the one to weigh. It buys the invariant "one destruction at a time": a destructor never runs in the middle of another destructor, a library class that wraps a foreign value (D12) is never re-entered by the destruction of something it released, and the stack bound holds for any hook. In the target, hooks exist only on library classes, which are always objects, so the rule is uniform there; the difference between a hooked struct inside an `Rc` and outside one lasts until stage 7 removes hooked structs.

A runtime error in a hook ends the program, or under `--watch` the run, with objects still queued; `prism_runtime::start` clears the thread's destruction state as it clears the access stack.

**Run-time cost.** Measured with the model of D6: an object created and destroyed costs 1.5 ns more than today when one type is destroyed in a row (18.7 to 20.2 ns with the system allocator, 4.6 to 6.1 ns with a size-class free list like stage 0's): one thread-local lookup, the descriptor's loads, one indirect call. When four types alternate at random at the single destroy site, the indirect call mispredicts and the cost is 7.5 to 9 ns more than today (27.5 ns and 12.3 ns); that is the upper bound, and real programs destroy runs of one type. Releasing a chain of 1,000,000 objects through the queue takes 4.3 ns per object, the free included. `share_timing.rs` gets a create-and-destroy program to confirm the first figure on generated code (target: at most 3 ns over today's).

Rejected:
- **Recursion, as today**: the stack overflow the migration study lists as a risk to retire before long chains of objects are common.
- **Depth-first order with an explicit stack driven by trace entries**: the order would be today's, but a trace entry cannot drop the strings, boxes and lists between an object's shares, in declaration order; it would need a second drop protocol beside drop glue.
- **Recursion to a fixed depth, the queue beyond**: keeps today's order for shallow structures, at the price of an order that depends on how deep the release happens to start.
- **A last-in, first-out queue**: reverses the order in which one object's fields are destroyed.
- **Running a hook's own releases at once** (a bracket around each hook call): keeps hook bodies uniform, but lets destruction nest and recurse through hooks without bound, and costs two runtime calls per hooked drop in every glue function.
- **A budget per frame** (prior art, risk 5): not while hooks print and tests observe when; it can be added to the queue's loop when destructors are library-only.

### D8. Trace entries are glue that visits each share a value holds

`GlueKind::Trace`, `<unit>#trace(<type>)`, with the signature `(value, visit, context)` where `visit` is `fn(context, reference)`. It walks a value as drop glue does and calls `visit` once for each share that is not `null`: in a struct's fields, in the payloads of an enum's current variant, in a nullable that is present, in a box's contents, in each element of a list. It does not enter the object a share refers to: the walker owns the traversal, which is what a collector that marks needs. `needs_trace(ty)` is true for a type that reaches an `Rc` through those; other types have a null entry and no glue. Trace glue checks the stack on entry, like all glue, because it recurses through boxes.

It does **not** follow function values. A closure's environment is not an object yet, and a function value's holder cannot tell what its environment word is (a frame address, an allocation, an inline share) without the closure's descriptor. Stage 2 turns stored environments into objects with a descriptor of their own (D3), and then a function value in a traced value is one more reference to visit. Until then a share held by a closure is a reference the report cannot see (which is why a type that holds a function value is not flagged as free of cycles, D3): a cycle through a callback is reported as a leaked object with its type and site, but not named as a cycle (execution, "A leaked object names its type and creation site").

**Compile-time cost.** One small function per type that is constructed in a share and can hold one, plus those of the parts it reaches through fields, boxes and lists; nothing for leaf types. It is the drop glue's walk with one call per share, so linear in the fields reached. Shapes: `object-descriptors` and `traced-fields`, below.

Rejected:
- **A table of offsets** (what most collectors use; no code to generate): Prism values hold enums whose payloads depend on a tag, nullables with a tag byte, lists whose length is in the value and boxes to follow, so a table needs a small interpreter and an encoding for each of those, where the drop glue's walk already exists.
- **Tracing through closures now**, with a fifth word in each closure's descriptor: it would find the most common real cycle one stage earlier, with a per-closure trace function that stage 2 replaces by the environment object's own descriptor. The brief for this stage defers it; D8 is where a reviewer may disagree.
- **A trace that recurses into objects**: the walker could neither mark nor bound the traversal.

### D9. The leak report: an object table in the allocation check, grouped lines, cycles by strongly connected components

Under `--check-allocations`, `prism_rt_object_allocate` records each object in a table of `object.rs` (the contents' address to its descriptor, its site, its ordinal, which is the number of objects made before it, and the thread that made it, for D12), and destruction removes it. Without the option nothing is recorded: one relaxed load of the existing `CHECKING` flag per allocation and per destruction.

`finish_tracking` appends, after the line of live allocations:

```
allocation check: objects still live at exit: 4
  main::Leaf, created at main.prism:7:21: 1
  main::Leaf, created at main.prism:8:21: 1
  main::Node, created at main.prism:7:13: 1
  main::Node, created at main.prism:8:13: 1
allocation check: reference cycles: 1
  main::Node (main.prism:7:13) -> main::Node (main.prism:8:13) -> main::Node (main.prism:7:13)
```

- Objects are grouped by type name and site, sorted by name and then site, at most 20 lines, then `  ... and <k> more`.
- Cycles: the report calls each live object's trace entry with a visitor that keeps the references found in the table, which gives the graph of live objects; an iterative Tarjan pass (no recursion, so a leaked list of a million nodes cannot overflow the report's stack) gives its strongly connected components. Each component with two objects or more, or one object that holds itself, is a cycle. Cycles are ordered by their first-made object, and each is printed as a shortest path from that object back to itself (breadth first, following references in trace order), cut after 8 objects; at most 10 cycles are printed.
- Nothing printed depends on an address, so the lines are the same on every run and can be snapshots.

Allocations that are not objects (string and list buffers, boxes, closure environments) are still only counted by the first line, as today.

Foreign code in the report (interop requests 2 and 5, built in D12): an object of a descriptor that a library defined is listed like any other, by the descriptor's name and the site the library gave, or as `created by foreign code` when it gave none. A reference that foreign code holds through the table's `hold` entry is a root: its object is live because of it, not because of a cycle, and the report says which. Between the objects and the cycles it prints `allocation check: references held by foreign code: <n>` and one line per type, site and label (`  main::Model, created at main.prism:8:13, held by todo::Store: 2`), cut at 20. That is what makes a leak through Rust findable (a Rust object that keeps a Prism lambda capturing that object, `interop.md` section 6): the Prism object names its Rust holder, and the Rust object is listed beside it by its own descriptor's name.

**Run-time cost.** Under the check: one more table entry per object. The report costs time and memory linear in the live objects and their references, when `main` returns and only if an object is live. Outside the check: nothing.

Rejected:
- **Printing every object**: a leaked list of 95,000 items would print 95,000 lines; groups by type and site say the same.
- **Addresses in the report**: not reproducible, and they mean nothing to the reader.
- **Reporting who holds an object when no traced object does** ("held by a closure"): the report does not know; it would be a guess until environments are objects.
- **A new exit status or a separate option**: a leaked object is a live allocation, already status 102.

### D10. Hot reload: an object keeps the descriptor it was made with

Rule: an object's descriptor word is written once. Its last release, by whatever code, runs that descriptor's drop entry and frees the size that descriptor gives. Type descriptors are data of their JIT module, and old modules stay mapped ("Old Code Stays Mapped" now names them), so the descriptor and its glue outlive every reload. Hooks are still called through their slots, so "Hooks Are Reloaded Like Functions" holds, and "Values Keep the Hooks of the Code That Made Them" now holds by construction for objects: the glue that calls or does not call a hook is the glue the object was made with.

Fingerprints, slot contracts and value records do not change, and still keep an object of a changed type away from code compiled for the new one. The rule matters as soon as a channel is not typed by a fingerprint: interfaces and shared generic instances (stages 2 and 6), and already the runtime's release entry, which is how it is tested: a fixture where an object outlives a reload that changes its type (and adds a hook, which must not run), and a Rust test in `crates/prism-codegen/tests/reload_tests.rs` that releases, through `prism_rt_object_release`, an object whose type the reload changed.

Rejected: **looking the descriptor up by fingerprint at release**: slower, and it would pick the glue of the current layout, which is exactly the bug the rule forbids.

### D11. The compose runtime uses the runtime's descriptor and entry points

`SlotType` becomes `prism_runtime::TypeDescriptor`; `Composer::keep_share` calls `prism_rt_object_retain` instead of writing the word before the contents. Nothing else of `prism-compose` or `prism-ui` reads a share's layout (searched). The slot table, typed slots and their blocks are unchanged; stage 4 is where a kept object stops needing a block.

### D12. Rust interoperability (D-006, D-008): what this packet builds, and what it leaves

`docs/design/interop.md`, section 9, asks six things of stage 1. The orchestrator folded requests 1, 2, 3 and 5 into this packet, which replaces that design's `foreign-object-abi` packet; its exit test is the one that design names ("a Rust test allocates an object through the table; a leak names it"). No binding, library loading or support crate is built here: everything below is exercised by Rust tests that play the foreign library.

| Request | Here |
|---|---|
| 1. Header and descriptor as `#[repr(C)]` types in a dependency-free, versioned crate; count word first, descriptor second, payload at offset 16 and aligned to 16 | Built: `prism-object` (D3), the layout of D1 |
| 2. A descriptor may live in any loaded library; C function-pointer entries; a "never trace" flag | Built: below, and flags bit 0 (D3) |
| 3. Allocate, retain and release as entries of a versioned runtime table, thread-checked in development builds | Built: below |
| 4. A function value callable from C; promoting a frame-built environment as a runtime entry | **Follow-up for stage 2.** The first half already holds (closure code takes `(result, environment, arguments)` with the C convention, `prism-runtime/src/function_value.rs`). Promotion does not exist before environments are objects, which is stage 2's subject; the entry is appended to the table there |
| 5. Handles held by foreign code are roots in the leak report, printed with their label | Built: `hold`, `unhold` and the report's section (D9) |
| 6. The JIT's symbol lookup accepts externals beyond the three runtime tables | **Follow-up for `rust-packages`** (interop's packet 3), not stage 2: it is `entry_points()` in `crates/prism-codegen/src/externals.rs` and the JIT's symbol table, and its only consumer and only possible test is a loaded library, which that packet brings |

**Descriptors from any library (request 2).** The runtime reads a descriptor's fields and calls its entries with the C calling convention, and does nothing else with it: it never asks which module a descriptor belongs to, never registers it, and compares two of them by fingerprint, size and alignment (`matches`), never by address. So a static that a Rust macro emits is as good as one of a compiled unit. A foreign descriptor has a null trace entry and sets flags bit 0 when its values hold no Prism reference; a foreign object that does hold handles leaves the bit clear and reports them through `hold` (request 5), since the collector cannot trace into Rust. How a library computes a fingerprint that no Prism type can share is the binding packet's (a domain of its own in the hash); the runtime only compares them.

**The runtime table (request 3).** `RuntimeTable` (`prism-object`) is a `#[repr(C)]` struct: `version` and `object_layout` (two 32-bit numbers), then C function pointers that are only ever appended, each append raising `version`:

| Entry | Effect |
|---|---|
| `allocate(descriptor, site)` | `prism_rt_object_allocate`: a new object counted once |
| `retain(reference)`, `release(reference)` | `prism_rt_object_retain`, `prism_rt_object_release` |
| `hold(reference, label, label_length)` | a retain; under the allocation check the reference is recorded with its label, a static UTF-8 name of the holder |
| `unhold(reference, label, label_length)` | a release; under the check one record of that label is removed |

`prism_rt_runtime_table()` returns the table, a static of `prism-runtime`. A library built against table version `v` and layout `l` accepts a table with `version >= v` and `object_layout == l`. Later packets append to it (strings and collections in stage 3, promotion in stage 2, the post to the loop with coroutines). Handing it to a loaded library is `rust-packages`'.

**The thread check ("in development builds").** Under the allocation check, the object table records the thread that allocated each object, and the table's `retain`, `release`, `hold` and `unhold` end the program with `allocation check: an object was used on another thread than its own` when another thread calls them. "Development builds" is read as "under the allocation check" because that is where an owner can be looked up at all: the header has no owner field (and must not grow one), the pool has no owner per block, and every fixture and the interop fixture crate run under the check. The entries generated code calls (`prism_rt_object_release`) do not check: generated code runs on its program's thread by construction, and a table lookup per release would slow every checked run. Outside the check nothing is looked up.

**What the entry points promise.** Allocate returns a new object counted once, its header written. Retain adds one reference to a live object. Release gives one up and, if it was the last, the object's drop entry runs exactly once and its memory is freed before the release returns, or, when the release happens during another object's destruction, right after that one; the reference must not be used afterwards. Bindings and the support crate never read a header: `prism-object` gives them the types they need to *define* descriptors, and the table everything they need to *use* objects. The clone that generated code does in place is the same compiler's knowledge of the same layout, not a second contract.

**Thread confinement.** An object's count word may be read and written only on the thread that allocated the object. Foreign code that ends up with a reference on another thread must hand it back to the owning thread, which releases it; `interop.md` gets this from `!Send` handles, and from `Send` handles that hold an index into a table on the Prism thread and post their release to its loop. Nothing in the header stands in the way of that queue: it lives in the runtime, per owning thread, with nodes of its own (another thread cannot use the count word as a link, since only the owner may write it), and a handle carries which thread owns its object. The reserved shared-immutable bit and the free sign bit are untouched.

**Destructors.** A library class that wraps a foreign value is an object whose descriptor's drop entry is its destructor: a drop hook calling an external in this stage, a class destructor in the target, Rust's `Drop` for a descriptor a macro emits. The only caller of an object's drop entry is `destroy` (D7). So it runs exactly once: the count reaches zero once, and the being-destroyed bit guards against a second time. It runs inside the release that dropped the last reference, never before that call and never after it returns (or, inside another destruction, right after that one): there is no finalizer path and no destructor left for some later time. "After the triggering write" is then a matter of where the release is placed, which this change does not move: a store into a field reached through a reference, into a guarded field or into a state already stores first and drops after (`references`; compose, "the hook of the replaced value runs after the write"); an assignment to a local drops the old value first (execution, "Moved Values Run No Drop Hook"), where no destructor can reach the place; the count pass of the target stores first everywhere. And it runs under the same rules as every other drop: a release during a pass of the compose runtime is an ordinary release, and what the compose runtime defers to the end of a pass it defers for every value alike.

**Identifying a type across the boundary.** The fingerprint: it is the same in every unit and in every version of a unit that uses the type (hot-reload, "Type Fingerprints Depend on the Type Alone"), and changes when the type's definition does. A descriptor's address is not an identity (one record per unit, D4), and a name is for messages. Left to the binding packets: whether fingerprints must be stable across compiler versions (today their encoding belongs to one compiler, and `interop.md` checks a binding record's hash at load instead), and what the `methods` word holds for calls from Rust into interface methods.

**Run-time cost.** A table entry is one indirect call more than the entry point it stands for. Under the check: a table lookup per table-entry call, and a record per held reference. Outside the check: nothing. **Compile-time cost.** None: no compiler stage sees the table.

Rejected:
- **The thread check in every `prism run`**: needs an owner per object without a table, so a header field, or a thread-local "this thread runs Prism" flag that cannot tell two isolates apart.
- **Checking the thread in the entries generated code calls**: a lookup per release in every checked run, to catch what generated code cannot do.
- **Labels on every retain**: plain `retain` and `release` stay for references that live for a call; `hold` is for the ones that outlive it, which are the ones a leak report must explain.
- **A handle table in this packet** (the index-based handles of `Send` callbacks): it belongs with posted callbacks (`rust-objects-and-callbacks`); `hold` records are what it will report through.

### D13. The memory invariant changes with D-004

`system-invariants`' "Pure Zero-Cost Memory Safety" is removed and "Memory Safety by Automatic Sharing" added (a rename would have had to keep the scenario "Deterministic cleanup with zero runtime overhead", whose name the new model contradicts; no fixture is named after it). The invariants are design constraints that also cover what is not built yet, so the new one states the target, and its scenario "While the migration runs" says what holds meanwhile: `ownership` and `references` still describe the compiler, and changes move toward the invariant.

One clause of the compose invariant's scenario "State owned by data" said the state is freed "without a garbage collector or a reference count"; it now says "deterministically, without a tracing garbage collector" (a state's value has been in an `Rc` since `library-state`). That requirement's own text ("owned like any value") is due with stage 4, when the state library is ported.

The one-line summary for `AGENTS.md` §2 item 5, which this packet may not edit (task 10.1):

> 5. **Memory safety by automatic sharing**: no memory management in app code. Immutable values are copied; objects are shared, counted by the compiler and freed with their last reference, cycles by a collector that runs between frames. Ownership and borrowing are the compiler's analysis for removing counts. No tracing GC, no lifetime annotations (D-004; migrating in stages, [`docs/design/memory-model.md`](docs/design/memory-model.md)).

and for the matching line of `openspec/config.yaml`'s context:

> - Memory safety by automatic sharing (D-004): no memory management in app code; immutable values copied, objects shared and counted by the compiler, cycles collected between frames; no tracing GC, no lifetime annotations. Migrating in stages (docs/design/memory-model.md); until the last stage, the ownership and references specs describe what is implemented.

### D14. What does not change

`Heap<T>`, `String`, `List<T>`, closure environments and closure descriptors (still four words), type fingerprints, slot contracts, the ABI hash, the typed tree, the MIR, `prism dump-layout` (an `Rc<T>` value is still one pointer), `prism_rt_allocate`, `prism_rt_free`, the first line of the leak report, and `prism-runtime`'s freedom from Cranelift (its one dependency, `prism-object`, has none).

### D15. Nothing here forecloses generic code over a uniform word

The owner is about to decide that generic code is compiled once over a uniform word, as on the JVM: a word is null, an object pointer, or a tagged immediate with its low bit set (a kind or value-class id in the low half, a 32-bit payload such as an `Int`, `Float`, `Char` or `Boolean` in the high half). This packet implements none of it. What it guarantees so that the decision stays free:

- **A word can tell what it is.** A reference is a non-zero multiple of 16 (D1, and a requirement of this packet), null is 0, as `Rc<T>?` already has it, and so the low four bits of every reference are zero: bit 0 can tag immediates. Static objects (stage 3) must be aligned to 16 as well; D2's count word does not depend on where the object is.
- **Retain and release over words.** The entry points take the reference by value, in a register, not the address of a typed place and not a typed value. A version over words is the same function behind one test of its argument (not null, low bit clear), or the same entry with its contract widened; either way no header bit, no count bit and no signature changes. `prism_rt_object_release_at` reads a word from a place and takes the same test. The clone in place becomes the same three instructions behind that test where a type is not known to be an object.
- **Equality, hash and text over words.** Every entry that takes a value takes the *address of a value of the descriptor's type* (D3), and for an object that address is the reference. So for a word that is an object pointer, shared code loads the descriptor from the header and calls its entry with the word itself: no boxing, no conversion. For an immediate, the kind's descriptor is found from the id in the word's low half, and its entry is given the address of a temporary holding the payload in the kind's layout; the built-in kinds need no call at all. Which words may be compared is decided before any entry is called (identical words, null, an object against an immediate, two objects whose descriptors do not match), so the entries keep comparing two values of one type. Kotlin's `equals(other: Any?)` (the surface follows Kotlin's classes, D-007) makes the equality entry of a *class* descriptor take its second argument as a word of any kind, which its code tests first: the machine signature (two pointer-sized arguments, a byte back) is the same, and descriptors of values keep comparing two values of their type.
- **A kind id needs a descriptor per kind.** Descriptors are per unit and matched by fingerprint (D4), which is what a per-program registry from kind id to descriptor needs to unify the records of several units. Nothing here registers descriptors, and nothing prevents it.
- **Trace skips immediates.** A trace entry is generated code that decides, slot by slot, what to visit (D8), and the visitor is only ever given references. Today it skips a share that is null; for a field or an element that is a uniform word it also skips a word whose low bit is set. An offset table would have needed a kind per slot to do the same. Immediate kinds have no trace entry and carry flags bit 0.
- **The leak report and the collector** see references only, through visitors, so they are unaffected.

What a uniform word would change that this packet does build: nothing in the header, the count word, the descriptor's existing fields, the table or the report. It would add a kind registry and word-shaped variants of the entry points, and it would make the hash and text entries mandatory for classes, as stage 6 already expects.

## Costs in one place

**Run time** (measured figures are from the Rust model of D6 and D7; `share_timing.rs` confirms them on generated code, task 9.2).

| | Today | After |
|---|---|---|
| Bytes per object | 8 + contents | 16 + contents |
| A share taken and dropped | 1.03 ns (model), 1.11 ns (Prism, migration study) | 0.76 ns (model) |
| An object created and destroyed, one type | 18.7 ns; 4.6 ns on a free list | 20.2 ns; 6.1 ns |
| The same, four types at random (upper bound) | as above | 27.5 ns; 12.3 ns |
| A chain of 1,000,000 shares dropped | stack overflow | 4.3 ns per object, constant stack |
| Allocation check off | one flag load per allocation and free | one more per object made and destroyed |
| A runtime table entry (foreign callers only) | none exists | one indirect call over the entry point; under the check, a table lookup for the thread |

**Compile time.**

- Descriptors: one 112-byte record per type per unit that constructs a share of it, keeps it or remembers it; fingerprints come from the unit's memoized `TypeFingerprints`, linear in the definitions reached.
- Glue: per-type share drop functions removed; drop glue of the contents only where shares are constructed; one trace function per constructed type that can hold a share.
- Per construction site one location record; per drop site one call, as today.
- No front-end stage changes: `type`, `mir`, `borrow`, `compose` and `inst` are untouched.

New `compile_timing` shapes (`crates/prism-cli/tests/compile_timing.rs`), which must grow at most x4.6 per x4 in `lower` and `clif` like the other linear shapes:

- `object-descriptors`: `n` struct types, each holding a `String` and a share of the previous one, each constructed in an `Rc`, cloned and dropped: `n` records, `n` drop functions, `n` trace functions.
- `traced-fields`: one struct with `n` fields that are in turn an `Rc<T>`, an `Rc<T>?` and a `List<Rc<T>>`, constructed once: one trace function linear in its fields.

Existing shapes to compare before and after, since they clone, drop or keep shares: `shared-captures`, `library-state-uses`, `kept-callbacks`, `drop-hooks`, `generic-hook-instances`, `contract-fingerprints`. Expected: `lower` and `clif` flat or slightly down.

## How later stages build on this without a layout change

- **Stage 2, `class`.** A class is lowered as a share of a struct, so its instance is this object, its descriptor this record and its construction this call. A destructor is the drop entry. The being-destroyed bit gets its check when `this` becomes reachable in a destructor.
- **Stage 2, shared function values.** A stored environment becomes an object: this header, and a descriptor as described in D3. A function value stays two words. Promotion on store is today's duplicate entry writing into `prism_rt_object_allocate`'s result; dropping a promoted value is `prism_rt_object_release`. Trace glue then visits a function value's environment, and the report names cycles through callbacks.
- **Stage 3, strings and collections.** Objects with this header; literals and empty collections are static objects (bit 0, count 2^46); a variable-size object says so in the descriptor's flags word; hash and text entries get their signatures.
- **Stage 4, compose keeps by sharing.** A kept object is a reference in a slot, retained and released through the entry points D11 already uses; the slot needs no record of the object's type, since the header has it.
- **Stage 5, the count optimizer.** `Retain` and release are the operations of D6; inlining release's fast path is a code-generation choice.
- **Stage 6, shared instances.** `==`, hash and text go through the header's descriptor; that is when a class's descriptor must be complete, and when one descriptor per class per program can replace per-unit records (D4).
- **The cycle collector.** Trial deletion needs, per object, a colour and a buffered mark (bits 4 to 7), the references it holds (trace entries, with environments from stage 2) and a way to destroy what it finds (the drop entry and the being-destroyed bit). The report's graph walk is its first half; its candidate buffer and pacing are its own.
- **Weak references.** Bit 1 and a side table; no weak count.
- **Interop.** D12: later packets append entries to the runtime table and hand it to loaded libraries; the handle table of posted callbacks reports through `hold` records.
- **Generic code over a uniform word.** D15.

## Risks / Trade-offs

- **[Destruction order changes]** for nested shared values and for shares dropped inside hooks of shared values → three fixtures pin the new order and one pins what does not change; no existing fixture changes; hooks are library-only in the target.
- **[A destroy site that sees many types]** costs up to 9 ns per object → bounded and measured; an inlined, per-site release in stage 5 would also give the indirect call a per-site history if it matters.
- **[Cycles through closures are not named]** in this stage → the leaked object's type and site are; stage 2 completes it.
- **[Two things land in `prism-runtime` at once]** (the allocator and `object.rs`) → `object.rs` is a new file that calls two functions whose signatures are frozen; task 1.1 reconciles.
- **[The report runs generated code after `main`]** (trace entries) → the same thread and stack as the drops of top-level values that already run there; trace glue checks the stack; the report's own walk is iterative.
- **[A record read with the wrong layout]** (codegen writes bytes, Rust reads a struct) → a Rust test compares the emitted record with `TypeDescriptor` field by field, as "Externals Match the Runtime" does for signatures.
- **[A table and a layout crate with no real caller yet]** (no library is loaded before interop's `rust-packages`) → kept to five entries and plain types, each used by a Rust test that plays the library; the object entry points behind them are the ones generated code and `prism-compose` use every day.
- **[The thread check covers only table entries, only under the check]** → that is where foreign calls arrive and where an owner can be looked up; the rule itself (D12) is unconditional.

## What a reviewer should attack

1. **The order of destruction (D7).** Probe hooks that drop shares, replace fields, read fields of siblings, or reach the compose runtime (`Composition`'s hook inside a shared model). Is "destroyed after the object" ever worse than surprising? Is the asymmetry between a hooked struct inside and outside an `Rc` acceptable until stage 7?
2. **Count arithmetic (D2).** The comparison `word < 65536` with flags set; a static object's word; the word during destruction; a queued object's word (it is a link); an underflow.
3. **The record's bytes (D3, D4).** Offsets against `#[repr(C)]`; records defined after bodies and before glue, with every entry they name queued; the union of entries when a unit both constructs and remembers a type; instance units; determinism of `dump-clif`.
4. **Trace glue (D8).** The current variant only; `Rc<T>?` as a null pointer and as a tagged nullable of a struct holding one; a list's size, not its capacity; boxes that reach the type itself; generic instances; zero-sized contents.
5. **The report (D9).** Determinism (no address, no hash order); cuts at 20, 10 and 8; a self-cycle; two cycles sharing an object (one component); an object held by a cycle; a million leaked nodes; a leak inside an undisposed composition; ordering with the lines of `prism-compose`'s finish report.
6. **Hot reload (D10).** An object made before a reload, released after it by new code, by old code and by the runtime; a hook added, removed and edited by the reload; slot types of two loads matching by fingerprint.
7. **The allocation check.** The size freed (from the descriptor) against the size allocated; objects made before `start_tracking`; a runtime error inside a hook while objects are queued, then a second run under `--watch`.
8. **The compose runtime (D11).** `keep_share`, `keepForReaders`, kept closures holding shares in inline environments; nothing else writing a count.
9. **Compile time.** The two new shapes at 4,096; a file that drops shares of many imported types generates less than before.
10. **D8's deferral** and **D4's local records**: the two places where a cheaper stage 1 was chosen over doing stage 2's or stage 6's work now.
11. **The foreign side (D12).** A descriptor defined in a test with every field a macro would emit; an object allocated on one thread and used on another through each table entry; `hold` and `unhold` out of balance, with a label that differs, on a dead object; a held object that is also in a cycle; the report's order with all three sections present; whether "development builds" should mean more than the allocation check.
12. **Uniform words (D15).** Try to define, on paper, `equals`, `hash`, `toString`, trace, retain and release for a `List<T>` instance over words holding a class instance, a data class, an `Int`, a `Float` NaN, a value class and null, using only this packet's header, descriptor and entry points. Any case that needs a new header bit or a changed entry signature is a finding.

## Implementation notes (apply)

What the implementation settled that the decisions above left open, and where it differs from them.

- **`prism-object` is `no_std`.** It uses `core` alone, so a foreign library or a freestanding target can take the layout without `std`. `TypeDescriptor::new(name, size, alignment, fingerprint)` and `Location::new(file, line, column)` are `const fn`, so a descriptor is a `static` written with struct update syntax, as a macro would emit it. The fingerprint field is `[u8; 32]` (it was `[u64; 4]` in `SlotType`): the same bytes, with no byte order for a foreign definer to get wrong.
- **A descriptor's `size` is the storage size, at least one byte** (`Layout::storage_size`), as slot type records already had it: one record serves an object's contents and a slot's value (D4), and a slot's value always has an address. So a share of a zero-sized value is an allocation of 17 bytes where it was 8; a test pins it (`a_share_of_a_zero_sized_value`). Rejected: a size of zero in the record, which would have changed what the compose runtime allocates for slots of empty values for no gain.
- **Flags are dropped when an object dies.** `destroy` sets the count word to exactly "one reference, being destroyed" before the drop entry, and a queued object's word is a link; so whatever a later stage keeps in the flags (the weak bit, the collector's marks) must be acted on at the release that reaches zero, before the object is queued. That is where a weak table is cleared and a buffered candidate is handed to the collector anyway.
- **A borrow holds nothing.** Flags bit 0 is set for a reference type (the record of a kept borrow): a borrow keeps no object alive, so it can be on no cycle. A type the table does not know is not flagged.
- **One more site releases by reference.** Beside the `Drop` terminator of a share held in a variable (D6), the replacement of a share reached through a reference keeps the old reference in a variable and releases it after the write, instead of spilling it for `prism_rt_object_release_at`; and a clone into a variable increments in place and copies the reference, with no temporary.
- **Descriptors asked for after they are defined are an internal error.** Records are defined once, between the bodies and the glue; glue never constructs a share or keeps a value, and `type_descriptor` returns a `BackendError` if it ever does, rather than leaving a declared symbol undefined.
- **Trace glue writes at most eight list loops per function.** D8 has a list's elements traced "in a loop"; written in place for every list field, a struct of 4,096 lists of shares made one function of 4,096 loops in sequence, and Cranelift's time for it was quadratic (the `traced-fields` shape with list fields alone: `clif` 3.6, 23.9 and 313.1 ms at 256, 1,024 and 4,096, x13 for the last x4). Null tests in sequence are linear (2.3, 3.2 and 12.7 ms) and stay in place. So a trace function loops in place over the first eight lists it meets (`TRACE_INLINE_LOOPS`) and calls the list type's own trace glue, `<unit>#trace(List<...>)`, for the others; with that the shape's `clif` is 2.0, 4.4 and 18.5 ms. The scenario "Trace glue in the IR dump" (one list) is unchanged, and a test traces a value of eleven lists. Rejected: every list out of line (a call and a stack check per list field in what will be the collector's inner loop, for the common struct with one or two lists); every loop in place (the quadratic above). **Compile-time cost:** bounded blocks per trace function; one more small function per list type of a struct with more than eight lists.
- **The report's details that D9 left open.** `... and <k> more` counts the lines that were cut (groups of a type and a site, or cycles), not objects. An object without a site is named `<type> (foreign code)` on a cycle's path, and `created by foreign code, held by <label>` among held references. The records of what foreign code holds of an object go with the object when it is destroyed, so that an `unhold` too few cannot attach a label to a later object at the same address; an `unhold` of a label that holds nothing is a plain release. The check's table records objects from `prism_runtime::start` on: an object made before the run is unknown to it, is never reported and passes the thread check. The graph is two arrays (where each object's references begin, and the references), so a million leaked objects cost two allocations beside the table's snapshot; the test of a million objects in a chain runs the report on a 64 KiB stack.
- **`prism_runtime::object_report()`** is public: it gives the report's object lines as `finish` appends them, so that Rust tests read them in their own process. The whole of stderr, with the order of the lines of live allocations, objects and a write to freed memory, is pinned by a child-process test (`leaked_objects_and_their_cycle_follow_the_leak_line`).
- **D7's prediction held.** With shares switched to objects, the whole suite ran with three expected failures and no other: the stderr snapshot of `execution/a-cycle-is-reported-as-a-leak` (16 bytes to 24) and the two tests of `run_cli_tests.rs` that named `#drop(Rc<`. No other fixture's output changed, hooks' orders included.

## Measurements (apply, 2026-11-14)

On the 14-core machine the suite runs on, release builds. Other agents were building and testing in the same checkout all day, so no run had an idle machine in the strict sense: every figure below was taken when `top` showed 67% to 82% of the CPU idle (load average between 6 and 13, falling), with the binary of before (built at `881038c2`, the commit before group 2, and kept aside) and the binary of after run in turn, program by program, so that a disturbance hits both. Runs taken while the machine was busy (under 5% idle) were thrown away; they moved medians by 30% and more.

**Run time, on generated code** (`share_timing`'s programs, 10 million iterations each, median of 21 runs of `prism run`, in ms):

| Program | Before | After |
|---|---|---|
| `shares.prism` | 21.65 | 16.05 |
| `share_borrows.prism` (the baseline of the two below) | 10.42 | 10.26 |
| `share_lifetimes.prism` | 46.69 | 68.09 |

| | Before | After | The design's bound |
|---|---|---|---|
| A share taken and dropped | 1.12 ns | 0.58 ns | within 0.2 ns of before (the model: 1.03 to 0.76 ns): **met**, 0.54 ns better |
| An object constructed and dropped (one type, 8 bytes, no drop entry) | 3.63 ns | 5.78 ns | at most 3 ns over before (the model: 1.5 ns over): **met**, 2.15 ns over |
| A closure's share (`share_captures` against `copy_captures`, a second run of 15) | 2.55 ns | 1.51 ns | none |
| A chain of 1,000,000 shares built and dropped, ten times | stack overflow | 8.1 ns per object, construction included | the model: 4.3 ns per object for the release alone |
| The same objects dropped one at a time | | 7.1 ns per object | |

- A second run of the three programs, of 15 runs each, gave the same within 0.1 ns: 1.09 and 0.62 ns for a share, 3.59 and 5.83 ns for an object.
- The first implementation of group 4 cost 7.7 ns per object, 4.1 ns over before and past the bound. Nothing in the design was wrong; the entry points were: `prism_rt_object_allocate` saved eight registers on entry for the allocation check's record, which was inlined into it, `prism_rt_object_release` kept a frame, and destruction went through two calls before it reached its thread-local state. With the record out of line, `destroy` in the C convention (the release entry is seven instructions and jumps to it) and one thread-local access by address, the cost is the 5.78 ns above. What is left over the model is the entry points' own shape: the model had the allocation and the free in place, and the pool's entry points cost 2.9 ns a pair with their two thread-local accesses (`pool-allocator`'s figure).
- The chain's objects have a drop entry (their contents hold the next share), which is the 1.3 ns between 5.78 and 7.1; the queue and a million live objects out of the caches are the 1.0 ns between 7.1 and 8.1.
- **What this says to stage 2.** A 64-bit box of `uniform-words` is an object of 8 bytes without a drop entry: made and released through these entry points it costs about 5.8 ns today, against that packet's target of 2.4 ns and its threshold of 3.2 ns. Its first fix (freeing an object without a drop entry at once) saves the thread-local access of the destruction state, about 0.7 ns, and is left to it since it changes a sentence of `execution`; the rest is the allocation's and the free's fast paths in place, which `ROADMAP.md` already lists under `pool-allocator`. A "Baseline update" note in that packet's `design.md` says so.

**The example apps** (`prism run --frame-stats --headless`, five runs of each session per binary, interleaved; the median of the runs' medians and the largest 99th percentile, in ms):

| Session | Before | After |
|---|---|---|
| Counter, 200 clicks: frame median, p99 | 0.003, 0.005 | 0.003, 0.005 |
| 1,000 items, 100 paced toggles: frame median, p99 | 1.597, 4.112 | 1.516, 3.883 |
| the same: recomposition median | 0.191 | 0.191 |
| 1,000 items, 100 paced keys: frame median, p99 | 2.056, 4.817 | 2.089, 5.145 |
| the same: recomposition median | 1.335 | 1.368 |
| 1,000 items, 100 resizes: layout median, p99 | 0.758, 0.864 | 0.758, 0.823 |
| 1,000 items: live allocations after each frame | 95,280 | 95,281 |
| 1,000 items: peak resident memory of the process | 41.2 MB | 41.4 MB |
| Todo app, first frame after start: cold, warm | 38.49, 4.81 | 38.30, 4.79 |
| `examples/run/main.prism`, total to `main`: cold, warm (25 runs) | 12.25, 2.60 | 12.11, 2.57 |

Nothing moved beyond the noise of the paced sessions, whose 99th percentiles spread from 1.6 to 5.1 ms between runs of one binary (the north star already calls that benchmark too noisy to gate on). The 0.2 MB of resident memory are the 16-byte blocks that one-word objects grew by (D1, the reconciliation) and the larger records.

**Compile time.** The two new shapes, `lower` and `clif` in ms at 256, 1,024 and 4,096:

| Shape | `lower` | `clif` | Growth per x4, on average |
|---|---|---|---|
| `object-descriptors` | 13.3, 56.3, 233.1 | 17.8, 70.9, 289.7 | x4.18 and x4.03 |
| `traced-fields` | 1.3, 4.9, 19.6 | 2.0, 4.4, 18.5 | x3.91 and x3.06 |

Both under the x4.6 that `compile_timing` now asserts for them (`LINEAR_BACKEND`). `traced-fields` is what found the quadratic loops of the implementation notes; `object-descriptors` restarts its chain every 32 types because of a limit of the backend's support check that is older than this change (`ROADMAP.md`).

The existing shapes that clone, drop or keep shares, at 4,096, before (the `compile_timing` binary built before group 3) and after, in ms:

| Shape | `lower` before | after | `clif` before | after |
|---|---|---|---|---|
| `shared-captures` | 298.8 | 275.2 | 792.3 | 741.1 |
| `library-state-uses` | 118.6 | 117.5 | 176.5 | 170.1 |
| `kept-callbacks` | 543.7 | 526.1 | 1325.3 | 1313.0 |
| `drop-hooks` | 280.6 | 257.6 | 776.0 | 731.2 |
| `generic-hook-instances` | 155.4 | 155.1 | 287.6 | 282.0 |
| `contract-fingerprints` | 1555.4 | 1531.5 | 90.5 | 89.4 |

Flat or slightly down, as expected: the per-type share drop functions are gone, and units that only drop shares generate no glue for their contents.

**The whole suite under `PRISM_ASSERT_TIMING=1`** was run twice and failed twice, for reasons outside the stages this change touches, which is not a pass and is reported as such:

- The first run failed on `generic-closures-4096 (clif)` (2,157 ms where the shape alone, run right after, took 381 ms, and 420 ms with the binary of before) and on `object-descriptors (lower x4.67 per x4)`; the second on four `parse` and `abi` steps (`kept-callbacks-1024` parsed in 38.8 ms and `-4096` in 19.5 ms). Each is one size of one shape taking several times its usual time while another agent's build ran: the load average rose to 47 during the second run. Five runs of the two new shapes alone gave `lower` x4.15 to x4.23 and `clif` x4.00 to x4.09 for `object-descriptors`, and x3.84 to x3.96 and x2.98 to x3.06 for `traced-fields`.
- `library_imports_cost_per_file` failed both times: 41.6 to 41.9 us per file at 256 files and 50.4 to 54.4 us at 4,096, against a bound of x1.2. It measures Phase 2 of the type checker, with another agent's uncommitted refactoring of `crates/prism-typechecker` compiled in; the `compile_timing` binary built before this change gives 38.0, 39.6 and 38.7 us and passes. It is not this change's, and the orchestrator is told.

So the suite still has to be run on a quiet machine before the archive; what this change adds to it passed every time it was not disturbed. The review ran it and looked for the regression commit by commit: "Review", R4.

## Review (2026-11-14 and 15)

A fresh reviewer attacked the list above with `.prism` probes, Rust tests and the nightly toolchain's checkers, then archived. Four commits came out of it ("Fix ... in object-headers"); the rest held.

**R1. The stack was not checked once `main` had returned (fixed).** The program's thread cleared its stack limit before `finish`, so the glue that runs there checked nothing: the trace entries the leak report calls, which this change added, and the drop glue of top-level values under the check, which is older. A leaked share reaching a chain of a million boxes ended `prism run --check-allocations` with the host's abort (status 134) where the build before this change printed its leak line. The risk "The report runs generated code after `main`" answered "trace glue checks the stack", which was true of the code and false of the limit. The limit now stays until `finish` returns and `main` returning turns off the reload interrupt alone (`prism_runtime::end_interrupts`); both programs end with `panic: stack overflow`, as "Glue Checks the Stack" asks, with two scenarios there. Rejected: writing the report's first lines before the trace walk, so that the leak is still named: a chain that deep cannot be dropped either (`code-generation`, "Dropping a very deep list"), and boxes leave the language at stage 7.

**R2. An object made and dropped cost 2.2 ns more than a share did (fixed: 0.3 ns less).** Measured again, the three binaries in turn (`share_timing`'s programs, medians of 21 runs, the machine 63% to 84% idle), in ns:

| | Before the change | As implemented | After the review |
|---|---|---|---|
| A share taken and dropped | 1.09 | 0.57 | 0.59 |
| An object of 8 bytes without a drop entry, constructed and dropped | 3.65 | 5.87 | 3.34 |
| A node holding a leaf (two objects, one with a drop entry) | 8.0 | 12.5 | 9.5 |
| A chain of 1,000,000 built and released, ten times, per object | stack overflow | 8.6 | 7.1 |

The implementer's figures are confirmed (1.12 to 0.58 ns and 3.63 to 5.78 ns). Three things brought the object down:

- **An object without a drop entry is freed at once**, by the release that gave up its last reference, whatever else is being destroyed. It runs no code, so nothing observes when it goes, and its release no longer reads the thread's destruction state. D7's rule is about drop entries: `execution` gains "Objects That Need No Drop Are Freed at Once". This is fix (1) of `uniform-words` D18, done here because it changes a sentence this packet wrote.
- **The entry points' paths for an object the pool serves** (aligned to 16, at most 1,008 bytes of contents) pop and push the thread's list in place and keep no callee-saved register; the system allocator and the check's record are out of line. The check's flag is never set without the instrumented one, so one flag is read.
- **The pool's fast paths take the thread cache's address** and work on it in their caller. They ran inside a closure given to `LocalKey::with`, which one build of this review did not inline: a call per free, 0.7 ns, with nothing in the source to say why.

What is left of 3.3 ns is two calls from generated code and two thread-local accesses. The 2.4 ns that `uniform-words` wants for a box needs the allocation's fast path in generated code, with the thread's cache at hand, which `ROADMAP.md` lists under `pool-allocator`.

**R3. Two tests were undefined behaviour under Miri (fixed); the runtime was not.** The tests that build an object in their own memory took its reference from a borrow of the contents field, and the runtime read the header before it. With the references taken from the whole object, the tests of a million objects scaled to 2,000 under Miri and the queue's links written as exposed addresses, Miri passes `prism-object`'s tests, `prism-runtime`'s `object_tests`, the unit tests of `object` and `pool`, and the pool's stress tests (`pool_stress.rs`), which this review's change of its fast paths called for (`MIRIFLAGS=-Zmiri-ignore-leaks`, since the pool keeps its chunks). Three groups of the runtime's unit tests do not run there, none for a fault: `function_value`'s call code through an address kept as an integer, `stack`'s and `reload`'s apply a reload, which executes `isb`, and `allocation`'s fill and compare megabytes of quarantine byte by byte and were stopped after ten minutes (a `ROADMAP.md` line). AddressSanitizer and ThreadSanitizer (`-Zbuild-std`, as `pool_stress.rs` says) pass every unit and integration test of `prism-object`, `prism-runtime` and `prism-compose`. On the way AddressSanitizer found a test of `prism-compose` that gave a record of 40 bytes a value of 32, and a loaded machine a race in a test of the quarantine that counted the pool's chunks while other tests took some; both are fixed in commits of their own and neither is this change's.

**R4. The timing regression of `library_imports_cost_per_file` is in no commit.** The implementer saw 41.6 us per file at 256 files and 54.4 at 4,096. The benchmark was built from an export of each of the 18 commits since `881038c2` that touch what it measures (the type checker's split, the parser and lexer fixes, the implementer's last commit) and run three times each: 37.2 to 39.2 us at every size, at every commit, as at the head and with the binary of before. Under 14 busy loops it gives 39 us at every size. So it was the machine while other builds ran, or a state of the type checker's refactoring that was never committed; there was nothing to bisect to and nothing to fix. The whole `PRISM_ASSERT_TIMING=1` suite of `compile_timing` was then run: `library_imports_cost_per_file` and `instances_are_collected_in_linear_time` passed, and one of the 79 shapes of `every_stage_compiles_in_linear_time` failed, `library-state-uses` (`compose` at 4,096 and `borrow` x6.15 per x4), measured while a sanitizer build was running. Run alone three times it passes, with `borrow` x4.38 to x4.52 per x4 and `compose` x5.9 to x6.2 for the last x4. The two shapes of this change: `object-descriptors` `lower` x4.22 and `clif` x4.08 per x4, `traced-fields` x3.85 and x3.03.

**R5. Hook order.** Every executable fixture (923 cases) was run with the binary of before and the head and their output compared: stdout differs for the two fixtures written to show the new order (`execution/shared-values-are-destroyed-after-their-holder-in-order`, `a-share-dropped-inside-a-hook-waits-for-the-hook-s-object`) and for no other; `dropping-a-long-chain-of-shares` no longer overflows. One probe changed for the better: a hook that clears a top-level field whose value has a hook that clears it again ended in `field accessed while borrowed` when destruction nested, and runs now.

**What was attacked and held.**

- *Destruction (1, 2, 7).* Hooks that release other objects, replace fields of the dying object, keep a share of a sibling in a top-level value, raise a runtime error with objects queued (then a second run under `--watch`, whose report names only its own leak); a list of a million shares and a tree of 2^18 nodes inside one holder; a composition disposed inside a shared object's destruction; values replaced in a state. A count that passes its 47 bits lands in the sign bit, touches no flag, destroys nothing and comes back (a test). No Prism source can reach a queued object: every path to one was a counted reference.
- *Trace and the report (4, 5).* Cycles through lists, nullables, boxes, enum payloads, tagged nullables of structs, states (the cycle goes through the state's value object, named by its type) and the eleventh list of a struct (the out-of-line path); through closures, inline and allocated: the objects are listed, no cycle is named, the status is 102. Sites inside a generic helper of another file name the helper's file and line, as the requirement says. The report runs with no lock held, on the program's thread, on modules that are still mapped; a run that ends on a runtime error takes no report, and the next run starts from an empty table.
- *Hot reload (6).* One session changed a shared type's fields, their types and its hook while objects of the old layout were in a list, a state, a top-level value and two closures: the old ones were released by the old glue and hook, the new ones by the new, nothing leaked. A hook edited by a reload runs its new body for old objects; a hook removed keeps running for them.
- *The table (11).* Each entry on another thread (the implementer's tests), holds out of balance, a held object released by its other holders, versions that do not match.
- *Uniform words (12).* Worked on paper for a list over words holding a class instance, a data class, an `Int`, a `Float` NaN, a value class and null: no header bit, count bit or entry signature is missing. Two things it will need that are not layout: descriptors of objects that reach generic code must have an equality entry (today a unit writes one only when its own code compares, D4), and two `Float` NaNs of different bits are equal in Kotlin, so equality of immediates is by kind, not by word.

**Not verified.** The paced frame sessions were compared before and after but stay too noisy to gate on (the north star says so). No loaded library exists yet, so the runtime table has only Rust tests for callers. ThreadSanitizer sees the runtime's own threads only: generated code is not instrumented.

## Migration Plan

No Prism source changes, and nothing for users to migrate but the destruction order of D7.

In the repository: one stderr snapshot (`execution/a-cycle-is-reported-as-a-leak`, 16 bytes to 24 and four new lines); two tests of `run_cli_tests.rs` that name share glue (`share_glue_in_the_ir_dump`, `a_handler_sharing_one_value_allocates_nothing`) and its four assertions that name `#slot-type(`; the `SlotType { .. }` literals of `prism-compose`'s tests. The build cache needs nothing: code entries are keyed by the executable's hash.

The workspace gains one crate, `crates/prism-object`, listed in the root `Cargo.toml` (a shared file: one targeted line) and depended on by `prism-runtime`.

Each task group leaves `cargo test --workspace` green: the layout crate and the runtime's object functions land unused, then the record format switches in code generation and `prism-compose` together, then shares switch to the header in code generation and `Composer::keep_share` together; the runtime table and the foreign side of the report come last, on top of the report.

At archive: the new invariant is appended after the compose invariant by the tooling; move it to fifth place by hand so `AGENTS.md`'s numbering still matches.

## Open Questions

None that blocks. Three that later stages answer with measurements, none of which changes a spec of this packet: whether release's fast path is inlined (stage 5); whether destruction gets a budget per frame once hooks are library-only; whether descriptors of classes move to their declaring unit (stage 6).
