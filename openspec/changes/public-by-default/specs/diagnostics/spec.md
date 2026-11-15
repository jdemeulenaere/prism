## ADDED Requirements

### Requirement: A Use of a Declaration Without a Written Type Says What to Write
`E4042` MUST be located at the use, MUST show the declaration as a related location in its own file, and MUST carry a help line that quotes the line of the declaration that takes the type, with the inferred type inserted as that file writes types. When the type could not be inferred, the help MUST say to write the type in that file, and why none is shown. Its text MUST NOT use the words owner, borrow, move or lifetime.

#### Scenario: The line to write for a function
- **WHEN** `app/helper.prism` holds `package app` and, on its second line, `package fun help() = 1`, `app/main.prism` holds `package app`, an empty line and `fun main(): Int = help()`, and `prism check app/main.prism` runs
- **THEN** it prints `error[E4042]: 'help' has no written type, so only its own file can use it`, the location `app/main.prism:3:19`, the related location `app/helper.prism:2:13`, and `   = help: write its type: 'package fun help(): Int = 1'`

#### Scenario: The line to write for a value
- **WHEN** `app/helper.prism` instead declares `fun names() = listOf("a")` and `val flags = names().isEmpty()`, and `app/main.prism` declares `fun main() { println(flags); println(names().size) }`
- **THEN** the two diagnostics' help lines are `write its type: 'val flags: Boolean = names().isEmpty()'` and `write its type: 'fun names(): List<String> = listOf("a")'`

#### Scenario: A parameter list over several lines
- **WHEN** `app/helper.prism` declares `fun sum(` and, on the lines after it, `    a: Int,`, `    b: Int,` and `) = a + b`, and `app/main.prism` calls `sum(1, 2)`
- **THEN** the related location is the name `sum`, and the help line is `write its type: '): Int = a + b'`

#### Scenario: The type could not be inferred
- **WHEN** a Rust test of the driver checks `app/b.prism`, which declares `fun pong(): Int = ping()`, before `app/a.prism` of its cycle, which declares `fun ping() = missing()` and `fun viaB(): Int = pong()`
- **THEN** the `E4042` for `ping` has the help `write the type of 'ping' in app/a.prism: it could not be inferred, because that file has errors`

## MODIFIED Requirements

### Requirement: Diagnostics Show Related Locations
When a diagnostic has a label for its primary location or related locations, such as where a used value was moved, the CLI MUST render the primary location's snippet with its label, then each related location in source order with its own location line, snippet and label, then the diagnostic's notes and help lines. A related location MAY be in another file, and is then shown by that file's path, with a snippet of that file.

#### Scenario: Rendered related location
- **WHEN** `prism check` reports an `E5001` for `fun take(s: String) {}` and `fun f(s: String) { take(s); take(s) }`
- **THEN** after the header, the location and snippet of the second `s` labelled "value used here after move", it prints the location and snippet of the first `s` labelled "value moved here", then a `note` line and a `help` line

#### Scenario: A related location in another file
- **WHEN** `prism check app/main.prism` reports the `E4042` of the scenario "The line to write for a function"
- **THEN** after the header it prints the location and snippet of the use in `app/main.prism`, labelled "used here", then the location line `  --> app/helper.prism:2:13` with the snippet of that file's line 2, labelled "declared here without a type", then the help line
