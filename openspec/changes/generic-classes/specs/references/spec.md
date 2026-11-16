## MODIFIED Requirements

### Requirement: A Var String Field Is Not Guarded
A `var` field or property whose declared type is `String` or `String?` MUST NOT be guarded: reading, borrowing or writing it MUST take no access and MUST never raise `field accessed while borrowed`. A write MUST compute the new value first and run no program code between releasing the old reference and storing it. A field of another type that is not `Copy` MUST stay guarded, one whose declared type is a struct's or a function's type parameter included, whatever it is instantiated with, except a field of word type ("A Var Field of Word Type Is Not Guarded").

#### Scenario: A callee assigns the field it was lent
- **WHEN** `struct Holder { var name: String }` and `fun show(text: &String, h: &Holder) { h.name = "new"; println(text) }` are declared and `fun main() { val h = Holder("old"); show(h.name, h); println(h.name) }` runs with `--check-allocations`
- **THEN** stdout is `old` and `new`, one per line, and the exit status is 0

#### Scenario: A class's var string property
- **WHEN** `class Profile(var name: String)`, `fun rename(p: Profile): Int { p.name = p.name + "!"; return p.name.length }` and `fun show(text: &String, n: Int) { println(text); println(n) }` are declared and `fun main() { val p = Profile("Ada"); show(p.name, rename(p)); val t = p.name; println(t) }` runs with `--check-allocations`
- **THEN** stdout is `Ada`, `4` and `Ada!`, one per line, and the exit status is 0

#### Scenario: A state's string stays guarded
- **WHEN** `fun clear(s: &MutableState<String>) { s.value = "" }` and `fun show(text: &String, s: &MutableState<String>) { clear(s); println(text) }` are declared and `fun main() { val s = mutableStateOf("old"); show(s.value, s) }` runs
- **THEN** stderr holds `panic: field accessed while borrowed`, and the exit status is 101: the state's field has the type of a type parameter

## ADDED Requirements

### Requirement: A Var Field of Word Type Is Not Guarded
A `var` field or property whose declared type is a word, `Any`, `Any?`, or a class's or an interface's type parameter or its nullable, MUST NOT be guarded, as a `var` string field is not: reading, borrowing or writing it MUST take no access and MUST never raise `field accessed while borrowed`. A by-value read of it MUST take a share of the word (`ownership`, "A Place of Word Type Is Read by Sharing").

#### Scenario: A template whose later part writes an earlier part's property
- **WHEN** `class Pet(val id: Int)` and `class Box<T>(var value: T)` are declared, with `fun bump(b: Box<Int>): Int { b.value = b.value + 1; return 0 }`, `fun swapPet(b: Box<Pet>): String { b.value = Pet(9); return "!" }` and `fun swapWord(b: Box<Any?>): String { b.value = null; return " " }`, and `fun main() { val b = Box(1); println("${b.value} ${bump(b)} ${b.value}"); val p = Box(Pet(1)); println("${p.value.id} ${swapPet(p)} ${p.value.id}"); val w = Box<Any?>("old"); println("${w.value ?: "null"}${swapWord(w)}${w.value ?: "null"}") }` runs with `--check-allocations`
- **THEN** stdout is `1 0 2`, `1 ! 9` and `old null`, one per line, and the exit status is 0

### Requirement: A Shared Borrow of a Var Word Field Lends a Share
A shared borrow of a `var` field of word type, written or implicit (an argument, a receiver, an operand, a template part, a printed argument), MUST lend a share of the word taken where the borrow is made, released where the access of a guarded field would have ended, so that a later write of the field changes nothing an earlier read or borrow sees. A `&mut` borrow MUST be the field's own address.

#### Scenario: A word compared with what replaced it
- **WHEN** `class Box<T>(var value: T)`, `fun replace(b: Box<Int>): Int { val old = b.value; b.value = old + 10; return old }` and `fun rename(b: Box<String>): String { b.value = "new"; return "old" }` are declared and `fun main() { val a = Box(5); println(a.value == replace(a)); println(a.value); val s = Box("old"); println(s.value == rename(s)); println(s.value) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `15`, `true` and `new`, one per line, and the exit status is 0

#### Scenario: A loop that reads and writes a word property
- **WHEN** `class Pet(val id: Int)` and `class Box<T>(var value: T)` are declared and a `main` adds `0..4` into a `Box(0)` by `b.value = b.value + i`, reads and replaces a `Box<Pet?>` three times in a `while` loop printing `previous?.id ?: -1`, and reads and replaces a `Box<Any>` holding a `Pet` three times in a `for` loop printing `held is Pet`, with `--check-allocations`
- **THEN** stdout is `10`, `-1`, `0`, `1`, `true`, `false` and `false`, one per line, and the exit status is 0
