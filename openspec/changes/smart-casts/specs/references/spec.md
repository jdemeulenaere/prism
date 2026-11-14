# Spec Delta: references

## ADDED Requirements

### Requirement: Borrows of Narrowed Paths
A narrowed path MUST be lent as the place it is: an implicit borrow at an argument or a receiver, or a written `&`, is a shared borrow of the nullable's payload, which conflicts with a write to the nullable while it is used, as a borrow of a field does. `&mut` of a narrowed path MUST borrow the declared nullable and end its facts (`type-system`, "Writes Through a Local End Its Facts"). A narrowed path through a `var` field does not exist, so no field guard is involved.

#### Scenario: A borrow of a narrowed local conflicts with its assignment
- **WHEN** `fun len(s: &String): Int = s.length` and `fun f(a: String?): Int { var s = a; if (s == null) return 0; val r = &s; s = null; return len(r) }` are checked
- **THEN** `r` has type `&String`, and the borrow checker emits `E5004` for the assignment of `s`, labelling the borrow `&s` and its later use

#### Scenario: A mutable borrow takes the declared type
- **WHEN** `fun clear(s: &mut String?) { *s = null }` and `fun f(a: String?): Int { var s = a; if (s == null) return 0; clear(&mut s); return s.length }` are checked
- **THEN** `&mut s` has type `&mut String?`, and the type checker emits `E4006` for `s.length`
