# system-invariants: Design Rationale

Decisions from `library-state` (C9's sixth packet, user direction 2026-10-21 in `docs/milestone-2-review-notes.md`: "I just want `MutableState` to be in a pure separate library that the compiler isn't aware of"; the rest decided while proposing, applying and reviewing it, logged in `docs/decisions-for-review.md`):

- **Invariant 6 amended** (D10, user direction 2026-10-21). State objects are ordinary library values owned like any value, whose observation the compose runtime keeps; no generational state handles remain, and the compiler knows nothing of state. The scenario "State owned by data" holds unchanged.

Decisions from `object-headers` (stage 1 of the memory-model migration, D-004 of `docs/decision-log.md`; decided by the owner on 2026-11-14 and refined while implementing and reviewing the change):

- **The memory invariant is automatic sharing** (D13, decision D-004). "Pure Zero-Cost Memory Safety" is removed and "Memory Safety by Automatic Sharing" added in its place rather than renamed, since its scenario "Deterministic cleanup with zero runtime overhead" contradicted the new model. The invariants are design constraints that also cover what is not built, so the new one states the target, and its scenario "While the migration runs" says what holds meanwhile: `ownership` and `references` describe the compiler until the last stage, and a change must move toward the invariant. The compose invariant's scenario "State owned by data" now says "without a tracing garbage collector": a state's value has been counted since `library-state`.
