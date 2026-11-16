## ADDED Requirements

### Requirement: Reading a Var Property of Class Type Holds No Access
A read of a `var` property of class or interface type that shares its value out MUST take no run-time access of the field guard: the share is its own reference, which no later write invalidates. A write of such a property, a borrow of it (`&h.child`) and a `mut fun` receiver reached through it MUST keep their accesses.

#### Scenario: A read during a write elsewhere
- **WHEN** `class Child(val id: Int)`, `class Holder(var child: Child)` and `fun swap(h: Holder, k: Holder): Int { val a = h.child; h.child = k.child; k.child = a; return h.child.id * 10 + k.child.id }` are declared and `fun main() { val h = Holder(Child(1)); println(swap(h, h)); val k = Holder(Child(2)); println(swap(h, k)) }` runs with `--check-allocations`
- **THEN** stdout is `11` and `21`, one per line, and the exit status is 0

#### Scenario: No access in the MIR of a read
- **WHEN** `class Child(val id: Int)` and `class Holder(var child: Child)` are declared and `prism dump-mir` runs on `fun f(h: Holder): Int = h.child.id`
- **THEN** the body shares `child` into a temporary with no `access begin` or `access end` statement
