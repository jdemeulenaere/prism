## MODIFIED Requirements

### Requirement: Mapping and Folding Helpers
These helpers MUST visit the elements in order:

| Helper | Signature |
|---|---|
| `map` | `fun <T, R> List<T>.map(transform: (&T) -> R): List<R>` |
| `fold` | `fun <T, R> List<T>.fold(initial: R, operation: (R, &T) -> R): R` |
| `sumOf` | `fun <T> List<T>.sumOf(selector: (&T) -> Int): Int` |
| `joinToString` | `fun <T> List<T>.joinToString(separator: &String = ", ", transform: (&T) -> String): String` |

`sumOf` MUST add as `+` does, wrapping at 32 bits.

#### Scenario: Running the mapping helpers
- **WHEN** `fun main() { val xs = listOf(3, 1, 4, 1, 5); println(xs.map { x -> x * 10 }.joinToString(separator = "-") { x -> x.toString() }); println(xs.fold(0) { a, x -> a * 10 + x }); println(xs.sumOf { x -> x }) }` runs with `--check-allocations`
- **THEN** it prints `30-10-40-10-50`, `31415` and `14`, each on its own line, and frees every allocation

#### Scenario: A sum past the largest Int wraps
- **WHEN** `fun main() { println(listOf(2147483647, 1).sumOf { x -> x }) }` runs with `--check-allocations`
- **THEN** it prints `-2147483648`, and the exit status is 0
