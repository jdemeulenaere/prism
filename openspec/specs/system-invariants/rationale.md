# system-invariants: Design Rationale

Decisions from `library-state` (C9's sixth packet, user direction 2026-10-21 in `docs/milestone-2-review-notes.md`: "I just want `MutableState` to be in a pure separate library that the compiler isn't aware of"; the rest decided while proposing, applying and reviewing it, logged in `docs/decisions-for-review.md`):

- **Invariant 6 amended** (D10, user direction 2026-10-21). State objects are ordinary library values owned like any value, whose observation the compose runtime keeps; no generational state handles remain, and the compiler knows nothing of state. The scenario "State owned by data" holds unchanged.
