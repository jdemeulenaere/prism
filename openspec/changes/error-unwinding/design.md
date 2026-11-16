# Design: error-unwinding

## Context

See `proposal.md`. This packet implements [D-018](../../../docs/decision-log.md), which keeps what [D-010](../../../docs/decision-log.md) says errors are (Kotlin's exceptions, run-time errors thrown the same way, an error escaping a handler or a composable caught by the runtime, "may throw" in no signature) and replaces its mechanism. Every figure called "spike" is from [`docs/design/studies/errors-unwinding.md`](../../../docs/design/studies/errors-unwinding.md), measured on the throwaway branch `worktree-agent-a2aa52e2d37f82cf5` (head `dea6e096`, never merged). This design is the one record of the error mechanism: `error-returns` is withdrawn, its decisions that stand are carried below ("Decisions carried from `error-returns`"), and its packet is in history at `30e29b78`, its last commit on `main`. Below, "ER-D*n*" is decision *n* of that packet and "D*n*" one of this one.

**Baseline: `main` at `0f886bd5` (2026-11-16).** `error-returns` is implemented behind `PRISM_ERROR_RETURNS=1` and was never made unconditional: with the switch off, every run-time error is fatal (`prism_rt_panic` and its kin, no drop); with it on, every function returns an error word that its caller tests, elaborated MIR has error edges and cleanup chains, and the boundaries report errors and go on. The harness runs every executable case and session both ways (`fixture_tests.rs`, `error_returns()`), against the same snapshots unless a case holds `stdout.returns.snap`, `stderr.returns.snap` (4 files), `// run-returns:` (1 case) or `// error-returns: only` (46 cases). `ci.yml` runs the suite twice on both jobs; `nightly.yml` runs injection with the switch on.

**Two probes on `main`'s release binary of 2026-11-16 (03:19)**, with the switch on:

- An override reached through a virtual call has no error edge: `raise::call_has_error_edge` omits `Callee::Dispatched`, so the backend's `unhandled_error` ends the program through `prism_rt_fatal` where the error should propagate. This packet fixes it by listing dispatched calls among raise sites (D3).
- **A half-constructed object is released from garbage.** `class Holder(d: Int) { val n: Int = compute(d); val c: Child = Child(d) }`, made a thousand times with `d = 1` and then with `d = 0` (`compute` divides by `d`), crashes with a segmentation fault under `--check-allocations`: the initialization pass of `classes` allocates the object without zeroing it (nothing reads `this` early), the error path releases `this`, and its drop entry releases the fresh-fill bytes of `c` as a share. The prototype has the same fault, since it records `this` the same way. It is not a flaw of D-018: any mechanism that releases a frame's values on an error meets it. D13 fixes it.

## Reconciliation

Against `main` at `0f886bd5`.

- **`interfaces-and-inheritance` groups 1 to 6 are merged** (dispatched calls, class tables, `#init` bodies taking the object last, adapters, `===`, tests and casts). Their code with the switch on: adapters treat an escaping error as fatal (`adapters.rs`, the `errors::enabled()` branch), dispatched calls end the program on an error (above), casts to classes and interfaces raise through `prism_rt_raise_class_cast`. This packet converts all three (D3, D10). Groups 7 to 10 are being implemented in a worktree: D21 says what their code must do.
- **`strings-as-objects` is being implemented in a worktree.** It adds raising runtime entries (a substring's range, a negative `repeat` count, a number's format) and makes `String` a counted object. D21 says what it must do; whichever lands second converts the other's code (D21 of this packet replaces `strings-as-objects` D22's mention of `error-returns`).
- **`numeric-tower` is archived.** Integers wrap; only integer `/` and `%` of `Byte`, `Short`, `Int` and `Long` raise among the operators; `PanicKind::IntegerOverflow` is gone.
- **Codes.** No compiler error is added, so no code is taken (`openspec/specs/diagnostics/spec.md`).
- **At apply (group 1, `main` at `7314eabd`).** `interfaces-and-inheritance` groups 7 and 10 had landed: `#drop` and `#trace` functions with slots for open and abstract classes, called by the glue of subclasses in other units, which return nothing in either mode (glue: D7's glue entries; the hooks they reach go through `call_hook`, D10), the `hierarchy_programs.rs` generator and `dispatch_timing.rs`. No main spec this packet modifies had moved (`interfaces-and-inheritance` and `strings-as-objects` are not archived), so no MODIFIED block was copied again. `strings-as-objects` had not landed.
- **Deltas.** Every MODIFIED block was copied from today's main spec and differs from it only by this packet's edits (checked by script). The behavioural deltas of `error-returns` (`execution`, `compose`, `ui`, `hot-reload`, `references`, `diagnostics`) are carried with their scenarios, since the behaviour is the same; its `code-generation` and `mir` deltas are replaced, since they described the error word and error edges. `classes`' "Mutable Properties of Single-Owner Types Keep the Field Guard" and `execution`'s "Reading an Uninitialized Property Is a Runtime Error", written after `error-returns`' deltas, said "end the program" and are modified.

## Goals / Non-Goals

**Goals:**
- Everything `error-returns` gives with its switch on, through unwinding, with the switch and the error word gone.
- Compile time within the spike's figures: the borrow-checking stage unchanged, the pipeline within 2% on ordinary shapes.
- Each stage of the work leaves `cargo test --workspace` green, and the work can stop halfway with a consistent tree.
- What `exceptions-surface` needs is in place: the protected call from generated code, the outlined-body contract, the result-address rule.

**Non-Goals:**
- Syntax to raise or catch; exception classes; stack traces.
- Targets other than aarch64 with Mach-O or ELF objects; hardware shadow stacks.
- Errors that escape glue (ER-D15) and the misuse errors (ER-D6) stay fatal.
- Several program threads.

## Decisions

### D1. What of `error-returns` is kept, changed or removed

| `error-returns` | Here | What changes |
|---|---|---|
| D1 the split with `exceptions-surface` | kept with a change | The surface packet builds `try` by outlining (D22), not by chains ending at handlers. |
| D2 the error word in every signature | **removed** | Calls carry nothing (D2). |
| D3 what a callee guarantees; the result address never holds a value | kept with a change | The guarantees hold by records instead of chains. `lower_assign`'s temporary becomes unconditional (`mir` delta). |
| D4 the error as a counted runtime object | kept with a change | Its creation site is always the raising location record (D9). |
| D5 cold blocks call raise entries | kept with a change | The raise entries never return: they make the object and unwind. `RuntimeFunction::raises` stays, read by the scan of D3; `RuntimeFunction::raising`, the C forms and `prism_rt_string_character_raising` go. |
| D6 what stays fatal | kept as is | |
| D7 error edges in elaborated MIR | **removed** | `OnError`, `ReturnError`, the `error` of calls, `error_successors`, the graph with error edges. `raise.rs` keeps the predicates of raise sites. |
| D8 cleanup chains, holes and flags | **removed** | Its rule for accesses is kept as records of the access kind (D3). |
| D9 the test after each call, cold chains, one error exit | **removed** | |
| D10 scalars of large bodies in the frame; the single-pass allocator | **removed** | Their cause, a block per call, is gone; `FRAME_BUDGET`, `set_frame_budget`, `frame_locals` and `ERROR_SLOT_EDGES` go. |
| D11 `main`, the report, status 101, `--watch` | kept as is | |
| D12 handlers, effects, the frame loop | kept as is | The boundary gets the error from the protected call. |
| D13 a pass that raises keeps what it composed; parking | kept as is | |
| D14 measure policies and steps | kept as is | |
| D15 errors escaping glue are fatal | kept with a change | Glue calls user code through the protected call (D10). |
| D16 initializers, default generators, closures | kept with a change | The accessor's protected call (D10). |
| D17 stack overflow at entry; the lowered limit | kept with a change | Records are linked before the check (D6). |
| D18 hot reload | kept with a change | Nothing to register: D14. |
| D19 the switch; injection | kept with a change | The switch changes meaning and goes at the flip (D16); injection is retargeted (D20). |
| D20 costs and bounds | **replaced** | D17. |
| D21 what the next packets get | **replaced** | D22. |

From its "Implementation notes": kept are parking (`Group::parked`), `Group::never_ended`, `Composition::take_error`, `DeferredRaise` with the `#error-location` namespace, injection's skip rules and the field-guard defect it recorded (`references/a-returned-composition-keeps-its-content-s-accesses-in-the-caller`, status 102); removed are `MaybeUninitialized`, the sparse sites, the error slot, the error variable, the chain algorithm, the flag placement at raising statements and the error edges of `remember` and `key` (they are raise sites for D3). The leak "an operand that raises inside a call that moves something" is fixed (D4).

### D2. The mechanism

Calls are untouched: no error word, no test, no edge. A body that holds a value needing a drop across a raise site keeps a **shadow frame** in a stack slot: the previous frame, the address of a static table `<unit>#shadow<n>`, and one word per record. A **raise** walks the shadow frames from the head down to the head that the innermost **protected call** saved, releases the set records, and returns from that protected call with the error. The protected call is an assembly trampoline (`crates/prism-runtime/src/unwind.rs`) that saves the callee-saved registers. Everything Rust calls that can raise is a protected call (D7), and a runtime entry that fails raises last (D9), so no Rust frame holding anything is ever left.

The table holds, per record, the drop glue of the local's type and its kind: **address** (the record holds the address of a value in memory: a slot, or an argument or result in the caller's memory; cleanup `glue(record)`), **inline** (the record holds a share, a box or a word kept in a register; cleanup `glue(&record)`), **access** (the address of an access record of the field guard; cleanup truncates the access stack, D8).

**Compile-time cost.** One pass per body (D3), a store per set and clear, a table per body with records, the glue of each recorded type asked once per unit. **Run-time cost.** Link and unlink per call of a body with records (a load and three stores, then a load and a store), a store per set and clear, nothing per call. The spike: pipeline +0.6% to +0.8% on ordinary shapes, +7.9% on 4,095 live strings; the borrow-checking stage unchanged.

Rejected (D-018): error returns with looser bounds; Cranelift's `try_call`; error returns at the Rust boundary only, with shadow frames inside (kept in view if protected calls come to dominate a frame: D17's resize row).

### D3. Which values have records

A local gets a record when its type has drop glue and it is an owned argument, or it is a user local, a temporary or the result **that crosses a raise site**. `crossing_locals` (`crates/prism-codegen/src/shadow.rs`) makes one pass over each straight-line run of blocks (a block and the blocks continued into it, the backend's own Cranelift block, `continued_blocks`): a local written whole is pending until a whole move or drop of it; a raise site, or the end of the run, marks every pending local. No dataflow. Locals that the composition keeps in place (framed closures) have none: the composed-MIR validator proves that no raise site lies between their build and their keeping (kept from `error-returns`' task 2.5). Captures have none: their environment owns them. An access record gets one in a body with a raise site.

**Raise sites** are `crates/prism-mir/src/raise.rs`' predicates, reduced to what they answer: `statement_raises`, `rvalue_raises`, `operand_raises`, `place_raises`, `builtin_raises`, `terminator_raises`, and `call_raises`, which replaces `call_has_error_edge`: a call of a function, a function value, a default generator, a **dispatched member** (the omission found above), `remember` and `key` (the calculation and the content they call), and an external that the runtime table marks `raises` (the backend reads the table; MIR, which cannot, treats no external as raising). Glue, composer operations and the other built-ins raise nothing.

**Compile-time cost.** The pass is linear in the body's statements; the glue lookup is cached per type and unit (`UnitContext::record_glue`), which the spike found to matter (a per-local lookup made `ui-calls`' `lower` +163%). Rejected: a record for every local that needs a drop (the spike's first version: `ui-calls`' code +9%); a dataflow for crossing (the cost this change removes).

### D4. Where records are set and cleared

- **Set** after a whole assignment, after a call returns into its destination (never before, so that a callee that raised after writing part of its result leaves no record), at each part a destructuring writes, and at the entry for owned arguments (D6).
- **Cleared** at a whole move of the local, at its drop, and when a destructuring takes it apart. **A call's moved arguments are cleared after every operand is evaluated, at the call instruction**, and a built-in's moved operands after its checks: the callee owns them from there. This fixes the leak the prototype and `error-returns` shared (an element read beside a moved argument raised with the moved one unrecorded and unreleased). An rvalue's moved operands are cleared after its assignment, so that a raise while it evaluates finds them still recorded and the destination not yet.
- **A record's local is never partly uninitialized at a raise site.** The language forbids partial moves except by destructuring (`E4017`); a drop of a part is lowered as a replacement with the write that follows it (`replace`, `lower.rs`), with no raise site between, and those writes set the record (the prototype's first fault was a replacement that skipped it). The backend reports an internal error for a partial drop of a recorded local that is not lowered as a replacement, rather than emitting a record that could be released twice.
- A write through `Deref` touches no record: the place belongs to another frame.

**Compile-time cost.** A store per set and clear point, decided from the statement alone.

### D5. Records are released in the order a `return` drops them

The spec's rule is "as a `return` at that point would". A `return` drops each scope's locals in reverse order of their entry into the scope (`build/scope.rs`), innermost scope first, and that order is not the order of local numbers wherever the builder puts a local into a scope after a newer one was created (`move_locals_to_parent`, branch locals of `when`, and any later builder path). So each `LocalDeclaration` gets a **scope rank**: a counter the builder bumps each time it puts a local into a scope (`push`, `schedule`, `schedule_unstarted`, `move_locals_to_parent`), carried by the codec, instantiation and the compose transform's renumbering, and not printed in dumps. The table lists records by descending rank; the walk releases them in table order. Within one frame the order is then the return's; frames are released newest first.

**Compile-time cost.** A counter per scoped local in the builder, a sort of each body's records (few). **Run-time cost.** None.

Rejected: **local numbers** (the prototype's; differs from a return for the cases above); **a run-time sequence per set** (a second store per set, to follow the dynamic order of initialization, which is not the order a return uses either); **reverse postorder of `StorageLive`** (a traversal per body, and only approximately the builder's order). The owner's task said "initialization order"; this design reads that as the return's order, which is the order the spec states (see "The decisions I am least sure of").

### D6. The frame: linking, unlinking, and the entry check

A body links its frame at entry, **before the stack check**, so that a stack overflow or an injected error at the entry finds the owned arguments recorded: the prologue has allocated the frame, and the 256 KiB reserve under the limit covers the stores. Linking stores the previous head and the table address, zeroes the records (D18 may skip those set in the entry run before its first raise site), and stores the frame as the head. A body whose only records are arguments and that has no raise site past its entry links only on the entry check's failing path, which never returns. Every return unlinks, through one unlinking epilogue per body (D18). ER-D17's lowered limit stays: while an overflow unwinds, the limit is lowered by half of `STACK_RESERVE` so that cleanup can call glue and hooks; a second overflow below it is fatal; a boundary restores it.

**Run-time cost.** About 100 bytes of code per linking body in the spike's JIT code, a few stores per call. **Compile-time cost.** None beyond D3.

### D7. The protected call, and every Rust call of generated code

`prism_rt_protected_call(code, arguments) -> error` (aarch64): saves x19 to x28, d8 to d15, fp and lr in a record on its own stack frame, links the record (the previous record, the shadow head at the call, the arguments' address), loads up to eight integer argument words, calls `code`, writes the callee's x0, x1 and d0 over the arguments, unlinks and returns 0. 41 instructions, about 3 ns over a direct call. Two register forms, `prism_rt_protected_call1(code, a) -> (error, result)` and `prism_rt_protected_call2(code, a, b) -> (error, result)`, serve glue and accessors without an argument array (D18). Arguments are integer words only; a floating argument goes through memory.

**Every call that the runtimes make of generated code that can raise is a protected call**: `main` (`program.rs`), the seven `FunctionValue::call*` (handlers, restart functions, root content, effects, measure policies, layout steps), and nothing else. **Glue entries** (drop, clone, equality, hash, text, trace, environment drop and duplicate) are generated code the runtimes call directly: they cannot raise, since their calls of user code are protected and fatal (D10) and their stack check is fatal. A test (`crates/prism-cli/tests/runtime_calls.rs`) reads the sources of `prism-runtime`, `prism-compose`, `prism-ui`, `prism-desktop` and `prism-codegen/src/program.rs`, finds every conversion of a code address into a callable (`transmute` to a function type, a field or local of `extern "C" fn` type that is called), and fails on one that is not in its table, each entry naming its file, its function and whether it is a protected call or a glue entry. A new Rust entry that calls Prism therefore fails the suite until it is classified.

**Run-time cost.** About 40 instructions per protected call: 7,000 per resize frame of the 1,000-item app (+1.6%), one per handler, restart function and effect. Rejected: reading the access stack's depth in every protected call instead of access records (resize +1.4% instead of toggle +1.2%: the spike tried it first).

### D8. The raise

`prism_rt_unwind(error) -> !` walks from `prism_rt_shadow_head` to the shadow head the innermost protected record saved: for each frame, newest first, each set record in table order is cleared and then released through its glue; an access record contributes its position to the lowest held; then `prism_rt_access_truncate(lowest)` ends the accesses the frames held (ER-D8's rule: everything above the lowest belongs to them), and the resume restores the record's registers and stack pointer and returns from the protected call with the error. A raise while a walk runs (a hook that cleanup ran raised inside its protected call: D10 makes that fatal anyway) and a raise with no protected record are fatal. Two errors are never in flight.

**Run-time cost.** The spike: 12.1 ns through two frames, 1.25 ns per frame left; ER-D4's bound was 60 ns and 5 ns.

### D9. Runtime entries raise as their last action, through one shape

A runtime entry that fails returns through its own Rust frames and raises only from a frame that holds nothing: every such entry is a thin `extern "C"` function over an inner function returning `Result<T, ErrorWord>`, which raises on `Err` after the inner frame is gone (`unwind::raise_on_error`). The inner function frees what it allocated before returning the error, as any Rust function returning an error does. That covers: the raise entries of inline checks (`prism_rt_raise`, `prism_rt_raise_list_index`, `prism_rt_raise_list_empty`, `prism_rt_raise_class_cast`, now `-> !`), a string's character, the state checks (`prism_compose_check_write`, `prism_compose_check_create`), and the composition's driving entries (`prism_compose_start`, `start_composable`, `set_content`, `set_composable`, `recompose`), which return through the pass, dispose a composition whose first pass raised, and then raise the pass's error (`Composition::take_error`). Each symbol has one address: the second addresses of ER-D5 go.

**The error's creation site is always its location record.** Inline checks pass the static location record (`#error-location<n>`) that `error-returns`' raise entries already take, so a leaked error is reported where it was raised; the prototype's switch-off entries, which took a file, a line and a column and kept them in the object, are not used (they left the creation site empty). The fatal entries (`prism_rt_panic`, `prism_rt_panic_without_location`, `prism_rt_fatal`) stay for the kinds of ER-D6; `prism_rt_list_index_out_of_range`, `prism_rt_list_empty` and `prism_rt_class_cast_failed` go at the flip.

**Run-time cost.** None on the path that does not fail. Rejected: raising from inside the entry (`panic_at_caller` raising in place, as the prototype did for state checks): correct only while the entry's frames hold nothing, which nothing checks but D11.

### D10. User code that glue and accessors call

- **Glue** (`call_hook`, `glue.rs`), **the equality expansion** (`call_equals`, `equality.rs`) and **a class descriptor's adapters** (`adapters.rs`: overrides of `equals`, `hashCode`, `toString` reached through the runtime's word operations) call user code through the register forms of the protected call and, on an error, call `prism_rt_fatal`: ER-D15 stands, and "A Runtime Error in a Hook Ends the Program" covers adapters too. Without the protected call, a raise from a hook run by the runtime's release walk would unwind over Rust frames.
- **A top-level value's accessor** (`UnitContext::accessor`, `unit.rs`) calls its initializer through the protected call; on an error it ends the program-code window (`prism_compose_end_program`), stores the uninitialized state and raises the error again with `prism_rt_unwind`. The next read runs the initializer again (ER-D16). This is the shape a `try` takes (D22).
- **Default generators and closures** are ordinary generated code: their calls are calls, their bodies keep frames.

**Run-time cost.** One protected call per hook, `equals` operator or override called by glue, and per first read of a top-level value. Rejected: letting errors propagate out of glue through Rust (needs every runtime caller of glue to clean up and raise last; hooks and glue's user code leave the language at stage 7).

### D11. Checked runs verify the frames a raise leaves

Under `--check-allocations`, `prism_rt_unwind` first walks the frame-pointer chain from its own frame to the protected record's: the frames must be those of the raising entry (code that `dladdr` finds in a loaded image), then only generated code (in no image), and never an image's frame again. A violation ends the program with `panic: internal error: a raise would leave a frame of the runtime` and the symbol `dladdr` names, before any record is released. It needs frame pointers in Rust and in generated code: Cranelift keeps them (`preserve_frame_pointers`), macOS arm64 requires them, and the Linux job builds with `-C force-frame-pointers=yes`. It is tested on a constructed violation (a Rust function, called through the protected call, that calls a generated function directly), and armed in every fixture and session run, since every executable case runs under the check.

**Run-time cost.** Only in checked runs, only on a raise: a `dladdr` per frame left (about a microsecond; an overflow of 100,000 frames takes about 0.1 s). **Compile-time cost.** None. Rejected: a separate switch (`PRISM_UNWIND_CHECK`, the spike's), which nothing would set; the JIT's own code ranges (the linker would have to register each module: kept for Windows and AOT, where `dladdr` does not exist or images hold generated code).

### D12. One program thread

The heads (`prism_rt_shadow_head`, `prism_rt_protected_head`) and the walk's flag are process statics, like the stack limit, read by generated code as imported data. The rule: **one thread runs generated code, the program thread of the current run**; `unwind::reset`, called when a run starts (`program.rs`), clears the heads and records that thread, and in checked runs the protected call compares the current thread with it (D11's internal error, another message). Under `--watch`, a run that a fatal error ended leaves its thread parked with stale heads, which the next run's reset clears; nothing of it runs again.

**What isolates will need**: the heads per thread. Either a thread-local block (on Linux arm64 a read of `tpidr_el0` per link and unlink; on macOS a `tlv_get_addr` call, too slow per call, so the block's address would be loaded once per body or passed in), or a context pointer passed to every function (a convention change). The isolates packet decides with measurements; nothing here forecloses either.

### D13. An object whose construction raises is freed safely

Two rules, both needed:

1. **The initialization pass zeroes an object that can be left half constructed** (`crates/prism-typechecker/src/class_initialization.rs`): besides its current reasons, `zeroed` is set when a raise site comes before every stored property is definitely written. At the typed-tree level a raise site is a call of a function, a member, an extension, a function value or a default generator, a call of any external (the checker cannot see the runtime table), integer `/` and `%`, an element read or write, a cast `as`, a top-level value's read and a checked property read. String concatenation and the other built-ins that cannot fail are not.
2. **A class's drop entry skips a share or a word field that is zero** (`glue.rs`): an object that escaped during construction (zeroed by the pass's current rule) and whose construction then raised lives on in the holder of the escaped reference, and is destroyed later with unwritten properties. Strings, lists and nullables already release nothing at zero.

**Run-time cost.** A clear of the object (in place up to `ZEROED_IN_PLACE_LIMIT`) for constructors that call something before their last property write, and a compare per share field when an object is destroyed; `class_timing` measures both. **Compile-time cost.** One more condition per expression in the pass's existing walk. Rejected: recording `this` only once construction is complete (the properties already written leak); a bitmap of written properties per object (a store per write, and a record kind of its own); zeroing every object (pays for constructors that cannot raise, which the pass already proves).

### D14. Hot reload

Nothing is registered, retired or looked up. A frame of replaced code is walked safely because everything the walk reads belongs to the code that made the frame: its table is static data of its own module, the glue its table names is that module's glue, and modules stay mapped after a reload (as they must already, since an object is released by the descriptor it was made with). The values the records hold have the layouts that code was compiled with, and a reload that changes a class's layout restarts the program instead of being applied (D-016). A reload can be applied during a walk, at the entry of a hook that a release runs (outside `runApp`); it repoints slots only, and the walk goes on with the tables it is reading. While `runApp` runs, reloads wait for the top of the frame loop, so none is applied during a walk.

### D15. Targets

- **aarch64 with Mach-O objects** (macOS, iOS): built and measured.
- **aarch64 with ELF objects** (Linux, Android): written in this packet, differing in symbol relocation syntax (`adrp x9, sym` and `:lo12:sym`, not `@PAGE` and `@PAGEOFF`), `.type` and `.size` directives, and a `bti c` landing pad at both entries (a no-op without branch protection, required if a binary is ever built with it). It is assembled here by `cargo build -p prism-runtime --target aarch64-linux-android` (installed; nothing is downloaded) and first run by CI's Linux job, which moves to an arm64 runner (`ubuntu-24.04-arm`). The frame check needs `-C force-frame-pointers=yes` there. If the runtime is ever a shared object, the statics need GOT relocations.
- **Every other target fails to compile** with `compile_error!("the protected-call trampoline of prism-runtime (src/unwind.rs) is not written for this target; see ROADMAP.md, error-unwinding-targets")`. `cargo build -p prism-runtime --target wasm32-unknown-unknown` shows it here. Nothing falls back.
- **`error-unwinding-targets`, a later packet** (one `ROADMAP.md` line): x86-64 System V (save rbx, rbp, r12 to r15, the x87 control word and MXCSR's control bits; arguments in rdi, rsi, rdx, rcx, r8, r9, more in memory), Windows x64 (also rdi, rsi and xmm6 to xmm15, a 32-byte shadow space, and unwind information for the trampoline through `.seh_*` directives so that the system and debuggers can walk through it; generated code then needs `RtlAddFunctionTable` too, and D11 uses the JIT's ranges instead of `dladdr`), Windows arm64 (x18 is reserved, unwind codes required), and the hardware shadow stacks: with Intel CET the trampoline saves the shadow-stack pointer (`rdsspq`) and the resume pops it back with `incsspq`, as `longjmp` does; with Arm GCS it saves `GCSPR_EL0` and pops with `gcspopm`; arm64e signs lr with `pacibsp` at the trampoline's entry and the resume authenticates with `retab` after restoring the same stack pointer. Until then no binary is marked as compatible with a shadow stack, so none is enforced.
- **Gate 5** ("the headless suite passes on Linux and Windows"; owner, 2026-11-16: an arm64 Linux runner counts as Linux for the gate, Windows does not move, and x86-64 on either system is wanted before a release, so `error-unwinding-targets` is on the path to gate 5 and needs a machine or a CI run that can build x86-64, which this one cannot without installing a target) then waits on: CI's arm64 Linux job seen green (this packet), and `error-unwinding-targets` for Windows; x86-64 Linux, if wanted beside arm64, is the same packet.

### D16. The transition: the switch changes meaning, then goes

The switch keeps its name, `PRISM_ERROR_RETURNS=1`, until the flip deletes it: renaming it would touch the harness, both workflows and the headers of 46 cases for a few days. Its meaning: "errors are raised" (by the error word until group 3, by unwinding from group 3 on).

| After group | Default suite (switch off) | Second suite (switch on) |
|---|---|---|
| 1 (the unwinder in the runtime) | errors fatal, as today | error word, as today |
| 2 (records kept, nothing walks them) | as today | error word, plus records in the code |
| 3 (raises unwind) | as today | **unwinding**, against the same snapshots and statuses (`.returns` included): the check that unwinding gives what error returns gave |
| 4 (the MIR's error paths leave) | as today; the result-address rule changes some MIR snapshots | unwinding; MIR dumps equal the switch off's |
| — stopping point: `error-returns`' mechanism is gone, unwinding is complete behind the switch — | | |
| 5 to 7 (hardening, packets in flight, measurements) | as today | unwinding |
| 8 (the flip) | **errors raised**: the default suite runs unwinding | removed |

At the flip, the expectations move as follows: each `stdout.returns.snap` and `stderr.returns.snap` replaces its plain snapshot (`ui/a-policy-divides-by-zero`, `ui/reloaded-code-divides-by-zero`, `references/a-returned-composition-keeps-its-content-s-accesses-in-the-caller`), the one `// run-returns: 102` replaces its `// run:`, the `// error-returns: only` lines left are deleted (the proposing commit deleted the 10 error-edge MIR cases, whose scenarios left with `error-returns`' `mir` delta, and group 4 makes `mir/assigning-a-call-s-result-over-a-value` an ordinary case), and those of the 151 cases with `// run: 101` whose error is raised rather than fatal now reach `main` through their frames and are checked for leaks (they have been, with the switch on, since group 3). The runs that end the program today and are caught at a boundary afterwards are exactly those holding a `.returns` snapshot or `// error-returns: only`.

**Rollback.** Groups 1 to 7 change nothing with the switch off. After the flip, reverting group 8 alone restores the switch.

### D17. Costs and bounds

Measured before the flip, release build, the switch on against off in one binary, interleaved, figures written in this file. Instruction counts (`compile_timing`'s and `app_frame_timing`'s per-thread counters, `/usr/bin/time -l` for a process, `error_timing`'s new instruction rows) decide at any load; times need an idle machine (`docs/agent-workflow.md`). **A missed bound stops the flip** and is reported with its figures, as in `error-returns`.

| Measure | Spike | Bound |
|---|---|---|
| pipeline instructions at 4,096: `kept-callbacks`, `many-functions`, `ui-calls` | +0.6%, +0.6%, +0.8% | each at most +2% |
| pipeline instructions, `moves-and-drops-4096` | +7.9% | at most +10% |
| backend (`lower` + `clif`) instructions, the same four | +0.8%, +0.8%, +1.8%, +21.4% | +2%, +2%, +3%, +25% |
| borrow-checking stage instructions, every shape | −0.2% to +0.1% | within ±1% |
| every `compile_timing` shape | all keep their growth | all keep their growth assertions |
| code, todo app with its library | +7.1% | at most +8% |
| code, `kept-callbacks-4096`, `many-functions-4096` | +0.0%, 0 | at most +0.5% |
| code, `ui-calls-4096`; `moves-and-drops-4096` | +1.8%; +29.2% | at most +3%; +32% |
| instructions of the todo app's cold run to its first frame | +3.8% | at most +4.5% |
| the todo app's cold first frame (median of 30, idle) | +1.7 ms | at most +2.0 ms |
| frame instructions of each `app_frame_timing` session's median frame | +1.0% to +2.1% | at most +2.5% each, with the split below |
| allocations per frame | unchanged | exactly unchanged |
| `fib(40)`, 500 million small calls, 300 million function-value calls | −0.8%, +0.3%, −0.4% | each within 2% |
| 20 million allocate-and-call iterations | +4.6% | at most +6% (D19) |
| a protected call that does not raise | about 40 instructions, 3 ns | at most 50 instructions over a direct call |
| a raise through 2 frames; per frame left | 12.1 ns; 1.25 ns | at most 20 ns; 2.5 ns |

**The frame records** (`app_frame_timing.rs`) are re-written in a commit of their own after the flip (group 9), with the before and after of each session and the spike's split: protected calls (measure policies and steps), field-guard access records, value records, and the boundaries' compose state (ER-D13's bookkeeping, on in both modes).

### D18. The todo app's code (+7.1%)

Where it is (spike): protected calls in glue, accessors and the compose wrappers, +1.9%; link, unlink and record stores, +4.2%; drop glue generated only for the tables, for types the app only ever moves, +1.0%. **Reduced now**, each kept only if it shrinks the todo app's code without costing a bound (measured in group 7): (1) the register forms of the protected call for glue and accessors (no argument array, no stores and loads around it; built in group 1); (2) one unlinking epilogue per body, which every return jumps to, instead of an unlink at each return (built in group 2); (3) no zeroing of records set in the entry run before its first raise site (arguments, and values made before the first call). **Not now**: the moved-only glue goes when stage 5 makes every recorded value a counted word, released by the runtime with no glue; a PC-relative table address would need the JIT's data colocated with its code. The bound stays +8% whatever the reductions give.

### D19. The loop that keeps a droppable value across calls (+4.6%)

The record of a struct of a string and a list is set and cleared on each of 20 million iterations: two stores, half a nanosecond per iteration. **Accepted.** Rejected: eliding a clear followed by a set of the same local with no raise site between (the loop's drop and assignment are in different blocks, so a per-run rule never sees the pair); a dataflow to the same end (the cost this change removes); recording the slot's address once with a separate "held" flag (the same two stores). Under stage 5 the record becomes an inline word set and cleared the same way.

### D20. Soundness is the gate

- **Injection** (ER-D19's `--inject-error`) stays and is retargeted: the entry check's failing path raises the injected error by unwinding, and every entry is counted as before. `PRISM_INJECT=all` over the corpus and the example sessions, balanced under the allocation check, with D11's check armed by `--check-allocations`, is a task of its own (group 5) and runs nightly.
- **Fixtures** for the adversarial shapes: a value moved on one branch before a raising call; a destructured value; a closure that owns a capture built before a raising argument; and the three faults injection found in the prototype: a drop of a place reached through a reference lowered as a replacement whose write skipped its record; a local settled by the drop of one of its fields (`drop t.next` before `t.next = ...`); and an access held by a frame below the protected call's depth (the first prototype truncated to the depth at the protected call). Partial moves and partial re-initialization cannot be written (`E4017`); the spike's two programs of those shapes become `expect` cases of that error.
- **The checks of D7, D11 and D12** run in every suite.

### D21. What the packets in flight must do

- **`interfaces-and-inheritance` groups 7 to 10.** Calls of overrides need nothing (D3 lists dispatched calls). Generic thunks (group 9) are ordinary bodies: a thunk that holds a box across its call of the override records it. Object expressions and SAM conversions (group 8) own their captures as closures do: their value is recorded, their captures are not. `#init` bodies are ordinary bodies; the allocating constructor's `this` is recorded across the `#init` call, which is why D13 must land first or with them. `dispatch_timing` (group 10) is measured in the mode of the day. New code that calls an override from Rust or glue uses D10's protected call. If those groups land before this packet's group 6, group 6 converts their code; otherwise their implementer follows these rules.
- **`strings-as-objects`.** Its new failing entries (a substring's range, a negative `repeat` count, a number's format) take a location record and raise through D9's shape, freeing what they allocated first; `prism_rt_string_character` keeps that form. A `String` becomes an inline record released by the object release. Whichever packet lands second converts the other's code.
- **Both** keep `cargo test --workspace` green in both modes until the flip, as `error-returns` required.

### D22. What the next packets get

- **`exceptions-surface`.** `throw e` makes the object and calls `prism_rt_unwind` from generated code. **`try` is an outlined body called through the protected call from generated code** (`errors::protected_call`, D7), under this contract: (1) the body is a function of the same unit whose one argument is the address of the enclosing frame; (2) it reaches enclosing locals through that address, and moving or assigning one clears or sets the enclosing frame's record at its known offset, so a body that contains a `try` whose body touches a recorded local always links its frame; (3) the enclosing shadow frame is below the protected record, so a raise in the body releases only the body's frames and the enclosing frame goes on; (4) ER-D3's rule holds, so a `var` assigned in the body is readable after a caught error; (5) `catch` and `finally` are ordinary code after the call: test the error's class, handle it (releasing it) or raise it again; `finally` never runs during a walk, so cleanup never runs user code; (6) `try` around a composable call is an error (ER-D13). Cost: one protected call per entry into a `try` and one function per `try`, nothing per call inside it. It also replaces which object is raised (instances of Kotlin's classes, made by a library function that the raise entries call), raises the reachable misuse errors (ER-D6), and makes the uncaught handler a value.
- **`rust-data-and-errors`**: a shim calls Rust; on `Err`, or a panic caught with `catch_unwind`, it makes the error and raises through D9's shape. Rust frames are never unwound by this mechanism, and Rust unwinding never crosses generated frames.
- **`rust-objects-and-callbacks`**: a Rust callback into Prism is a protected call; posted callbacks follow ER-D12.
- **Stage 5's count pass**: counted temporaries kept across a call get inline records (two stores per counted argument); the tables need a kind per record and no glue pointer; the moved-only glue goes.
- **Ahead-of-time builds**: the tables are static data with function relocations, like closure descriptors; nothing is registered.

### D23. The program role: how Rust tests and embedders meet D12

Found after group 4 (the second implementer, `main` at `9333cd67`): `PRISM_ERROR_RETURNS=1 cargo test -p prism-compose --lib` ended, one run in two, with a segmentation fault, a bus error or `the shadow frames do not reach the protected call`. Rust's test harness runs tests on many threads, and `prism-compose`'s tests drive compositions and function values on several at once; their protected records interleaved on the one head, and a raise resumed on another thread's stack. D12's check, armed only in checked runs and keyed to the thread `reset` last saw, never fired. With `--test-threads=1` the crate passed; the switch-on workspace runs of groups 3 and 4 passed by the luck of scheduling.

**The program thread is a role that one thread holds at a time** (`unwind::take_role`, a guard; `unwind::holds_role`):

- A run's thread takes it before `reset` and holds it until the run has ended (`Program::start`), waiting for the thread of a run still ending. A fatal error parked under `--watch` gives it up with its heads cleared (`abandon_role`, from `panic::stop_program`), before the session is told.
- The runtime's wrappers of the protected call (`protected_call`, `protected_call1`, `protected_call2`), through which every runtime call of generated code goes (D7), take it around the call when the calling thread does not hold it, waiting while another thread does. A thread that holds it pays one comparison of its thread register; nested calls take nothing.
- Rust tests that call generated code directly, without a protected call, hold it for the test (`take_role`, or `hold_role_on_this_thread` in the helpers that hand out compiled functions).
- Taking a free role and giving it back check that no shadow frame and no protected record is linked, and `reset` on a thread without the role is an internal error.
- **Code that bypasses the role fails loudly.** The trampoline stores its caller's thread register in the protected record (two instructions), and a raise compares it with its own and checks that the record and every frame it walks lie between its stack pointer and the record; otherwise the program ends with D12's internal error (`generated code called from a thread that is not the program's`) before anything is released. That catches the races of a glue entry or a direct call made on a thread without the role, and a frame or record of another thread on the heads.

**Run-time cost.** A real program's thread takes the role once per run. Per protected call from Rust: a read of the thread register, a load and a compare, where the checked-runs flag was loaded before. Per protected call of any kind: two instructions in the trampoline. Per raise: two comparisons per frame left. Per change of hands (tests, an embedder that calls from several threads): an uncontended lock and unlock. **Compile-time cost.** None.

Rejected: **a test-only lock** (embedders and real races stay silent, and every test crate must remember it); **failing a second thread's protected call instead of waiting** (tests and embedders that use threads one after another are correct and would end); **per-thread heads reached through a static pointer the role's holder installs** (a load more per link and unlink in every body, and the role is still needed to say whose pointer is installed); **thread-local heads** (a `tlv_get_addr` call per link on macOS, D12).

**What isolates will need** (`docs/design/memory-model.md`, "Objects belong to one thread"): several roles, one per isolate, each holding its heads, its walk flag and its stack limit in a block that generated code reaches through a pointer (D12's two options); the role's change of hands becomes the point where a thread takes an isolate. The record's thread register and the walk's bounds stay as they are, and keep catching a thread that runs an isolate's code without holding it.

## Decisions carried from `error-returns`

The text of the decisions that stand, edited for unwinding. Their rejected alternatives and measurements are in `error-returns`' design at `30e29b78`.

**ER-D3. What a callee guarantees when it raises.** (1) Its owned arguments are released: its records hold them from its entry. (2) Its result is unspecified: result memory may have been written or not, and a value it completed there was released through its record. (3) Every access it began is ended (D8), and nothing is handed over with the result. (4) It leaves groups it started open: the composer closes them (ER-D13). (5) Nothing else is undone: assignments, state writes and output stand, as after a Kotlin exception. For (2) to be invisible, a caller never passes as a result address memory that holds a value: `lower_assign` (`build/place.rs`) evaluates such an assignment into a temporary and copies it (`mir` delta), one copy per assignment of an aggregate from a call, not per declaration. Rejected: the callee building its result in its own frame (a copy on every aggregate return).

**ER-D4. The error is a counted object the runtime makes.** An object with the standard header, under a descriptor the runtime defines (`prism::RuntimeError`, holding no reference, never traced): the error's kind, its location (static data of the unit that raised, which stays mapped) and up to three words of detail. The message is formatted when the error is reported, not when it is raised. It is counted by the allocation check; a leaked one is named with its type and its location as creation site (D9). It is what `interop.md` asks for (an exception is an ordinary object Rust can hold and rethrow), and `exceptions-surface` replaces which object is raised, not how it travels.

**ER-D6. What stays fatal.** Output flushed, `panic:` and its location, status 101 (the thread parked under `--watch`), no cleanup, no allocation check: out of memory (met under the runtime's locks, and making an object would allocate); an error escaping a drop hook, a clone hook, an `equals` operator or an override run by glue, and a stack overflow or a field-access conflict inside glue (D10); composition and UI misuse (raised from about a hundred entries, reachable only through a compiler or library bug except the few Compose throws as `IllegalStateException`, which `exceptions-surface` raises); event script and display failures (the environment's, not the program's); unreachable code entered and unlinked functions (internal errors); `exitProcess` (not an error).

**ER-D11. `main`, the report, the exit status and `--watch`.** `main` is a boundary: an error it gets is reported exactly as today (`panic: <message>`, `  at <file>:<line>:<column>`), released, and the run ends as one whose `main` returned, with status 101; the end-of-run steps and the allocation check run (a leak then gives 102, the mechanism's bug). Where the program goes on, a third line names the boundary: `  uncaught in an event handler`, `a composable`, `a side effect`, `a measurement`. A run in which an error was reported exits with 101 when `main` returns, unless the check fails, so a scripted headless run fails. Under `--watch` an uncaught error ends the run with `watch: the program stopped with a runtime error; waiting for changes`, its thread ending and its memory freed; a fatal error parks the thread as today. Rejected: status 0 after reported errors (hides failures of scripted runs); ending the app (gate 2).

**ER-D12. Event handlers, side effects and the frame loop.** `App::perform` gets the handler's error from its protected call, reports it and goes on: it recomposes what the handler invalidated before it failed, lays out, and takes the next event. A side effect is called the same way after its pass; the first that raises ends the run of effects, and its error is the pass's. A callback posted from another thread will be called like a handler and reported as `uncaught in a posted callback`.

**ER-D13. A composable that raises.** When root content or a restart function returns an error to `run_pass`: (1) the open groups are closed as if the rest of each had been skipped (`skip_rest`, then `finish_frame`, from the innermost frame out to the scope being recomposed); what the pass composed stays, and what the error skipped keeps what it had from the last composition, or nothing in a first one; `remember` windows opened in those frames are closed; the values a group replaced in that pass are parked (`Group::parked`) until it next ends in a pass that does not raise, so that a callee the error skipped never names a released handler; (2) the pass ends: unreached scopes stay invalid for the next pass, removals are released, queued side effects are dropped; (3) the scope that raised is not left invalid: a state it read, its parent or a reload recomposes it, so a deterministic error is reported once; (4) a restart group that raised before it first ended (`Group::never_ended`) passes an invalidation to the nearest enclosing scope with a restart function; (5) the driver gets the error (`Composition::take_error`): `runApp` reports it and goes on, and the library's `composition { }`, `setContent` and `recompose()` raise it in their caller, a composition whose first pass raised under `composition { }` being disposed first. `try` around a composable call must be an error, as in Compose. Rejected: rolling back to the last complete frame (an undo log paid by every pass); emptying the scope (drops remembered state); discarding the composition; continuing the pass; handing every error to a handler.

**ER-D14. Measure policies and layout steps.** On an error, `call_policy` and `call_step` report it (`uncaught in a measurement`); the node or step measures 0 × 0 clamped into its constraints and places nothing (the `NO_LAYOUT` and `NOT_PLACED` checks skipped); the measurement counts as done until the node is measured again. A child whose policy raised gives its parent a 0 × 0 placeable. Rejected: propagating into the parent's policy; leaving the node dirty.

**ER-D17. Stack overflow at a function's entry is raised.** The entry check's failing path raises `stack overflow` at the declaration, with the owned arguments recorded (D6). While it unwinds, the limit is lowered by half of `STACK_RESERVE` (128 KiB) so that cleanup can call glue and hooks; it is restored when a boundary takes the error; a second overflow below it is fatal. An overflow inside glue stays fatal.

**ER-D19, injection.** `prism run --inject-error=<n>` makes the n-th entry of a body raise `injected error` at its declaration: the runtime keeps the stack limit at its interrupt value, so every entry takes the check's failing path, which counts the entries of bodies (glue passes a flag and is not counted). `--inject-error=count` prints the count. The harness runs each executable case and session at its first entry, its last and two chosen from its name (every entry up to 2,000 with `PRISM_INJECT=all`), under `--check-allocations`, and fails a run that reports a leak, an invalid free or an internal error, or ends on a signal. It skips the cases that leak by design (`// run: 102`), those that drive compositions through the protocol's `Int` handles, watch cases and cases that set `// inject:` themselves.

## Risks / Trade-offs

- [A Rust frame left by a raise] → D7's structure and its test, D9's shape, D11's check in every checked run.
- [A record set or cleared at the wrong point] → a double release or a leak → D4's rules, the internal error for a partial drop, injection with the allocation check over every case (D20), the adversarial fixtures.
- [A half-constructed object released] → D13; a fixture with a recycled block.
- [The trampoline on targets not built here] → ELF assembled here and run in CI; every other target fails to build (D15).
- [Protected calls dominating a frame] → the resize frame pays +1.6%; D-018's reversal criterion and D17's frame bound; the remedy is the layout driver in Prism (`layout-in-prism` started it).
- [The transition's switch reused with a new meaning] → it lives a few groups, and the table of D16 says what each mode does when.

## What a reviewer should attack

1. **D4, the balance.** A local recorded at a raise site where it holds nothing (a double release), or holding a value with no record (a leak): a value moved on one branch before a raising call; a `var` moved and reassigned in a loop around a raising call; an argument that raises beside a moved one, also for a built-in that checks (`insert` with an index out of range and a moved element); a destructured `when` subject under a guard that raises; a closure that owns its captures built before a raising argument; a value moved into the composition (`Keep`) beside a raising argument; a default generator's inputs; a callee that writes its result and then raises.
2. **D4, inline records.** A share, box or word held in a variable and changed without a whole assignment (a replacement, a `Share` of the same pointer): the record must hold the value the walk should release.
3. **D5.** A body where the builder puts a local into a scope after a newer one (a `?.` chain, `when` branch locals, the compose transform's temporaries): the error's hooks against a `return`'s.
4. **D6.** A frame larger than the reserve linked before the check; a body that links only on the cold path but has a raise site the scan missed.
5. **D7.** Any Rust call of generated code the test does not see: a function pointer stored in a struct by another name, a closure descriptor's code called through `std::mem::transmute_copy`, `prism-desktop`.
6. **D8.** A raise from a hook during a walk; the access stack after a raise from a frame whose caller holds an access (it must not be truncated below the caller's); the lowered stack limit after an overflow caught at a handler (the next deep recursion must raise again, not crash).
7. **D9.** A runtime entry that raises with a `RefCell` borrow, a lock or a Rust value with `Drop` still live in its frame.
8. **D13.** A constructor whose only raise site is in an `init` block after an escape of `this`; a subclass whose superclass's `#init` raises; a property whose type has no zero form that releases nothing (a function value, a word, an `Rc`).
9. **D14.** A reload applied at a hook's entry during a walk whose next frame belongs to the replaced code.
10. **D16.** A cache directory filled with the switch off and read with it on (the switch must stay in the compiler and target identities until the flip).

## The decisions I am least sure of

1. **D5, the order.** The owner's task said "initialization order"; I chose the order a `return` drops (the builder's scope order), because that is what the spec has always stated and what `error-returns` claimed. They differ for a deferred initialization or a reassigned `var` declared before another local. If the owner meant the dynamic order of initialization, the cost is a second store per set. **Owner, 2026-11-16: the return's order is what was meant.** A raise must behave as a `return` at that point would, because that is the order the borrow checker has judged (a value that borrows another is dropped before it); D5 stands.
2. **D13, the zeroing rule.** It is conservative (any call before the last property write zeroes the object) and touches a pass of `classes`. A narrower rule would need raise sites at the typed-tree level that `raise.rs` defines in MIR.
3. **D11, `dladdr` as the oracle of "runtime frame".** It needs frame pointers in Rust code on Linux and fails open if an image holds generated code (AOT); D15 moves it to code ranges when that comes.
4. **D16, reusing `PRISM_ERROR_RETURNS`.** Cheaper than a rename, misleading for a few groups.
5. **D7's cost on frames.** One protected call per measure policy, +1.6% of the resize frame, is accepted on the expectation that layout moves into Prism; a toolkit that measures 30,000 nodes through Rust would pay four times that.

## Migration Plan

Ten task groups, each one commit with `cargo test --workspace` green with the switch off and on (until group 8, which removes it); groups 1 to 7 change nothing with the switch off. The stopping point is after group 4. Group 8 flips; group 9 re-writes the frame records in a commit of its own; group 10 writes the documents and runs the final checks. Rollback: revert group 8 alone.

## What the apply changed

Decisions the implementation took within the design, with their costs.

- **Group 1, the trampoline.** One `global_asm!` macro writes both object formats: on Mach-O the ELF-only lines (`.type`, `.size`, the `bti c` landing pad, written `hint #34` so that it assembles without the BTI feature) become comments. The register forms of the protected call return the error in x0 and the callee's result in x1; the runtime's table cannot express two results, so its entries record the first and `unwind::PAIR_RESULT_ENTRIES` names the two entries whose import gets the second. The thread check of D12 is in the Rust wrappers (`protected_call`, `protected_call1`, `protected_call2`), which every runtime call of generated code goes through; generated code's own protected calls (glue, accessors) run on the thread that called it. `dladdr` is declared in the crate rather than through a `libc` dependency, keeping `prism-runtime`'s one dependency. The frame check fails open where the frame-pointer chain does not reach the protected record (a frame without a record), rather than reporting a frame it cannot name.
- **Group 1, targets.** `cargo build -p prism-runtime --target aarch64-linux-android` and `--target aarch64-apple-ios` finish; `--target wasm32-unknown-unknown` fails with the one error `the protected-call trampoline of prism-runtime (src/unwind.rs) is not written for this target; see ROADMAP.md, error-unwinding-targets` (the rest of the module is gated so that no other error follows it).
- **Group 2, scope ranks.** The builder gives a local its rank where it enters a scope (`Builder::rank`, called by `schedule`, `schedule_unstarted`, `new_access_record`, `move_locals_to_parent` and the arguments' entry), from 1; a local no scope owns (a drop flag, a local the compose transform adds) keeps 0 and is released last. The cache's format version rises to 14, since summaries encode local declarations. Cost: a counter and a store per scoped local.
- **Group 2, `call_raises`.** It is `call_has_error_edge` without `External` and with `Dispatched`, as D3 states (task 2.2 said "plus `Dispatched`"): an external raises when the runtime's table marks it `raises`, which the backend's scan reads (`crate::externals::entry_point`); MIR treats none as raising.
- **Group 2, sets and clears.** A record is set after a whole write only: a write of a part never sets one (a struct written field by field would otherwise be released half written), and a part's write after a part's move cannot be written (`E4017`). A record is cleared at any move that reaches the local without a reference, of the whole or of a part, so that a part moved by some MIR shape leaks the rest on an error instead of releasing the moved part twice. A partial drop of a recorded local outside error blocks must be followed by the write of the same place in the block it continues into (`replacement_follows`), or the backend reports an internal error; error blocks, still lowered under the error word until group 3, are exempt, since their chains drop the remaining parts of holes. A frame linked only on the entry check's failing path is written only there: its other paths store nothing.
- **Group 2, what crosses.** The temporaries of string literals held to the end of a statement that calls something are recorded, as any value with drop glue held across a call is; their drop releases nothing, and the table names `prism_rt_string_drop` for them. Group 7 may give literals a cheaper rule if the todo app's code needs it.
- **Group 3, the switch off pays nothing.** With the switch off, the runtimes call generated code directly, as before (`FunctionValue::call*`, `main`, glue's hooks, adapters, the equality expansion, accessors): only the switch-on path makes protected calls. Group 7 measures the two modes in one binary, so the baseline must not pay a trampoline it does not need; the flip removes the direct path.
- **Group 3, which form of the protected call.** A function value of one or two words (handlers, restart functions, a `(String) -> Unit`) is called through a register form; content and the measure policies and steps, of three to six words, through the array form. Glue's hooks, adapters and `equals` operators take one or two words and use the register forms. An accessor uses `prism_rt_protected_call1` (the storage address, or a dummy word) except for a `Float` or `Double` value, read from the array form's third word (`d0`).
- **Group 3, one form per entry.** `prism_rt_string_character` takes a location record in both modes: with the switch off it ends the program through `panic_at_caller`, which prints the same report the file, line and column gave. The compose state checks and driving entries have one form each in D9's shape (an inner function returning `Result`, raised by `unwind::raise_on_error`); with the switch off the state checks stay fatal and the driving entries never get an error. `errors::raise`, which made an error without raising it, is renamed `errors::error`, so that `unwind::raise` is the one raise.
- **Group 3, elaboration's error paths.** Until group 4, elaborated MIR keeps `OnError`, error blocks and `ReturnError`: the backend skips error blocks (they are reached only through error edges), lowers `OnError` to nothing and reports an internal error if a `ReturnError` reaches it.
- **Group 3, the checks of checked runs** are armed in `Program::start`, beside `prism_runtime::start(arguments, check_allocations)`, which is where the allocation check starts for `prism run` and the harness alike.
- **Group 3, a fixture's status.** `inheritance/an-override-reading-an-object-early--through-a-lambda-the-superclass-stores` gets `// run-returns: 102` and a `stderr.returns.snap`: its object stores a closure that captures the object, a cycle that the program's normal path leaks too (the same program with the error removed reports both objects live at exit, in both modes). Error returns gave 101 because its error paths released one reference more than the frames held (the object's count reached zero with the closure's share still live, and the destruction ignored that share's release); unwinding releases exactly what the frames hold, and the cycle leaks as it does without the error. The reviewer should confirm this reading; the leak disappears with the cycle collector, not with this change.
- **Group 3, D13.** The probe of the Context (a `Holder` whose initializer divides by `d`, made a thousand times and then with `d = 0`) still crashes under `--check-allocations` with the switch on, as it does on `main` under error returns: no fixture covers it, so group 3's verification did not trip on it, and D13 stays in group 5.
- **Group 3, verification.** With the switch on, every executable case and session of the default suite passes against the snapshots and statuses error returns gave, under the allocation check with the frame check armed, but the one case above: `cargo test --workspace` 5,598 passed, 0 failed, both ways. `error_timing` runs (release, a loaded machine; figures are group 7's): `calls` +0.06%, `allocating-calls` +2.26% (its target is now D17's 6%), `function-values` +0.57%, `fib` noise; a raise and release through 2 frames 10.5 ns, 0.54 ns per frame left. Its raise rows call `once` through the protected call.
- **Group 4, what replaced the error edges.** The backend keeps skipping the blocks no path from `bb0` reaches (`unreached_blocks`, the former `error_blocks`, which also served unreachable blocks with the switch off). The borrow checker's elaboration check of calls into memory that holds a value now applies to every call whose callee raises (`call_raises`), since the temporary of ER-D3 is unconditional; `elaborate_body` lost its type table, which only the cleanup chains read. The cache's format version rises to 15 (the codec lost two tags). No MIR snapshot but the two of the `mir` delta changed with the switch off: the corpus had no assignment of a value in memory over a held one outside them.
- **D13, done here.** The early injection run (below) crashed on `execution/a-hierarchy-holding-strings-and-objects--one-object-under-its-supertypes`, entry 6 of 8: the allocating constructor of an open class (`Person`) allocates without zeroing and its `#init` call raised at its entry, so the object was released with fresh-fill bytes for properties. D13's two rules are therefore in a commit of their own after group 4, gated on the switch until the flip so that nothing changes with it off: the initialization pass zeroes an object when a raise site (a call other than `print`, integer `/` and `%`, an element access, a cast, a top-level value's read, a checked property read) comes before every stored property is written, and the allocating constructor of an open class always zeroes (its `#init` entry can raise first); the drop glue of a class's contents skips a share, a word, a box or a function value that is zero. The fixture `classes/a-property-initializer-that-raises` covers the scenario of the `classes` delta, and the Context's probe passes. Not done: 5.2's `class_timing` row (group 7 measures it).
- **Early injection (after group 3).** `PRISM_ERROR_RETURNS=1 PRISM_INJECT=all` over `execution/`: 299 cases with entries, 766,381 entries, 8,902 injected runs, 6.5 minutes; one case failed, by the half-built object above, and none reported an internal error (the frame check is armed in every run). After D13 that entry passes. The full sweep is group 5's.
- **After the rebase on `bda0394f` (`interfaces-and-inheritance` group 8).** Its case `execution/a-listener-that-holds-its-holder--released-while-it-runs` failed injection at entry 4 of 4: the error enters `fire` before `b.listener = null` breaks the cycle between the button and its listener, which then leaks, as the leak report's cycle line says. That is the program's cycle: no count can free it until the collector does, and error returns balanced it only by releasing one reference more than its frames held (as for the lambda case of group 3). The harness gains a header, `// injection: leaves a cycle`, under which an injected run may leak a reference cycle and nothing else (no invalid free, no write to freed memory); the case has it. Group 8's object expressions need nothing else here: their constructors and members are ordinary class calls, and an anonymous class has a superclass, so its objects were zeroed already.
- **Early compile-time figures (after group 4, head `c043a214`, before group 7).** Release build, `compile_timing` with `PRISM_TIMING_SHAPES` set to the seven shapes, the switch off then on in one binary, millions of instructions at 4,096 (load average 20 to 25: instructions only):

  | Shape | Pipeline off → on | Borrow stage | Backend (`lower` + `clif`) | D17 bound (pipeline; backend) |
  |---|---|---|---|---|
  | `kept-callbacks` | 45,020 → 45,701 (+1.51%) | −0.23% | 31,932 → 32,653 (+2.26%) | 2%; 2% |
  | `many-functions` | 2,764 → 2,838 (+2.70%) | −0.42% | 1,952 → 2,029 (+3.93%) | 2%; 2% |
  | `ui-calls` | 16,348 → 16,515 (+1.02%) | −0.02% | 8,599 → 8,765 (+1.92%) | 2%; 3% |
  | `moves-and-drops` | 1,874 → 2,033 (+8.50%) | +0.17% | 703 → 862 (+22.5%) | 10%; 25% |
  | `error-edges` | 1,960 → 2,079 (+6.05%) | −0.03% | 617 → 742 (+20.3%) | — |
  | `live-borrows` | 2,029 → 2,387 (+17.7%) | +0.83% | 746 → 1,099 (+47.4%) | — |
  | `struct-fields` | 1,526 → 1,644 (+7.70%) | +0.55% | 927 → 1,043 (+12.5%) | — |

  The borrow-checking stage is within ±1% in every shape. Over their bounds: `many-functions` (pipeline and backend) and `kept-callbacks` (backend, by 0.26 points). `many-functions` has no record at all (its values are `Int`s): its cost is the switch-on path of every body's stack check, a deferred cold block that selects the kind and calls `prism_rt_raise` with a location record of its own per body (D9's creation site), where the switch off calls `prism_rt_panic` with the location's words. The spike measured its switch-off entries, which took no record. A cheaper shape for group 7 to try: one shared location record per unit for the entry checks (the declaration's line is in the body's own record already), or a stack-check failure entry that takes the body's location record and decides the kind itself. `live-borrows` (+47% backend) pays the access records: every body that begins a field access links a frame to record it, the cost the spike measured on frames and that stage 7 removes with the field guard. These are the early warning the task asked for; group 7 measures every row of D17.

## Open Questions

None that changes what is built. For the owner: whether D5 should follow the dynamic order of initialization instead of a return's (a second store per set), and whether CI's Linux job on an arm64 runner counts toward gate 5's "Linux".
