## MODIFIED Requirements

### Requirement: Watching a Running Program
`prism run --watch <file.prism>` MUST compile and run the program as `prism run` does, and keep the process running after `main` returns. It MUST watch every file of the program and the target path of every unresolved import. When one of them changes, it MUST reload the program, patching the running program without restarting it. The session MUST end only when interrupted, when its edit script ends, or when its workspace root is removed.

#### Scenario: Saving an edited body while the program runs
- **WHEN** `prism run --watch main.prism` runs `fun value(): Int = 1` and `fun main() { var n = 0; while (value() == 1) { n += 1 }; println(value()) }`, and `main.prism` is then saved on disk with `fun value(): Int = 2`
- **THEN** the program prints `2` without being restarted, and stderr holds `reload: applied main.prism` and then `watch: main returned with status 0; waiting for changes`

### Requirement: Only the Program's Files Are Watched
A change of a file that is not one of the program's files, nor the target of one of its unresolved imports, MUST not reload the program, and the session MUST NOT read it: neither the other files of the program's directories nor a file created in them. A file the program stops importing is no longer watched, so it MUST be read again when an import brings it back.

#### Scenario: An edit to a file outside the program does nothing
- **WHEN** `fun main() { println(1) }` runs under `after exit: edit notes.prism notes.prism.v2`, and no file of the program imports `notes.prism`
- **THEN** stdout is exactly `1`, stderr is exactly `watch: main returned with status 0; waiting for changes`, and the session exits with status 0

#### Scenario: A file imported again is read again
- **WHEN** a Rust test of the watch session runs `main.prism`, which imports `helper.prism`, then edits `main.prism` to drop the import, then changes `helper.prism` on disk so that `value` divides by zero, and then edits `main.prism` to import it again
- **THEN** the last run of `main` stops with `panic: division by zero` in `helper.prism`

#### Scenario: A broken file created beside the program does nothing
- **WHEN** a Rust test of the watch session runs `app/main.prism`, then creates `app/draft.prism`, which no file imports, holding text that does not parse, and then saves `app/main.prism` with another body
- **THEN** creating the draft reloads nothing and reports nothing, and the save reloads `app/main.prism` alone

### Requirement: Changes Are Detected From File-System Events
Without an edit script, the session MUST detect changes from the platform's file-system events on the directories that hold the program's files and its unresolved imports' targets, registered again after each reload. A file saved between a build's read and the registration MUST reload once it is done. After the first event it MUST wait for 10 ms without events, and at most 100 ms, before reloading. If events are unavailable, it MUST poll the files every 100 ms and say so on stderr.

#### Scenario: An atomic save is seen
- **WHEN** an editor saves `main.prism` by writing `main.prism.tmp` and renaming it to `main.prism` while the program runs
- **THEN** the session reloads the program once
