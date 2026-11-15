## MODIFIED Requirements

### Requirement: Watching a Running Program
`prism run --watch <file.prism>` MUST compile and run the program as `prism run` does, and keep the process running after `main` returns. It MUST watch every file of the program, the directories and files of the packages it references, and the target of every unresolved import. When one of them changes, it MUST reload the program, patching the running program without restarting it. The session MUST end only when interrupted, when its edit script ends, or when its workspace root is removed.

#### Scenario: Saving an edited body while the program runs
- **WHEN** `prism run --watch main.prism` runs `fun value(): Int = 1` and `fun main() { var n = 0; while (value() == 1) { n += 1 }; println(value()) }`, and `main.prism` is then saved on disk with `fun value(): Int = 2`
- **THEN** the program prints `2` without being restarted, and stderr holds `reload: applied main.prism` and then `watch: main returned with status 0; waiting for changes`

### Requirement: Only the Program's Files Are Watched
A change of a file that the program neither reached nor outlined, nor awaits as the target of an unresolved import, MUST not reload the program. A change of a file it only outlines MUST reload it only when it changes what a name the program mentions resolves to. A file the program stops reaching MUST be read again when a name or an import brings it back.

#### Scenario: An edit to a file outside the program does nothing
- **WHEN** `fun main() { println(1) }` runs under `after exit: edit notes.prism notes.prism.v2`, and no file of the program mentions a name that `notes.prism` declares, before or after the edit
- **THEN** stdout is exactly `1`, stderr is exactly `watch: main returned with status 0; waiting for changes`, and the session exits with status 0

#### Scenario: A file imported again is read again
- **WHEN** a Rust test of the watch session runs `main.prism`, which imports `helper.prism`, then edits `main.prism` to drop the import, then changes `helper.prism` on disk so that `value` divides by zero, and then edits `main.prism` to import it again
- **THEN** the last run of `main` stops with `panic: division by zero` in `helper.prism`

#### Scenario: A sibling that starts declaring a mentioned name reloads
- **WHEN** `lib/text.prism` declares `public fun label(): Int = 1`, `app/main.prism` declares `package app`, `import lib.*` and `fun main() { println(label()) }`, and it runs under `after exit: edit app/names.prism app/names.prism.v2`, where `app/names.prism.v2` declares `package app` and `package fun label(): Int = 2` and `app/names.prism` did not exist
- **THEN** stdout is `1` and `2`, one per line, and stderr holds `watch: running main again` after the reload of `app/names.prism` and `app/main.prism`

### Requirement: Changes Are Detected From File-System Events
Without an edit script, the session MUST detect changes from the platform's file-system events on the directories of the packages the program references and of its unresolved imports' targets, registered again after each reload. A file saved between a build's read and the registration MUST reload once it is done. After the first event it MUST wait for 10 ms without events, and at most 100 ms, before reloading. If events are unavailable, it MUST poll the files every 100 ms and say so on stderr.

#### Scenario: An atomic save is seen
- **WHEN** an editor saves `main.prism` by writing `main.prism.tmp` and renaming it to `main.prism` while the program runs
- **THEN** the session reloads the program once

#### Scenario: A file created in a referenced package is seen
- **WHEN** a new `.prism` file is created in the directory of a package the running program references, declaring nothing the program mentions, and is then saved again declaring a function the program's star import had been giving it from another package
- **THEN** the session outlines the file at its creation without reloading, and reloads the program at the second save

#### Scenario: The package of an unresolved import is awaited
- **WHEN** a Rust test of the watch session starts an entry that declares `import extra.bonus` in a workspace with no directory `extra`, which fails with `E1010`, then creates `extra/bonus.prism` declaring `package extra` and `public fun bonus(): Int = 1`; and the entry then also imports `extra.more`, which no file of the package declares, and `extra/more.prism` is created declaring it
- **THEN** the session runs `main` after each creation, the entry not being saved again: the directory the package would be, then a source file created in the package's directory, are changes it awaits
