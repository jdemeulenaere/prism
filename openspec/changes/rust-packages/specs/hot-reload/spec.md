## MODIFIED Requirements

### Requirement: Only the Program's Files Are Watched
A change of a file that is not one of the program's files, nor the target of one of its unresolved imports, nor a file of the last dep-info of its crates' library or one of their `Cargo.toml` files, MUST not reload the program, and the session MUST NOT read it: neither the other files of the program's directories nor a file created in them. A file the program stops importing is no longer watched, so it MUST be read again when an import brings it back.

#### Scenario: An edit to a file outside the program does nothing
- **WHEN** `fun main() { println(1) }` runs under `after exit: edit notes.prism notes.prism.v2`, and no file of the program imports `notes.prism`
- **THEN** stdout is exactly `1`, stderr is exactly `watch: main returned with status 0; waiting for changes`, and the session exits with status 0

#### Scenario: A file imported again is read again
- **WHEN** a Rust test of the watch session runs `main.prism`, which imports `helper.prism`, then edits `main.prism` to drop the import, then changes `helper.prism` on disk so that `value` divides by zero, and then edits `main.prism` to import it again
- **THEN** the last run of `main` stops with `panic: division by zero` in `helper.prism`

#### Scenario: A broken file created beside the program does nothing
- **WHEN** a Rust test of the watch session runs `app/main.prism`, then creates `app/draft.prism`, which no file imports, holding text that does not parse, and then saves `app/main.prism` with another body
- **THEN** creating the draft reloads nothing and reports nothing, and the save reloads `app/main.prism` alone

## ADDED Requirements

### Requirement: A Rust Edit Restarts the Program
On a change of a crate's file, the session MUST rebuild the library while the program runs on; if the Prism files check against the new records it MUST restart the program in a fresh process, with every unchanged Prism unit taken from the cache, and say `watch: rebuilt the Rust library; restarting`, and if not, it MUST report the errors and keep the program. A loaded library MUST NOT be replaced in place.

#### Scenario: A Rust body edit under watch
- **WHEN** a session runs a program that prints `greet("Ada")` and the body of `greet` changes
- **THEN** the session prints the restart line and the new greeting, and recompiles no Prism unit
