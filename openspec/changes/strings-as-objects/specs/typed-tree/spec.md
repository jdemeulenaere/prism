# Spec Delta: typed-tree

## ADDED Requirements

### Requirement: Shared Strings Are Explicit
A place of type `String` or `String?` whose value is consumed ("Consumed Places Are Explicit Moves or Copies") MUST be wrapped in a share node, never in a move or a copy, and the dump MUST print it as `share`. A string read through a reference where a `String` is expected MUST be a share of the dereferenced place. A consumed string that is not a place MUST appear unwrapped.

#### Scenario: Shares of string places
- **WHEN** `struct User { val name: String }` and `fun f(u: &User, r: &String, s: String): String { val a = u.name; val b: String = r; val c = s; return a + b + c + "!" }` are dumped with `prism dump-typed-tree main.prism`
- **THEN** the initializers of `a`, `b` and `c` are `share` nodes over `(*u).name`, `*r` and `s`, the operands of `+` are places read in place, and no node is a `move` of a string

### Requirement: A For Loop Over a String Is Marked
A `for` statement over a string MUST record that it iterates a string, as it records a range, a list or a cursor, with its loop variable a local of type `Char`; the dump MUST print the kind.

#### Scenario: The iteration kind of a string loop
- **WHEN** `fun f(s: String) { for (c in s) { } }` is dumped with `prism dump-typed-tree main.prism`
- **THEN** the `for` statement is printed as iterating a string, and `c` has type `Char`
