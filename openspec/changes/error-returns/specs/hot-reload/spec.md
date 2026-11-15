# Spec Delta: hot-reload

## ADDED Requirements

### Requirement: A Reload Applied While an Error Propagates
A reload applied at a safe point that a propagating error reaches (the entry of glue or of a hook called on an error path, or a runtime call at which an edit script stops the program) MUST leave the frames the error is returning through in the code they entered: each MUST clean up and return the error as it was compiled to, and the error MUST reach its boundary unchanged.

#### Scenario: An edit applied inside a hook on an error path
- **WHEN** with the `Noisy` of `execution`'s "Locals run their hooks in reverse order", `fun zero(): Int = 0`, `fun fail(): Int = 1 / zero()`, `fun work(): Int { val a = Noisy("a"); return fail() }` and `fun main() { println(work()) }` run with `--check-allocations` under `after line 1: edit main.prism main.prism.v2`, where `work` returns `7` without calling `fail`
- **THEN** stdout is `drop a`, stderr holds `reload: applied main.prism` and `panic: division by zero` with the location of the division in the first version, then `watch: the program stopped with a runtime error; waiting for changes`, and no leak is reported

#### Scenario: A run after an uncaught error runs the new code
- **WHEN** the same program runs under `after exit: edit main.prism main.prism.v2`
- **THEN** stderr holds the runtime error, `watch: the program stopped with a runtime error; waiting for changes` and `watch: running main again`, and stdout is `drop a`, then `drop a` and `7`

## MODIFIED Requirements

### Requirement: A Runtime Error Stops the Program, Not the Session
Under `--watch`, a runtime error that ends the run MUST be reported as the `execution` spec requires, and MUST end the run and not the session: no further code of the program runs. The session MUST print `watch: the program stopped with a runtime error; waiting for changes` and keep watching. The next change that compiles MUST run `main` again in a fresh program.

#### Scenario: Fixing a division by zero
- **WHEN** `fun main() { val zero = 0; println(1 / zero) }` runs under `after exit: edit main.prism main.prism.v2`, where `main.prism.v2` prints `1 / 1`
- **THEN** stderr holds `panic: division by zero` with its location, `watch: the program stopped with a runtime error; waiting for changes` and `watch: running main again`, stdout holds `1`, and the session exits with status 0
