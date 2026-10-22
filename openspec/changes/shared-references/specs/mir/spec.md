## MODIFIED Requirements

### Requirement: Calls Name Their Callee
A call MUST name its callee: a declaration path for an own or imported function, extension or extension property getter, the built-in `clone`, `length`, `get` (a string's character), `Heap` (constructing a box), `Rc` (constructing a share), `unbox`, `print` or `println`, a function-typed place, or a default value's generator. It MUST pass one operand per parameter in parameter order, the receiver first, and be marked composable when its callee is composable.

#### Scenario: Imported function named by its module
- **WHEN** `models/user.prism` declares `public fun greet(n: Int): Int = n`, and a file importing `/models/user` declares `fun hello(): Int = greet(1)`
- **THEN** the MIR of `hello` calls `models/user::greet` with the constant `1`

#### Scenario: Composable calls are marked
- **WHEN** `compose fun Label() {}`, `fun log() {}` and `compose fun Screen() { Label(); log() }` are declared
- **THEN** the body of `Screen` is composable, its call of `Label` is marked composable, and its call of `log` is not

#### Scenario: Share built-ins are calls
- **WHEN** `fun f(n: Int): Int { val r = Rc(n); val s = r.clone(); return s }` is lowered
- **THEN** the MIR of `f` calls `builtin Rc<Int>` with the value of `n` into `r`, then `builtin clone` with a receiver borrow of `r` into `s`, and returns a copy of the dereference of `s`

## ADDED Requirements

### Requirement: Shares Are Owned Captures Taken by Clone
A closure value that shares a captured path MUST be built from a move of a temporary that the enclosing body fills, where the closure is built, by the built-in `clone` of a shared receiver borrow of the path's `Rc` place, taking the accesses of that borrow as any borrow does. The closure's capture local MUST be of the `Rc` type, and its body MUST read the rest of the path through it.

#### Scenario: A share capture in MIR
- **WHEN** `struct Counter { var n: Int }` is declared and `prism dump-mir` runs on `fun clicker(c: &Rc<Counter>): () -> Unit = { c.n += 1 }`
- **THEN** the MIR of `clicker` calls `builtin clone` with a receiver borrow of `*_1` into a temporary and builds the closure value from a move of that temporary, and the closure's body writes the field `n` of the dereference of its capture local
