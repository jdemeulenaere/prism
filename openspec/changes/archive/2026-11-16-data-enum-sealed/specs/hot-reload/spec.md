## ADDED Requirements

### Requirement: A Reload That Changes an Enum Class's Entries Runs main Again
A reload in which an enum class gains, loses, renames or reorders entries, or changes its constructor's properties, MUST run `main` again, printing `reload: the entries of <module>::<Enum> changed; running main again`. A reload that changes only entries' arguments MUST keep the program and initialize the entries' properties again at their next access; held enum values MUST keep naming their entries.

#### Scenario: An entry's argument edited, then an entry added
- **WHEN** `enum class Size(val px: Int) { Small(10), Big(20) }` and a `main` holding `Size.Big` in a top-level value and printing its `px` in a loop run under an edit script that changes `Big(20)` to `Big(30)` and later adds `Huge(40)`
- **THEN** the lines printed after the first edit read `30` from the same running program, and the second edit prints the restart line and runs `main` again

### Requirement: An Object Is Kept Across Reloads That Keep Its Layout
An object's instance MUST be kept across a reload that keeps its class's layout and tables, without running its initializers again, and a reload that changes them MUST run `main` again, as for any class.

#### Scenario: A member edited, the state kept
- **WHEN** `object Counter { var n: Int = 0; fun bump(): Int { n += 1; return n } }` and a `main` printing `Counter.bump()` in a loop run under an edit that makes `bump` add 10
- **THEN** the printed numbers go on from the count reached, by steps of 10 after the edit, with no restart line
