## ADDED Requirements

### Requirement: Rc Construction
A call `Rc(value)` MUST construct an `Rc<T>` holding `value`, where `T` is the call's explicit type argument, else the contents' type of the expected `Rc<T>` (or `Rc<T>?`), else the type of `value`. The argument MUST be checked against `T` in a consuming position, and exactly one positional argument MUST be given (`E4004`). The type argument MUST hold no borrow (`E4022`).

#### Scenario: Sharing a value
- **WHEN** `struct Todo { val id: Int, var done: Bool }` is declared and `fun f(): Rc<Todo> = Rc(Todo(1, false))` and `fun g(): Rc<Int?> = Rc(1)` are checked
- **THEN** both typecheck, the `1` being converted to `Int?` before it is shared

#### Scenario: Wrong arguments of Rc rejected
- **WHEN** `fun f(a: Int) { val x = Rc(); val y = Rc(1, 2); val z = Rc<&Int>(&a) }` is checked
- **THEN** the type checker emits `E4004` for the first two calls and `E4022` for the third

### Requirement: The Name Rc Is Built In
`Rc` MUST be a built-in type name in scope everywhere, and in call position MUST name the built-in constructor whatever is in scope. A top-level function, struct, enum or `val`, or a type parameter, named `Rc` MUST be rejected with `E4010`, and `Rc` named without a call with `E4001`.

#### Scenario: A declaration named Rc rejected
- **WHEN** a file declares `struct Rc { val x: Int }`
- **THEN** the type checker emits `E4010`, saying that the declaration would hide the built-in `Rc`

#### Scenario: Rc named without a call rejected
- **WHEN** `fun f() { val g = Rc }` is checked
- **THEN** the type checker emits `E4001` for `Rc`, with help saying that the share constructor can only be called

### Requirement: Rc Types Are Invariant
`Rc<U>` MUST be assignable to `Rc<T>` only when `U` and `T` are the same type, as for `Heap<T>`. A mismatch MUST be reported like any other, with help saying that the contents can be converted when the share is built.

#### Scenario: Rc types are invariant
- **WHEN** `fun f(r: Rc<Int>): Rc<Int?> = r` is checked
- **THEN** the type checker emits `E4005`, with help suggesting that the share be built as an `Rc<Int?>`
