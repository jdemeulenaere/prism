# Design: cycle-reports

## Context

**Baseline.** `main` at `bb32efc7` (2026-11-19). Under `--check-allocations` the runtime records each live object with its creation site, and at exit lists what is live and the cycles among it, found by calling each object's trace entry (`execution`, "Reference Cycles Are Reported": a shortest path per cycle, cut after 8 objects, 10 cycles). A path names types and creation sites, not properties. References held by the composition runtime, by handler entries and by frames are not traced, and function environments are not traced until `shared-function-values`. D-024: the report is the tracer of today's exit report, run in development, freeing nothing.

## Goals / Non-Goals

**Goals.** A developer who writes a cycle sees it within a second of it becoming garbage, with the line to change. No cost in a run without the flag. No change to generated code.

**Non-Goals.** Freeing anything. Running in a release or ahead-of-time build. Leaks that are not cycles (a listener never removed is alive by a real reference: the exit report lists it). Suggesting where to dispose.

## Decisions

### D1. The analysis is one pass over the live objects, on the side

For each live object, count the references to it that the trace entries of all live objects show: its **inside** count. An object whose count is above its inside count is held from outside (a frame, the composition, a handler, a static): a root. Everything a root reaches through trace entries is alive. What is left is garbage that only counting keeps: it is made of cycles and what they hold. The pass is linear in the objects and their references, keeps its numbers in a table of its own, and writes no count word, so a program cannot observe it and an error in it cannot free anything.

It is conservative by construction: a reference the tracer cannot see (a function environment today) looks like an outside holder and hides a cycle rather than inventing one.

Rejected: recording candidates where a count falls without reaching zero (Bacon and Rajan), which is what a collector needs to be incremental and would put a branch on every release in development code; trial deletion in place, which writes counts.

*Compile time:* none.

### D2. When it runs

At exit of a checked run, as today. In a `--watch` session and in a checked run of an app: when the program has been idle for half a second after any allocation or release since the last pass; never twice without activity between, so an idle app stays idle. In a program without frames: at exit only, and when the live objects have doubled since the last pass. On demand: a line on the session's input.

### D3. What it prints

Each cycle once per session, on stderr, when first found:

```
cycle: 2 objects that only each other keep alive (120 bytes with what they hold)
  main::Comment (main.prism:12:17) .replies -> ArrayList -> main::Comment (main.prism:14:21) .parent -> main::Comment (main.prism:12:17)
  = help: mark one reference of the cycle '@Weak', for example 'parent' of 'main::Comment', or clear it when the owner is done
```

The path is the shortest, as in the exit report, with the property each step goes through. The help names the property on the path whose type is a nullable class or interface, the last such one in path order (a back link is usually written after the forward one); when the step is a lambda's capture of `this`, it writes `@Weak { … }` instead. An object reported is remembered until it is freed, so a cycle is not printed again. The exit report keeps its form and gains the property names.

### D4. Property names beside descriptors

In a run with the report on, the backend emits for each class and closure descriptor the names of its traced properties, in trace order, as static data the report reads; a run without it emits none. The code key of a unit includes the switch, so the cache holds both forms apart.

*Compile time:* a few bytes of data per class in development runs.

### D5. Bounds

| What | Bound |
|---|---|
| A run without `--watch` or `--check-allocations` | no instruction added; frame records and cold start equal |
| The registry of live objects in a `--watch` session | measured first; at most 10% of a frame's instructions, or the report becomes a switch of the session that is off by default |
| One pass | 50 ns an object (about 6 ms for the todo app's 111,000), at idle |
| A session with no activity | no pass |

### D6. Staging

1. Deltas; the registry's cost in a session measured. 2. The pass (D1) behind the exit report, replacing its cycle search, with the existing scenarios unchanged. 3. Property names (D4) and the new lines (D3). 4. The session's trigger (D2). 5. The study's three shapes as session fixtures (the cycle is printed after the screen closes); the guide's page.

## Risks / Trade-offs

- **The registry may cost too much to be on by default in a session.** D5 decides by measurement; sampling creation sites is the fallback.
- **A cycle through a lambda is invisible until closures are traced.** Stated in the guide until `shared-function-values` lands.
- **The suggested property may be the wrong end.** It is a suggestion; the path is printed whole.

## What a reviewer should attack

1. A false report: any counted reference the trace entries do not show must look like an outside holder. Try the composition's slots, handlers, the toolkit's nodes, values on the stack during the pass, statics, objects under construction.
2. The pass running during a reload, during destruction, and in a program that raises.
3. That a run without the flag is bit-for-bit what it was.

## Open Questions

1. Whether the report should also run in `prism test` once it exists. Recommended: yes, failing a test that leaves a cycle.
