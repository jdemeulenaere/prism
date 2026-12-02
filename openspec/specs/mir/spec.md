# MIR Specification

## Purpose

The MIR is the control-flow graph of each body of a file that typechecks: typed locals, places, explicit storage, drops, branches and calls, from which the borrow checker and the code generator work without re-deriving any decision of the type checker.

## Requirements

### Requirement: MIR for Every File Without Type Errors
A file that typechecks MUST be lowered to MIR holding one body per function with a body, per top-level `val`, per parameter default value and per closure. A file with type errors MUST NOT be lowered.

#### Scenario: Bodies of a file
- **WHEN** a file declares `fun run(g: () -> Int): Int = g()`, `fun f(a: Int, b: Int = a + 1): Int = run { a + b }` and `val LIMIT = 3`
- **THEN** its MIR holds a body for `run`, for `f`, for the default value of `b`, for the closure in `f`, and for `LIMIT`

### Requirement: Locals Are Typed and Ordered
Every body MUST declare each of its locals with a type: the return place first, then the arguments in parameter order (the receiver first), then a closure's captures, then bindings and temporaries in order of creation. A local that stands for a binding of the typed tree MUST record the binding's name.

#### Scenario: Locals of a function
- **WHEN** `fun f(a: Int, s: String): Int { val n = a; return n }` is lowered
- **THEN** its body declares the return place of type `Int`, the arguments `a: Int` and `s: String`, and a local `n: Int`

### Requirement: Statements Assign Rvalues to Places
Every place MUST be a local followed by projections: dereferences, fields by index, nullable payloads, payloads of a variant by index, and indices. A consumed place MUST be a move or copy operand, and every borrow MUST be an rvalue over a place recording whether it is shared or mutable and why it exists.

#### Scenario: Field read through references
- **WHEN** `struct User { val id: Int }` is declared and `fun f(u: &&User): Int = u.id` is lowered
- **THEN** the return place is assigned a copy of field `id` of the place reached by two dereferences of the argument `u`

#### Scenario: Moves, copies and borrows
- **WHEN** `fun greet(n: &List<Int>): Int = 1` is declared and `fun f(s: List<Int>, n: Int): Int { val a = n; val b = s; return greet(b) }` is lowered
- **THEN** `a` is assigned a copy of `n`, `b` a move of `s`, and `greet` is called with a shared argument borrow of `b`

### Requirement: Storage Is Marked
Every local other than the return place, the arguments and a closure's captures MUST be marked live where its scope starts and dead where its scope ends, on every path that leaves the scope.

#### Scenario: Storage of a block local
- **WHEN** `fun f(c: Bool) { if (c) { val x = 1 } }` is lowered
- **THEN** `x` is marked live before it is assigned and dead at the end of the `if` branch, and is not live on the path where `c` is false

### Requirement: Values Are Dropped Where Their Scope Ends
A local or temporary whose type needs a drop (any type except `Copy` types, mutable borrows and nullables of these) MUST be dropped where its scope ends, in reverse order of creation, on every path leaving the scope; arguments MUST be dropped when the body returns, after its locals. In the MIR as lowered, a drop MUST NOT depend on whether the value was moved: drop elaboration refines it once the file passes the borrow checker.

#### Scenario: Locals dropped in reverse order
- **WHEN** `fun f() { val a = "a"; val b = "b" }` is lowered
- **THEN** at the end of the block `b` is dropped, then `a`

#### Scenario: A moved value keeps its drop
- **WHEN** `fun take(s: List<Int>) {}` is declared and `fun f(s: List<Int>) { take(s) }` is lowered
- **THEN** `take` is called with a move of the argument `s`, and `s` is still dropped when `f` returns in the MIR as lowered

#### Scenario: Early return drops the live locals
- **WHEN** `fun f(c: Bool): Int { val s = "x"; if (c) return 1; return 2 }` is lowered
- **THEN** both paths to the return drop `s` before returning

#### Scenario: Copy values are not dropped
- **WHEN** `fun f(n: Int, r: &mut Int) { val m = n }` is lowered
- **THEN** the body has no drop

### Requirement: Assignments Drop the Old Value
An assignment to a place whose type needs a drop MUST evaluate the new value first, then drop the place's old value, then write the new value.

#### Scenario: Writing through a reference drops the old referent
- **WHEN** `fun f(r: &mut String) { *r = "b" }` is lowered
- **THEN** the dereference of `r` is dropped and then assigned the string `"b"`

#### Scenario: Assigning a variable to itself
- **WHEN** `fun f() { var s = listOf(1); s = s }` is lowered
- **THEN** `s` is moved into a temporary before its old value is dropped, and the temporary is then moved into `s`; in the elaborated MIR that drop is removed, because `s` has moved

### Requirement: Scope Exits Are Located Where Control Leaves the Scope
The drops and storage ends that a braced block runs when control reaches its end MUST carry the span of the block's closing brace, and those that a `return`, `break` or `continue` runs MUST carry the span of that jump. Other scopes MUST keep their own span.

#### Scenario: Block-end drops at the closing brace
- **WHEN** `fun f(c: Bool) { if (c) { val s = "a" } }` is lowered, and `fun g(c: Bool) { while (c) { val s = "a"; if (c) break } }`
- **THEN** in `f` the drop and the storage end of `s` are at the `}` that closes the `if` branch, and in `g` the drop of `s` on the path of the `break` is at the `break`, and on the other path at the `}` that closes the loop body

### Requirement: Drops Are Elaborated After Borrow Checking
When a file passes the borrow checker, each drop of its MIR MUST be elaborated: removed where the value was moved on every path reaching it, kept where it holds a value on every path, and otherwise guarded by a drop flag: a `Bool` local without storage markers, found only in elaborated MIR, that is true exactly when the value is present. A drop flag MUST be set where its value is assigned and cleared where the value moves and where its storage starts or ends.

#### Scenario: A moved value is not dropped
- **WHEN** `fun take(s: List<Int>) {}` is declared and `fun f(s: List<Int>) { take(s) }` passes the borrow checker
- **THEN** the elaborated MIR of `f` calls `take` with a move of `s` and has no drop

#### Scenario: A conditionally moved value is dropped under a flag
- **WHEN** `fun take(s: List<Int>) {}` is declared and `fun f(c: Bool, s: List<Int>) { if (c) take(s) }` passes the borrow checker
- **THEN** the elaborated MIR of `f` has a drop flag for `s`, set on entry and cleared where `s` moves into `take`, and the drop of `s` before the return runs only when the flag is set

#### Scenario: Assigning over a possibly moved variable
- **WHEN** `fun take(s: List<Int>) {}` is declared and `fun f(c: Bool) { var s = listOf(1); if (c) take(s); s = listOf(1) }` passes the borrow checker
- **THEN** in the elaborated MIR the drop of the old value of `s` before the second list is written runs only when the flag of `s` is set, and the drop of `s` at the end of the block has no flag

#### Scenario: Reinitialization after a move drops nothing
- **WHEN** `fun take(s: List<Int>) {}` is declared and `fun f() { var s = listOf(1); take(s); s = listOf(1) }` passes the borrow checker
- **THEN** in the elaborated MIR the second assignment drops nothing, and `s` is dropped at the end of the block without a flag

#### Scenario: Deterministic scope exit cleanup
- **WHEN** `fun g() {}` is declared and a body of `fun f(c: Bool)` declares `val a = "a"`, then runs `if (c) { val b = "b" }`, then `g()`
- **THEN** in the elaborated MIR `b` is dropped at the end of the `if` branch, before `g` is called, and `a` after `g` returns, at the end of the body, each without a flag

#### Scenario: Drop of a declaration that a continue skipped
- **WHEN** `fun f(c: Bool, d: Bool) { do { val s = "a"; if (c) continue; val t = "b" } while (d) }` passes the borrow checker
- **THEN** in the elaborated MIR `s` is dropped without a flag on both edges of the condition, and the drop of `t` is guarded by a flag that the `continue` path leaves cleared

### Requirement: Temporaries Live Until the End of Their Scope
A temporary MUST be dropped at the end of the innermost enclosing statement, block tail or body value, or of the innermost part that is evaluated conditionally or repeatedly: a condition, a `when` pattern test, a `for` range, a branch of `if` or `when`, the right operand of `&&` or `||`, the fallback of `?:`, or the rest of a `?.` chain after its first test.

#### Scenario: Argument temporary dropped at the end of the statement
- **WHEN** `fun greet(n: &String): Int = 1` and `fun make(): String = "x"` are declared and a body runs `greet(make())` as a statement
- **THEN** the `String` returned by `make` is held in a temporary that `greet` borrows, and the temporary is dropped after `greet` returns, at the end of the statement

#### Scenario: Condition temporaries dropped before branching
- **WHEN** `fun check(s: &String): Bool = true`, `fun make(): String = "x"` and `fun g() {}` are declared and a body runs `if (check(make())) g()`
- **THEN** the temporary holding the result of `make` is dropped before the branch on the condition

#### Scenario: Branch temporaries dropped in their branch
- **WHEN** `fun greet(n: &String): Int = 1` and `fun make(): String = "x"` are declared and `fun f(c: Bool): Int = if (c) greet(make()) else 0` is lowered
- **THEN** the temporary holding the result of `make` is created and dropped in the `then` branch, and the `else` branch drops nothing

#### Scenario: Tail temporaries dropped before the block's locals
- **WHEN** `fun greet(n: &String): Int = 1` and `fun make(): String = "x"` are declared and `fun f(): Int { val s = "a"; greet(make()) }` is lowered
- **THEN** the temporary holding the result of `make` is dropped before `s` is dropped

### Requirement: Borrowed Branch Temporaries Live as Long as the Whole Value
A temporary whose written borrow is the value of a branch of `if` or `when`, of the fallback of `?:` or of a block tail, through any nesting of these, MUST belong to the scope of the whole expression whose value that borrow becomes, instead of the branch's: its storage MUST start before that expression is evaluated, and it MUST be dropped at the end of that scope, on the paths where it was created.

#### Scenario: A borrowed fallback temporary lives until the end of the statement
- **WHEN** `fun greet(n: &String): Int = 1` is declared and `fun f(n: String?): Int = greet(&n ?: &"anon")` is lowered
- **THEN** the storage of the temporary holding `"anon"` starts before the tag of `n` is read, the temporary is assigned only on the edge where `n` is `null`, and it is dropped after `greet` returns; in the elaborated MIR that drop is guarded by a drop flag

### Requirement: Borrowed Initializer Temporaries Live as Long as Their Binding
When the initializer of a `val` or `var` is a written borrow of a place rooted at a temporary, or an expression whose value is such a borrow in a branch of `if` or `when`, the fallback of `?:` or a block tail (the temporaries of the previous requirement), each such temporary MUST belong to the binding's block and be dropped just after the binding, instead of at the end of the declaration.

#### Scenario: Borrowed temporary in a val initializer
- **WHEN** `fun make(): String = "x"` and `fun greet(n: &String): Int = 1` are declared and `fun f(): Int { val r = &make(); return greet(r) }` is lowered
- **THEN** the temporary holding the result of `make` is still live when `greet` is called, and is dropped when the block ends

#### Scenario: Borrowed temporaries in the branches of a val initializer
- **WHEN** `fun make(): String = "x"` and `fun greet(n: &String): Int = 1` are declared and `fun f(c: Bool, s: String): Int { val r = if (c) &make() else &s; return greet(r) }` is lowered
- **THEN** the storage of the temporary holding the result of `make` starts before `c` is tested, it is assigned only in the `then` branch, and it is still live when `greet` is called and dropped when the block ends, under a drop flag in the elaborated MIR

### Requirement: Conditional Operators Become Branches
`if`, `&&`, `||` and `?:` MUST become branches that evaluate only the operands and branches their values need. `?:` MUST read the tag of its nullable operand and, when it is present, move or copy its payload out. A `?:` whose left operand is not nullable MUST evaluate only that operand, as its value, unless the operand's type is a type parameter: such an operand MUST be wrapped into a `T?` temporary, whose tag is then read as for a nullable operand.

#### Scenario: Logical and evaluates its right operand only when needed
- **WHEN** `fun g(): Bool = true` is declared and `fun f(a: Bool): Bool = a && g()` is lowered
- **THEN** the body branches on `a`, calls `g` only on the edge where `a` is true, and gives `false` on the other edge

#### Scenario: Elvis branches on the tag
- **WHEN** `fun f(n: List<Int>?): List<Int> = n ?: listOf(1)` is lowered
- **THEN** `n` is moved into a temporary whose discriminant is read; where it is present its payload is moved into the return place, and where it is `null` the list `listOf(1)` is

#### Scenario: Elvis on a non-nullable left side is the left side
- **WHEN** `fun g(): Int = 2` is declared and `fun f(a: Int): Int = a ?: g()` and `fun h(s: List<Int>): List<Int> = s ?: listOf(1)` are lowered
- **THEN** `a` is copied and `s` moved into the return place, no discriminant is read, and neither `g` nor the list `listOf(1)` is evaluated

#### Scenario: Elvis on a type parameter wraps its left side
- **WHEN** `fun <T> orElse(a: T, c: T): T = a ?: c` is lowered
- **THEN** `a` is wrapped into a temporary of type `T?` whose discriminant is read; where it is present its payload is moved into the return place, and where it is `null` `c` is

### Requirement: Safe Navigation Tests Each Payload
A `?.` chain MUST read the tag of each nullable it looks into, give `null` as soon as one is `null`, dropping the temporaries the chain created so far, and otherwise read the payload where it lives.

#### Scenario: Safe-navigation chain over a place
- **WHEN** `struct Team { val lead: User? }`, `struct User { val name: String }` and `fun User.greet(): Int = 1` are declared and `fun f(t: Team?): Int? = t?.lead?.greet()` is lowered
- **THEN** the tag of `t` and then the tag of the `lead` field of its payload are read, either `null` gives `null`, and `greet` is called with a shared receiver borrow of the payload of that `lead` field, whose result is wrapped as non-null

#### Scenario: A safe call on null evaluates no argument
- **WHEN** `struct User { val name: String }`, `fun next(): Int = 1` and `fun User.greet(n: Int): Int = n` are declared and `fun f(u: User?): Int? = u?.greet(next())` is lowered
- **THEN** `next` is called only on the edge where `u` is present

#### Scenario: A wrapped chain value is moved, not dropped
- **WHEN** `struct User { val name: String }` is declared and `fun f(u: User?): String? = u?.name?.clone()` is lowered
- **THEN** the result of `clone` is held in a temporary that is moved, wrapped, into the return place, and that temporary is dropped on neither path

### Requirement: When Branches Test Patterns in Order
A `when` MUST evaluate its subject once. A `when` without guards whose patterns are all variant patterns with only wildcard and binding sub-patterns, or `else`, MUST switch on the subject's discriminant; any other `when` MUST test its patterns in order, each constructor pattern by its tag and then its sub-patterns from left to right. When no pattern matches, an exhaustive `when` without `else` MUST reach an unreachable terminator.

#### Scenario: When over variants switches on the discriminant
- **WHEN** `enum Color { Red, Green }` is declared and `fun f(c: Color): Int = when (c) { Red -> 1; Green -> 2 }` is lowered
- **THEN** the discriminant of `c` is read once and switched on, `0` leading to the branch giving `1`, `1` to the branch giving `2`, and any other value to an unreachable terminator

#### Scenario: When patterns tested in order
- **WHEN** `fun f(x: Int): Int = when (x) { 0 -> 1; in 1..10 -> 2; else -> 3 }` is lowered
- **THEN** `x` is first compared with `0`, then tested against `1` and `10` only when it is not `0`, and the `else` branch is reached when both tests fail

#### Scenario: Payload bindings switch on the discriminant
- **WHEN** `enum Shape { Circle(Double), Rect(Double, Double) }` is declared and `fun f(s: Shape): Double = when (s) { Shape.Circle(val r) -> r; Shape.Rect(val w, _) -> w }` is lowered
- **THEN** the discriminant of `s` is switched on once; the block of variant 0 copies payload 0 of `Circle` into `r`, the block of variant 1 copies payload 0 of `Rect` into `w`, and any other value reaches an unreachable terminator

#### Scenario: Nested sub-patterns are tested in order
- **WHEN** `enum Box { Of(Int), Empty }` is declared and `fun f(b: Box): Int = when (b) { Box.Of(0) -> 1; Box.Of(val n) -> n; Box.Empty -> 2 }` is lowered
- **THEN** the discriminant of `b` is compared with `0`, then only on that edge its payload is compared with `0`; when either test fails the second pattern's discriminant test follows

### Requirement: Loops Become Cycles of Blocks
`while`, `do`/`while` and `for` MUST become cycles of blocks. A `for` loop over a range MUST evaluate its range once and step its variable from the start to the last element without overflowing; a `for` loop over a list walks it by index ("For Loops Over Lists Walk Them by Index"). `break` and `continue` MUST jump to their loop's exit or next iteration, dropping every scope they leave.

#### Scenario: For loop over a closed range
- **WHEN** `fun g(i: Int) {}` is declared and `fun f(n: Int) { for (i in 0..n) g(i) }` is lowered
- **THEN** the range is evaluated once into a local, the loop is skipped when the range is empty, and after each call of `g` the variable is compared with the last element before it is incremented

#### Scenario: Break drops the scopes it leaves
- **WHEN** `fun f(c: Bool, d: Bool) { while (c) { val s = "x"; if (d) break } }` is lowered
- **THEN** the path of the `break` drops `s` and then jumps to the block after the loop

#### Scenario: Continue in a do-while reaches the condition
- **WHEN** `fun next(): Int = 0` is declared and `fun f(c: Bool) { do { val s = "a"; if (c) continue; val x = next() } while (x > 0) }` is lowered
- **THEN** the path of the `continue` keeps `s`, marks `x` live without assigning it, and jumps to the condition, after which `x` and `s` end on both edges; reading the unassigned `x` there is a read of an uninitialized value, which the borrow checker rejects with `E5002` (see `ownership`)

#### Scenario: A loop's test branches to its exit first
- **WHEN** `fun f(c: Bool) { var n = 0; while (c) n += 1 }` is lowered
- **THEN** the loop's head switches on the negation of `c`, its zero target being the iteration and its other target the exit, so that the backend's branch has the exit as its first successor and lays each body out beside its head; a body of many loops then compiles in time linear in the loops (`compile_timing`'s `while-loops`)

### Requirement: Diverging Code Ends Its Block
Code after an expression of type `Nothing` (`return`, `throw`, `break`, `continue`, or a call returning `Nothing`) MUST NOT be lowered, and every block of a body MUST be reachable from its entry. A call whose callee returns `Nothing` MUST have no successor block.

#### Scenario: Code after return is not lowered
- **WHEN** `fun g() {}` is declared and `fun f() { return; g() }` is lowered
- **THEN** the body of `f` has no call of `g`

#### Scenario: Code after throw is not lowered
- **WHEN** `import /prism/core/exceptions`, `fun g() {}` and `fun f() { throw IllegalStateException("x"); g() }` are lowered
- **THEN** the MIR body of `f` has no call of `g`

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

### Requirement: Receivers Lead the Operands of Calls
The first operand of a call of an extension, of an extension property getter, or of `clone`, `length`, `get` or `unbox` MUST be the receiver, whose type the path or the built-in names. So MUST the first argument of an extension's or getter's body. No other call has one.

#### Scenario: An extension call names its receiver
- **WHEN** `lib/team.prism` declares `public struct Team { var lead: String }` and `public fun Team.captain(o: &String): &String = &lead`, and a file importing `/lib/team` declares `fun f(t: Team, s: String): Int { val c = t.captain(&s); return 1 }`
- **THEN** the MIR of `f` calls `lib/team::Team.captain`, whose path names the receiver type `Team`, with the receiver borrow of `t` first and the borrow of `s` second

#### Scenario: Output built-ins take no receiver
- **WHEN** `fun f(n: Int) { println(n); println() }` is lowered
- **THEN** the MIR of `f` calls `builtin println` with a copy of `n`, which is not a receiver, and then `builtin println` with no operand, and `prism dump-mir` prints both callees as `builtin println`

#### Scenario: String members are built-in calls
- **WHEN** `fun f(s: String, i: Int): Char = s[i]` and `fun g(s: &String): String = s.length.toString()` are lowered
- **THEN** the MIR of `f` calls `builtin get` with a shared receiver borrow of `s` and a copy of `i`, and no place of `f` has an index projection; the MIR of `g` calls `builtin length` with a receiver borrow of the referent of `s` into a temporary, then `prism/core::Int.toString` with a shared receiver borrow of that temporary

#### Scenario: Box built-ins are calls
- **WHEN** `fun f(n: Int): Int { val h = Heap(n); return h.unbox() }` is lowered
- **THEN** the MIR of `f` calls `builtin Heap<Int>` with the value of `n`, which is not a receiver, into `h`, then `builtin unbox` with a move of `h` as its receiver

### Requirement: Call Arguments Are Evaluated in Order
A call MUST evaluate its receiver first: a receiver that the call moves or copies (the receiver of a `consuming fun`, or a `Copy` receiver copied out of a reference) is moved or copied then, and a receiver that the call borrows has its place evaluated then and is borrowed after the written arguments. The written arguments MUST be evaluated in source order, then the omitted arguments in parameter order, and then the call made.

#### Scenario: A mutable receiver is borrowed after the arguments
- **WHEN** `struct Stack { var count: Int }`, `mut fun Stack.push(n: Int) {}` and `fun Stack.size(): Int = count` are declared and a body runs `var v = Stack(0); v.push(v.size())`
- **THEN** `size` is called before the mutable receiver borrow of `v` is taken, and `push` is called with that borrow and the result of `size`

#### Scenario: A consuming receiver is moved before the arguments
- **WHEN** `struct Stack { var count: Int }`, `struct Point : Copy { val x: Int }`, `consuming fun Stack.into(n: Int): Int = n`, `consuming fun Point.moved(n: Int): Point = this` and `fun next(): Int = 1` are declared, and `fun f(s: Stack): Int = s.into(next())` and `fun g(p: &Point): Point = p.moved(next())` are lowered
- **THEN** `s` is moved into a temporary, and the dereference of `p` copied into one, before `next` is called, and each call receives that temporary and the result of `next`

#### Scenario: Named arguments are evaluated as written
- **WHEN** `fun g(): Int = 1`, `fun h(): Int = 2` and `fun f(a: Int, b: Int = 2, c: Int = 3): Int = a` are declared and `fun k(): Int = f(c = g(), a = h())` is lowered
- **THEN** `g` is called before `h`, then the generator of `b`, and `f` is called with the results of `h`, the generator and `g`, in that order

### Requirement: Safe-Call Receivers Are Borrowed at Their Test
A borrowed receiver that a `?.` test reaches (the payload of a nullable) MUST be borrowed right after its test, before the written arguments, so that no argument can change the tested value while the receiver is reached through it.

#### Scenario: A safe-call receiver is borrowed after its test
- **WHEN** `struct Stack { var count: Int }`, `mut fun Stack.push(n: Int) {}` and `fun next(): Int = 1` are declared and `fun f(s: Stack?) { var t = s; t?.push(next()) }` is lowered
- **THEN** on the edge where `t` is present, the mutable receiver borrow of the payload of `t` is taken before `next` is called, and `push` is called with that borrow and the result of `next`

### Requirement: Operands Are Evaluated in Order
The operands of an operator, a range and a construction MUST be evaluated in source order, and the subject of a `when` once. An operand that reads a place which a later operand, or a later pattern of the `when`, may write MUST hold the value the place had when the operand was evaluated.

#### Scenario: An operand read before a later write
- **WHEN** `fun inc(r: &mut Int): Int { *r = r + 1; return r }` is declared and `fun f(): Int { var n = 1; return n + inc(&mut n) }` is lowered, or `struct Pair { val a: Int; val b: Int }` is declared and `fun g(): Pair { var n = 1; return Pair(n, inc(&mut n)) }`, or `fun k(): Int { var n = 0; return when (n) { inc(&mut n) -> 1; else -> 2 } }`
- **THEN** `n` is copied into a temporary before `inc` is called, and the sum, the construction or the comparison reads that temporary

### Requirement: Default Values Are Generator Bodies
Each parameter's default value MUST be lowered to its own body, which returns the parameter's value and takes shared borrows of those of the context, the receiver and the earlier arguments that the default may read: a parameter or the context named in it, the receiver and the context when it names `this` or anything else, or all for a block, closure, `when` or jump, or a type that may hold a borrow. A call omitting the argument MUST call the generator with borrows of the same arguments.

#### Scenario: Default reading an earlier parameter
- **WHEN** `fun f(a: Int, b: Int = a + 1): Int = b` is declared and `fun g(): Int = f(1)` is lowered
- **THEN** the generator of `b` takes a `&Int` and returns its dereference plus `1`, and `g` holds `1` in a temporary, calls the generator with a shared borrow of it, and calls `f` with both values

#### Scenario: A constant default borrows nothing
- **WHEN** `fun f(a: Int, b: Int = 2, c: Int = b): Int = a + c` is declared and `fun g(): Int = f(1)` is lowered
- **THEN** the generator of `b` takes no argument, the generator of `c` takes only a `&Int`, a borrow of `b`'s value, and `g` passes `1` to `f` as a constant

### Requirement: Borrowed Default Temporaries Live in the Caller
The generator of a parameter of reference type MUST also take a mutable borrow of a slot of the referent's nullable type, `null` on entry, created by the caller and dropped at the end of the caller's statement. A default that borrows a temporary MUST store the temporary in the slot and return a borrow of it there.

#### Scenario: Default borrowing a temporary
- **WHEN** `fun greet(n: &String = "anon"): Int = 1` is declared and `fun f(): Int = greet()` is lowered
- **THEN** the generator of `n` stores `"anon"` in its slot and returns a borrow of the slot's payload, and `f` creates a `null` slot of type `String?`, passes a mutable borrow of it to the generator, calls `greet` with the result, and drops the slot afterwards

### Requirement: Optional Mutable Borrows Are Reborrowed
Where a `(&mut T)?` place is lent as a `(&T)?`, the MIR MUST read its tag and pass `null`, or a shared borrow of the dereferenced payload wrapped as non-null, without moving the place.

#### Scenario: Lending an optional mutable borrow twice
- **WHEN** `struct User { var name: String }` and `fun show(n: (&User)?): Int = 1` are declared and `fun f(m: (&mut User)?) { show(m); show(m) }` is lowered
- **THEN** before each call the tag of `m` is read, and `show` receives either `null` or a wrapped shared argument borrow of the dereference of `m`'s payload; `m` is never moved

### Requirement: Optional Mutable Borrows Are Reborrowed as Mutable
Where a `(&mut T)?` place is lent as a `(&mut T)?`, the MIR MUST read its tag and pass `null`, or a mutable borrow of the dereferenced payload wrapped as non-null, without moving the place.

#### Scenario: Lending an optional mutable borrow as mutable twice
- **WHEN** `struct User { var name: String }` and `fun edit(n: (&mut User)?) {}` are declared and `fun f(m: (&mut User)?) { edit(m); edit(m) }` is lowered
- **THEN** before each call the tag of `m` is read, and `edit` receives either `null` or a wrapped mutable argument borrow of the dereference of `m`'s payload; `m` is never moved

### Requirement: Closures Are Separate Bodies
Each closure MUST be lowered to its own body with a capture local per captured path, of the path's type, after its arguments, which a use of the path or of a place within it reads. The enclosing body MUST build the closure value from the paths in capture order: a move or copy of each owned one, the place of each other one. MIR as lowered MUST record no capture mode; elaborated MIR MUST record one per capture local, shared, mutable or owned, as the borrow checker infers it (see `references`).

#### Scenario: Captured bindings
- **WHEN** `fun run(f: () -> Int): Int = f()` is declared and `fun g(a: Int, b: Int): Int = run { b + a + b }` is lowered
- **THEN** the closure's body has the capture locals `b` and `a` and adds them, and the body of `g` builds the closure value from its arguments `b` and `a` and passes it to `run`

#### Scenario: Capture modes in elaborated MIR
- **WHEN** `struct User { var name: String }` and `fun run(f: () -> Int): Int = f()` are declared and `fun f(n: Int) { var u = User("a"); run { u.name = "z"; n } }` passes the borrow checker
- **THEN** the elaborated MIR of `f` builds the closure value from a mutable borrow of `u.name` and a shared borrow of `n`, while the MIR as lowered records no mode

#### Scenario: Mixed capture modes in elaborated MIR
- **WHEN** `fun greet(s: &List<Int>): Int = 1` is declared and `fun f(): Int { var count = 0; var h: () -> Int = { 0 }; if (count == 0) { val s = listOf(1); h = { count += 1; greet(s) } }; h(); return count }` passes the borrow checker
- **THEN** the elaborated MIR of `f` builds the closure `{ count += 1; greet(s) }` from a mutable borrow of `count` and a move of `s`, and its body records the modes mutable and owned

#### Scenario: Captured paths are capture locals
- **WHEN** `struct P { var x: Int, var y: Int }` and `fun run(f: () -> Int): Int = f()` are declared and `fun f(): Int { var p = P(1, 2); return run { p.x += 1; p.x + p.y } }` passes the borrow checker
- **THEN** the closure's body has the capture locals `p.x` and `p.y`, each of type `Int`, and the elaborated MIR of `f` builds the closure value from a mutable borrow of the place `p.x` and a shared borrow of the place `p.y`

### Requirement: Comparisons Borrow Non-Copy Operands
`==` and `!=` over a type that is not `Copy` MUST compare shared borrows of their operands, nullable operands as optional borrows, without moving or copying them. Any other operator over a type that is not `Copy` (string concatenation) MUST likewise read shared borrows of its operands. A comparison with `null` MUST read the tag.

#### Scenario: String equality borrows its operands
- **WHEN** `fun f(s: String): Bool = s == "a"` is lowered
- **THEN** the comparison is between a shared borrow of `s` and a shared borrow of a temporary holding `"a"`, and `s` is not moved

#### Scenario: Comparing a value with a nullable one
- **WHEN** `fun f(a: String, b: String?): Bool = a == b` is lowered, or `fun g(x: String?, y: String): Int = when (x) { y -> 1; else -> 2 }`
- **THEN** the nullable operand is viewed through a test of its tag as an optional shared borrow, the other is borrowed where it lives and wrapped as non-null without a tag test, and neither is moved

#### Scenario: String concatenation borrows its operands
- **WHEN** `fun f(a: String, b: String): String = a + b` is lowered
- **THEN** the return place is assigned the sum of a shared borrow of `a` and a shared borrow of `b`, and neither is moved

#### Scenario: Comparison with null reads the tag
- **WHEN** `fun f(s: String?): Bool = s == null` is lowered
- **THEN** the discriminant of `s` is read and compared with the discriminant of `null`

### Requirement: MIR Is Well Formed
The MIR of a file without type errors MUST satisfy these invariants: every block ends in a terminator and is reachable, used locals are declared, an assignment's value has its place's type except for an explicit subtyping conversion, projections and call operands are well typed, no operand moves through a dereference or out of a capture local, only values needing a drop are dropped, used locals are storage-live, and a destructuring moves a whole local into one local per non-`Copy` part.

#### Scenario: Error-free MIR
- **WHEN** a file typechecks successfully
- **THEN** its MIR satisfies every structural invariant, and so does its elaborated MIR when it passes the borrow checker

### Requirement: MIR Text Dump
`prism dump-mir <file.prism>` MUST print the MIR of the file, checked against its direct imports' ABIs, as deterministic text: each body with its locals and its blocks, one statement or terminator per line with its line and column. With type errors it MUST report them, print no MIR, and exit with a failure status. `prism dump-mir --elaborated <file.prism>` MUST print the elaborated MIR instead, and with borrow-checker errors MUST report them, print no MIR, and exit with a failure status.

#### Scenario: Dumping a file
- **WHEN** `prism dump-mir main.prism` runs twice on a file that typechecks successfully
- **THEN** it prints the same text both times and exits with status 0

#### Scenario: Dumping a file with type errors
- **WHEN** `prism dump-mir main.prism` runs on `fun f(): Int = nope + 1`
- **THEN** it reports `E4001`, prints no MIR, and exits with a failure status

#### Scenario: Dumping elaborated MIR
- **WHEN** `fun take(s: String) {}` is declared and `prism dump-mir --elaborated main.prism` runs on a file holding `fun f(s: String) { take(s) }`, and then on one holding `fun g(s: String) { take(s); take(s) }`
- **THEN** the first prints the elaborated MIR, marked as elaborated, and exits with status 0; the second reports `E5001`, prints no MIR and exits with a failure status, while `prism dump-mir main.prism` still prints its MIR as lowered

### Requirement: Generic Bodies Are Lowered Once
A generic declaration's body, and its default values and closures, MUST be lowered once, recording the declaration's type parameters, with locals typed by them. A call of a generic callee MUST record its type arguments and the callee's declared parameter types. A value of a type parameter that is not `Copy` MUST be dropped like any value that needs a drop, and one bounded by `Copy` MUST NOT be dropped.

#### Scenario: Dropping a type-parameter value
- **WHEN** `fun <T> discard(x: T) {}` and `fun <T : Copy> keep(x: T): Int = 1` are lowered
- **THEN** the body of `discard` records the type parameter `T` and drops its argument when it returns, and the body of `keep` has no drop

#### Scenario: A call with type arguments
- **WHEN** `fun <T> id(x: T): T = x` is declared and `fun f(s: List<Int>): List<Int> = id(s)` is lowered
- **THEN** the MIR of `f` calls `main::id` with the type argument `List<Int>`, the declared parameter type `T` and a move of `s`, and `prism dump-mir` prints the callee as `main::id<List<Int>>`

#### Scenario: A default value of a generic function
- **WHEN** `fun <T : Copy> f(x: T, y: T = x): T = y` is declared and `fun g(): Int = f(1)` is lowered
- **THEN** the generator of `y` records the type parameter `T : Copy`, and the MIR of `g` calls it with the type argument `Int`, which `prism dump-mir` prints as `default main::f<Int> y`

#### Scenario: Elaborated drops of a generic body
- **WHEN** `fun <T> pass(x: T): T = x` and `fun <T> pick(a: T, b: T, c: Bool): T = if (c) a else b` are lowered and elaborated
- **THEN** `pass` drops nothing, since `x` is moved into the return place, and `pick` drops the argument it did not return, under a drop flag or on each branch

### Requirement: Compound Assignments Read Then Write Their Target
A compound assignment MUST evaluate its target's place once, then read the place's current value (a copy for a `Copy` type, a shared operator borrow otherwise), then evaluate the value, then apply the operator. A `Copy` result MUST be written to the place directly; any other result MUST be computed into a temporary, after which the old value is dropped and the temporary moved in. Both the read and the write MUST be at the target's span.

#### Scenario: Compound assignment of an integer local
- **WHEN** `fun f(): Int { var n = 1; n += 2; return n }` is lowered
- **THEN** `n` is assigned the sum of a copy of `n` and the constant `2`, with no temporary, at the span of `n`

#### Scenario: The target is read before the value is evaluated
- **WHEN** `fun inc(r: &mut Int): Int { *r += 1; return r }` is declared and `fun f(): Int { var n = 1; n += inc(&mut n); return n }` is lowered
- **THEN** `n` is copied into a temporary before `inc` is called, and `n` is then assigned the sum of that temporary and the call's result

#### Scenario: The target's place is evaluated once
- **WHEN** `fun pick(a: &mut Int, b: &mut Int): &mut Int = a` is declared and `fun f() { var a = 1; var b = 2; *pick(&mut a, &mut b) += 1 }` is lowered
- **THEN** `pick` is called once, and the dereference of its result is both read and written

#### Scenario: String compound assignment drops the old value
- **WHEN** `fun f(t: String): String { var s = "a"; s += t; return s }` is lowered
- **THEN** a temporary is assigned the sum of a shared operator borrow of `s` and a shared operator borrow of `t`, then `s` is dropped and assigned a move of the temporary, and `t` is not moved

### Requirement: Compound Assignment Targets Are Pinned Before a Re-pointing Value
When the value of a compound assignment may re-point a reference that its target is reached through, because it assigns or mutably borrows the binding or field holding that reference, the target's place MUST first be pinned by a mutable borrow of the referent of its last dereference, and then read and written through that borrow.

#### Scenario: The target's reference is read before the value re-points it
- **WHEN** `fun f(): Int { var a = 1; var b = 10; var r = &mut a; *r += if (b > 0) { r = &mut b; 1 } else 0; return a }` is lowered
- **THEN** a mutable borrow of the referent of `r` is taken before the value is evaluated, and the sum is written through that borrow rather than through `r`, so it is `a` that is incremented

### Requirement: Variant Payloads Are Places
Payload `i` of variant `v` of an enum place MUST be a place of its own, of the payload's type with the enum's type arguments substituted, which a pattern reads, copies or borrows in place. `prism dump-mir` MUST print it as `(place as Variant).i`.

#### Scenario: Borrowing a payload
- **WHEN** `enum Msg { Text(String), Empty }` and `fun len(s: &String): Int = 1` are declared and `fun f(m: &Msg): Int = when (m) { Msg.Text(val s) -> len(s); Msg.Empty -> 0 }` is lowered
- **THEN** in the block of variant 0, `s` is assigned a shared borrow of payload 0 of `Text` of the referent of `m`, printed `&((*_1) as Text).0`, and `m` is not moved

### Requirement: Taking a Value Apart Moves It Into Its Parts
Where a pattern takes its subject apart, MIR MUST move the whole subject local in one destructuring statement into one local per non-`Copy` part of the matched variant or struct: the part's binding, or a temporary of the branch when the part is not bound. A non-whole subject (a nullable's payload) MUST first be moved into a temporary. `Copy` parts MUST be copied before it.

#### Scenario: Destructuring with an unbound part
- **WHEN** `enum Pair { Of(String, String, Int) }` is declared and `fun f(p: Pair): String = when (p) { Pair.Of(val a, _, val n) -> a }` is lowered
- **THEN** in the branch, `n` is copied from payload 2 of `Of`, then one destructuring statement moves `p` into `a` (payload 0) and a temporary (payload 1); the temporary is dropped where the branch ends, and the elaborated MIR drops `p` nowhere

#### Scenario: Nested take-apart
- **WHEN** `struct User { val name: String, val bio: String }` and `enum Event { Joined(User), Left }` are declared and `fun f(e: Event): String = when (e) { Event.Joined(User(val name, _)) -> name; Event.Left -> "" }` is lowered
- **THEN** `e` is destructured into a temporary holding its `User`, which is destructured into `name` and a temporary for `bio`

### Requirement: Bindings Are Made After the Tests and the Guard
A branch MUST make its copying and borrowing bindings after its pattern's tests succeed and before its guard. Its moving bindings MUST be made only once the guard is true. While the guard runs, a moving binding MUST read its part in place, and a shared borrow of the subject (origin `guard`) MUST be held from before the guard until the subject is taken apart. A guard MUST be lowered once per pattern of its branch, and a false guard MUST continue with the next pattern.

#### Scenario: A guard reads a moving binding in place
- **WHEN** `enum Msg { Text(String), Empty }` and `fun short(s: &String): Bool = true` are declared and `fun f(m: Msg): String = when (m) { Msg.Text(val s) if short(s) -> s; else -> "long" }` is lowered
- **THEN** `m` is borrowed with origin `guard` before the guard, which calls `short` with a shared borrow of payload 0 of `Text` of `m`; on its `true` edge that borrow is read and `m` is destructured into `s`, and on its `false` edge control reaches the `else` branch with `m` whole

### Requirement: Destructuring Declarations Lower Like Patterns
A destructuring declaration MUST evaluate its value once, as a place when it is one and otherwise into a temporary, then bind its entries as an irrefutable struct pattern would, its bindings and the temporaries of unbound non-`Copy` fields being locals of the enclosing block.

#### Scenario: Destructuring a parameter
- **WHEN** `struct User { val name: String, val email: String, val id: Int }` is declared and `fun f(u: User): Int { val (id, name) = u; return id }` is lowered
- **THEN** `id` is copied from field `id` of `u`, then `u` is destructured into `name` and a temporary for `email`, both dropped where the body's block ends, and `u` is not dropped

### Requirement: A Box's Contents Are Its Dereference
The contents of a `Heap<T>` place MUST be the place's dereference. Reading, borrowing and writing the contents MUST use that place, and writing it MUST drop the old contents first, as any assignment does. No operand MUST move out of it: contents MUST leave a box only through a call of the built-in `unbox`, which moves the whole box.

#### Scenario: Writing a box's contents drops the old contents
- **WHEN** `fun f(h: Heap<String>) { var m = h; *m = "b" }` is lowered
- **THEN** the dereference of `m` is dropped and then assigned the string `"b"`, and `m` is dropped where its scope ends

#### Scenario: Unboxing moves the whole box
- **WHEN** `fun f(h: Heap<String>): String = h.unbox()` is lowered
- **THEN** the MIR of `f` calls `builtin unbox` with a move of `h`, and the elaborated MIR drops `h` nowhere

### Requirement: Taking Apart Through a Box Unboxes It
Where a pattern takes its subject apart through a box, MIR MUST move the box part into a temporary as for any nested part, call the built-in `unbox` on it into a second temporary, and destructure that temporary.

#### Scenario: Destructuring through a box
- **WHEN** `enum Doc { Text(String), Wrapped(Heap<Doc>) }` is declared and `fun f(d: Doc): String = when (d) { Doc.Wrapped(Doc.Text(val s)) -> s; else -> "" }` is lowered
- **THEN** in the first branch, `d` is destructured into a temporary holding its `Heap<Doc>`, which is moved into a call of `builtin unbox` whose result is destructured into `s`

### Requirement: Templates Build One String
A template MUST be lowered to one template rvalue assigned to a `String` place, holding its parts in source order: each text run as a constant text, each `String` part as a shared borrow of its place with the `operator` origin (as for the operands of `+`), and each scalar part as an operand of its type. The lowering MUST NOT call `toString()` for scalar parts nor concatenate. `prism dump-mir` MUST print the rvalue as `template(...)`, with text parts as quoted strings and value parts as operands.

#### Scenario: A template is one rvalue
- **WHEN** `fun f(n: Int, s: &String): String = "$n: $s"` is lowered
- **THEN** the MIR of `f` takes an `operator` borrow of the referent of `s` into a temporary and assigns its result a template over a copy of `n`, the text `": "` and a move of that temporary, printed as `template(copy _1, ": ", move _3)` when `_3` is the temporary, with no call

### Requirement: Template Parts Are Evaluated in Order
The parts of a template MUST be evaluated left to right: a scalar part that a later part may write MUST first be copied to a temporary, as for the operands of a call. A `toString()` call that gives a part its text form MUST be a call before the rvalue, writing a temporary that is dropped at the end of the statement.

#### Scenario: A later part writing a scalar part
- **WHEN** `fun bump(r: &mut Int): Int { *r = r + 1; return r }` and `fun f(): String { var n = 1; return "$n ${bump(&mut n)}" }` are lowered
- **THEN** the MIR of `f` copies `n` to a temporary before the call of `bump`, and the template reads that temporary, then the result of the call

#### Scenario: A toString part is called before the template
- **WHEN** `struct Point : Copy { val x: Int }`, `fun Point.toString(): String = "p"` and `fun f(p: Point): String = "at $p"` are lowered
- **THEN** the MIR of `f` calls `Point.toString` into a temporary, assigns the template over the text `at ` and a borrow of that temporary, and drops the temporary after the template

### Requirement: Instances Are Substituted Bodies
An instance of a generic body MUST be its elaborated MIR with the instance's type arguments substituted for the body's type parameters in every local, aggregate, constant and call type argument, while each call keeps its callee's declared parameter types. The instance MUST record its type arguments and no type parameter. A drop of a value whose substituted type no longer needs a drop MUST become a jump to its target. The instance MUST be well-formed elaborated MIR.

#### Scenario: Instances of a generic function
- **WHEN** `fun <T> discard(x: T) {}` is declared and `fun main() { discard(1); discard("a") }` runs through `prism dump-mir --instances main.prism`
- **THEN** it prints the bodies `main::discard<Int>`, whose argument `_1` is an `Int` and which drops nothing, and `main::discard<String>`, whose argument is a `String` that it drops when it returns

#### Scenario: A call inside an instance names its instance
- **WHEN** `fun <T> id(x: T): T = x` and `fun <T> twice(x: T): T = id(id(x))` are declared and `fun main() { println(twice(1)) }` runs through `prism dump-mir --instances main.prism`
- **THEN** the body `main::twice<Int>` calls `main::id<Int>` twice, each call keeping the declared parameter type `T`, and `main::id<Int>` is printed too

### Requirement: Nullable Arguments Flatten Instances
In an instance where a type parameter `T` has a nullable argument, `T?` is that argument (the `generics` spec), so wrapping a value of type `T` into a `T?` MUST be the value itself, and the payload of a place of type `T?` MUST be the place itself. A tag read from a `T?` MUST read the argument's own tag.

#### Scenario: Wrapping and unwrapping a nullable argument
- **WHEN** `fun <T> wrap(a: T): T? = a` and `fun <T> first(a: T?, c: T): T = a ?: c` are declared and `fun main() { println(wrap<Int?>(null) ?: 0); println(first<Int?>(null, 5) ?: 0) }` runs through `prism dump-mir --instances main.prism`
- **THEN** `main::wrap<Int?>` moves `_1` into the return place without a wrap, and `main::first<Int?>` reads the discriminant of its `Int?` temporary and, where it is present, moves the temporary itself into the return place, with no payload projection

### Requirement: Instance MIR Dump
`prism dump-mir --instances <file.prism>` MUST print, as deterministic text, the elaborated MIR of every instance that the program whose entry is the file needs, in order of their symbols, each headed by the generic's path followed by its type arguments. When any file of the program has errors, it MUST report them, print no MIR and exit with a failure status.

#### Scenario: Dumping the instances of a program
- **WHEN** `lib/box.prism` declares `public fun <T> keep(x: T): T = x`, and `app/main.prism` imports `/lib/box` and declares `fun main() { println(keep(1)); println(keep(true)) }`
- **THEN** `prism dump-mir --instances app/main.prism` prints the bodies `fun lib/box::keep<Boolean>(_1: Boolean): Boolean` and then `fun lib/box::keep<Int>(_1: Int): Int`, the same text on every run, and exits with status 0

#### Scenario: Dumping an instance that reads another file's class
- **WHEN** `lib/holder.prism` declares `public class Holder(public var zeta: String, public val alpha: Int)` with a private property and `public var middle: Long`, `lib/show.prism` imports it and declares `public fun <T> show(holder: Holder, extra: T): String` reading and writing `zeta`, `alpha` and `middle`, and `app/main.prism` calls `show(h, h)` and `show(h, 1)` on a `Holder`
- **THEN** `prism dump-mir --instances app/main.prism` prints both instances, each reading and writing the properties `show.prism` names, as `prism run` runs them: an instance's body indexes a class's properties as its generic's file sees them, whichever files its type arguments reach

### Requirement: Function Names and Variant Constructors as Values Are Adapter Closures
A top-level function or a variant constructor read as a value MUST be lowered as a closure without captures, the next closure of the enclosing body. Its arguments MUST have the parameter types of the value's function type, and its body MUST call the function, or build the variant, with each argument converted to the declared parameter type, returning the result converted to the value's result type. MIR MUST hold no other function value.

#### Scenario: A function passed as a value
- **WHEN** `fun double(n: Int): Int = n * 2` and `fun apply(f: (Int) -> Int): Int = f(1)` are declared and `fun main() { println(apply(double)) }` is lowered
- **THEN** the body of `main` builds the closure value `main::main#closure0` with no captures and passes it to `apply`, and the body `main::main#closure0` takes an `Int` argument and returns the result of calling `main::double` with it

#### Scenario: An adapter converts its arguments
- **WHEN** `fun show(n: Int?) {}` and `fun each(f: (Int) -> Unit) { f(1) }` are declared and `fun main() { each(show) }` is lowered
- **THEN** the adapter body takes an `Int` argument, wraps it as an `Int?` and calls `main::show` with the wrapped value

#### Scenario: A variant constructor passed as a value
- **WHEN** `enum Shape { Circle(Int), Dot }` and `fun build(f: (Int) -> Shape): Shape = f(3)` are declared and `fun main() { val s = build(Shape.Circle) }` is lowered
- **THEN** the adapter body takes an `Int` argument and assigns the return place the variant `Circle` of `main::Shape` built from it

### Requirement: Instances Carry Their Closures
An instance of a generic body MUST include every closure lowered inside that body, nested ones included, each instantiated with the instance's type arguments and built by the instance from those instantiated bodies.

#### Scenario: A closure inside a generic body
- **WHEN** `fun run(g: () -> Int): Int = g()` and `fun <T : Copy> count(x: T, f: (T) -> Int): Int = run { f(x) + 1 }` are declared and `fun main() { println(count(2) { n -> n * 10 }) }` runs through `prism dump-mir --instances main.prism`
- **THEN** it prints the body `main::count<Int>`, which builds the closure value `main::count<Int>#closure0` from its arguments `f` and `x`, and the body `main::count<Int>#closure0`, which has the capture locals `f` of type `(Int) -> Int` and `x` of type `Int`

### Requirement: Owned Captures Are Operands of the Closure Value
A closure value MUST be built from a move of each non-`Copy` capture it owns and a copy of each `Copy` capture it owns, a copied path read from its place, as the typed tree records them, already in MIR as lowered, and, in elaborated MIR, a borrow of each capture it borrows, in capture order. The enclosing body MUST NOT drop a binding a closure moved, and `prism dump-mir` MUST print owned captures as operands (`[move _1, copy _2, _3]` as lowered, `[move _1, copy _2, &_3]` elaborated).

#### Scenario: Owned captures in elaborated MIR
- **WHEN** `fun greet(s: &List<Int>): Int = 1` is declared and `fun f(s: List<Int>, n: Int): () -> Int = { greet(s) + n }` passes the borrow checker
- **THEN** the MIR of `f`, as lowered and elaborated, builds the closure value from a move of `s` and a copy of `n`, and the elaborated MIR has no drop of `s`

#### Scenario: Copied paths in MIR
- **WHEN** `struct Todo { val id: Int, val title: String }` is declared and `prism dump-mir` runs on `fun f(t: &Todo): () -> Int = { t.id }` and `fun g(u: Todo): () -> Int = { u.id }`
- **THEN** it prints the closure value of `f` as built from `[copy (*_1).id]` and that of `g` from `[copy _1.id]`, and the body of `g` still drops `u`

### Requirement: Context Arguments Lead the Operands of Calls
A call of a function with a context parameter MUST pass the context argument as its first operand, before the receiver and the other arguments. A lambda with a receiver MUST lower like any closure, its receiver being its first parameter.

#### Scenario: A context call and a receiver lambda in MIR
- **WHEN** `struct Modifier : Copy { val fraction: Double }`, `struct RowScope : Copy {}`, `fun row(f: RowScope.() -> Modifier): Modifier = f(RowScope())` and `context(scope: RowScope) fun Modifier.weight(w: Double): Modifier = Modifier(w)` are declared and `prism dump-mir` runs on a file adding `fun g(): Modifier = row { Modifier(0.0).weight(1.0) }`
- **THEN** the closure's body is a separate body whose first parameter is `this` of type `&RowScope`, and its call of `main::Modifier.weight#context(RowScope)` passes a shared borrow of `*this` first, then a shared borrow of the `Modifier` temporary, then `1.0`

### Requirement: Composable Bodies Mark Their Regions
The lowered MIR of a composable function or closure MUST hold a group start marker where each region of compose, "Conditional and Repeated Composable Code Runs in Its Own Groups", begins, and a group end marker on every path that leaves it, falling through or by `return`, `break` or `continue`. Each marker MUST name its region, its parent region and its construct, and a loop's region MUST record whether a `continue` targets it. Markers MUST NOT read, write, move or drop anything.

#### Scenario: A branch with a composable call is marked
- **WHEN** `compose fun A() {}`, `fun log() {}` and `compose fun V(on: Bool) { if (on) { A() }; if (on) { log() } }` are lowered
- **THEN** `prism dump-mir` shows a group start at the beginning of the first `if`'s branch and a group end where it joins, and no marker for the second `if`

#### Scenario: A return leaves a loop's region
- **WHEN** `compose fun A() {}` and `compose fun F(n: Int) { while (true) { A(); if (n > 0) { return } } }` are lowered
- **THEN** the loop's region starts before its first iteration, and the path of the `return` ends it before returning

#### Scenario: A continue marks its loop
- **WHEN** `compose fun A() {}` and `compose fun F(n: Int) { for (i in 0..n) { if (i == 1) { continue }; A() } }` are lowered
- **THEN** `prism dump-mir` shows the loop's group start as `loop 0, continued`

### Requirement: Composed MIR
After borrow checking, the MIR of every file MUST be composed. A composable body MUST take the composer and its change words as `Long` arguments after its declared ones, start its body group first and end it before every return, and every composable call MUST pass the caller's composer and change words for the callee. Composed MIR MUST hold no region marker and MUST be well formed.

#### Scenario: Composer passed to composable calls
- **WHEN** `compose fun Label(n: Int) {}` and `compose fun Screen() { Label(1) }` are compiled
- **THEN** `prism dump-mir --composed` shows the call of `Label` passing `Screen`'s composer and a change word marking its argument static

#### Scenario: A composable lambda takes the composer
- **WHEN** `compose fun Column(content: compose () -> Unit) { content() }` and `compose fun Screen() { Column { } }` are composed
- **THEN** the body `main::Screen#closure0` takes a composer and a change word, and `Column`'s call of `content` passes them

### Requirement: The Current Composer Is the Body's Composer Argument
In composed MIR, a call of `currentComposer()` MUST be an assignment of a copy of the body's `$composer` argument, with no call and no group.

#### Scenario: The composer read in a composable
- **WHEN** `prism dump-mir --composed` runs on `compose fun C(): Int = currentComposer()` with `import /prism/compose/runtime`
- **THEN** the body of `main::C` assigns a copy of `$composer` to its return place, and calls no composer operation for it

### Requirement: Bodies With Explicit Groups Start No Group
In composed MIR, the body of a composable annotated `@ExplicitGroupsComposable` MUST still take the composer and change words of every composable, and MUST start and end no group, keep no parameter, test no skipping and have no restart closure. Its composable calls MUST pass its composer and the change words it derives as in any composable body.

#### Scenario: A node function's body
- **WHEN** `prism dump-mir --composed` runs on a library test module `/prism/compose/test` that declares `@ExplicitGroupsComposable compose fun L(kind: Int, update: (Int) -> Unit) { update(kind) }`
- **THEN** the body of `L` takes `$composer` and one change word, calls the update closure, and calls no `composer start_group`, `composer start_restart_group` or `composer end_group`, and the dump has no `L#restart` body

### Requirement: Library Composables Are Called Like Any Function
Calls of `composition`, `setContent`, `recompose`, `dump`, `invalidate`, `currentRecomposeScope`, `SideEffect`, `Node`, `LeafNode` and `runApp` MUST lower as calls of their declarations, composable ones with the caller's composer and change words, and no body MUST get a root content adapter.

#### Scenario: A composition started in MIR
- **WHEN** `compose fun Hello() {}` and `fun main() { val c = composition { Hello() } }` are composed
- **THEN** `prism dump-mir --composed` shows `main` calling `prism/compose/runtime::composition` with the content lambda, moved, and no `main::main#root-content` body

#### Scenario: A toolkit composable calls its node function
- **WHEN** `prism dump-mir --composed` runs on a library test module `/prism/compose/test`, of the package `prism.compose`, that imports `ui` and declares `compose fun T(text: &String) { LeafNode(4) { node -> } }`
- **THEN** the body of `T` calls `prism/compose/ui::LeafNode` with `const 4`, the update closure, its composer and a change word, inside its own body group, and starts no node group itself

### Requirement: Skippable Bodies Keep, Compare and Skip
A skippable body MUST keep each argument in a slot of its restart group (a reference as its address, in a slot of its reference type), compare it when its bits are uncertain, test whether it may skip, and on skipping drop what it owns and go to its group's end. It MUST end its restart group with its restart closure, `<symbol>#restart`, which captures nothing, reads the kept arguments and calls the composable with the force bit.

#### Scenario: A skippable body and its restart closure
- **WHEN** `compose fun Badge(n: Int) { println(n) }` is composed
- **THEN** `prism dump-mir --composed` shows `main::Badge` compare its argument with its kept slot of type `Int`, a skip path that ends its restart group, and the body `main::Badge#restart`, without captures, which reads kept slot 0 as an `Int` and calls `main::Badge` with it and the force bit

#### Scenario: A skippable body keeping a borrow
- **WHEN** `compose fun Show(s: &String) { println(s) }` is composed
- **THEN** `prism dump-mir --composed` shows `main::Show` keep `s` in a slot of type `&String` and compare its address when its bits are uncertain, with no version argument and no replaceable path, and the body `main::Show#restart` read kept slot 0 as a `&String` and call `main::Show` with it and the force bit

### Requirement: Composed MIR Dump
`prism dump-mir --composed <file.prism>` MUST print the composed MIR of the file as deterministic text, its composable bodies marked composed and the skippable ones marked skippable, each group key as 16 hexadecimal digits followed by its construct. With errors of any stage up to borrow checking it MUST report them and print no MIR.

#### Scenario: Dumping composed MIR
- **WHEN** `prism dump-mir --composed main.prism` runs twice on a file declaring `compose fun Label(n: Int) {}`
- **THEN** it prints the same text both times, with `main::Label` marked composed and skippable, and exits with status 0

### Requirement: Generic Composables Are Composed Once
A generic composable MUST be composed once, in its polymorphic MIR, and its record MUST hold the composed bodies, its restart closure included. Its instances MUST substitute the composed MIR, with the slot types of its kept and remembered values substituted too.

#### Scenario: Instances of a generic composable
- **WHEN** `compose fun <T : Copy> Show(x: T) { }` is declared and `fun main() { val c = composition { Show(1); Show(true) } }` runs through `prism dump-mir --instances main.prism`
- **THEN** it prints `main::Show<Boolean>` and `main::Show<Int>`, each keeping its argument in a slot of its own type argument, each with its restart closure

### Requirement: Composed MIR Marks Remember Windows and Side Effects
In composed MIR, the calculation of a `remember` that misses its slot MUST run between a `begin_remember` and an `end_remember` composer operation, the end after the result's slot is written, and `remember` of a non-`Copy` type MUST give a shared reference to the slot's value. A call of `SideEffect` MUST be a call of its declaration, which queues the effect through the compose runtime.

#### Scenario: Composed remember of a state
- **WHEN** `prism dump-mir --composed` runs on `compose fun C() { val s = remember { mutableStateOf(0) } }`
- **THEN** the missing path calls `composer begin_remember`, then the calculation, then `composer set_slot<MutableState<Int>>`, then `composer end_remember`, and `s` holds a shared reference to the slot's `MutableState<Int>` on both paths

### Requirement: Cursor Loops Call the Protocol
A cursor loop MUST lower to: a borrow of the iterable for the whole loop, a cursor local assigned the call of `iterator` with that borrow reborrowed shared, a loop header calling `hasNext` with a reborrow and a shared borrow of the cursor and branching on its result, a body block that assigns `next`'s result (called with a reborrow of the loop's mode and a mutable borrow of the cursor) to the variable, and an exit dropping the cursor. `continue` MUST jump to the header.

#### Scenario: Cursor loop MIR
- **WHEN** `prism dump-mir main.prism` runs on a file declaring the `Bag` cursor protocol of `operators` and `fun f(b: &Bag) { for (item in b) { if (item.name == "x") continue } }`
- **THEN** the MIR of `f` calls `iterator` once before the loop, calls `hasNext` in the header block with `&cursor`, calls `next` with `&mut cursor` at the start of each iteration, jumps from the `continue` to the header, and marks the cursor's storage dead on the exit edge

### Requirement: Compound Assignments Through Operator Functions Lower Once
A compound assignment through an operator function MUST evaluate its target place once, call the function with that place as the receiver (borrowed, or moved for a consuming receiver) and the value, and assign the result to the same place, dropping the old value first unless it was moved.

#### Scenario: Compound assignment MIR
- **WHEN** `prism dump-mir main.prism` runs on a file declaring `struct Text { val s: String }`, `operator fun Text.plus(other: &Text): Text = Text(s + other.s)` and `fun f(xs: &mut List<Text>, i: Int, t: &Text) { xs[i] += t }`
- **THEN** the MIR of `f` computes the index place once, borrows the element for the call of `plus`, drops the old element and assigns the call's result to that same place

#### Scenario: Consuming compound assignment MIR
- **WHEN** `prism dump-mir main.prism` runs on a file declaring `struct Text { val s: String }`, `operator consuming fun Text.plus(other: &Text): Text = Text(s + other.s)` and `fun g(t: &Text): Text { var a = Text("x"); a += t; return a }`
- **THEN** the MIR of `g` moves `a` into the call of `plus` and assigns the call's result to `a`, with no drop of the moved value

### Requirement: Extension Property Reads Lower to Calls
A read of an extension property written in Prism MUST lower to a `Call` terminator of its getter's declaration path, whose first operand is the receiver's shared borrow, as for an extension call with a shared receiver, writing the property's value to the call's destination. A getter's body MUST lower as the body of an extension function with no parameter.

#### Scenario: A unit property in MIR
- **WHEN** `prism dump-mir` runs on `fun f(n: Int): Dp = n.dp` with `import /prism/compose/ui`
- **THEN** the body of `f` calls `prism/compose/ui::Int.dp` with a shared receiver borrow of `n` into the return place, and builds no aggregate `Dp`

### Requirement: Field Defaults Are Generator Bodies
Each field's default value MUST be lowered to its own body in the struct's file, which returns the field's value and takes shared borrows of the earlier field values the default may read. A construction omitting the field MUST evaluate its given arguments in source order into temporaries, then call the generators of the omitted fields in field order with borrows of those values, then build the struct.

#### Scenario: A construction calling a field default
- **WHEN** `prism dump-mir` runs on a file declaring `struct Range2 { val start: Int, val end: Int = start + 10 }` and `fun f(): Range2 = Range2(1)`
- **THEN** the generator of `end` takes a `&Int` and returns its dereference plus `10`, and `f` holds `1` in a temporary, calls the generator with a shared borrow of it, and builds `Range2` from both values

### Requirement: Field Accesses Are Calls Around Their Scope
A borrow or write of a guarded field MUST lower to a located call beginning its access, shared or exclusive, with the field's address and size, before the borrow or write. On every path out of the access's scope, the body MUST end the accesses the scope began by restoring the depth it saved where the scope started. The accesses a call whose result can hold a borrow leaves held MUST end with the caller's scope.

#### Scenario: An access around a call that changes a field
- **WHEN** `prism dump-mir` runs on a file declaring `struct Bag { var items: List<Int> }` and `fun f(b: &Bag) { b.items.add(1); println(1) }`
- **THEN** the body calls `access begin exclusive` with the address of `(*b).items` before the call of `add`, and ends the accesses of that statement after it, before the call of `println`

#### Scenario: A borrow bound to a val ends its access with its block
- **WHEN** `prism dump-mir` runs on a file declaring `struct Bag { var items: List<Int> }` and `fun g(b: &Bag): Int { val items = &b.items; println(items.size); return 1 }`
- **THEN** the body calls `access begin shared` before `items` is initialized and ends the block's accesses once, when the block's locals end, on the path that returns

#### Scenario: A copied simple field has no access
- **WHEN** `prism dump-mir` runs on a file declaring `struct Counter { var n: Int }` and `fun h(c: &Counter): Int { c.n += 1; return c.n }`
- **THEN** the body has no access call

### Requirement: Shares Are Owned Captures Taken by Clone
A closure value that shares a captured path MUST be built from a move of a temporary that the enclosing body fills, where the closure is built, by the built-in `clone` of a shared receiver borrow of the path's `Rc` place, taking the accesses of that borrow as any borrow does. The closure's capture local MUST be of the `Rc` type, and its body MUST read the rest of the path through it.

#### Scenario: A share capture in MIR
- **WHEN** `struct Counter { var n: Int }` is declared and `prism dump-mir` runs on `fun clicker(c: &Rc<Counter>): () -> Unit = { c.n += 1 }`
- **THEN** the MIR of `clicker` calls `builtin clone` with a receiver borrow of `*_1` into a temporary and builds the closure value from a move of that temporary, and the closure's body writes the field `n` of the dereference of its capture local

### Requirement: Composable Calls Keep What They Pass
In composed MIR, a call of a composable MUST be preceded, for each argument moved into the composition, by an operation keeping the value in the group open at the call and giving its kept address, and, for each argument passed through a share, by an operation keeping the share and giving the contents' address; the call MUST pass those addresses, with the caller's bits saying different for a moved value the operation did not keep. A closure given to a composable MUST be kept the same way.

#### Scenario: A template and a closure kept for a call
- **WHEN** `compose fun Button(label: &String, onClick: &() -> Unit) { }` is declared and `prism dump-mir --composed` runs on `compose fun Screen(n: Int) { Button("count $n") { println(n) } }`
- **THEN** `main::Screen` builds the template into a temporary and keeps it with `composer keep_value<String>`, builds the closure and keeps it with `composer keep_value<() -> Unit>`, and calls `main::Button` with the two kept addresses and the bits of both uncertain: a kept `String` that equals the new one keeps its address, as a closure with equal captures does

### Requirement: Boxes Are Rvalues Over a Consumed Operand
A box coercion MUST lower to one assignment of a box rvalue, printed `box <operand>`, whose operand is the converted value, copied or moved, and whose result has the type of the assigned place, `Any` or `Any?`. It MUST end no block. The operand is evaluated where the coerced expression is, in the order of its statement's operands.

#### Scenario: Boxing in MIR
- **WHEN** `struct Todo { val id: Int }` and `fun show(x: Any) {}` are declared and `fun f(d: Double, t: Rc<Todo>, n: Double?) { show(d); show(t); val a: Any? = n }` is lowered
- **THEN** a temporary of type `Any` is assigned `box copy` of `d` and moved to the first call, another is assigned `box move` of `t`, and `a`, of type `Any?`, is assigned `box copy` of `n`

### Requirement: Casts Are Unbox Rvalues
An unbox coercion MUST lower to one assignment of an unbox rvalue, printed `unbox <operand>`, and an unbox-or-null coercion to one printed `unbox or null <operand>`, typed by the assigned place. For a `Copy` type the operand MUST be a shared borrow of the tested word, made as a comparison borrows an operand; otherwise an owned word, moved: a temporary, or a share of a word place taken into one (`ownership`, "A Place of Word Type Is Read by Sharing").

#### Scenario: Casting to a number borrows the word
- **WHEN** `fun f(x: Any): Double = x as Double` is lowered
- **THEN** the return place is assigned `unbox` of a shared borrow of `x`, and `x` is not moved

#### Scenario: Casting to a share moves the word
- **WHEN** `struct Todo { val id: Int }` is declared and `fun f(x: Any): Rc<Todo>? = x as? Rc<Todo>` is lowered
- **THEN** a temporary of type `Any` is assigned `share` of `x`, the return place, of type `Rc<main::Todo>?`, is assigned `unbox or null move` of the temporary, and `x` is dropped at the end of the body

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

### Requirement: Smart Casts Lower to Payload Projections
A smart cast of a nullable place MUST lower to that place projected by its payload, `(place as payload)`, with no test of the nullable and no block of its own: the type checker proved the value is there. Moves, copies and borrows of the node are those of the projected place, and a closure that reads a narrowed capture projects its capture local.

#### Scenario: A narrowed read without a test
- **WHEN** `prism dump-mir` runs on `fun f(s: String?): Int { if (s == null) return 0; return s.length }`
- **THEN** the body tests the tag of `s` once, for the `if`, and the call of `length` borrows `(s as payload)` in the block after it

#### Scenario: A narrowed value moved
- **WHEN** `prism dump-mir` runs on `fun f(s: List<Int>?): List<Int> { if (s == null) return listOf(1); return s }`
- **THEN** the returned value is a move of `(s as payload)`, which the borrow checker records as a move of `s`, so `s` is not dropped on that path

#### Scenario: A narrowed capture
- **WHEN** `prism dump-mir` runs on `fun run(f: () -> Int): Int = f()` and `fun f(s: String?): Int { if (s == null) return 0; return run { s.length } }`
- **THEN** the closure captures `s` as a shared borrow of the nullable, and its body borrows the payload of what its capture local refers to

### Requirement: A Class Value Is a Share of Its Contents in MIR
In MIR a value of class type MUST have the type of a share of the class's contents, a struct with the class's identity whose fields are its stored properties, a checked property's field being the nullable of its type. `prism dump-mir` MUST print a class type as `Rc<Name>`. Every MIR rule for a share (places through a dereference, drops, storage, the validator's) MUST apply to it unchanged, so the borrow checker and the compose transform need no rule for classes.

#### Scenario: A member's locals
- **WHEN** `class Todo(val id: Int, var title: String)` is declared and `prism dump-mir` runs on `fun f(t: Todo): Int = t.id`
- **THEN** the argument local is `_1 t: Rc<Todo>`, the return place is assigned `copy (*_1).id`, and `_1` is dropped before the return

### Requirement: Sharing a Class Value Is One Statement
A share node MUST lower to one assignment of a share rvalue over the shared place, printed `share <place>`, which gives another reference to the object the place refers to and leaves the place initialized. It MUST end no block and call nothing. The borrow checker MUST treat it as a read of the place.

#### Scenario: Two shares in one block
- **WHEN** `class Todo(val id: Int)` and `fun take(a: Todo, b: Todo): Int = a.id + b.id` are declared and `prism dump-mir` runs on `fun f(t: Todo): Int = take(t, t)`
- **THEN** two temporaries of type `Rc<Todo>` are assigned `share _1` in the block that calls `take`, both are moved to the call, and no `clone` call and no move of `_1` appears

### Requirement: Constructor Bodies Allocate Their Object
A constructor's body MUST start with a call of the built-in that makes an object of its class, printed `call builtin object(<Class>)`, or `call builtin object(<Class>, zeroed)` unless the initialization pass proved that nothing reads a property or uses `this` before every property is written. The constructor MUST return `this` by moving it out of its local, the one move of a class value from a place, which no program writes. A construction MUST be a call of the constructor's function.

#### Scenario: A constructor that lets this out
- **WHEN** `prism dump-mir` runs on `class Node(val id: Int, r: Registry) { init { r.add(this) }; val name: String = "n" }`, with `class Registry { var count: Int = 0; fun add(n: Node) { count += 1 } }`
- **THEN** the body starts with `call builtin object(Node, zeroed)`, and the argument of `add` is a `share` of `this`

### Requirement: Initializing Writes Drop Nothing
A write the initialization pass marked as initializing MUST be an assignment that drops nothing; every other write of a property MUST be an ordinary assignment, which drops the replaced value after the write. A checked property MUST be written as its value wrapped in its nullable.

#### Scenario: A constructor without early uses
- **WHEN** `prism dump-mir` runs on `class Todo(val id: Int, var title: List<Int>) { var done: Boolean = false }`
- **THEN** the body `main::Todo` assigns its `this` local from `call builtin object(Todo)`, then assigns `(*this).id`, `(*this).title` with the wrapped parameter moved in, and `(*this).done`, with no drop of a replaced value, and assigns the return place `move` of `this`

### Requirement: Checked Property Reads Test Their Storage
A read the typed tree marks as checked MUST lower to one statement before the read, printed `check initialized <place> /* <property> of <class> */`, which ends the program with the uninitialized-property error when the property's storage is `null`, then the place of the payload. The statement MUST end no block. A read not marked as checked MUST be the payload's place alone, and a property that is not checked MUST be read as its field.

#### Scenario: A checked read and a proved read
- **WHEN** `prism dump-mir` runs on `class Label(val text: String) { val size: Int = text.length; fun again(): Int = text.length }`
- **THEN** the constructor reads the length through the payload of `(*this).text` with no check, and `main::Label.again` holds `check initialized (*_1).text /* text of main::Label */` before it borrows the payload

### Requirement: Paths Through Var Properties Read a Temporary Share
Where the typed tree holds a temporary share for a path through a `var` property, list element or top-level value of class type, MIR MUST assign a temporary `share` of that place and build the rest of the path on the temporary, which MUST be dropped where the statement's temporaries are, or with the block of a `val` that binds a borrow of the path.

#### Scenario: A borrow through a var property
- **WHEN** `class Todo(var title: String)`, `class Holder(var current: Todo)` and `fun show(s: &String) {}` are declared and `prism dump-mir` runs on `fun f(h: Holder) { show(h.current.title) }`
- **THEN** a temporary is assigned `share (*_1).current`, a second one a `share` of that temporary's `title`, a `var` string property lending a share (`references`, "A Shared Borrow of a Var String Field Lends a Share"), the argument borrows the second's payload, and both are dropped after the call

### Requirement: Number Constants Carry Their Type
A number constant MUST have one of the six number types. The dump MUST print an `Int` and a `Double` constant as before (`const 1`, `const 1.5`), a `Long` as `const 1L`, a `Float` as `const 1.5f`, and a `Byte` or a `Short` with its type (`const 1 as Byte`).

#### Scenario: Constants of every number type
- **WHEN** `prism dump-mir` runs on `fun f(): Long { val a: Long = 1; val b: Byte = 2; val c = 1.5f; val d = 3; return a }`
- **THEN** the body assigns `const 1L`, `const 2 as Byte`, `const 1.5f` and `const 3`

### Requirement: Number Conversions Are Rvalues
A number conversion, written (`n.toLong()`) or added for an operand of a mixed operation, MUST lower to a conversion rvalue assigned to a place of the target type, printed `convert <operand> as <type>`, and MUST NOT end a block. The two operands of a binary operator MUST have one type.

#### Scenario: A mixed addition converts its narrower operand
- **WHEN** `prism dump-mir` runs on `fun f(n: Int, l: Long): Long = n + l`
- **THEN** the body's one block assigns `convert copy _1 as Long` to a temporary of type `Long`, adds that temporary and `_2`, and returns

### Requirement: Bit Functions Lower to Bit Operators
A call of a built-in bit function MUST lower to the bit operator rvalue of its operation, printed with `&`, `|`, `^`, `<<`, `>>` for `shr` and `>>>` for `ushr`; `inv()` MUST lower to `^` with the constant `-1` of the operand's type.

#### Scenario: Bit operators in the dump
- **WHEN** `prism dump-mir` runs on `fun f(a: Int, b: Int): Int = (a shl 2 xor b).inv() ushr 1`
- **THEN** the body computes `copy _1 << const 2`, then `^` with `copy _2`, then `^` with `const -1`, then `>>> const 1`

### Requirement: An Interface Value Is a Word in MIR
In MIR a value of interface type MUST have the type `Any`: every MIR rule for a word applies to it unchanged, and the borrow checker and the compose transform need no rule for interfaces. A share rvalue MUST be accepted over a place of type `Any` that the typed tree shares, and MUST then retain the word.

#### Scenario: A function over an interface
- **WHEN** `interface Named { fun id(): Int }` and `fun keep(n: Named): Named = n` are declared and `prism dump-mir` runs
- **THEN** the argument local is `_1 n: Any`, the return place is assigned `share _1`, and `_1` is dropped before the return

### Requirement: Virtual and Interface Calls Are Callees
A call terminator MUST be able to name a virtual callee (a class, a table position and the member's declaration path) and an interface callee (an interface, a position and the path); the receiver MUST be the first argument. `prism dump-mir` MUST print them `call virtual <path>[<position>](...)` and `call interface <path>[<position>](...)`. The validator MUST reject a virtual call whose receiver is not a share of the class's contents or of a subclass's.

#### Scenario: Calls in a MIR dump
- **WHEN** `interface Named { fun id(): Int }`, `open class Shape { open fun area(): Int = 0 }` and `fun f(s: Shape, n: Named): Int = s.area() + n.id()` are declared and `prism dump-mir` runs
- **THEN** the body of `f` holds `call virtual main::Shape.area[3](` with a share of `_1`, and `call interface main::Named.id[0](` with a share of `_2`

### Requirement: Upcasts Change the Type and Nothing Else
An upcast coercion MUST lower to one assignment of an upcast rvalue, printed `upcast <operand>`, whose result has the type of a share of the superclass's contents and the operand's bits. A read narrowed to a class or an interface MUST lower to its place at the narrowed type with no statement, and one narrowed to a scalar to the checked unbox of the word.

#### Scenario: An upcast in a MIR dump
- **WHEN** `open class Shape`, `class Circle : Shape()` and `fun f(c: Circle): Shape = c` are declared and `prism dump-mir` runs
- **THEN** the return place is assigned `upcast` of a share of `_1`, and its type is `Rc<Shape>`

### Requirement: Tests and Casts Name Classes and Interfaces
The type test, unbox and unbox-or-null rvalues MUST accept a class and an interface as their target, and an operand that is a share of a class's contents as well as a word. The dump MUST print the target as the class's share type, or the interface's name after `interface`.

#### Scenario: Tests in a MIR dump
- **WHEN** `interface Named`, `open class Shape`, `class Circle : Shape(), Named` and `fun f(s: Shape, a: Any): Boolean = s is Circle && a is Named` are declared and `prism dump-mir` runs
- **THEN** the body holds `is _1 Rc<Circle>` and `is _2 interface main::Named`

### Requirement: Initializers of Open Classes Are Bodies
A constructor of an `open` or `abstract` class MUST have an initializer body, `<constructor path>#init`, that takes the object and the constructor's parameters and performs the class's construction steps on it, its superclass's initializer first; the constructor body of an open class MUST allocate and call it, and a subclass's construction MUST call its superclass's. An object of a class with a superclass MUST be allocated zeroed.

#### Scenario: Construction of a subclass in a MIR dump
- **WHEN** `open class Shape(val sides: Int)` and `class Square(val side: Int) : Shape(4)` are declared and `prism dump-mir` runs
- **THEN** it holds the bodies `main::Shape`, `main::Shape#init` and `main::Square`; `main::Shape` assigns `object(Shape)` and calls `main::Shape#init` with it; and `main::Square` assigns `object(Square, zeroed)` and calls `main::Shape#init` with the object and `4` before it writes `side`

### Requirement: Sharing a String Is One Statement
A consuming use of a place of type `String` or `String?` MUST lower to one share rvalue of that place, printed `share <place>`, which ends no block and leaves the place initialized; a temporary of string type MUST be moved. A binding of string type MUST be dropped where its scope ends on every path, with no drop flag: no path moves out of it.

#### Scenario: A string used twice
- **WHEN** `fun take(s: String): Int = s.length` and `fun f(s: String): Int { val t = s; return take(s) + take(t) }` are declared and `prism dump-mir --elaborated main.prism` runs
- **THEN** the body of `f` assigns `t` from `share s`, passes `share s` and `share t` to the two calls, and drops `t` and `s` once each before it returns, with no drop flag

### Requirement: A Borrow of a Var String Field Borrows a Temporary Share
A shared borrow of a place whose last field is a `var` field of string type MUST lower to a share of that place into a temporary and a borrow of the temporary, with no access statement; the temporary MUST be dropped where the access of a guarded field would end. A write of such a field MUST be a plain assignment followed by the drop of the old value, with no access statement.

#### Scenario: A var string field lent and written
- **WHEN** `struct Holder { var name: String }` and `fun show(text: &String) {}` are declared and `fun f(h: &Holder) { show(h.name); h.name = "new" }` is dumped with `prism dump-mir main.prism`
- **THEN** the body shares `(*h).name` into a temporary, passes a borrow of the temporary to `show`, drops the temporary after the call, and assigns `(*h).name` with no `access begin` or `access end` statement

### Requirement: A For Loop Over a String Walks Its Units by Index
A `for` loop over a string MUST lower to a share of the string into a temporary, a read of its length, and a loop over the indices from 0 to the length that reads each unit with the built-in string-character call on the temporary, which is dropped after the loop on every exit.

#### Scenario: A loop over a string
- **WHEN** `fun f(s: &String): Int { var n = 0; for (c in s) { if (c == 'a') { n += 1 } }; return n }` is dumped with `prism dump-mir main.prism`
- **THEN** the body shares `*s` into a temporary before the loop, reads the temporary's length once, calls the string-character function with the temporary and the index in the loop, and drops the temporary after it

### Requirement: A Call's Result Is Never Written Over a Held Value
A call whose result is held in memory MUST have a destination that holds no value when the call is made: an assignment of such a result to a place that holds one MUST call into a temporary and then assign the place from it, so that a callee that raises after writing part of its result leaves the place as it was. A result held in a register needs no temporary.

#### Scenario: Assigning a call's result over a value
- **WHEN** `struct Point : Copy { val x: Int, val y: Int }`, `fun compute(n: Int): Point = Point(n, n)` and `fun f(): Int { var p = Point(1, 1); p = compute(2); return p.x }` are lowered
- **THEN** the MIR of `f` calls `compute` into a temporary and then assigns `p` from it

#### Scenario: A first assignment needs no temporary
- **WHEN** the same file declares `fun g(): Int { val p = compute(3); return p.y }` and is lowered
- **THEN** the MIR of `g` calls `compute` with `p` itself as the destination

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

### Requirement: A Member That Tracks Its Caller Takes Its Location Last
A member function or a property accessor that tracks its caller (standard-library, "Library Annotations") MUST take its call's location as its last argument, as a function annotated `@TrackCaller` does, and every call of it MUST pass it: a direct call, a call through a class table and a call through an interface table. An override of such a member MUST take it too, a default accessor included, so that the code a table holds and every call through it agree on the member's form.

#### Scenario: A tracked member is passed its call's location
- **WHEN** a library test module `/prism/test` declares `interface Meter { @TrackCaller fun read(n: Int): Int }`, `class Strict : Meter` overriding `read` without the mark and raising through a `@TrackCaller` function for a negative `n`, and `class Gauge` with `@TrackCaller var level: Int` and a written setter, and `prism dump-mir` runs on it
- **THEN** `Strict.read` takes `(_1: Rc<Strict>, _2: Int, _3: Long)` and `Gauge.level#set` takes `(_1: Rc<Gauge>, _2: Int, _3: Long)`, each passing `const caller_location`, its own, to the function that raises

### Requirement: A Loop Over a State List Walks Its ArrayList
A `for` over a class with an `@IterationList` member MUST call `iterationList` once, through a borrow of the iterable's local, into the iterator's local, whose drop releases the list; read its count and length once; test the cursor against that length at its head, the exit first; and step with `arrayListNext` over it in a block of its own, never writing the iterable's local. A loop over an interface MUST take this form for a state list; one over `ArrayList` MUST NOT build it.

#### Scenario: A loop over a state list in MIR
- **WHEN** `prism dump-mir` runs on `fun sum(s: SnapshotStateList<Int>): Int { var total = 0; for (x in s) total += x; return total }`
- **THEN** after the iterable's local, the body calls the built-in `iterationList` through a borrow of it into the iterator's local, then calls `arrayListModifications` and `arrayListLength` through that local; the loop's head compares the cursor with that length (`>=`) and switches to the exit first; the step calls `arrayListNext` through the iterator's local; the loop's end drops the iterator's local; the iterable's local is never assigned; and nothing in the body calls `iterationForm`, `iterator`, `hasNext` or `next`

### Requirement: Counted MIR
Each body the backend lowers, instances included, MUST first pass through the count pass. In its output a lent parameter (`ownership`, "Parameters and Receivers Are Lent") is never dropped and a consuming use of one is a share; a counted argument for a lent parameter is held by a caller's temporary released after the call; a lent local holds a reference without a count and is never dropped. Single-owner values MUST keep their elaborated drops.

#### Scenario: A naive caller and a lent callee
- **WHEN** `class Node(val id: Int)` and `fun use(n: Node): Int = n.id` are declared and `PRISM_COUNTS=naive prism dump-mir --counted` runs on `fun f(): Int { val n = Node(1); val m = n; return use(m) }`
- **THEN** `use` has no drop of its argument, which is printed `(lent)`, and `f` shares `m` into a temporary, passes a copy of it to `use` and drops the temporary after the call

#### Scenario: Single-owner values keep their drops
- **WHEN** `struct Label { val text: String }` and `fun size(l: Label): Int = 1` are declared and `prism dump-mir --counted` runs on them
- **THEN** `size` drops `l` before it returns, as the elaborated MIR does

### Requirement: Arguments From Stable Places Are Lent Without a Count
A counted argument for a lent parameter MUST be passed without a count when it is read from a stable place: a lent parameter or `this` the body never assigns, a capture the closure owns, or a local no `&mut`, borrowing or pointer capture reaches that nothing writes or moves between the read and the call, followed only by `val` properties, `val` fields and payloads. Any other argument MUST be retained by the caller for the call.

#### Scenario: A val path from a parameter is lent
- **WHEN** `class Child(val id: Int)`, `class Holder(var child: Child, val fixed: Child)` and `fun use(c: Child): Int = c.id` are declared and `prism dump-mir --counted` runs on `fun f(h: Holder): Int = use(h.fixed) + use(h.child)`
- **THEN** the argument of the first call is an uncounted copy of `h.fixed`, and that of the second a share of `h.child` dropped after the call

#### Scenario: A local written in the argument list is retained
- **WHEN** `class Child(val id: Int)` and `fun two(a: Child, b: Int): Int = a.id + b` are declared and `prism dump-mir --counted` runs on `fun f(c: Boolean): Int { var v = Child(1); return two(v, if (c) { v = Child(2); 1 } else 0) }`
- **THEN** the first argument of `two` is a share of `v` dropped after the call

### Requirement: A Share Used Before Any Code Runs Is Fused With Its Release
A share into a temporary that is never consumed, whose uses come before any call, drop or built-in that releases or calls, except that its last use may be an operand of a built-in that reads its operands first, MUST be an uncounted copy with no release. A word made from a scalar of at most 32 bits or `null` MUST own nothing. A built-in that shares out an element MUST give it without a count where its result meets the same condition.

#### Scenario: A var property read and used at once
- **WHEN** `class Child(val id: Int)` and `class Holder(var child: Child)` are declared and `prism dump-mir --counted` runs on `fun f(h: Holder): Int = h.child.id`
- **THEN** the body reads `child` into a lent temporary, reads `id` through it, and holds no share and no drop

#### Scenario: A call between the read and the use keeps the count
- **WHEN** `class Child(val id: Int)`, `class Holder(var child: Child)` and `fun g() {}` are declared and `prism dump-mir --counted` runs on `fun f(h: Holder): Int { val c = h.child; g(); return c.id }`
- **THEN** `c` is a share of `child` dropped at the end of the body

### Requirement: A Last Use That Hands a Local On Moves It
A share of a whole owned local into a consuming position (a store, a return, an argument of a constructor, an owned capture), where the local's next mention in the same run of blocks is its drop and no lent value rooted at it is used at or after the share, MUST be a move of the local, and that drop MUST be removed. A last use in another run MUST keep its share.

#### Scenario: A local stored at its last use
- **WHEN** `class Node(val id: Int)` and `class Box(val node: Node)` are declared and `prism dump-mir --counted` runs on `fun f(): Box { val n = Node(1); return Box(n) }`
- **THEN** the constructor's argument is a move of `n` and `n` has no drop

#### Scenario: A last use in a branch keeps its share
- **WHEN** `class Node(val id: Int)` and `class Holder { var node: Node? = null }` are declared and `prism dump-mir --counted` runs on `fun f(h: Holder, c: Boolean) { val n = Node(1); if (c) h.node = n }`
- **THEN** the write shares `n`, and `n` is dropped where its scope ends

### Requirement: Counted MIR Dump
`prism dump-mir --counted <file>` MUST print the counted MIR of every body of the file in the counting mode of the run, after the elaborated and composed phases, marking each lent local `(lent)` after its kind, and MUST print each body in the dump's existing form otherwise.

#### Scenario: The phase and the marks
- **WHEN** `class Node(val id: Int)` and `fun use(n: Node): Int = n.id` are declared and `prism dump-mir --counted main.prism` runs
- **THEN** the dump starts with `phase counted`, and the local `_1 n: Rc<Node>` of `use` is printed with `(argument, lent)`

### Requirement: Array Operations Are Built-In Calls
A `WordArray` or `IntArray` read, write, `size`, construction, copy and fill MUST be MIR calls of array built-ins (`get`, `set`, `size`, `array`, `copyOf`, `copyInto`, `fill`); a read of a word array MUST give an owned share, and a write MUST take its value and release the replaced word.

#### Scenario: An array read and write in MIR
- **WHEN** `prism dump-mir` runs on a library test module whose function reads `a.get(i)` and writes `a.set(i, v)` of a `WordArray`
- **THEN** the body holds `call builtin set` and `call builtin get`, and no call of a list built-in

### Requirement: For Loops Over Interfaces Branch on ArrayList
A `for` loop whose iterable's static type is `ArrayList` or an interface it implements MUST evaluate the iterable once, test its class once (`iterationForm`: `0` for `ArrayList`, `1` for a state list per `state-objects` D11) and build one loop whose head branches on it once an iteration: `arrayListLength` and `arrayListNext` on `ArrayList`, else `hasNext()` and `next()`, each test switching to the exit first, both writing one word unboxed once into a fresh iteration variable.

#### Scenario: The two loops in MIR
- **WHEN** `prism dump-mir` runs on `fun f(xs: Iterable<String>): Int { var n = 0; for (s in xs) n += s.length; return n }`
- **THEN** after the iterable's local, a call of the built-in `iterationForm` decides between the built-in `arrayListModifications` with `const null` for the iterator (form `0`), the state list's `iterationList` (form `1`) and the interface call of `iterator`; the loop's head switches on the form once, to `arrayListLength` compared with the cursor, to the state list's test, or to `hasNext` negated, each switching to the exit first; the steps, `arrayListNext` with the cursor and the count or the interface call of `next`, write one local, which one `unbox` reads before the body

### Requirement: A Cast Read Through at Once Is a Borrow
A cast `x as C` to a class, `x` a binding or what a binding's shared borrow refers to, used only to read a `Copy` property as a value, MUST be lowered as a shared borrow of `x`, an unbox of it into a `&C` (the class test, no count) and the property copied at once into a temporary: no share, no drop. Every other use of a cast's result MUST take its share as before.

#### Scenario: A cast read through in MIR
- **WHEN** `prism dump-mir` runs on a loop over `&List<Shape>` whose body adds `(s as Square).side`
- **THEN** the body borrows the element, unboxes the borrow into a `&Square`, copies `side` out of it into a temporary, and holds no `share`, no `drop` of a `Square` and no unbox of a moved word

#### Scenario: A cast read through, against its source changing
- **WHEN** a program reads `(s as Square).side` with `s` a `var` replaced right after the read and in the same statement, the source's last other reference released before the read, the cast's result stored in a `val`, returned and passed to a function, and, as its own program, a cast that fails while the body holds other objects, under the allocation check
- **THEN** it prints what Kotlin prints, the failed cast ends the program with the class-cast error and releases what the frames hold once, and nothing leaks or is freed twice

### Requirement: Vararg Lists Are Built by the Library Before the Call
A vararg's elements MUST be evaluated in order into the words of its elements, passed to one call of the built-in `varargList` writing a `List<E>` temporary that the call takes in the vararg's place; the backend lowers it to the array of the words and a call of `/prism/collections/vararg_list::varargList` (an `ArrayList` over the array, or the shared empty list for none). A spread MUST pass the built-in `varargSpread` of its collection, lowered to a call of the library's copy.

#### Scenario: A vararg call in MIR
- **WHEN** `prism dump-mir` runs on `fun sum(vararg xs: Int): Int = xs.size` and `fun f(): Int = sum(1, 2)`
- **THEN** `f` boxes the two operands, calls the built-in `varargList` with them, then `sum` with its result

### Requirement: Throw Lowers to a Diverging Raise Call
A `throw e` expression MUST lower its operand, pass ownership of the `Throwable` object (retaining lent values or moving owned ones under counted MIR) to the built-in throw call, and terminate its block with no successor.

#### Scenario: Throwing a lent parameter retains it
- **WHEN** `import /prism/core/exceptions` and `fun rethrow(e: Throwable): Nothing { throw e }` are lowered to counted MIR
- **THEN** `e` is retained before the diverging throw call so the runtime receives an owned reference

### Requirement: Try Outlines Its Body With Exits
A `try` body MUST be outlined into a local borrowing function of its enclosing body, called through the protected call, returning whether it ended normally or by `return`, `break`, or `continue`. With `finally`, the `try` and its `catch` clauses MUST be outlined once more so `finally` runs before any pending exit or raise.

#### Scenario: Try body outlined as a local function
- **WHEN** a function containing `try { work() } catch (e: Exception) { 0 }` is lowered to MIR
- **THEN** the `try` body appears as a separate outlined body called through the protected call

### Requirement: Delegated Declarations Lower to Delegate Calls
In MIR, a delegated local MUST initialize its hidden delegate local once, pass a static `KProperty` constant to each `getValue`/`setValue` call, and drop the hidden delegate at scope exit. A lambda reading or writing a delegated local MUST capture the hidden delegate local directly, with no mutable cell.

#### Scenario: Delegated local in MIR
- **WHEN** `prism dump-mir` runs on `fun f(): Int { var n by mutableStateOf(0); val bump = { n += 1 }; bump(); return n }`
- **THEN** the body initializes the hidden delegate local once, the closure captures that hidden delegate local directly with no cell, and reads and writes are calls to `getValue` and `setValue` passing the static property constant

### Requirement: The Share of a Function Value Is a Promoting Share
In counted MIR, a function type MUST be counted, and a value of one MUST reach an owning position (a property, an element, a cell, an owned capture, a result, a constructor argument, a word) only through `share`, which the backend lowers to the promoting share. The local a closure value is built in MUST be lent: never dropped, never recorded. `prism dump-mir --counted` MUST print these, and the counted-MIR checker MUST reject a function-typed local stored without a share.

#### Scenario: A lambda stored by a constructor is shared where it is stored
- **WHEN** `class Holder(val f: () -> Int)` is declared and `prism dump-mir --counted main.prism` runs on a file holding `fun make(a: Int): Holder = Holder({ a + 1 })`
- **THEN** `make` builds the closure in a local printed `(lent)`, gives the constructor `share` of it, and drops nothing for it

#### Scenario: A lambda that is only passed is never shared
- **WHEN** `fun run(f: () -> Int): Int = f()` is declared and `prism dump-mir --counted main.prism` runs on a file holding `fun twice(a: Int): Int { val g = { a + 1 }; return run(g) + run(g) }`
- **THEN** `twice` holds no `share` and no drop of `g`, and passes it to `run` as an uncounted copy

### Requirement: Shared Variables Are Cells
A local `var` that an owning closure captures and that is assigned after its declaration MUST be lowered as a cell: a counted object of one word made where the variable is declared, through which the body and every closure that captures it read and write. A closure MUST capture the cell by a share. Any other captured local MUST be captured by value.

#### Scenario: A written captured variable in MIR
- **WHEN** `prism dump-mir main.prism` runs on a file holding `fun counter(): () -> Int { var n = 0; return { n += 1; n } }`
- **THEN** `counter` declares `n` as a cell, its closure captures the cell, and the closure's body reads and writes `n` through its capture
