## MODIFIED Requirements

### Requirement: The Apps Start Quickly
The benchmark MUST report when the todo app's first frame is ready after `prism run` starts, headless on a release build, without the build cache and with a warm one. It SHOULD be under 25 ms and under 20 ms.

#### Scenario: Timing the first frame
- **WHEN** the same benchmark runs `prism run --frame-stats --headless examples/apps/todo/main.prism` twenty times without the cache and twenty times with it, two of each after every round of the sessions
- **THEN** it reports the median `first frame ready ... after start` of each with its smallest and largest run, and, with `PRISM_ASSERT_TIMING=1`, fails if either misses its target, judged through the twenty runs' spread as the wall-clock figures are

## ADDED Requirements

### Requirement: Cold Starts Are Bounded in Instructions
An ignored benchmark MUST run, on a release build without the build cache (`PRISM_CACHE=off`), `prism run --timings --headless` with `PRISM_INSTRUCTION_STATS=1` five times on each of: the todo app; the todo app whose `main` first builds a `mutableListOf`, a `mutableMapOf` and a `mutableSetOf`; and a file whose `main` prints one string. It MUST report the fewest instructions to `main` of each, and with `PRISM_ASSERT_TIMING=1` fail above 205 M, 248 M and 44 M. It MUST also report, not bounded, the todo app's warm start from a build cache of its own that one run filled.

#### Scenario: Timing the cold starts
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test cold_start_timing -- --ignored --nocapture` runs
- **THEN** it prints the three programs' fewest instructions to `main` with their time to `main`, and fails naming each program over its bound, whatever the machine's load
