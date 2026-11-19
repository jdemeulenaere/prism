## ADDED Requirements

### Requirement: A Development Session Reports a Cycle When It Becomes Unreachable
A `prism run --watch` session and a checked run MUST report, when the program goes idle after activity and at exit, each set of objects that only each other keep alive: once, with the types, the creation sites, the property each step of a shortest path goes through, and a reference to mark `@Weak`. The report MUST free nothing and MUST write no count.

#### Scenario: A parent link written without a marker
- **WHEN** a session's screen builds a comment whose reply holds it through `val parent: Comment?`, and the screen closes
- **THEN** within a second of the session going idle, stderr has a `cycle:` line, the path `main::Comment … .replies -> … .parent -> main::Comment …`, and a help line that names `parent` and `@Weak`; and the objects are still allocated

#### Scenario: Reported once
- **WHEN** the session goes idle again with nothing allocated or released in between
- **THEN** no pass runs and nothing is printed

#### Scenario: A run without the report
- **WHEN** the same program runs with neither `--watch` nor `--check-allocations`
- **THEN** it executes the instructions it executed before this requirement existed
