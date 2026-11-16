## MODIFIED Requirements

### Requirement: Casts Are Unbox Rvalues
An unbox coercion MUST lower to one assignment of an unbox rvalue, printed `unbox <operand>`, and an unbox-or-null coercion to one printed `unbox or null <operand>`, typed by the assigned place. When that type is `Copy` the operand MUST be a shared borrow of the tested word, made as a comparison borrows an operand that is not `Copy`; otherwise it MUST be an owned word, moved: a temporary itself, or a share of a word place taken into a temporary (`ownership`, "A Place of Word Type Is Read by Sharing").

#### Scenario: Casting to a number borrows the word
- **WHEN** `fun f(x: Any): Double = x as Double` is lowered
- **THEN** the return place is assigned `unbox` of a shared borrow of `x`, and `x` is not moved

#### Scenario: Casting to a share moves the word
- **WHEN** `struct Todo { val id: Int }` is declared and `fun f(x: Any): Rc<Todo>? = x as? Rc<Todo>` is lowered
- **THEN** a temporary of type `Any` is assigned `share` of `x`, the return place, of type `Rc<main::Todo>?`, is assigned `unbox or null move` of the temporary, and `x` is dropped at the end of the body

#### Scenario: Casting a temporary
- **WHEN** `fun make(): Any = 1.5` is declared and `fun f(): Double = make() as Double` is lowered
- **THEN** the result of `make()` is held in a temporary, the return place is assigned `unbox` of a shared borrow of it, and the temporary is dropped at the end of the statement

## ADDED Requirements

### Requirement: Bodies of Generic Classes Are Lowered Over Words
The bodies a generic class or interface declares (members, accessors, constructors, initializers, default values, and the closures and object expressions in them) MUST be lowered once, with no type parameter: a value of one of its type parameters MUST be an `Any?`, and a class type of any arguments the share of its one contents. Such a body MUST record no type parameter and no instance MUST be made of it.

#### Scenario: A box over words
- **WHEN** `class Box<T>(val value: T) { fun get(): T = value }` and `fun f(b: Box<Long>): Long = b.get()` are lowered and `prism dump-mir` runs
- **THEN** the body of `main::Box.get` records no type parameter and returns an `Any?`, `this` is an `Rc<Box>`, and the MIR of `f` assigns `unbox` of the call's result to a `Long`

### Requirement: Calls From a Body Over Words Instantiate at Words
A call of a generic function from a body lowered over words MUST give each of the class's type parameters it passes as `Any?`, so that the function's instance for them is the instance at `Any?`.

#### Scenario: A generic function called from a member
- **WHEN** `fun <U> keep(x: U): U = x` and `class Box<T>(val value: T) { fun kept(): T = keep(value) }` are lowered
- **THEN** the MIR of `main::Box.kept` calls `main::keep<Any?>`, which `prism dump-mir` prints so
