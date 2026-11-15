# Spec Delta: mir

## ADDED Requirements

### Requirement: Smart Casts Lower to Payload Projections
A smart cast of a nullable place MUST lower to that place projected by its payload, `(place as payload)`, with no test of the nullable and no block of its own: the type checker proved the value is there. Moves, copies and borrows of the node are those of the projected place, and a closure that reads a narrowed capture projects its capture local.

#### Scenario: A narrowed read without a test
- **WHEN** `prism dump-mir` runs on `fun f(s: String?): Int { if (s == null) return 0; return s.length }`
- **THEN** the body tests the tag of `s` once, for the `if`, and the call of `length` borrows `(s as payload)` in the block after it

#### Scenario: A narrowed value moved
- **WHEN** `prism dump-mir` runs on `fun f(s: String?): String { if (s == null) return ""; return s }`
- **THEN** the returned value is a move of `(s as payload)`, which the borrow checker records as a move of `s`, so `s` is not dropped on that path

#### Scenario: A narrowed capture
- **WHEN** `prism dump-mir` runs on `fun run(f: () -> Int): Int = f()` and `fun f(s: String?): Int { if (s == null) return 0; return run { s.length } }`
- **THEN** the closure captures `s` as a shared borrow of the nullable, and its body borrows the payload of what its capture local refers to
