# Unwinding over Shadow Frames

A measurement spike beside [`errors.md`](errors.md) and the `error-returns` change (`openspec/changes/error-returns/` at `30e29b78`, behind `PRISM_ERROR_RETURNS=1`; withdrawn by `error-unwinding`, which carries its decisions that stand), 2026-11-16. It measures the one family `errors.md` did not: no edge per call at all. The prototype is on the branch `worktree-agent-a2aa52e2d37f82cf5`, behind `PRISM_ERRORS=unwind`, on `main` at `f1983cf7` (error-returns' switch-off frame fix included). It is a throwaway and must not be merged. aarch64 macOS only.

## Verdict

**Unwinding over shadow frames removes nearly all of error-returns' compile-time cost and keeps its soundness on today's ownership model; its run-time cost moves to the boundaries where Rust calls Prism.** Recommendation (b): adopt it, keep `error-returns`' error object, raise entries, boundaries, D13, injection and reports, and drop D7 to D10.

Measured on one release binary, the three modes interleaved, Apple M-series:

- **Compile time.** The borrow-checking stage is unchanged in every shape (−0.2% to +0.1% instructions, against error-returns' +21% to +56%). The pipeline of `kept-callbacks`, `many-functions` and `ui-calls` at 4,096 costs +0.6% to +0.8% instructions (error-returns +10% to +20%); `moves-and-drops`, 4,095 strings live in one body, +7.9% (+50%). All 94 shapes of `compile_timing` keep their growth bounds under the mode.
- **Code size.** +0.0% on `kept-callbacks` and `many-functions`, +1.8% on `ui-calls` (error-returns +34%), +29% on `moves-and-drops` (+92%), +7.1% on the todo app (+7.4%).
- **The todo app's cold first frame**: +1.7 ms (error-returns +4.4 ms); the cold run's instructions +3.8% (+8.3%).
- **Calls**: `fib`, 500 million calls and function values within noise. A loop that keeps a droppable value across calls: +4.6% (records).
- **Frames**: +1.0% to +2.1% instructions against error-returns' 0% to +0.8%. Two causes, both measured apart: a protected call costs about 40 instructions, and the resize frame makes 7,000 of them (one per measure policy), +1.6%; and records for the field guard's access records, +1.2% on toggle and +1.4% on typing, a cost of machinery stage 7 deletes. The records of values themselves cost 0% to +0.8%.
- **A raise**: 12.1 ns through 2 frames and 1.25 ns per frame left (error-returns 4.5 ns and 0.25 ns); a protected call that does not raise, about 3 ns.
- **Soundness**: under `PRISM_INJECT=all`, 57,309 injected runs over 871 cases and sessions balance under the allocation check, with a guard that would report a raise leaving a Rust frame; the 3,506 cases of the corpus give error-returns' outputs and statuses. Nothing found that the records cannot express (see "Soundness").

What would make this wrong is in "What would make each recommendation wrong".

## 1. The design as built

**Calls are untouched.** With `PRISM_ERRORS=unwind`, MIR, elaboration and signatures are those of the switch off: no error word, no test, no error edge, no chains, no fourth analysis. Inline checks keep their switch-off cold blocks, which call the switch-off entries (`prism_rt_panic`, `prism_rt_list_index_out_of_range`, `prism_rt_list_empty`, `prism_rt_class_cast_failed`, the string index); in this mode those entries make the error object of `error-returns` (D4, with its location held in the object, since they receive a file, a line and a column) and raise.

**A frame records what it holds** (`crates/prism-codegen/src/shadow.rs`, `lower.rs`). A body gets one stack slot: the previous shadow frame, the address of a static table `<unit>#shadow<n>`, and one word per record. The table holds, per record, the drop glue of the local's type and its kind:

| Kind | The record holds | Set | Cleared | Cleanup |
|---|---|---|---|---|
| address | the address of a local in memory (slot, or an argument or result in the caller's memory) | at a whole assignment, a call's return into it, a destructured part, the entry for an argument | at a move of the local, whole or in part, and at its drop | `glue(record)` |
| inline | the value of a scalar in a register: a share, a box, a word | as above, storing the value just written | as above | `glue(&record)` |
| access | the address of an access record of the field guard | at `BeginAccess` and `AccessDepth` | never | the access stack is truncated to the lowest position the unwound frames hold (D8 of `error-returns`) |

Which locals have one: arguments whose type has drop glue; and user locals, temporaries and the result whose type has drop glue **and that cross a raise site** (`crossing_locals`): one pass over each straight-line run of blocks (a block and those continued into it) marks a local assigned whole that is still held, neither moved nor dropped whole, at a raise site or at the end of the run. No dataflow: a run is the backend's own Cranelift block. Locals the composition keeps in place (framed closures) have none: the validator already proves no raise site lies between their build and their keeping. The glue of a type is asked once per unit.

A body links its frame at entry, **before** the stack check, so that a stack overflow or an injected error at the entry finds the owned arguments recorded; the prologue has already allocated the frame and the 256 KiB reserve covers the stores. A body whose only records are arguments and that has no raise site past its entry links its frame only on the entry check's cold path, which never returns. Every `Return` unlinks. The head is a static, `prism_rt_shadow_head`, imported like the stack limit; one thread runs generated code.

**The protected call** (`crates/prism-runtime/src/unwind.rs`) is a `global_asm!` trampoline: it saves x19 to x28, d8 to d15, fp and lr, links a record holding them, the previous record, the shadow head and the arguments' address, loads eight argument words, calls, writes the callee's x0, x1 and d0 back over the arguments, unlinks and returns 0. 41 instructions.

**A raise** (`prism_rt_unwind`) walks the shadow frames from the head to the head the innermost record saved, releasing set records newest first (by local number), truncates the access stack, restores the record's registers and returns from the trampoline with the error. A raise from cleanup, or without a record, is fatal. Nothing is registered per module and nothing reads a return address; hot reload needs nothing (the tables are static data of a module that stays mapped).

**Rust frames are never jumped over while they hold anything.** Every call from Rust into generated code goes through the protected call: `main`, and the seven `FunctionValue::call*` that handlers, restart functions, content, effects, measure policies and layout steps use. They get the error as a value, so `error-returns`' boundaries (D11 to D14) and its compose behaviour (D13, parking included) run unchanged; the compose runtime's D13 bookkeeping is on in both raising modes (`errors::raising`). Rust entries that fail return through their own frames and raise as their last action: the composition's driving entries and the state checks resolve to wrappers of their C forms (`prism_compose_*_unwinding`), and the string index and the list entries raise from frames that hold nothing. Glue that calls user code (hooks, `equals` operators) calls it through the protected call and ends the program on an error, which is D15. A top-level value's accessor calls its initializer through the protected call, ends the program-code window, leaves the value uninitialized and raises again: this is the shape a `try` takes (section 5).

**A checked-run guard** (`PRISM_UNWIND_CHECK=1`): before a raise, walk the frame-pointer chain from the raise to the protected record; frames must be those of the raising entry (code `dladdr` finds in an image), then generated code (in no image), and never an image's frame again. The sweep below ran with it on.

The mode is part of the compiler identity and the target identity, so the three modes share one binary and one cache directory without mixing.

## 2. The prototype's limits

- aarch64 macOS only; one program thread (the heads are statics, as the stack limit is).
- Records are released newest first by local number, not by initialization order; hooks' output order can differ from a `return`'s in a body that initializes locals out of number order. No fixture showed it.
- A call clears the records of its moved arguments before evaluating them, so an argument whose own evaluation raises (an element read beside a moved value) leaks the moved ones; `error-returns` has the same leak (its Implementation notes).
- The error object of the switch-off entries holds its location; its creation site in a leak report is empty.
- Knobs for measuring only: `PRISM_UNWIND_RECORDS=0|noglue|noaccess|all`, `PRISM_UNWIND_SPLIT=noset|noclear`, `PRISM_UNWIND_STATS=1`.
- No `throw`, `try` or `catch`; no x86-64, no AOT.

## 3. Numbers

One release binary at `7984c409` (compile figures at `48107d9a`, which differs only by measuring knobs), modes interleaved. Instruction counts are the kernel's per-thread counters (`compile_timing`, `app_frame_timing`) or `/usr/bin/time -l`'s instructions retired for a whole process; they do not move with the load. The load average was 2.5 to 6 for the compile, frame and run-time rows (12 at the end of the run-time rows) and 17 to 22 for the second frame run, which only counts instructions. Raw logs and scripts are in `spike/unwind/` on the branch.

### Compile time

Pipeline and stages at 4,096, millions of instructions, fastest of the `compile_timing` runs, and milliseconds at load 3 to 6.

| Shape | Stage | Off | Returns | Unwind |
|---|---|---|---|---|
| `kept-callbacks` | borrow | 7,258 | 8,762 (+20.7%) | 7,264 (+0.1%) |
| | backend (`lower` + `clif`) | 31,974 | 34,905 (+9.2%) | 32,221 (+0.8%) |
| | pipeline | 45,070 (2,564 ms) | 49,580 (+10.0%; 2,802 ms) | 45,324 (+0.6%; 2,560 ms) |
| `many-functions` | borrow | 347 | 471 (+35.8%) | 346 (−0.2%) |
| | backend | 1,959 | 2,357 (+20.3%) | 1,975 (+0.8%) |
| | pipeline | 2,772 (146 ms) | 3,295 (+18.9%; 175 ms) | 2,787 (+0.6%; 148 ms) |
| `ui-calls` | borrow | 4,262 | 5,260 (+23.4%) | 4,253 (−0.2%) |
| | backend | 8,595 | 10,812 (+25.8%) | 8,749 (+1.8%) |
| | pipeline | 16,431 (994 ms) | 19,681 (+19.8%; 1,177 ms) | 16,570 (+0.8%; 1,002 ms) |
| `moves-and-drops` | borrow | 789 | 1,229 (+55.7%) | 788 (−0.2%) |
| | backend | 706 | 1,203 (+70.4%) | 857 (+21.4%) |
| | pipeline | 1,878 (102 ms) | 2,817 (+50.0%; 155 ms) | 2,027 (+7.9%; 111 ms) |

The unwinding mode's compile cost is the backend's, and only for bodies holding values across raise sites: `moves-and-drops` (4,095 strings, each set, cleared and zeroed at entry) is the worst case, at a third of error-returns' backend growth. Two earlier versions of the prototype had pathologies the table no longer shows: asking for drop glue per local and body made `ui-calls`' `lower` +163% (the glue's type walk, now once per unit), and recording every temporary made `ui-calls`' code +9%.

**Compile growth.** The whole suite under `PRISM_ERRORS=unwind PRISM_ASSERT_TIMING=1` (94 shapes, load 4 to 27; other processes kept the machine busy during 2 shapes) passes: every growth assertion holds in instructions, and none was over its bound in time alone. The mode adds one pass over each body's statements (the crossing scan) and work per record; neither grows with anything but the body.

### Code size

Bytes of machine code of the program with its library (`PRISM_CODE_STATS`).

| Program | Off | Returns | Unwind | Unwind without records | Unwind, records but no glue for them |
|---|---|---|---|---|---|
| todo app | 151,628 | 162,844 (+7.4%) | 162,404 (+7.1%) | 154,480 (+1.9%) | 160,872 (+6.1%) |
| `kept-callbacks-4096` | 13,703,420 | 14,161,772 (+3.3%) | 13,703,940 (+0.0%) | 13,703,484 | 13,703,780 |
| `many-functions-4096` | 854,324 | 919,936 (+7.7%) | 854,324 (0) | 854,324 | 854,324 |
| `ui-calls-4096` | 6,063,560 | 8,126,804 (+34.0%) | 6,170,336 (+1.8%) | 6,065,968 | 6,169,376 |
| `moves-and-drops-4096` | 852,552 | 1,635,100 (+91.8%) | 1,101,536 (+29.2%) | 852,552 | 1,101,536 |

The todo app's +7.1% is three parts: the protected calls in glue and accessors and the compose wrappers (+1.9%), link, unlink and record stores (+4.2%), and drop glue generated only for the tables, for types the app only ever moves (+1.0%). Per frame that links, about 100 bytes: two absolute addresses (16 bytes each in the JIT), the zeroing, and the unlink at each return.

### The todo app's cold start

| Measure | Off | Returns | Unwind |
|---|---|---|---|
| first frame, cold (median of 2, load 3) | 43.4 ms | 47.8 ms (+4.4 ms) | 45.1 ms (+1.7 ms) |
| first frame, warm | 5.47 ms | 6.27 ms | 5.61 ms |
| instructions of a cold run to its first frame | 617.5 M | 668.8 M (+8.3%) | 641.1 M (+3.8%) |

Without records the unwinding mode's cold run is 620.8 M (+0.5%): the rest is the records' code and their glue.

### Run time

`error_timing`, fastest of 16 interleaved runs per mode, load 2.5 to 12.

| Benchmark | Off | Returns | Unwind |
|---|---|---|---|
| `fib(40)` | 357.4 ms | 352.3 ms (−1.4%) | 354.4 ms (−0.8%) |
| 500 million small calls | 774.0 ms | 904.0 ms (+16.8%) | 776.2 ms (+0.3%) |
| 20 million allocate-and-call iterations | 227.0 ms | 227.3 ms (+0.1%) | 237.4 ms (+4.6%) |
| 300 million calls of a function value | 494.4 ms | 513.7 ms (+3.9%) | 492.6 ms (−0.4%) |

The returns column's +16.8% on the call loop disagrees with error-returns' own −0.7% and was not rerun; read it as one noisy run. The allocate-and-call loop keeps a struct of a string and a list across three calls: its record is set and cleared each iteration.

### Frames

`app_frame_timing`, instructions of each session's median frame, one binary; allocations per frame were exactly the records' in every mode.

| Session | Off | Returns | Unwind | Unwind without records | Unwind without access records |
|---|---|---|---|---|---|
| counter click | 69,891 | 70,386 (+0.71%) | 70,801 (+1.30%) | 70,190 (+0.43%) | 70,742 (+1.22%) |
| todo toggle, back to back | 3,841,239 | 3,845,336 (+0.11%) | 3,886,674 (+1.18%) | 3,842,235 (+0.03%) | 3,841,470 (+0.01%) |
| todo typing, back to back | 6,668,670 | 6,673,932 (+0.08%) | 6,783,548 (+1.72%) | 6,670,189 (+0.02%) | 6,691,268 (+0.34%) |
| todo toggle, paced | 3,852,232 | 3,879,402 (+0.71%) | 3,891,764 (+1.03%) | 3,847,946 | 3,852,586 |
| todo typing, paced | 6,716,329 | 6,701,898 (−0.21%) | 6,791,624 (+1.12%) | 6,707,024 | 6,709,297 |
| counter empty click | 9,860 | 9,860 | 9,860 | 9,860 | 9,860 |
| todo empty click | 1,493,297 | 1,491,910 | 1,492,813 | 1,491,685 | 1,492,004 |
| todo resize | 17,769,973 | 17,904,208 (+0.76%) | 18,141,288 (+2.09%) | 18,168,978 (+2.25%) | 18,139,963 (+2.08%) |

Where the unwinding mode's frame cost comes from, in the split the task asked for:

- **Boundaries and compose state, which every mechanism pays**: the same D13 and D14 bookkeeping as error-returns (on in both modes), and one boundary per Rust call of Prism code. Error-returns pays a test there; the unwinding mode pays a protected call, about 40 instructions. The resize frame makes about 7,030 (2,115,926 in 301 frames, one per measure policy and step), which is its +1.6% to +2.1% with or without records. The counter's +0.43% without records is its handler call and its passes.
- **The mechanism itself**: link, unlink and record stores. For values, 0% to +0.8% (the "without access records" column against "without records"). For the field guard's access records, +1.2% on toggle and +1.4% on typing: each body that begins a field access now links a frame to record it. The alternative tried first, reading the access stack's depth in every protected call (a thread-local read), cost the resize frame +1.4% instead. Stage 7 deletes the field guard and with it both costs.

### The cost of a raise

`error_timing`'s raise rows: a Rust function calls `once` a million times, through the protected call in the unwinding mode, directly in the returns mode; `down` holds a string in each frame.

| Measure | Returns | Unwind |
|---|---|---|
| a call through 2 frames, no raise | 6.6 ns | 10.5 ns |
| a call through 22 frames, no raise | 114.0 ns | 129.9 ns |
| raise and release through 2 frames | 4.5 ns | 12.1 ns |
| per frame left | 0.25 ns | 1.25 ns |

A protected call that does not raise costs about 3 ns over a direct call (the 2-frame row, less the two frames' records). A raise pays the walk (a table read and a glue call per set record) and the register restore; 12 ns is under error-returns' bound of 60 ns, and the walk's 1.25 ns per frame under its 5 ns.

## 4. Soundness on today's ownership model

**Injection.** `PRISM_HARNESS_ERRORS=unwind PRISM_INJECT=all PRISM_UNWIND_CHECK=1` over the fixture corpus and the example sessions (`fixture_tests` runs the "on" side under the unwinding mode): 871 cases and sessions with entries, 1.66 million entries, 57,309 injected runs (14 cases capped at 2,000). Every run balanced under the allocation check, none ended on a signal, none reported an internal error (the guard's or the shadow list's). The same sweep runs every executable case and session in the unwinding mode against error-returns' snapshots and statuses: all 3,506 cases pass. The prototype's adversarial programs (a value moved on one branch before a raising call, a destructured value, a closure that owns a capture built before a raising argument) balance at every entry too; partial moves and partial re-initialization cannot be written (`E4017`).

**What injection found**, each fixed, each with the cases that failed:

1. A drop of a place reached through a reference, lowered as a replacement with the write that follows it, skipped the records of that write: the moved value stayed recorded and was freed twice (5 cases).
2. The crossing scan settled a local at the drop of one of its fields (`drop t.next` before `t.next = ...`), so `t` lost its record (2 cases).
3. The first version truncated the access stack to its depth at the protected call; one case then differed from error-returns, whose frames truncate to what their records hold. The access kind of record replaced it.

**What the records cannot express, by cause.** Nothing in the corpus. The kinds of cleanup today's model has, and how each is covered:

| Cleanup | Covered by | Cost |
|---|---|---|
| strings, lists, structs and enums with drop glue, held inline | an address record and the type's glue | a store at each set and clear; the glue of moved-only types (+1.0% of the app's code) |
| shares, boxes, words in registers | an inline record | the same |
| conditional moves | exact by construction: cleared on the path that moves | none beyond the store |
| partial moves | forbidden by the language except by destructuring, which moves the whole | — |
| closures' owned environments | a record of the function value, released by its descriptor's drop entry | the same |
| framed closures (environment in the frame) | never recorded; no raise site between build and keep (error-returns' validator) | — |
| field-guard accesses | an access record, truncated after the walk | +1.2% to +1.4% of UI frames, until stage 7 |
| open groups, remember windows | the boundary (D13) | as error-returns |
| a top-level initializer's window and state | the accessor's protected call | one protected call per first read |
| hooks and `equals` under glue | a protected call that ends the program (D15) | one protected call per hook call |
| an argument whose evaluation raises beside moved arguments | not covered: those leak (as in error-returns) | a fix moves the clear after the evaluation |

**In the decided memory model** (`memory-model.md`) every value needing cleanup is a counted word, so every record is an inline word and its cleanup one runtime release: the tables need no glue pointers (a count, or a bit per record for "word" against a later kind), no unit generates glue for them, and the moved-only glue cost goes. Parameters are borrowed there, so a caller keeps its argument temporaries across the call: those cross the call and get records, set before the call and cleared at their release after it, two stores per counted argument where error-returns' chains add a block per argument temporary (`errors.md`: 34 to 69 cleanup blocks for the app). Field-guard records go with the guard.

## 5. `try` in source (sketch, not built)

`try { body } catch (e: T) { handler } finally { tail }`:

- The body is outlined into a local function whose environment is the enclosing frame's address, as a closure that borrows its captures; it reaches enclosing locals through it. Its own records are in its own shadow frame.
- The enclosing function calls it through the protected call. The enclosing frame's shadow frame is below the protected record, so a raise in the body releases only what the body's frames hold; the enclosing frame goes on. A move of an enclosing local inside the body clears the enclosing frame's record through the environment, since the record is a slot of that frame.
- `catch` and `finally` are ordinary code after the call: test the error's type, run the handler or raise again (`prism_rt_unwind`), as the accessor of a top-level value does today.
- Cost: one protected call per entry into the `try`, about 3 ns and 41 instructions, nothing per call inside it; the outlined body is one more function to compile. `try` around a composable call stays an error (D13).

## 6. Hazards

- **A Rust frame entered without a protected call.** By construction, the runtime calls generated code only through `FunctionValue` and `main` (protected) and through descriptor glue, whose calls of user code are protected; a test can enumerate `transmute`s of code addresses in the runtime crates (the spike found none outside `function_value.rs`). In checked runs, the frame-pointer guard of section 1 reports a raise that would leave a Rust frame; it found none in the sweep, and was not tested on a constructed violation. It needs frame pointers in Rust and in generated code (`preserve_frame_pointers` is on) and a way to tell generated code from images (`dladdr` on macOS and Linux; `RtlLookupFunctionEntry` or the JIT's own ranges on Windows).
- **Stack overflow at entry.** Records are linked before the entry check, inside a frame the prologue allocated; the reserve covers the stores. Error-returns' lowered limit (D17) is kept: cleanup glue and hooks run below the raising frame.
- **x86-64, Linux and Windows.** The trampoline per target: System V saves rbx, rbp, r12 to r15; Windows x64 also rdi, rsi and xmm6 to xmm15, and needs the trampoline's own unwind info so that the OS can walk through it. Frame pointers are not needed for the mechanism. **Shadow stacks** need care: with Intel CET (Windows and Linux) or Arm GCS, the resume `ret` must first pop the hardware shadow stack by the frames it skips (`incssp`, as `longjmp` does), or the process faults; macOS arm64e's pointer authentication would sign the saved lr with the stack pointer. None was tried.
- **AOT builds** (`prism build`): nothing per module to register; the tables are static data with function relocations, like closure descriptors; the shadow head becomes a thread-local once programs have several threads, a cost on every link and unlink (one TLS address per function entry, cached in a register on x86-64 with `fs:`).
- **Rust interop** (D-008): a generated shim calls Rust, which returns a `Result`; the shim makes the error object and raises as its last action. A Rust panic is caught at the shim (`catch_unwind`) and becomes one. A Rust callback into Prism is a protected call. Rust frames are never unwound by this mechanism, and Rust unwinding never crosses generated frames.
- **Two errors in flight.** A raise during cleanup is fatal, as in error-returns (D11, D15). `finally` running user code during a raise needs the walk to be resumable: the outlined-body design runs `finally` after the protected call returns, so no cleanup runs user code.

## 7. What this did not cover

- x86-64, Windows, Linux, AOT, CET or GCS; a second program thread.
- `throw`, `try`, `catch`, `finally`: the sketch's cost is the protected call's, measured; the outlining is not.
- A constructed violation of the frame guard.
- The todo app's time to `main` (the cold-run instructions and the first frame are given instead) and wall-clock compile rows on an idle machine (load 3 to 6).
- The returns column of the call loop (+16.8%) was not rerun.
- Order of hooks' output between records and `return` in out-of-order bodies.

## 8. Recommendation

**(b) Adopt unwinding over shadow frames.**

What stays from `error-returns`:

- the error as a counted object and its reports, formatting at report time (D4, D11);
- the raise entries' C forms (D5), now called by Rust wrappers that raise as their last action, and the runtime table's `raises` flag for externals;
- the boundaries (D11 to D14) and the compose behaviour of a pass that raised, parking included (D13), reached through the protected call instead of an error word;
- D15 (glue's user code ends the program on an error), D16 (initializers: the accessor's protected call), D17 (stack overflow at entry, the lowered limit), D18 (nothing for reload), D19 (injection, and its sweep);
- D3's rule that a result address never holds a value: it is what keeps a `var` readable after a caught error, and `try` makes that reachable.

What goes: D2 (the error word in every signature), D7 to D10 (error edges in elaborated MIR, cleanup chains, the fourth initialization analysis, the test after each call, the frame-slot rule and the error slot), and with them their bounds' misses.

What it adds: the records (planned per body in one pass, linked before the entry check), the protected call per target, the walk, and the checked-run frame guard.

What it costs in the next packets: each new Rust entry that calls Prism must use the protected call (a test that lists them); `exceptions-surface` builds `try` by outlining; the count pass of stage 5 gives counted temporaries records instead of chain blocks.

## 9. What would make each recommendation wrong

- **(b) is wrong** if Rust-to-Prism calls are too many per frame: the resize frame's 7,000 protected calls cost +1.6%; a UI that measures 30,000 nodes per frame through Rust pays four times that. The remedy is moving the layout driver into Prism (which `layout-in-prism` started), so the boundary is crossed once per pass; if that is not planned, (b)'s frame cost exceeds error-returns'. Also if shadow stacks (CET, GCS) become mandatory on a target and their unwinding costs more than measured here, or if a future feature needs Rust frames between Prism frames that hold state (a Rust iterator driving a Prism closure that raises would have to be a protected call per element).
- **(a) is wrong** because its compile cost is structural: an edge per call makes the borrow-checking stage 21% to 56% slower and code generation 9% to 70%, and the mitigations error-returns lists (lazy cold blocks, sparse chains) still pay the block per call. It is right only if compile speed were not the primary criterion, or if x86-64's trampoline or shadow-stack costs made unwinding unworkable there.
- **A variant worth keeping in view**, not measured: error returns at the Rust boundaries only (the runtime calls Prism through an error-returning shim) with shadow frames inside, which would replace the 40-instruction protected call by a test, at the price of a second calling convention for function values called from Rust.

## Reproducing

On the branch: `PRISM_ERRORS=unwind prism run ...`; `PRISM_UNWIND_STATS=1` prints the raises, frames and records released, and the records planned; `PRISM_UNWIND_CHECK=1` arms the frame guard; `PRISM_HARNESS_ERRORS=unwind` runs `fixture_tests`' "on" side in the mode. Scripts and raw logs: `spike/unwind/`.
