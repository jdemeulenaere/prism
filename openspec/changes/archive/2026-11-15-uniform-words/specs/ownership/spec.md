## ADDED Requirements

### Requirement: Any Is Clone and Never Copy
`Any` MUST be `Clone` and MUST NOT be `Copy`, like an `Rc<T>`: a use in a consuming position moves it, `x.clone()` gives another owned `Any` of the same value, taking a share when the value is an object, and `Any?` follows as every nullable does. A value converted to an `Any` MUST be consumed as a by-value argument is: a `Copy` value is copied and a share is moved.

#### Scenario: A word is moved, and cloned explicitly
- **WHEN** `fun take(x: Any) {}` is declared and `fun f(x: Any) { take(x.clone()); take(x) }` and `fun g(x: Any) { take(x); take(x) }` are checked
- **THEN** `f` passes, and `g` is rejected with `E5001` at the second `x`

#### Scenario: Any in marker declarations
- **WHEN** `struct Holder : Clone { val value: Any?, val count: Int }` and `struct Bad : Copy { val value: Any }` are declared
- **THEN** the first typechecks, and the second is rejected with `E4016` naming the field `value` and the type `Any`

#### Scenario: A share given for a word is moved
- **WHEN** `struct Todo { val id: Int }` and `fun take(x: Any) {}` are declared and `fun f(t: Rc<Todo>) { take(t.clone()); take(t); println(t.id) }` is checked
- **THEN** the borrow checker emits `E5001` at `t` in `t.id`: `take(t)` moved the share into the word

### Requirement: A Cast to a Share Consumes Its Operand
The operand of `as` or `as?` MUST be read in place, and stay usable, when the cast's type is `Copy`. When the type is a share, or `Any`, or the nullable of one, the operand MUST be consumed as a by-value argument is: a local is moved, and an operand that cannot be moved (a field, an element, a borrow) MUST be rejected with `E4017`, with help suggesting `.clone()`. The operand of a type test is never consumed.

#### Scenario: Casting to a number keeps the word
- **WHEN** `fun f(x: Any, r: &Any): Double = (x as Double) + (x as Double) + (r as Double)` is checked
- **THEN** it passes: each cast copies the number out of the word

#### Scenario: Casting to a share moves the word
- **WHEN** `struct Todo { val id: Int }` is declared and `fun f(x: Any): Int { val t = x as Rc<Todo>; val u = x as Rc<Todo>; return t.id + u.id }` and `fun g(x: Any): Int { val t = x.clone() as Rc<Todo>; val u = x as Rc<Todo>; return t.id + u.id }` are checked
- **THEN** `f` is rejected with `E5001` at the second `x`, and `g` passes

#### Scenario: Casting a borrowed word to a share rejected
- **WHEN** `struct Todo { val id: Int }` and `struct Slot { val value: Any }` are declared and `fun f(r: &Any, s: &Slot) { val a = r as Rc<Todo>; val b = s.value as? Rc<Todo> }` is checked
- **THEN** the type checker emits `E4017` twice, each with help suggesting `.clone()`
