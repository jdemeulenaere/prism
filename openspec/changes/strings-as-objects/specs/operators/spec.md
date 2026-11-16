# Spec Delta: operators

## MODIFIED Requirements

### Requirement: Operator Functions a Built-In Operator Covers Are Rejected
An operator function the built-in operator always serves could never be called and MUST be rejected with `E4010`, saying that the built-in operator takes precedence: an arithmetic, unary or ordering function on `Int`, `Double`, `Char`, `Bool` or `String` whose operand types the built-in operator accepts, and `get`, `set`, `iterator`, `hasNext`, `next` or `contains` on `List` or `Range`, or `get` or `set` on `String`.

#### Scenario: Redefining a built-in operator rejected
- **WHEN** a file declares `operator fun Int.plus(other: Int): Int = 0`, `operator fun Double.compareTo(other: &Double): Int = 0`, `operator fun Bool.not(): Bool = true` and `operator fun <T> List<T>.get(index: Int): &T = &this[0]`
- **THEN** the type checker emits `E4010` for each, saying that the built-in operator always takes precedence

#### Scenario: Operand types the built-in operator rejects
- **WHEN** a file declares `operator fun String.times(count: Int): String = this.clone()` and `operator fun Bool.compareTo(other: Bool): Int = (if (this) 1 else 0) - (if (other) 1 else 0)`
- **THEN** the file typechecks, and `"a" * 3` and `false < true` call them (a `compareTo` of `String` is the member of `String`, `strings`)
