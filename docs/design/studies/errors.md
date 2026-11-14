# How Run-Time Errors Propagate

A measurement spike for stage 0 of the memory model ([`memory-model.md`](../memory-model.md), "Still open: Errors"), 2026-11-14. The prototype is on the branch `worktree-agent-ad0570b146aa1ff8c`, behind the environment variable `PRISM_ERRORS`. It is a throwaway and must not be merged.

## Verdict

**Adopt one error-return convention for every function: an error word in a second return register, tested after each call, with cleanup paths shared within a body.** "May throw" then stays out of every signature and ABI hash.

Measured on arm64 (Apple M4 Pro), Tier 1 code:

- **Run time:** about 1% or less on naive `fib`, on a loop of 500 million calls and on a loop that allocates and calls; 9.5% on a 1.6 ns loop around a function value. No difference in `app_frame_timing`'s recomposition and layout.
- **Code size:** 5.5% more for the todo app with its library, 6.5% and 8.1% on shapes of ordinary functions: 4 bytes per call and about 20 per function. 27% more on one function of 53,000 calls.
- **Compile time:** the backend takes 6% to 11% longer and the whole pipeline 4% to 8% on ordinary functions; on the 53,000-call function, 30% and 15%. The todo app's cold first frame goes from 49.2 and 49.9 ms (two runs) to 51.1 ms, past its 50 ms target. A block per call makes two shapes of the suite quadratic, with landing pads too; keeping long-lived scalars in the frame makes them linear again.
- **A raised error** costs about 190 ns to make and 3.5 ns per frame it leaves, less than a normal return from that frame.

Landing pads (`try_call`) cost nothing on the normal path but compile no faster and need an unwinder that restores registers; the variant whose unwinder is simple makes `fib` 7.8 times slower. Checked errors cannot port Kotlin code, and fatal errors cannot be contained without unwinding.

## 1. The designs

1. **An error word for every function** (the candidate). Each function returns one more word: zero, or the error. A caller tests it after each call and branches to a cleanup path that releases what is live and returns the error in turn. Measured three ways: a second return register, a flag in memory, a pinned register.
2. **Landing pads.** Cranelift's `try_call` gives each call an exception edge and a table entry; throwing runs an unwinder we write. Measured on the normal path in two variants: the host calling convention, whose unwinder must restore callee-saved registers from per-function tables, and Cranelift's `tail` convention, where no register survives a call and the unwinder only walks frame pointers.
3. **Checked errors only**, Swift's `throws` and `try`. Not prototyped.
4. **Fatal errors with a boundary** that discards the composition. Not prototyped.

## 2. The prototype

`PRISM_ERRORS` selects `register`, `flag`, `pinned`, `trycall` or `trycall-tail`. The mode is part of the cache key.

| Mode | After each call of Prism code | Elsewhere |
|---|---|---|
| `register` | `cbnz x1, cleanup` (4 bytes) | `mov x1, #0` before each return |
| `flag` | the flag's address (16 bytes in the JIT), `ldr`, `cbnz` (24 bytes) | nothing |
| `pinned` | `mov xN, x21`, `cbnz xN` (8 bytes; 4 with a lowering rule Cranelift lacks) | the runtime enters Prism code through a stub that clears `x21` |
| `trycall` | nothing | a table entry per call, not generated here |

**Cleanup is really generated**, not replaced by a trap. The MIR has no error edges, so a flow over the composed MIR in the backend (`prism_mir::cleanup`) finds the locals that hold a value to drop at each call and inline check. The error edge branches into a chain of cold blocks, one per such local, each dropping its local (under its drop flag when it has one) and continuing with the next older one, down to a block that returns the error. Chains are shared: an edge enters at its newest live local.

**Run-time errors propagate.** Integer overflow, division by zero, a list index out of range and `removeLast()` on an empty list record the error with the runtime, then take the cleanup path. The program's entry and every call of a function value by the runtime (handlers, restart functions, measure policies) are boundaries: they report the error and go on. A spike-only `catching { }` is a `catch` written in the runtime.

**The allocation check validates it.** The fixture corpus (2,812 cases, the executable ones under `--check-allocations`) passes with the prototype off and with `trycall`. With `register`, `flag` and `pinned`, 2,807 pass. Of the 25 fixtures that raise one of these errors, 20 unwind to `main`, free everything and print the same message; 5 differ by design, because a boundary now catches the error (a measure policy that divides by zero is reported and the app goes on). With the cleanup switched off such programs leak. Only the fixture tests were run, in release, not the whole workspace suite.

## 3. Numbers

Reference machine, release build of `prism`. Other agents were building in another checkout: the load average was 11 when the final run started, under 5 for the second and third repetitions of the compile timings, and 0.8 to 4.7 during the frame benchmark. Compile timings are the fastest of three interleaved runs; the second and third agree within 1%.

### Code size

Bytes of machine code, and the growth over the prototype off.

| Program | Tested calls | Off | `register` | `flag` | `pinned` | `trycall` | `trycall-tail` |
|---|---|---|---|---|---|---|---|
| todo app and library (411 functions) | 287 | 152,196 | +5.5% | +8.2% | +5.9% | +3.5% | +9.5% |
| `kept-callbacks-4096` (57,361 functions) | 36,869 | 13,781,952 | +6.5% | +9.9% | +7.0% | +5.9% | +19.7% |
| `many-functions-4096` | 4,096 | 1,212,516 | +8.1% | +12.2% | +9.5% | +9.5% | +32.4% |
| `ui-calls-4096` (one function of 5 MB) | 53,266 | 5,922,880 | +27.3% | +34.4% | +20.1% | +3.6% | +7.4% |
| `moves-and-drops-4096` (one function, 4,095 strings live) | 6,146 | 849,208 | +44.8% | +48.6% | +30.3% | +19.7% | +19.7% |

- **Ordinary functions** (the app, `kept-callbacks`, `many-functions`) pay 4 bytes per call and 16 to 26 per function, for the `mov x1, #0` and a second epilogue that returns the error: 5,720 of the app's 8,432 added bytes. Sharing the epilogue would halve the per-function part.
- **One huge function** (`ui-calls`, `moves-and-drops`) pays 27 to 30 bytes per call. Functions over 2,048 instructions get the single-pass register allocator, which often stores the error word to the frame and reloads it before the branch, in a frame too large to address in one instruction. With the backtracking allocator forced on `ui-calls` the growth is 7% at 256 items and 16% to 19% beyond, so sheer size costs too. This is the backend's doing, not the design's, but it is what Tier 1 emits today.
- **Cleanup blocks** are 28 bytes each in the JIT (16 of them the far address of the drop glue) and few: 34 in the app, where at most 2 values are live at an error edge and none at 86% of them, because most values are borrowed or moved into the composition. The app also gains 10 drop glue functions, for types that were only ever moved. `moves-and-drops` is the worst case: one block per string, 52 bytes each, linear.

`try_call` adds only the handler blocks. Its tables are not in these figures: 16 to 24 bytes per call in Wasmtime's encoding, more than the test they replace (an estimate).

### Compile time

`register` against off, in milliseconds, at size 4,096.

| Program | `lower` | `clif` | Backend | Whole pipeline |
|---|---|---|---|---|
| `kept-callbacks` | 477 → 524 (+10%) | 1,252 → 1,305 (+4%) | +5.8% | 2,453 → 2,553 (+4.1%) |
| `many-functions` | 23.2 → 26.4 (+14%) | 95.3 → 105.3 (+10%) | +11% | 157 → 170 (+8.4%) |
| `ui-calls` | 211 → 266 (+26%) | 238 → 319 (+34%) | +30% | 894 → 1,031 (+15%) |
| `moves-and-drops` | 11.3 → 19.2 (+70%) | 22.1 → 35.9 (+62%) | +65% | 90 → 112 (+24%) |

- **The cost is the block every call now ends, not the bytes.** `trycall` takes as long as `register` or longer (backend +33% on `ui-calls`, +7.8% on `kept-callbacks`) while adding almost no code. Any design with an edge per call pays it, and the single-pass allocator pays most.
- **Part of `lower` is the spike's own flow.** With the cleanup off, `lower` grows 7% on `ui-calls` and 12% on `moves-and-drops`; the rest is the flow, a set of thousands of locals per block, which the real design does not run.
- **Two shapes turn quadratic.** The whole suite was run once each way (75 shapes; the load varied, so only code sizes and growth factors are used). Code grows by a median of 7.5% (quartiles 0.4% and 12.8%). `live-borrows` and `template-computed-parts` grow ×11 per ×4 (backend 36 → 260 ms and 16 → 142 ms at 4,096): thousands of values live across thousands of calls, each call now a block that Cranelift's SSA builder and allocators charge every live variable to. Today's backend avoids this by lowering a run of calls as one block. The cleanup is not the cause: `trycall` does the same. Holding a scalar live in more than 16 blocks in the frame, as drop flags already are, restores linear growth (54 and 24 ms) and leaves `ui-calls`, `kept-callbacks` and the fixture corpus as they were (`PRISM_ERRORS_FRAME_BLOCKS=16`; run-time cost not measured). The other shapes stay linear.

### Run time

Wall time of `prism run`, fastest of 16 runs over two sessions, interleaved.

| Benchmark | Off | `register` | `flag` | `pinned` | `trycall` | `trycall-tail` |
|---|---|---|---|---|---|---|
| naive `fib(40)`, 331 million calls | 344 ms | +1.1% | +13% | +2.2% | −1.0% | ×7.8 |
| loop, 500 million calls of a small function | 763 ms | −0.1% | +1.4% | +3.8% | +0.7% | +8.2% |
| loop, 20 million times a string, a list and three calls | 481 ms | −0.8% | +2.2% | +4.6% | −0.2% | +4.2% |
| loop, 300 million calls of a function value | 482 ms | +9.5% | +7.4% | +2.8% | +2.9% | not run |

Differences under 2% are noise. The function-value loop takes 1.6 ns per iteration and `register` adds 0.15 ns: the loop's value can no longer stay in `x1`, now a return register, so a move joins its dependency chain. `trycall-tail` saves and restores 18 callee-saved registers in every function that makes a call.

`app_frame_timing` on a quiet machine, medians in milliseconds, off (two runs) then `register`:

| Measure | Off | `register` |
|---|---|---|
| todo toggle, recomposition | 0.424, 0.416 | 0.424 |
| toggles back to back, frame | 0.191, 0.194 | 0.196 |
| full relayout of 1,000 items, layout | 0.758, 0.758 | 0.758 |
| typing, recomposition (paced, noisy) | 2.57, 2.61 | 2.15 |
| first frame from a cold start, median of 20 | 49.9, 49.2 | 51.1 |

The other modes give 50.3 to 50.6 ms for the cold first frame, so every mode crosses the 50 ms target.

### The cost of an error

`catching { }` around a call chain that fails at the bottom, a million times, each frame holding a string to drop (`register`): 20 ms without an error and 206 ms with one through 2 frames, 101 and 276 ms through 22. Raising and catching costs about 190 ns, nearly all of it formatting the message. Each frame the error leaves costs 3.5 ns, against 4.0 ns for a normal return through it. A table-driven unwinder pays a lookup per frame instead.

## 4. What the prototype did not cover

- **No `throw`, `try`, `catch` or `finally`**, and no exception objects: the error word is 0 or 1 and the error is a message held by the runtime.
- **The cleanup comes from a flow in the backend**, not from the MIR builder's scopes, so the cost to the MIR and to the count pass was not measured.
- **Today's ownership, not counted objects.** Under the decided model parameters are borrowed, so a caller keeps its argument temporaries across the call and releases them on the error edge too. Generating that shape takes the app from 34 cleanup blocks to 69 and from +5.5% to +6.8%, and `kept-callbacks` from 1 block to 4,098 and from +6.5% to +7.3%. The bound is one cleanup block per scope-end release.
- **Errors raised inside the runtime** (a string index, misuse of the composer, a state written during a pass) still end the program. Testing the flag after every `external fun` and composer operation too, an upper bound, takes the app to +12.9% and `kept-callbacks` to +18.5%.
- **Gaps in the cleanup:** a framed closure leaks on an error edge between its creation and its keeping; errors in drop hooks, in `equals` called from glue and in top-level initializers are swallowed; field-access records are not ended. Stack overflow stays fatal.
- **A composable that raises** leaves its groups open; the composer's existing `abort_pass` ends the pass safely, and nothing was built beyond it.
- **`try_call` has no unwinder**: only its normal path was measured.
- **x86-64, ahead-of-time code and Tier 2** were not measured. Tier 1 code is bulky (a call through the function table is 24 bytes), so in dense ahead-of-time code the same 4 bytes per call are a larger share: perhaps 8% to 12% of call-dense UI code, an estimate.

## 5. Recommendation

**Design 1 with the second return register.** The flag costs 24 bytes per call in the JIT and 13% on `fib`. The pinned register takes a register from all generated code and needs a stub at every entry from Rust, for no measured gain. Designs 3 and 4 fail the gates: Kotlin code cannot be ported if every throwing function and call must be marked, and a fatal error can only be contained by abandoning frames, which leaks everything they hold. Landing pads are the only real alternative. They trade a 4-byte test that costs about 1% for an unwinder with register-restore tables on three operating systems, table registration for every loaded and reloaded module, and runtime frames written in Rust that cannot be unwound through; they compile no faster and hit the same quadratic case. That trade is wrong for a JIT with hot reload.

How each feature works under it:

- **The convention.** Every function and function value returns the error word in the integer return register after its result's: null, or the thrown object, a counted reference owned by whoever handles it. It is fixed by the convention, so no signature, ABI hash or slot contract mentions it, and adding a `throw` to a body recompiles nothing downstream.
- **`throw e`** evaluates `e` and jumps to the innermost cleanup chain with it. A function returning `Nothing` returns only this way.
- **Run-time errors** (index out of range, `!!`, a failed cast, division by zero, a collection changed while iterated) keep their cold blocks, which call the runtime to make the exception object and then take the same chain. Stack overflow can become one, since its check runs at function entry, before the body. Out of memory stays fatal.
- **Runtime entry points that can fail** return the same two words and are tested like any call; the others are not tested. The runtime's table records which.
- **`try`/`catch`** is not a mechanism of its own. Calls inside a `try` block end their chain at the handler instead of the function's exit; the handler tests the object's type against each clause and continues the outer chain when none matches. **`finally`** is lowered on both the normal and the error path, as Kotlin's compiler does.
- **Cleanup of counted objects.** The count pass that inserts a release at each scope end also puts it on the scope's chain: one block per counted local, entered by every error edge after the local is initialized. Borrowed parameters need nothing. A local moved out (returned, stored) is skipped by a flag or by clearing it, as today. No destructor runs app code, so a release cannot raise.
- **Compose.** An event handler is called by the runtime, which is a boundary: the error goes to the uncaught-error handler (by default it is printed with its trace) and the frame loop goes on, with the state the handler wrote before failing, as in Kotlin. A composable that raises returns through its callers, which release their locals but end no group; the composer ends the pass with `abort_pass` and hands the error to the frame loop. What the app then sees is a toolkit decision this study does not take: Compose lets it end the app, and discarding the composition to compose again from the root becomes a policy, no longer the mechanism. Measure policies and effects are boundaries of the same kind.
- **Runtime code that calls back** (`equals` and `hashCode` from a map) must return the error itself, which argues for writing collections in Prism.
- **Hot reload** needs nothing: no unwind table to register or retire, and frames of replaced code return through the same convention.
- **Stack traces** walk frame pointers at the throw, in any design.

Not worth building: skipping the test when the callee is in the same file and cannot raise. It applies to 21 of the app's 287 calls and to none in the UI shapes, whose calls go to the library.

## 6. The compile-time cost, stated plainly

Per call of Prism code: one more block and one conditional branch in the backend's IR. Per local that owns something across a call: one cleanup block, shared by every edge of its body. In the MIR of the real design: one more successor per call and a chain of drops per scope, emitted with the scope-end drops; not measured.

Measured in the backend: 6% to 11% more time on ordinary functions, which is 4% to 8% of the whole pipeline, and 1.2 to 1.9 ms on the todo app's cold first frame, which then misses its 50 ms target by 1.1 ms where it met it by 0.1 to 0.8 ms. On a single function of tens of thousands of calls, 30% more backend time and 15% of the pipeline, because the single-pass allocator works block by block. A body with thousands of values live across thousands of calls compiles in quadratic time unless its long-lived scalars are kept in the frame: the design must include that. Two follow-ups would recover part of the rest: one epilogue per function, and a single-pass allocator that keeps the error word in a register between the call and its test.

## Reproducing

On the branch: `PRISM_ERRORS=<mode>` with `prism run --no-cache`; `PRISM_ERRORS_STATS=1` prints code bytes and edge counts; `PRISM_ERRORS_CLEANUP`, `PRISM_ERRORS_RUNTIME_CALLS`, `PRISM_ERRORS_FRAME_BLOCKS` and `PRISM_ERRORS_DISASM` select the variants. Benchmark programs, scripts and raw results are in `spike/errors/`.
