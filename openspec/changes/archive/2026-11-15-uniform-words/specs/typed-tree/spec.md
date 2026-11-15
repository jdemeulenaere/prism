## ADDED Requirements

### Requirement: Conversions to Any Are Box Coercions
Where a value of a type with a word form is given for an `Any` or an `Any?`, the typed tree MUST wrap it in a coercion node of kind box, printed `coerce box`, whose type is the expected one and whose value is consumed: a place is wrapped in a copy when its type is `Copy` and in a move otherwise. A `T` given for an `Any?` MUST be a box to `Any` inside a coercion to the nullable.

#### Scenario: A number and a share boxed
- **WHEN** `struct Todo { val id: Int }` and `fun show(x: Any) {}` are declared and `prism dump-typed-tree` runs on `fun f(d: Double, t: Rc<Todo>) { show(d); show(t) }`
- **THEN** the first argument is a `coerce box` of type `Any` around a copy of the binding `d`, and the second a `coerce box` of type `Any` around a move of the binding `t`

#### Scenario: A value boxed into a nullable word
- **WHEN** `prism dump-typed-tree` runs on `fun f(c: Char, n: Double?) { val a: Any? = c; val b: Any? = n }`
- **THEN** the initializer of `a` is a coercion to `Any?` around a `coerce box` of type `Any` around a copy of `c`, and the initializer of `b` is one `coerce box` of type `Any?` around a copy of `n`

### Requirement: Casts Are Unbox Coercions
`e as T` that is not a plain conversion MUST be a coercion node of kind unbox, printed `coerce unbox`, of type `T`, and `e as? T` one of kind unbox-or-null, printed `coerce unbox or null`, of type `T?`. Its operand MUST be read in place when the node's type is `Copy`, and consumed otherwise. An `as` whose operand is assignable to `T` MUST be the node of that conversion alone.

#### Scenario: Casts in the dump
- **WHEN** `struct Todo { val id: Int }` is declared and `prism dump-typed-tree` runs on `fun f(x: Any, y: Any): Double? { val t = y as Rc<Todo>; val up = 1.5 as Any; return x as? Double }`
- **THEN** the initializer of `t` is a `coerce unbox` of type `Rc<main::Todo>` around a move of the binding `y`, the initializer of `up` is a `coerce box` around the literal, and the returned value is a `coerce unbox or null` of type `Double?` around the binding `x`, read in place

### Requirement: Type Tests Are Test Nodes
`e is T` MUST be a type-test node of type `Boolean`, printed `is` followed by the tested type, over the operand read in place, and `e !is T` the same node marked negated, printed `is not`. The tested type MUST be recorded resolved, with its nominal types qualified by their modules.

#### Scenario: Type tests in the dump
- **WHEN** `struct Todo { val id: Int }` is declared and `prism dump-typed-tree` runs on `fun f(x: Any, y: &Any?): Boolean = x is Rc<Todo> && y !is Char?`
- **THEN** the body is a conjunction of an `is Rc<main::Todo>` node over the binding `x` and an `is not Char?` node over the dereference of the binding `y`, both of type `Boolean` and both reading their operand in place
