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
