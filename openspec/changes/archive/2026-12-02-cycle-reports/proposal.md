# Proposal: cycle-reports

## Why

Nothing collects a cycle (D-024), so a cycle that the program never breaks is memory lost in a release build. The user's decision pairs that with a promise: a development run reports every cycle, with its path and the reference to mark. Today the leak report finds cycles only when a checked run exits, names types and creation sites but not the properties on the path, and does not exist in a `--watch` session, which is where a developer is when they write the cycle.

## What Changes

- **A development session reports a cycle when it has become unreachable**: `prism run --watch` and checked runs analyse the live objects when the program goes idle (and at exit), and print each new cycle once: its types, where each object was created, the property each step goes through, and the reference to mark `@Weak`.
- **The report frees nothing and is not in a release build.** It reads counts and traces; it writes no count. Runs without the flag pay nothing.
- **Type descriptors name their properties** in development runs, so that a path reads `main::Comment.parent -> main::Comment.replies -> …`.
- **Bits 4 to 7 of the count word** stop being the collector's and stay reserved.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `execution`: the requirement added here; task 1.1 writes the MODIFIED deltas of `execution` ("Reference Cycles Are Reported": property names on the path), `code-generation` (the count word's bits 4 to 7; property names beside a descriptor), `hot-reload` (the report in a session).

## Impact

- **Order.** Independent of the other packets; cycles through lambdas appear once closures are objects with trace entries (`shared-function-values`), and `@Weak` in the help needs `weak-references` to be worth following.
- **Code.** `prism-runtime` (`object.rs`: the registry of live objects, the analysis), `prism-codegen` (property names as data in development runs), `prism-cli` (`run`, `watch`).
- **Performance.** Nothing without the flag. With it: the registry's cost per allocation and one pass per idle moment, both bounded in `design.md` D5.
