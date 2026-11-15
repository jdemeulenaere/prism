## ADDED Requirements

### Requirement: Boxes Are Rvalues Over a Consumed Operand
A box coercion MUST lower to one assignment of a box rvalue, printed `box <operand>`, whose operand is the converted value, copied or moved, and whose result has the type of the assigned place, `Any` or `Any?`. It MUST end no block. The operand is evaluated where the coerced expression is, in the order of its statement's operands.

#### Scenario: Boxing in MIR
- **WHEN** `struct Todo { val id: Int }` and `fun show(x: Any) {}` are declared and `fun f(d: Double, t: Rc<Todo>, n: Double?) { show(d); show(t); val a: Any? = n }` is lowered
- **THEN** a temporary of type `Any` is assigned `box copy` of `d` and moved to the first call, another is assigned `box move` of `t`, and `a`, of type `Any?`, is assigned `box copy` of `n`

### Requirement: Casts Are Unbox Rvalues
An unbox coercion MUST lower to one assignment of an unbox rvalue, printed `unbox <operand>`, and an unbox-or-null coercion to one printed `unbox or null <operand>`, typed by the assigned place. When that type is `Copy` the operand MUST be a shared borrow of the tested word, made as a comparison borrows an operand that is not `Copy`; otherwise it MUST be the word itself, moved.

#### Scenario: Casting to a number borrows the word
- **WHEN** `fun f(x: Any): Double = x as Double` is lowered
- **THEN** the return place is assigned `unbox` of a shared borrow of `x`, and `x` is not moved

#### Scenario: Casting to a share moves the word
- **WHEN** `struct Todo { val id: Int }` is declared and `fun f(x: Any): Rc<Todo>? = x as? Rc<Todo>` is lowered
- **THEN** the return place, of type `Rc<main::Todo>?`, is assigned `unbox or null move` of `x`

#### Scenario: Casting a temporary
- **WHEN** `fun make(): Any = 1.5` is declared and `fun f(): Double = make() as Double` is lowered
- **THEN** the result of `make()` is held in a temporary, the return place is assigned `unbox` of a shared borrow of it, and the temporary is dropped at the end of the statement

### Requirement: Type Tests Are Rvalues Over a Borrowed Word
A type test MUST lower to one assignment of a test rvalue, printed `is <operand> <type>`, of type `Boolean`, whose operand is a shared borrow of the tested word, so the word is neither moved nor copied; a negated test MUST be that rvalue followed by a negation. In an instance of a generic body the tested type MUST have the instance's type arguments substituted.

#### Scenario: A type test in MIR
- **WHEN** `fun f(x: Any): Boolean = x !is Char` is lowered
- **THEN** a temporary is assigned `is` of a shared borrow of `x` and `Char`, the return place is assigned its negation, and `x` is not moved

### Requirement: Words Are Compared Through Borrows
`==` and `!=` over two operands of type `Any` or `Any?` MUST compare shared borrows of them, as for every type that is not `Copy`, after an operand of another type has been boxed into a temporary that is dropped at the end of the statement. A comparison of an `Any?` with `null` MUST read whether the word is 0, calling nothing.

#### Scenario: Comparing a word with a number
- **WHEN** `fun f(x: Any): Boolean = x == 1.5` is lowered
- **THEN** a temporary of type `Any` is assigned `box const 1.5`, the comparison is between a shared borrow of `x` and a shared borrow of the temporary, the temporary is dropped after it, and `x` is not moved
