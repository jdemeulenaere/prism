# Decision Log

Major decisions by the owner (see [`north-star.md`](north-star.md)): those that change what users write, or that would be hard to reverse. One entry each: the decision, why, what was rejected, and what evidence would reverse it. Smaller decisions live in each change's `design.md` and are promoted to the spec's rationale when the change is archived.

Newest first.

## D-003 (2026-11-14): Decisions are no longer queued for the user

`docs/decisions-for-review.md` (about 900 rows) is frozen. The user delegated design decisions with the mandate, and a list that long cannot be reviewed anyway. From now on a change records its decisions in its own `design.md`; only major ones get an entry here.

Rejected: keeping the per-decision table (every packet added 5 to 40 rows that nobody read).

## D-002 (2026-11-14): Self-hosting is not a goal

The former Milestone 3, a compiler written in Prism, is dropped as a goal. The end goal is about apps: easy UI code, fast at run time, fast to build. A self-hosted compiler serves none of the gates, and would compete with the Rust compiler on the one thing it does well, compile speed. The language server and ahead-of-time builds, which were listed with it, stay (phases 4 and 5).

Would reverse it: a need the Rust compiler cannot meet, such as compiler plugins written in Prism.

## D-001 (2026-11-14): The plan is production readiness, defined by gates

The user's mandate sets the end goal. `north-star.md` turns "production ready" into six gates, each checked automatically. Work is ordered by which gate it moves, starting with the memory model, because every later feature (classes, collections, effects, the toolkit's signatures) is shaped by it.

Rejected: continuing the Milestone 2 backlog item by item (the probes of 2026-11-14 show its remaining problems come from the model itself, not from missing fixes).
