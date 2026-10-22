## ADDED Requirements

### Requirement: Properties Are Written Through Their Setters
A program assigning writable extension properties MUST run each assignment as one call of the setter and each compound assignment as one call of the getter and one of the setter, in that order, and free every value it builds exactly once.

#### Scenario: Setters run in order
- **WHEN** a program declares `struct Log { var n: Int }` and `var Log.v: Int get() { println("get"); return n } set(value) { println("set $value"); n = value }`, and runs `val l = Log(1); l.v += 2; l.v = 7` with `--check-allocations`
- **THEN** stdout is `get`, `set 3` and `set 7`, one per line, and the exit status is 0
