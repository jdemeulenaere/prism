## MODIFIED Requirements

### Requirement: The Library's Files
The bundled library MUST be `core`, `system` and `composer` of `library/prism/` and the files of `core`, `text`, `collections` and `compose/{runtime,ui,foundation,layout,material3}` (including `core/exceptions` and `core/preconditions`), named in lower case with `_` between words. A file's module path MUST be its path, which an import names (`import /prism/compose/material3/button`).

#### Scenario: A screen with the library's imports
- **WHEN** a file declares `import /prism/compose/layout/column`, `import /prism/compose/layout/padding`, `import /prism/compose/material3/text`, `import /prism/compose/ui/dp`, `import /prism/compose/ui/modifier`, `import /prism/compose/ui/run_app` and `fun main() { runApp { Column(modifier = Modifier.padding(8.dp)) { Text("a") } } }`, and runs with `--headless --check-allocations` and the script `dump`
- **THEN** the dump holds a `column #1` line with `padding(8)` and a `text #2` line showing `"a"`, stderr is empty and the exit status is 0

#### Scenario: The files of each directory
- **WHEN** `library_tests.rs` lists the bundled files by directory
- **THEN** `core` holds `primitives`, `equality`, `pair`, `exceptions`, and `preconditions` among its files; `collections` holds the member files `iterator`, `iterable`, `collection`, `list`, `set` and `maps`, the implementation files `array_list`, `hash_map`, `linked_hash_map`, `hash_set`, `empty` and `vararg_list`, a file per constructor family (`list_of`, `mutable_list_of`, `set_of`, `map_of`) and a file per operator or family of operators; and the `compose` directories hold the files they held before, `measurable` and `placeable` declaring interfaces and classes

#### Scenario: A former module is not a file
- **WHEN** a file declares `import /prism/collections` and `fun main() { val xs = listOf(1) }`
- **THEN** resolution fails with `FileNotFound` (`E1002`), whose help lists the files of the library directory `prism/collections` as the imports to choose from, `import /prism/collections/list_of` among them

## ADDED Requirements

### Requirement: The Exception Hierarchy Module
`/prism/core/exceptions` MUST declare `open class Throwable` (with `message`, `cause`, construction location, and Kotlin's `toString()`) and Kotlin's standard hierarchy (`Exception`, `RuntimeException`, `Error`, and the thirteen standard subclasses), open to user subclasses and under 200 lines. It MUST be imported explicitly and NOT linked unless imported.

#### Scenario: Standard exception classes and toString
- **WHEN** a program importing `/prism/core/exceptions` constructs each standard exception with and without messages and causes and prints `toString()`, `message`, and `cause`
- **THEN** each matches Kotlin's parent hierarchy, constructors, and `<SimpleName>: <message>` or `<SimpleName>` text form

#### Scenario: User subclass of standard exception
- **WHEN** a program declares `class DomainError(msg: String) : IllegalStateException(msg)` and prints `DomainError("bad").toString()`
- **THEN** it prints `DomainError: bad`, dynamically using the subclass's simple name

### Requirement: Preconditions and Resource Closing
`/prism/core/preconditions` MUST declare `require`, `requireNotNull`, `check`, `checkNotNull`, `error`, `TODO`, and `use`, throwing Kotlin's exception classes with Kotlin's default messages and providing `@Asserts` flow facts.

#### Scenario: Preconditions throw Kotlin exceptions and narrow types
- **WHEN** `require(x != null)` succeeds on `x: String?` and `require(false)` runs
- **THEN** `x` is narrowed to `String` after the first call, and the second throws `IllegalArgumentException: Failed requirement.`
