## ADDED Requirements

### Requirement: A Watch Session Reports Unreachable Cycles
A `prism run --watch` session with cycle reporting active MUST report each unreachable reference cycle once on stderr when the program goes idle after activity or on demand: object count, retained bytes, shortest path with property names, and `@Weak` help, freeing nothing and writing no count word. An idle session with no allocation or release since the last pass MUST run no pass, and an object reported once MUST NOT be reported again until freed.

#### Scenario: An unreachable cycle in a watch session is reported once
- **WHEN** a `prism run --watch` session with cycle reporting active creates two objects that only each other keep alive and goes idle
- **THEN** stderr prints one `cycle:` block naming both objects, their creation sites, the property names along the shortest path, and a `= help:` line referencing `@Weak`, and leaves both objects allocated with unchanged count words

#### Scenario: A watch session runs no pass without activity
- **WHEN** a `prism run --watch` session remains idle after a pass with no object allocation or release
- **THEN** no cycle-analysis pass runs and nothing more is printed to stderr

#### Scenario: On-demand cycle report in a watch session
- **WHEN** a `prism run --watch` session closes a screen that leaks a cycle, requests an on-demand `cycles` pass, and then applies a body reload
- **THEN** stderr prints the `cycle:` block once on demand, applies the body reload without crashing or double-reporting, and leaves the cycle objects allocated
