# Decision Log

Major decisions by the owner (see [`north-star.md`](north-star.md)): those that change what users write, or that would be hard to reverse. One entry each: the decision, why, what was rejected, and what evidence would reverse it. Smaller decisions live in each change's `design.md` and are promoted to the spec's rationale when the change is archived.

Newest first.

## D-006 (2026-11-14): Rust interoperability is a gate; Kotlin's is opportunistic

The user asked that Prism call into and be called from Rust, so that business logic can live in Rust, and, optionally, that it interoperate with Kotlin as long as that needs no big redesign. Rust interoperability becomes gate 7 of `north-star.md`. Its design is studied now rather than after the migration, because it constrains things being decided: the object header and release as a runtime interface foreign code can use, a string layout Rust can borrow as `&str`, how Rust's `Result` and panics meet Prism's errors, and how callbacks from Rust threads reach thread-confined objects.

It does not change D-004. Deterministic release is an advantage here: a Prism object that wraps a Rust value drops it when its last reference goes, with no finalizer.

Kotlin gets what is cheap: Kotlin's spellings (D-005) keep a pure-logic subset close to source-compatible, and a Kotlin/Native library can sit behind the same foreign boundary as a Rust one. No design choice is made for Kotlin alone.

The design, with what was rejected, will be `docs/design/interop.md`.

## D-005 (2026-11-14): The surface follows Kotlin's spellings

Where Prism spells the same thing differently from Kotlin for no gain, it adopts Kotlin's spelling: `@Composable fun` (not `compose fun`), `Boolean`, Kotlin's numeric types (`Int` 32-bit, `Long`, `Float`, `Double`), `++` and `--`, `const val`. Class, data class, enum class, sealed and interface declarations use Kotlin's syntax.

Why: in the user-code study, six programs differ from their Kotlin originals in 12.3% of lines as Prism is spelled today and 2.0% with Kotlin's spellings; gate 1 allows 10%. `compose fun` alone is 51 of 940 lines.

Still to design, in `docs/design/surface.md`: imports and packages against Kotlin's, the default visibility (Prism's is private, Kotlin's public), and the formatter's style.

Rejected: keeping Prism's own spellings where they are shorter (every one is a line a port must change and a thing to learn).

Would reverse it: a spelling whose Kotlin form forces an expensive analysis, which then gets its own entry.

## D-004 (2026-11-14): The memory model is automatic sharing

Prism gives up "one owner per value, zero hidden reference counting". Classes, strings, collections and stored lambdas are shared objects whose references the compiler counts; immutable data are values; ownership and borrowing become the compiler's internal analysis for removing counts. A cycle collector runs between frames. App code has no memory syntax. The design is [`design/memory-model.md`](design/memory-model.md).

Why:
- Compose's API assumes shared ownership. Three single-owner designs (state handles, owned state, C9's outlives rule) each left rules for the user; on 2026-11-14 the language still rejected ordinary patterns (`E5001`, `E4037`, `E4017`), panicked at run time on accepted code, and silently failed to redraw plain `var` fields.
- The checks that replaced counting cost more than counting: 3.9 ns per guarded field access and 3.1 ns per returned borrow, against 0.3 to 1.1 ns per count pair, measured on the reference machine. The 1,000-item typing frame would add about 1,000 pairs, under 1 µs of 1.2 ms.
- Compile time improves: the borrow checker's judging stage is about 37% of checking time on UI code and is deleted.
- In six paired programs the model costs 3 of 940 lines against Kotlin, with no memory syntax.
- Swift, Nim, Koka, Lean and Lobster converged on counts removed by ownership analysis; non-atomic counts and "no interior pointers" avoid Swift's two largest measured costs.

Changes the studies made to the first hypothesis: fixed calling conventions with nothing inferred across functions; no mutable value types anywhere; scope-anchored lifetimes; a cycle collector planned from the start, its tracer built first as the leak report; no destructors in app code; overflow wraps; one pipeline migrated in stages with the allocator first.

Rejected: more fixes to single ownership; checked (generational) references; a tracing garbage collector; state passed to callbacks; copy-on-write collections. Reasons are in the design.

Would reverse it: the frame gates failing because of count traffic that the planned removals cannot fix, or the collector's pauses breaking the frame gates. Stage 0's spikes and stage 4's exit test (`app_frame_timing` at or below today's figures) are the checks.

Not decided here: how errors propagate (measured in stage 0), and the isolate API.

## D-003 (2026-11-14): Decisions are no longer queued for the user

`docs/decisions-for-review.md` (about 900 rows) is frozen. The user delegated design decisions with the mandate, and a list that long cannot be reviewed anyway. From now on a change records its decisions in its own `design.md`; only major ones get an entry here.

Rejected: keeping the per-decision table (every packet added 5 to 40 rows that nobody read).

## D-002 (2026-11-14): Self-hosting is not a goal

The former Milestone 3, a compiler written in Prism, is dropped as a goal. The end goal is about apps: easy UI code, fast at run time, fast to build. A self-hosted compiler serves none of the gates, and would compete with the Rust compiler on the one thing it does well, compile speed. The language server and ahead-of-time builds, which were listed with it, stay (phases 4 and 5).

Would reverse it: a need the Rust compiler cannot meet, such as compiler plugins written in Prism.

## D-001 (2026-11-14): The plan is production readiness, defined by gates

The user's mandate sets the end goal. `north-star.md` turns "production ready" into six gates, each checked automatically. Work is ordered by which gate it moves, starting with the memory model, because every later feature (classes, collections, effects, the toolkit's signatures) is shaped by it.

Rejected: continuing the Milestone 2 backlog item by item (the probes of 2026-11-14 show its remaining problems come from the model itself, not from missing fixes).
