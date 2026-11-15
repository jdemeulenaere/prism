## MODIFIED Requirements

### Requirement: Program Arguments and Options
Arguments after `--` MUST be passed to the program and never interpreted by `prism`; no built-in reads them yet. The `--timings` option, before the file, MUST print to stderr the time spent in each stage (front end, code generation, linking), before the front end's line the part of it spent resolving the program (reading and parsing its files, indexing the packages it references and looking up the names it mentions), and the total time from the start of `prism` until `main` is called, before `main` runs. `--no-cache` and `--explain-cache`, before the file, MUST act as the `build-cache` spec states.

#### Scenario: Arguments after the separator
- **WHEN** `prism run main.prism -- --timings x` runs on `fun main() { println(1) }`
- **THEN** it prints `1` to stdout, nothing to stderr, and exits with status 0

#### Scenario: Reporting timings
- **WHEN** `prism run --timings main.prism` runs on `fun main() { println(1) }`
- **THEN** stderr holds a `timing: resolve` line, one line per stage and one line with the total time to `main`, each in milliseconds, and stdout holds `1`

#### Scenario: Cache options before the file
- **WHEN** `prism run --no-cache --explain-cache main.prism` runs on `fun main() { println(1) }`
- **THEN** stderr holds `Cache: off` and `  checked main.prism`, stdout holds `1`, and it exits with status 0
