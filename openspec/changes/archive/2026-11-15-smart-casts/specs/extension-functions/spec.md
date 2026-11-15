# Spec Delta: extension-functions

## MODIFIED Requirements

### Requirement: Safe-Navigation Calls
`value?.name(...)` MUST call the extension on the receiver when it is not `null` and give `null` otherwise, with the extension's return type made nullable (never nested). A chain of `?.` field accesses over a place (`t?.lead`) MUST be accepted as such a receiver. A `.` call on a nullable receiver that no fact narrows (`type-system`, "Null Tests Give Facts") MUST be rejected with `E4006`, with help suggesting `?.`. Extensions MUST NOT be declarable on nullable receiver types.

#### Scenario: Safe call on a nullable receiver
- **WHEN** `fun User.greet(): String` and `fun User.age(): Int?` are declared, and `fun f(u: User?): String? = u?.greet()` and `fun g(u: User?): Int? = u?.age()` are checked
- **THEN** both typecheck successfully: `u?.age()` has type `Int?`, not `Int??`

#### Scenario: Plain call on a nullable receiver rejected
- **WHEN** `fun User.greet(): String` is declared and `fun f(u: User?): String = u.greet()` is checked
- **THEN** the type checker emits `E4006`, with help suggesting `u?.greet()`

#### Scenario: Safe call chain over fields
- **WHEN** `struct User { val name: String }`, `struct Team { val lead: User? }` and `fun User.greet(): String` are declared, and `fun f(t: &Team?): String? = t?.lead?.greet()` is checked
- **THEN** the file typechecks successfully, and `t?.lead` is borrowed where it lives rather than reported as moved

#### Scenario: Plain call on a narrowed receiver
- **WHEN** `struct User { val name: String }` and `fun User.greet(): Int = 1` are declared and `fun f(u: User?): Int { if (u == null) return 0; return u.greet() }` and `fun g(u: User?): Int = if (u != null) u.greet() else 0` are checked
- **THEN** both typecheck, the receiver being lent to `greet` as a `User`
