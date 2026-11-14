# Spec Delta: typed-tree

## ADDED Requirements

### Requirement: Smart Casts Are Place Nodes
A read that a fact narrows MUST be a smart cast node over the place it reads, with the narrowed type: for a null fact, a place of type `T?` read as `T`. The node MUST be a place when its operand is, so that a move, a copy or a borrow wraps it as any place, and it MUST appear only where the checker proved the fact. The place an assignment replaces and the operand of `&mut` MUST NOT be smart casts. The dump prints it as `smart cast`.

#### Scenario: A narrowed read in the tree
- **WHEN** `prism dump-typed-tree` runs on `struct User { val nick: String? }` and `fun f(u: User?): Int { if (u == null || u.nick == null) return 0; return u.nick.length }`
- **THEN** the operand of the second `==` is field 0 of a smart cast of the binding `u`, of type `User`, and the receiver of `length` is a smart cast, of type `String`, of field 0 of a smart cast of `u`

#### Scenario: A narrowed value consumed and lent
- **WHEN** `prism dump-typed-tree` runs on `fun size(s: &String): Int = s.length` and `fun f(s: String?): String { if (s == null) return ""; val n = size(s); return s }`
- **THEN** the argument of `size` is a shared borrow of a smart cast of the binding `s`, and the returned value is a move of a smart cast of `s`

#### Scenario: An assignment target is not a smart cast
- **WHEN** `prism dump-typed-tree` runs on `fun f(a: String?) { var s = a; if (s != null) { s = null } }`
- **THEN** the assignment's target is the binding `s`, of type `String?`

#### Scenario: A tree without tests has no smart cast
- **WHEN** the typed tree of any fixture that compares nothing with `null` and calls no function annotated with a fact is built
- **THEN** it holds no smart cast node, and it is the tree built before this requirement
