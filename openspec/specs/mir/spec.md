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
- **WHEN** `fun greet(n: &String): Int = 1` is declared and `fun f(s: String, n: Int): Int { val a = n; val b = s; return greet(b) }` is lowered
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
- **WHEN** `fun take(s: String) {}` is declared and `fun f(s: String) { take(s) }` is lowered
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
- **WHEN** `fun f() { var s = "a"; s = s }` is lowered
- **THEN** `s` is moved into a temporary before its old value is dropped, and the temporary is then moved into `s`; in the elaborated MIR that drop is removed, because `s` has moved

### Requirement: Scope Exits Are Located Where Control Leaves the Scope
The drops and storage ends that a braced block runs when control reaches its end MUST carry the span of the block's closing brace, and those that a `return`, `break` or `continue` runs MUST carry the span of that jump. Other scopes MUST keep their own span.

#### Scenario: Block-end drops at the closing brace
- **WHEN** `fun f(c: Bool) { if (c) { val s = "a" } }` is lowered, and `fun g(c: Bool) { while (c) { val s = "a"; if (c) break } }`
- **THEN** in `f` the drop and the storage end of `s` are at the `}` that closes the `if` branch, and in `g` the drop of `s` on the path of the `break` is at the `break`, and on the other path at the `}` that closes the loop body

### Requirement: Drops Are Elaborated After Borrow Checking
When a file passes the borrow checker, each drop of its MIR MUST be elaborated: removed where the value was moved on every path reaching it, kept where it holds a value on every path, and otherwise guarded by a drop flag: a `Bool` local without storage markers, found only in elaborated MIR, that is true exactly when the value is present. A drop flag MUST be set where its value is assigned and cleared where the value moves and where its storage starts or ends.

#### Scenario: A moved value is not dropped
- **WHEN** `fun take(s: String) {}` is declared and `fun f(s: String) { take(s) }` passes the borrow checker
- **THEN** the elaborated MIR of `f` calls `take` with a move of `s` and has no drop

#### Scenario: A conditionally moved value is dropped under a flag
- **WHEN** `fun take(s: String) {}` is declared and `fun f(c: Bool, s: String) { if (c) take(s) }` passes the borrow checker
- **THEN** the elaborated MIR of `f` has a drop flag for `s`, set on entry and cleared where `s` moves into `take`, and the drop of `s` before the return runs only when the flag is set

#### Scenario: Assigning over a possibly moved variable
- **WHEN** `fun take(s: String) {}` is declared and `fun f(c: Bool) { var s = "a"; if (c) take(s); s = "b" }` passes the borrow checker
- **THEN** in the elaborated MIR the drop of the old value of `s` before `"b"` is written runs only when the flag of `s` is set, and the drop of `s` at the end of the block has no flag

#### Scenario: Reinitialization after a move drops nothing
- **WHEN** `fun take(s: String) {}` is declared and `fun f() { var s = "a"; take(s); s = "b" }` passes the borrow checker
- **THEN** in the elaborated MIR the assignment of `"b"` drops nothing, and `s` is dropped at the end of the block without a flag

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
- **WHEN** `fun f(n: String?): String = n ?: "anon"` is lowered
- **THEN** `n` is moved into a temporary whose discriminant is read; where it is present its payload is moved into the return place, and where it is `null` the string `"anon"` is

#### Scenario: Elvis on a non-nullable left side is the left side
- **WHEN** `fun g(): Int = 2` is declared and `fun f(a: Int): Int = a ?: g()` and `fun h(s: String): String = s ?: "anon"` are lowered
- **THEN** `a` is copied and `s` moved into the return place, no discriminant is read, and neither `g` nor the string `"anon"` is evaluated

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

### Requirement: Diverging Code Ends Its Block
Code after an expression of type `Nothing` MUST NOT be lowered, and every block of a body MUST be reachable from its entry. A call whose callee returns `Nothing` MUST have no successor block.

#### Scenario: Code after return is not lowered
- **WHEN** `fun g() {}` is declared and `fun f() { return; g() }` is lowered
- **THEN** the body of `f` has no call of `g`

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
- **WHEN** `fun greet(s: &String): Int = 1` is declared and `fun f(): Int { var count = 0; var h: () -> Int = { 0 }; if (count == 0) { val s = "a"; h = { count += 1; greet(s) } }; h(); return count }` passes the borrow checker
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
- **WHEN** `fun <T> id(x: T): T = x` is declared and `fun f(s: String): String = id(s)` is lowered
- **THEN** the MIR of `f` calls `main::id` with the type argument `String`, the declared parameter type `T` and a move of `s`, and `prism dump-mir` prints the callee as `main::id<String>`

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
- **THEN** `prism dump-mir --instances app/main.prism` prints the bodies `fun lib/box::keep<Bool>(_1: Bool): Bool` and then `fun lib/box::keep<Int>(_1: Int): Int`, the same text on every run, and exits with status 0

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
- **WHEN** `fun greet(s: &String): Int = 1` is declared and `fun f(s: String, n: Int): () -> Int = { greet(s) + n }` passes the borrow checker
- **THEN** the MIR of `f`, as lowered and elaborated, builds the closure value from a move of `s` and a copy of `n`, and the elaborated MIR has no drop of `s`

#### Scenario: Copied paths in MIR
- **WHEN** `struct Todo { val id: Int, val title: String }` is declared and `prism dump-mir` runs on `fun f(t: &Todo): () -> Int = { t.id }` and `fun g(u: Todo): () -> Int = { u.id }`
- **THEN** it prints the closure value of `f` as built from `[copy (*_1).id]` and that of `g` from `[copy _1.id]`, and the body of `g` still drops `u`

### Requirement: Elements Are Index Projections of Their List
An element `xs[i]` MUST be the place of the list with an index projection by an `Int` local, into which the index is evaluated before the place is used. The projection MUST be valid only on a `List<T>` place, giving a place of type `T`, and, as for a dereference, the validator MUST reject a move out of a place that has one. Assigning to an element MUST drop the old element first, as every assignment drops the old value of its place.

#### Scenario: Reading and writing elements
- **WHEN** `fun f(i: Int): Int { var xs = listOf(1, 2); xs[i + 1] = 3; return xs[0] }` is lowered
- **THEN** the MIR evaluates `i + 1` into a temporary, assigns `3` to the place of `xs` indexed by that temporary, evaluates `0` into another temporary, and returns a copy of `xs` indexed by it

#### Scenario: Borrowing an element of a list behind a reference
- **WHEN** `fun f(xs: &List<String>): &String = &xs[0]` is lowered
- **THEN** the MIR borrows the place `(*_1)` indexed by a temporary holding `0`

### Requirement: For Loops Over Lists Walk Them by Index
A `for` loop over a list MUST evaluate its iterable once into a hidden local holding the loop's borrow, read the size once through it, and skip the loop when it is 0. Each iteration MUST bind the variable, in a fresh scope, to a borrow (of the loop borrow's kind) of the element at a hidden `Int` counter; the latch (`continue`'s target) MUST increment the counter and exit once it equals the size. A temporary list MUST be dropped after the loop ends.

#### Scenario: For loop over a list
- **WHEN** `fun g(x: &Int) {}` is declared and `fun f(xs: List<Int>) { for (x in xs) g(x) }` is lowered
- **THEN** the MIR borrows `_1` once into a local, calls `builtin size` once, branches past the loop when the size is 0, and in each iteration binds `x` to a shared borrow of the borrowed list's dereference indexed by the counter, calls `g`, then compares the incremented counter with the size

### Requirement: List Operations Are Built-In Calls
A vararg's list, `size` and each intrinsic list member MUST be `Call` terminators of a built-in callee, printed `builtin varargList`, `builtin size`, `builtin add` and so on, with the list's receiver borrow first (when it has one), then the arguments, as for every call. `isEmpty`, `isNotEmpty` and `indices` MUST be calls of their declarations in `/prism/core`. `removeAt` and `removeLast` MUST write the removed element to their destination as a value the caller owns.

#### Scenario: Built-in list calls
- **WHEN** `fun f(): Int { var xs = listOf(1, 2); xs.add(3); if (xs.isNotEmpty()) return xs.removeAt(0); return 0 }` is lowered
- **THEN** the MIR calls `builtin varargList` with `1` and `2` into a temporary and `prism/collections::listOf` with a move of that temporary into `xs`, then `builtin add` with a mutable borrow of `xs` and `3`, `prism/core::List<T>.isNotEmpty<Int>` with a shared borrow of `xs`, and `builtin removeAt` with a mutable borrow of `xs` and `0` into the return place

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
After borrow checking, the MIR of every file MUST be composed. A composable body MUST take the composer, its change words and its version arguments as `Int` arguments after its declared ones, start its body group first and end it before every return, and every composable call MUST pass the caller's composer, change words for the callee and the versions of its borrowed arguments. Composed MIR MUST hold no region marker and MUST be well formed.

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
A skippable body MUST take its replaceable path when a version argument is `0`, keep each argument in a slot of its restart group (a borrow as its address and version, in a slot of its reference type), compare it when its bits are uncertain, test whether it may skip, and on skipping drop what it owns and go to its group's end. It MUST end its restart group with its restart closure, `<symbol>#restart`, which captures nothing, reads the kept arguments and calls the composable with the force bit.

#### Scenario: A skippable body and its restart closure
- **WHEN** `compose fun Badge(n: Int) { println(n) }` is composed
- **THEN** `prism dump-mir --composed` shows `main::Badge` compare its argument with its kept slot of type `Int`, a skip path that ends its restart group, and the body `main::Badge#restart`, without captures, which reads kept slot 0 as an `Int` and calls `main::Badge` with it and the force bit

#### Scenario: A skippable body keeping a borrow
- **WHEN** `compose fun Show(s: &String) { println(s) }` is composed
- **THEN** `prism dump-mir --composed` shows `main::Show` test `$version0` against `0` before its restart group, with a path that starts a replaceable group, keep `s` and `$version0` in a slot of type `&String`, and the body `main::Show#restart` read kept slot 0 as a `&String` and its version and call `main::Show` with both and the force bit

### Requirement: Composed MIR Dump
`prism dump-mir --composed <file.prism>` MUST print the composed MIR of the file as deterministic text, its composable bodies marked composed and the skippable ones marked skippable, each group key as 16 hexadecimal digits followed by its construct. With errors of any stage up to borrow checking it MUST report them and print no MIR.

#### Scenario: Dumping composed MIR
- **WHEN** `prism dump-mir --composed main.prism` runs twice on a file declaring `compose fun Label(n: Int) {}`
- **THEN** it prints the same text both times, with `main::Label` marked composed and skippable, and exits with status 0

### Requirement: Generic Composables Are Composed Once
A generic composable MUST be composed once, in its polymorphic MIR, and its record MUST hold the composed bodies, its restart closure included. Its instances MUST substitute the composed MIR, with the slot types of its kept and remembered values substituted too.

#### Scenario: Instances of a generic composable
- **WHEN** `compose fun <T : Copy> Show(x: T) { }` is declared and `fun main() { val c = composition { Show(1); Show(true) } }` runs through `prism dump-mir --instances main.prism`
- **THEN** it prints `main::Show<Bool>` and `main::Show<Int>`, each keeping its argument in a slot of its own type argument, each with its restart closure

### Requirement: State Operations Are Calls
Every state operation MUST lower to `Call` terminators of state operations, each with the value type as its type argument and the state object passed by shared borrow: creating a state; reading it, which gives a shared reference to its value tied to that borrow; reading its version; writing it; taking a shared or exclusive flag and ending it; moving its value out and putting one back; making a weak handle and resolving one. A state place MUST be the dereference of the reference a read gives.

#### Scenario: A compound assignment through a handle
- **WHEN** `prism dump-mir` runs on `fun f(s: &MutableState<Int>) { s.value += 1 }`
- **THEN** the body borrows `*s` into a temporary once, calls `state read<Int>` with it, adds 1 to a copy of the referent with an overflow check, and calls `state write<Int>` with the temporary and the sum

#### Scenario: An update call
- **WHEN** `prism dump-mir` runs on `fun f(s: &MutableState<Int>) { s.update { n -> n * 2 } }`
- **THEN** the body calls `state take<Int>`, calls the closure value with the taken value moved, and calls `state put<Int>` with the result moved

### Requirement: Composed MIR Marks Remember Windows and Side Effects
In composed MIR, the calculation of a `remember` that misses its slot MUST run between a `begin_remember` and an `end_remember` composer operation, the end after the result's slot is written, and `remember` of a non-`Copy` type MUST give a shared reference to the slot's value. A call of `SideEffect` MUST be a call of its declaration, which queues the effect through the compose runtime.

#### Scenario: Composed remember of a state
- **WHEN** `prism dump-mir --composed` runs on `compose fun C() { val s = remember { mutableStateOf(0) } }`
- **THEN** the missing path calls `composer begin_remember`, then the calculation, then `composer set_slot<MutableState<Int>>`, then `composer end_remember`, and `s` holds a shared reference to the slot's `MutableState<Int>` on both paths

### Requirement: Flags Outside Composition End With Their Scope
A borrow of a state's value that holds the state's flag (compose, "Borrows of a State's Value Outside Composition Hold Its Flag") MUST lower to a call taking the flag, shared or exclusive, before the borrow, and a call ending it where the temporary scope of its statement ends, or where the block of the binding it initializes ends, on every path out of that scope.

#### Scenario: A flag around a call that changes a list state
- **WHEN** `prism dump-mir` runs on `fun f(s: &MutableState<List<Int>>) { s.value.add(1); println(1) }`
- **THEN** the body calls `state begin exclusive<List<Int>>` with a borrow of `*s` and a borrow of the guard's local before the call of `add`, and `state end exclusive<List<Int>>` after it, before the call of `println`

#### Scenario: A borrow bound to a val ends its flag with its block
- **WHEN** `prism dump-mir` runs on `fun g(s: &MutableState<List<Int>>): Int { val items = &s.value; println(items.size); return 1 }`
- **THEN** the body calls `state begin shared<List<Int>>` before `items` is initialized and `state end shared<List<Int>>` once, when the block's locals end, on the path that returns

### Requirement: Weak Captures Are Words of the Closure Value
A weak capture MUST be a capture local of the weak reference's type. The enclosing body MUST build the closure value from a weak capture of the captured path's place, which makes the word by the capture function's operation and which the borrow checker sees as a shared borrow held by the closure value. A use of the path in the closure's body MUST be a place that views the local as the state object, never moved or dropped.

#### Scenario: A handler's weak capture in MIR
- **WHEN** `prism dump-mir` runs on a file declaring `struct Todo { val id: Int, val done: MutableState<Bool> }`, `fun keep(f: attached (Bool) -> Unit) {}` and `fun row(todo: &Todo) { keep({ todo.done.value = it }) }`
- **THEN** `row` builds the closure value from `weak (*_1).done`, a weak capture of the place `(*todo).done`, and the closure's body calls `state write<Bool>` on a borrow of a view of its capture local `todo.done`

### Requirement: Composable Calls Pass the Versions of Their Borrowed Arguments
A composable body MUST take, after its change words, one `Int` version argument per parameter that is a borrow, shared or mutable, or a nullable of one, whatever its referent, in parameter order, and every composable call MUST pass one per such parameter: `0` for none, `1` for a permanent source, a version argument or capture for a borrow derived from one, or the result of a `state version` call on the state object whose read the borrow derives from.

#### Scenario: Versions passed to a row
- **WHEN** `prism dump-mir --composed` runs on a file declaring `compose fun Show(s: &String) {}` and `compose fun Screen(items: &State<List<String>>) { for (s in items.value) { Show(s) } }`
- **THEN** `main::Show` takes `$version0` after its change word, and `main::Screen` calls `state version<List<String>>` with the state object it calls `state read<List<String>>` with, and passes a copy of that version in each call of `main::Show`

#### Scenario: Versions of locals, top-level values and parameters
- **WHEN** `prism dump-mir --composed` runs on a file declaring `val Title: String = "t"`, `compose fun Show(s: &String) {}` and `compose fun Screen(s: &String) { val local = "a" + "b"; Show(local); Show(Title); Show(s) }`
- **THEN** the three calls of `main::Show` in `main::Screen` pass `const 0`, `const 1` and a copy of `main::Screen`'s `$version0` as their version arguments

### Requirement: Composable Closures Capture the Versions of Their Borrowed References
A composable closure that captures a dereference of a reference MUST also capture that reference's version, after its other captures: by a shared borrow of the local holding it when the closure borrows its captures, by a copy when it owns them. Its body MUST use that capture as the version of borrows derived from the captured reference.

#### Scenario: A key lambda captures a version
- **WHEN** `prism dump-mir --composed` runs on a file declaring `compose fun Show(s: &String) {}` and `compose fun Screen(items: &State<List<String>>) { for (s in items.value) { key(s.length) { Show(s) } } }`
- **THEN** `main::Screen` builds the closure value of the `key` lambda from a borrow of `s` and then a borrow of the local holding the version it passes for `s`, and the lambda's body passes a copy of its last capture local as the version argument of its call of `main::Show`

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

### Requirement: Vararg Lists Are Built Before the Call
A vararg's elements MUST be evaluated into operands in order, then passed to a `Call` terminator of `builtin varargList<E>` writing a temporary, which the call MUST take as a moved operand in the vararg's place; a spread's list MUST be moved as that operand. No other MIR construct MUST know about varargs.

#### Scenario: A vararg call in MIR
- **WHEN** `fun sum(vararg xs: Int): Int = xs.size` is declared and `fun f(a: Int, ys: List<Int>): Int = sum(a, 2) + sum(*ys)` is lowered
- **THEN** the MIR calls `builtin varargList<Int>` with a copy of `_1` (through a temporary) and the constant `2` into a temporary, calls `main::sum` with a move of that temporary, and calls `main::sum` again with a move of `_2`

### Requirement: Extension Property Reads Lower to Calls
A read of an extension property written in Prism MUST lower to a `Call` terminator of its getter's declaration path, whose first operand is the receiver's shared borrow, as for an extension call with a shared receiver, writing the property's value to the call's destination. A getter's body MUST lower as the body of an extension function with no parameter.

#### Scenario: A unit property in MIR
- **WHEN** `prism dump-mir` runs on `fun f(n: Int): Dp = n.dp` with `import /prism/compose/ui`
- **THEN** the body of `f` calls `prism/compose/ui::Int.dp` with a shared receiver borrow of `n` into the return place, and builds no aggregate `Dp`

### Requirement: Attached Values Are Made by Registration
A function value attached by a coercion MUST be lowered as an `attach` of the value, moved. In a body that is not composable, the `attach` MUST be held by a registration local whose scope ends with the call's statement, or with the binding the call initializes, and whose end releases it, unless the argument is given to a function annotated `@DrivesComposition`. A composable body MUST hold no registration local.

#### Scenario: A registration in a plain function
- **WHEN** `prism dump-mir` runs on a file declaring `fun keep(f: attached () -> Unit) {}` and `fun f(n: Int) { keep { println(n) } }`
- **THEN** `f` builds the closure value, assigns `attach` of it to a registration local, passes `keep` a copy of the handle that local holds, and ends the registration local after the call, before `f` returns

#### Scenario: A registration in a composable
- **WHEN** `prism dump-mir` runs on a file declaring `fun keep(f: attached () -> Unit) {}` and `compose fun C(n: Int) { keep { println(n) } }`
- **THEN** `C` passes `keep` the `attach` of the closure value, with no registration local

### Requirement: Lent Attached Values Are Plain Views
An attached value given to a plain function parameter MUST be lowered as a `plain view` of a copy of its handle, a value of the plain function type that owns nothing and is never dropped.

#### Scenario: A lent handler in MIR
- **WHEN** `prism dump-mir` runs on a file declaring `fun runNow(f: () -> Unit) { f() }` and `fun g(onClick: attached () -> Unit) { runNow(onClick) }`
- **THEN** `g` passes `runNow` a temporary assigned `plain view` of a copy of `onClick`, which no `drop` follows

### Requirement: Comparable Lambdas Capture Versions and Identities
In composed MIR, a closure a composable body gives to a plain non-composable function parameter of a composable call returning `Unit`, which borrows its captures and whose captures all have an identity, MUST capture the version of each reference capture and each capture reached through a reference after its other captures, as a composable closure does, and MUST record one capture identity per capture local: `address`, `value` or `version`. Any other closure MUST record none.

#### Scenario: A provider's captures in composed MIR
- **WHEN** `prism dump-mir --composed` runs on a file declaring `compose fun Count(n: () -> Int) {}` and `compose fun Screen(items: &State<List<String>>, tick: &State<Int>) { val list = &items.value; val k = tick.value; Count(n = { list.size + k }) }`
- **THEN** `main::Screen` builds the closure value from a borrow of `(*list)`, a borrow of `k` and a borrow of the local holding the version it derives for `list`, and the closure's body has the capture locals `*list`, `k` and `$version(*list)` and is marked `comparable [address, value, version]`

#### Scenario: A closure given to a plain function records no identity
- **WHEN** `prism dump-mir --composed` runs on a file declaring `fun run(f: () -> Int): Int = f()` and `compose fun Screen(s: &String) { println(run { s.length }) }`
- **THEN** the closure's body has the single capture local `*s` and is not marked `comparable`

### Requirement: Skippable Bodies Keep Lambdas
A skippable body MUST test each plain function argument with `keepable_lambda` before its restart group, taking its replaceable path when it is not keepable, and keep it with `keep_lambda` of its function type, which gives its bits as `keep` does. Its restart closure MUST read it with `kept_lambda` of its function type and pass it to the composable moved.

#### Scenario: A skippable body keeping a lambda
- **WHEN** `compose fun Count(n: () -> Int) { println(n()) }` is composed
- **THEN** `prism dump-mir --composed` shows `main::Count` call `composer keepable_lambda` with a borrow of `n` and switch on its result to a path that starts a replaceable group, then call `composer keep_lambda<() -> Int>` with its composer, a borrow of `n` and its bits, and the body `main::Count#restart` read `composer kept_lambda<() -> Int>` slot 0 and call `main::Count` with it moved and the force bit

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

## Design Rationale
Decisions from `mir-lowering` (the shape agreed with the user in the borrow-checker roadmap exploration, 2026-10-17: a `prism-mir` crate lowering the typed tree to a place-based control-flow graph, with `prism dump-mir` for snapshot tests; the rest decided while proposing, implementing and reviewing the change and logged in `docs/decisions-for-review.md`). The consumers are the borrow checker (`borrowck-moves`, `borrowck-exclusivity`, `borrowck-elision`), drop elaboration, closure conversion, the Cranelift backend, `hot-reload` and `compose-transform`.

- **Only error-free trees are lowered** (`prism_mir::lower_file`). The tree's error-free invariants are the lowering's preconditions, and a violation is an internal compiler error, not a diagnostic: no consumer needs MIR for a broken file (the LSP reads the typed tree), and lowering error nodes would need a recovery story. `prism check` lowers every file that typechecks and discards the MIR, so every checked program exercises lowering and the borrow checker only has to be added to the pipeline.
- **A small, Rust-like MIR.** Places are a local plus projections (`Deref` of `&`, `&mut` or `Heap<T>`, `Field` by index, nullable `Payload`, `Index` by an `Int` local); operands move, copy or are constants; borrows are rvalues that keep the typed tree's origin (written, argument, receiver, conversion, operator, default); `Drop` and `Call` are terminators, so drop elaboration can turn a drop into a flag test or a call to drop glue without splitting blocks; `SwitchInt` branches on `Bool` and `Int`. `WrapNullable` is its own rvalue because it always changes the representation, and `Subtype` marks every other subtyping step, where the backend may need an adapter. Left out because Prism does not need them yet: unwinding edges (no unwinding panics), `Assert` (overflow semantics are undecided), casts, debuginfo scopes and promoted constants. Rejected: SSA, which the place-based borrow analyses would have to undo and Cranelift builds itself; a lowered tree with explicit drops, which leaves every dataflow analysis to rebuild the CFG.
- **Bodies and locals have symbolic identities.** One body per function, top-level `val`, parameter default and closure, ordered by item: a function, its closures, then each default generator and its closures. A closure is named by its parent body and its index there (`main::g#closure0`), so `hot-reload` and `compose-transform` can key bodies without global numbering. Locals are numbered as in Rust (`_0` the return place, then the arguments with `this` first, then captures, then bindings and temporaries in order of creation), and a local records the typed-tree binding and name it stands for, so diagnostics can say "use of moved value `s`".
- **Places come from typed-tree places.** A binding is its local (a generator's `*_i`, a closure's capture local); `Index` evaluates its index into a temporary first; a payload is reached through a tag test; a `Temporary` node is a temporary of the current temporary scope; a top-level `val` is `(*_t)` where `_t` holds a constant `&T`, as Rust lowers statics, so places stay local-rooted and `borrowck-elision` can recognize borrows of top-level values. A discarded place, or the subject of a `when` with only `else`, is a `Read` statement so the move checker sees the use. A string literal is a constant that evaluates to a fresh owned `String`.
- **Storage markers and drops are inserted at lowering time, unrefined by moves.** Lowering keeps a stack of scopes; where one ends, by falling through or by any jump out of it, each owned local is dropped (if its type needs a drop) and marked dead, in reverse creation order; arguments are dropped on return, after the locals. A type needs a drop unless it is `Copy`, a `&mut T`, or a nullable of these; whether a drop does anything is a layout question. A local moved into a call is still dropped at its scope's end: `borrowck-moves` computes maybe-moved places on this MIR, and drop elaboration turns each drop into nothing, a static drop or a flag-guarded one, as Rust's `ElaborateDrops` does. The one refinement is for temporaries lowering moves itself (call arguments, aggregate operands, assigned values, a wrapped `?.` value), which get no drop. An assignment to a place that needs a drop evaluates the value, drops the old value, then writes. Doing this at lowering is the only point where the scope structure exists, and the borrow checker must see drops as uses. Rejected: inserting drops after borrow checking (hides conflicts with live borrows) and running move analysis inside lowering (duplicates `borrowck-moves`).
- **Temporary scopes, as Rust's terminating scopes (with Rust 2024's tail rules).** A temporary lives until the end of its statement, block tail or body value, or of the conditionally or repeatedly evaluated part that creates it, so it is always created unconditionally within its scope and never needs a drop flag; a condition's temporaries are dropped before the branch, a tail's before the block's locals. A `when` subject and a chain's first nullable belong to the enclosing scope. A condition's `Bool` result lives in a scope of its own that the branch dissolves, marking it dead at the start of both successors. **Lifetime extension:** a `val` or `var` whose initializer is a written borrow of a place rooted at a temporary (`val r = &make()`, `val n = &make().name`) owns that temporary, created just before the binding; without this the code would always be a dangling borrow. Extension through branches and assignments is not done (possible relaxations). Rejected: one scope per statement with drop flags, and Rust 2021's tail rule that Rust itself reversed.
- **Control flow is destination-passing**, as rustc's `expr_into_dest`. `if`, `&&`, `||` and `?:` evaluate only what their value needs; `?:` moves or copies the payload of its consumed nullable out of a temporary that then needs no drop; a `?:` whose left side cannot be null, which the type checker accepts, is its left side, and its fallback is never lowered. A `?.` chain tests each payload, its null edge leaving the chain's scope like a `break`, and reads payloads where they live (`t?.lead?.greet()` borrows `((_1 as payload).lead as payload)`). A `when` over payload-free variants is one discriminant switch; any other `when` tests its patterns in order; an exhaustive `when` without `else` reaches `Unreachable`. A `for` evaluates its range once into a hidden local, exits at once when it is empty, computes the last element and compares with it in the latch before incrementing, so no addition overflows even for `0..Int.MAX`. Jumps exit every scope between them and their target. `Unit` destinations are written (`const ()`), so `borrowck-moves`' initialization analysis sees every `Unit` binding and return place initialized.
- **A `continue` in a `do`/`while` keeps the body's locals in scope.** The condition sees the body's top-level locals (the `loops` spec), so the `continue` path drops nothing of the body's scope and marks live, without a value, each body local declared after the `continue`. Reading one in the condition is a read of an uninitialized value, which the borrow checker rejects (`E5002`), as Kotlin does. Rejected: dropping the body's locals on that path (the condition still reads them) and a type error for every `continue` before a declaration.
- **Code after a diverging expression is not lowered**, so every block is reachable from the entry and code after `return` is not borrow-checked, as in Rust; a call returning `Nothing` has no successor. Blocks are created on demand, and a block that a `goto` is the only way into is merged into its predecessor.
- **Calls name their callee symbolically and evaluate in source order.** A callee is a declaration path (own or imported function or extension: the same path the ABI uses, so callers need only the ABI and `hot-reload` can key its tables), the built-in `clone`, a function-typed place, or a default generator. Operands are in parameter order with the parameter types repeated, so neither the validator nor the backend needs a signature. Order: a borrowed receiver's place (or a moved or copied receiver itself, see `borrowck-moves` below), the written arguments in source order (each in a temporary unless it is a constant no generator borrows), the borrowed receiver's borrow, the defaults in parameter order, the call. So in `v.push(v.size())` the `&mut v` is taken after `size` returns, and `borrowck-exclusivity` accepts it by liveness alone, with no special two-phase rule; a safe call's receiver is borrowed at its test instead (`borrowck-exclusivity` below). Composable calls and bodies stay marked for `compose-transform`.
- **Operands hold the value they had when evaluated.** An operator, range or construction collects its operands before its rvalue; an operand that reads a place which a later operand (or, for a `when`'s `Copy` subject, a later pattern) may write, because it calls a function or runs a statement, is first copied or moved into a temporary, as rustc's operands are, so `n + inc(&mut n)` adds the old `n`. Operands followed only by reads stay in place.
- **Default values are generator bodies** (Swift's default argument generators), owned by `Default { function, parameter }` in the callee's module, so a default may call the callee's private declarations. A generator takes a shared borrow of each of the context, the receiver and the earlier arguments, written or defaulted, that its default may read (revised by `ui-toolkit` D26, below), and returns the parameter's value; what it takes follows from the callee's signature and the default's syntax, which the ABI records, so a caller in another file derives it from the ABI. A reference-typed parameter's generator (`&R`, `&mut R`, `(&R)?`, `(&mut R)?`) also takes a `&mut R?` slot that the caller creates as `null` in its statement's temporary scope: a default that borrows a temporary (`n: &String = "anon"`) stores it in the slot and returns a borrow of the slot's payload, so it lives until the end of the caller's statement, as an argument's temporary does. Rejected: recording in the ABI whether a default borrows a temporary (Phase 1 reads only the AST), Kotlin's `$default` wrapper with a bitmask (needs placeholder values for omitted reference parameters), inlining defaults at call sites (impossible across files), rejecting such defaults.
- **An optional mutable borrow lent as an optional shared borrow is reborrowed**: its tag is read, and `null` or a wrapped shared borrow of the dereferenced payload is passed, so `show(m); show(m)` leaves `m` usable, as the reborrow of a plain `&mut T` does.
- **Closures are separate bodies with capture locals.** A capture local stands for the captured binding itself (never marked or dropped by the closure), and the enclosing body builds the closure value from the captured places, so the MIR says what each closure does with each capture without deciding how it is captured: `borrowck-exclusivity` infers the modes and records them in elaborated MIR, and `closures` converts each closure into a function plus an environment. Rejected: an environment argument now, whose field types depend on the undecided modes.
- **Operators over non-`Copy` operands read borrows.** `==`, `!=` and string `+` over a type that is not `Copy` read shared borrows of their operands (`Operator` origin), never moving or copying them; a nullable operand is an optional borrow `(&T)?` (a place through a tag test, a non-nullable side wrapped without one, a `?.` chain ending in a place borrowed inside the chain), and a comparison with `null` reads the tag. The backend implements these operators by operand type.
- **The type table travels with the tree and the MIR** (see `typed-tree`), so lowering, the borrow checker and the backend know `Copy`-ness and field types without the checker. The MIR's copy gives the built-in `Range` a third field, `endInclusive`, which a construction sets and a `for` reads; the type system keeps exposing `start` and `end` only.
- **A stable text dump and a validator.** `prism dump-mir` prints each body with its locals and blocks, one statement or terminator per line with `@line:column`, and drives `mir.snap` fixtures, re-blessed with `PRISM_BLESS=1`. `MirFile::validate` checks reachability, declared locals, typed projections and rvalues, call operands and destinations, drops of droppable places only, captures never marked or dropped, and, by forward dataflow, that every local is storage-live wherever it is used and dead on every path to a return; it runs over the MIR of every passing fixture and example.

Decisions from `borrowck-moves`:

- **By-value receivers are evaluated before the arguments** (orchestrator). A `consuming fun` receiver, or a `Copy` receiver copied out of a reference, is moved or copied into a temporary first, strict left-to-right as in Kotlin and Rust, so `s.consume(f(&mut s))` is a use after move rather than a move of the `s` that `f` mutated. A borrowed receiver keeps the two-phase shape above, which makes `v.push(v.size())` acceptable by liveness alone. This replaces the `mir-lowering` order for by-value receivers.
- **Drop elaboration runs on MIR after the borrow checker, with drop flags as locals.** It needs exactly the borrow checker's move paths and initialization analyses, as Rust's `ElaborateDrops` reuses its `MoveData`, so it runs when a file passes and the MIR becomes `elaborated`. A drop of a whole local stays where it holds a value on every path, goes where it was moved on every path, and is otherwise guarded by a `Bool` flag local (no storage markers), set on entry for an argument, after each initialization, and cleared before each move and at each storage marker, so it is true exactly when the local holds a value. A drop of a field or through a reference stays: the use check proved what holds it initialized. `runtime-strings-and-drops` keeps drop glue, what a drop does. Rejected: elaborating in the backend change, which would gather the move data again; flags as storage-marked temporaries; open drops of nullables, unneeded once payload moves count as moves of the nullable.
- **Elaboration is verified on every passing fixture and example.** A dataflow over the elaborated MIR alone tracks what each local holds (nothing, a value, or `null`, which owns nothing) and its flag, and checks that no value is dropped twice, used after its drop, or lost to an assignment, the end of its storage or a return, and that each flag mirrors its local. It is the only check of elaboration before a backend runs the MIR.
- **Operands carry their spans.** An operand that reads a place, and a function-typed callee, records the span of the source that reads it, so borrow errors point at the operand rather than at its statement (`Pair(s, s)`). A temporary per operand, as rustc does, was rejected: it would copy every `Copy` operand of an operator first. Writes are at their target's span, so a `Copy` write to a field or through a reference has a statement of its own.
- **An assignment moves a named value into a temporary before dropping the old one**, so `s = s` cannot drop the value it is about to move.

Decisions from `borrowck-exclusivity`:

- **Capture modes live on the closure body, in elaborated MIR.** `Body::capture_modes` holds one `CaptureMode` (`Shared` or `Mutable`) per capture local, empty as lowered and set by the borrow checker, and `prism dump-mir --elaborated` prints a closure value's captures with their modes (`closure main::f#closure0 [&mut _1, &_2]`), for `closures` to lay out environments. Rejected: recording the modes on `Rvalue::Closure`, the parent's rvalue, while a mode belongs to the body that defines it. The validator checks one mode per capture in elaborated MIR, none as lowered, and that no operand moves a place rooted at a capture local, which the type checker's rule on moving captures guarantees (`ownership`). A capture is never dropped as a whole, though a field of it may be when it is assigned, and the whole capture is when a closure assigns it (`s = s + "b"`): the drop's target block starts by assigning that capture local, which the validator accepts (`closures`).
- **Scope exits are located where control leaves.** The parser records a block's closing brace, the typed tree keeps it, and a block's drops and storage ends at its end carry the brace's span, those of a `return`, `break` or `continue` the jump's, so "dropped here while still borrowed" and the backend's debug information point where the drop runs. An unbraced block keeps its whole span, and a `do`/`while` body's locals, which its condition sees, drop at the body's brace on both edges. Rejected: the opening brace; recomputing positions from offsets in the CLI.
- **Borrowed temporaries in branch values live as long as the value.** A temporary whose written borrow is the value of a branch of `if` or `when`, a `?:` fallback or a block tail, through any nesting, belongs to the scope of the whole expression: the statement's, or the binding's block for a `val` or `var` initializer, extending `mir-lowering`'s lifetime extension through branches as Rust 1.79 does. Its storage starts before the expression, it is assigned in its branch, and it is dropped under a drop flag. Without it, `greet(&u.nick ?: &"anon")`, which `references` accepts, dropped `"anon"` while still borrowed. Rejected: rejecting the idiom; extending every branch temporary.
- **A straight-line write of a whole local is located at the target.** An assignment to a local that needs no drop carries the target's span, like other assignments, so `x = 2` while borrowed points at `x`.
- **A safe call borrows its receiver at its test** (review, autonomous). The receiver of a safe call is a payload reached through a tag test, so it is borrowed right after that test rather than after the arguments, which could otherwise make the tested nullable `null` before the call. Rejected: re-testing the tag after the arguments, which would evaluate the arguments of a call it then skips.

Decisions from `borrowck-elision`:

- **The receiver of a call comes from its callee's path.** A declaration path names an extension's receiver type, and an extension cannot be named as a value, so a call's first operand is a receiver exactly when its callee is an extension's path (or the built-in `clone`), and a body's first argument exactly when it is an extension's body; the borrow checker's rule 2 reads that. Rejected: a receiver flag on calls, which duplicates the path and needs a validator rule; the first parameter's type (a `&T` first parameter is not necessarily a receiver).
- **A `(&mut T)?` lent as a `(&mut T)?` is reborrowed** (orchestrator). Like the `(&T)?` case, the lowering tests the tag and passes `null` or a wrapped mutable reborrow of the payload's referent, so the binding stays usable, as a `&mut` binding passed as an argument does, and passing it twice to one call is a conflict. Rejected: moving it (unusable after one call); a typed-tree coercion for one case.

Decisions from `generics` (planned autonomously on 2026-10-17, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **Generic bodies are lowered once, and drops of type parameters stay in.** A body records its owner's type parameters, its default generators and closures included, and a value of a non-`Copy` type parameter "maybe needs drop": it is elaborated as usual and monomorphization resolves it to the instance's drop glue or removes it. A `T : Copy` value is never dropped. Calls, default generator calls and aggregates (`struct m::Box<T>(...)`, `variant m::Opt.Some<T>(...)`) record their type arguments, so a body stays self-describing and the validator checks operands against substituted types. Rejected: reading aggregate arguments from the assigned place's type, which hides them from anything reading the rvalue alone.

Decisions from `compound-assignment` (planned autonomously on 2026-10-17, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **Compound assignment lowers to existing statements.** The place is evaluated once, then read: a `Copy` value is copied (stabilized into a temporary when the value may write it, as `ordered_operands` does), anything else borrowed with the `Operator` origin; then `place = op(old, value)` at the target's span (`_1 = copy _1 + const 2`), or for a type with drop a temporary, a drop of the place and a move. rustc also lowers primitive compound assignment this way. Rejected: a MIR compound-assignment statement every borrow-checker analysis and the backend would have to learn.
- **A target reached through a reference the value re-points is pinned first** (from the review). A place such as `(*_3)` re-reads `_3` at each use, so `*r += if (c) { r = &mut b; 1 } else 0` would read through the old `r` and write through the new one. When the value assigns or mutably borrows a place holding a pointer the target is reached through (a syntactic walk, closures included), the target is pinned with `_t = &mut (*_3)` and read and written as `(*_t)`; re-pointing kills the loans through `r`, so the pin stays valid. Pinning only then keeps `*r += inc(r)` accepted. Rejected: pinning whenever the value may write; evaluating dereferenced targets after the value.

Decisions from `codegen-core` (planned autonomously on 2026-10-17, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **No assertion terminator for runtime checks** (D10). Overflow and division-by-zero checks are generated by the backend from each operator and its operand type, not represented in MIR: Rust needs `Assert` because panics unwind and constant evaluation reads MIR, and a Prism panic does neither, so the borrow checker never needs to see the panic edge.
- **Only `clone` has a receiver among the built-ins.** `Callee::has_receiver` is true for `clone` alone, so the argument of `print` or `println` is an ordinary argument. (`runtime-strings-and-drops` adds `length`, `get` and `toString`; see below.)

Decisions from `runtime-strings-and-drops` (planned autonomously on 2026-10-17, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **The string members and `toString` are built-in calls with receivers** (D5, D6, D22). `Callee::has_receiver` is true for `clone`, `length`, `get` (a string's character) and `toString`, so their receivers are borrowed (or, for `toString`, copied out of references) after the other arguments, like every receiver, and elision ties nothing to them since their results own no borrow. The MIR no longer produces `Projection::Index`: `projection_type` lost its `String` case and the validator rejects any index projection; `Projection::Index` stays defined for collections whose elements are stored (`List<T>` will index places).

Decisions from `payload-patterns` (planned autonomously on 2026-10-18, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **One projection into a variant's payload** (D15). `(_1 as Text).0` is a place typed by a Prism type at every step; Rust's `Downcast` followed by `Field` would leave an untyped intermediate place.
- **`Destructure` moves a whole local into its parts** (D15). One statement moves the source and initializes one local per non-`Copy` part (a binding, or a temporary of the branch for a part no binding takes, dropped where the branch ends, D8), which is exactly what the borrow checker must see: a whole-value move and several initializations. The validator requires every non-`Copy` part to be listed once, so nothing leaks. A nullable payload or a nested part is first moved into a temporary. Rejected: one move per part out of `(_1 as V).i`, which would need partial moves (see `ownership`).
- **Ordered tests, bindings, then the guard, then the take-apart** (D9, D15). Each pattern of a branch gets its own test path, binding block and guard copy, all jumping to one body. A `when` without guards whose top-level patterns are variants with only wildcard and binding sub-patterns still switches once on the discriminant. A guarded pattern that takes its subject apart holds a shared borrow of the subject (origin `guard`) from before the guard to the `Destructure`, so a guard that changes the subject is a borrow conflict (found at review). Decision trees are an optimization for later.

Decisions from `heap-boxes` (planned autonomously on 2026-10-17, refined while implementing and reviewing the change on 2026-10-18, and logged in `docs/decisions-for-review.md`):

- **Two built-in calls, no new place or rvalue** (D10). `Heap(v)` and `h.unbox()` are `Call` terminators of `builtin Heap<T>` and `builtin unbox`, so allocation failure happens at a terminator like any call; a box's contents are the existing `Deref` place, written by an ordinary assignment that drops the old value. Moves out of a dereference stay invalid, so contents leave a box only through `unbox`; a pattern taking apart through a box moves the box part into a temporary and unboxes it into a second one. Rejected: an `Rvalue::Box` (Rust's old `box` expression) and a move out of `(*_1)` allowed for boxes only (Rust's special case), which would put allocation or partial moves of boxes into every analysis.

Decisions from `string-templates` (planned autonomously on 2026-10-17, refined while implementing and reviewing the change on 2026-10-18, and logged in `docs/decisions-for-review.md`):

- **One `Rvalue::Template`** (D10), assigned to a `String` place, with constant text parts and operands that are `&String` `Operator` borrows or scalars; `toString()` parts are `Call` terminators before it, into temporaries dropped at the end of the statement. An rvalue, like string `+`, because a template fails only by running out of memory, its operands are uses at one point for the borrow checker, and the text parts are constants of the rvalue. Which scalar parts a later part may write is found in one backward pass over the parts (`later_may_write`), which `ordered_operands` uses for calls, constructions and ranges too, instead of a quadratic scan. Rejected: a `Call` of a variadic built-in, a chain of `+` (an allocation and a copy per step), and `toString()` calls for scalar parts.

Decisions from `monomorphization` (planned autonomously on 2026-10-17, refined while implementing and reviewing the change on 2026-10-18, and logged in `docs/decisions-for-review.md`):

- **Instances are substituted elaborated MIR** (D6, D17). `prism_mir::instantiate` copies a generic body and substitutes its type arguments into every local, aggregate, `null` constant and call type argument, in one pass. A call of a generic keeps its callee's declared parameter types, which mention the callee's own parameters; the backend substitutes the call's type arguments into them. A built-in's or a function value's parameter types (`clone()`'s `&T`) are the caller's own, so they are substituted. The instance records its arguments in `Body::type_arguments` and no type parameter, which the validator checks. A drop whose substituted type no longer needs one becomes a `Goto`; drop flags and their tests stay, correct but redundant, for Tier 2 to remove. Every instance is validated like freshly lowered MIR in debug builds (except one holding a closure, which is rejected before compilation), and none is borrow-checked again (`generics`).
- **Flattening rewrites two forms** (D6). Where `T`'s argument is `U?`, `T?` is `U?` itself, so a `WrapNullable` of an operand whose polymorphic type is `T` becomes a `Use`, and a `Payload` projection of a place whose polymorphic type is `T?` is removed, the place then being its base. Polymorphic place types come from the polymorphic locals and the record's table (`projection_type`). A `Discriminant` of such a place reads `U?`'s own tag unchanged. No other construct can flatten: a nullable is formed only by `?` around a type, and only a type parameter becomes nullable by substitution.
- **`?:` on a type parameter goes through a `T?` temporary** (D7 of `generics`), lowered exactly as a nullable left side, so the flattening rewrites give the Kotlin meaning in every instance with no instance-specific lowering.
- **`--instances` on `dump-mir`** (D11, D17). `prism dump-mir --instances` compiles the whole program, as `prism run` does, since an instance needs other files' records, and prints each instance's bodies in symbol order without the `module` and `phase` lines of a file's dump: every header names its module and arguments already (`fun lib/box::keep<Int>(...)`, an extension as `lib/box::Box<T>.get<Int>`, a default as `default lib/box::pad<Int> y(...)`). The fixture runner compares `instances-mir.snap`, which pins substitution and flattening as `mir.snap` pins lowering. Rejected: printing instances under the plain dumps (they would compile other files), a separate `dump-instances` command, and a `module` line per instance.

Decisions from `closures` (planned autonomously on 2026-10-17, refined while implementing on 2026-10-18, and logged in `docs/decisions-for-review.md`):

- **Function names and variant constructors as values are adapter closures** (D7). A function's code takes no environment and a variant constructor has no code, so neither can be a descriptor's target. Lowering turns each `FunctionReference` and `VariantConstructor` read as a value, with any `Subtype` coercion directly around it, into a closure without captures, the next closure of its parent, whose body calls the function or builds the variant with each argument converted (`WrapNullable`, `Subtype`, `Unreachable` after a `Nothing` call). `Constant::Function` and `Constant::VariantConstructor` left MIR, so the backend has one kind of function value. Adapters are borrow-checked like any closure and always pass, and call the function through its slot, so they never need recompiling. They are not shared: two uses make two tiny bodies; a per-file cache is an open option if their count shows in compile times. Rejected: an environment-taking entry point for every top-level function (doubles every file's functions, since a file cannot know which are used as values), every function taking an environment (a register at every call) and backend-generated adapters (outside the symbol scheme, invisible to MIR and the dumps).
- **Instances carry their closures** (D11). `instantiate` instantiates every closure lowered inside the generic body, nested ones and adapters included, with the instance's type arguments, and renumbers each `Rvalue::Closure` and `BodyOwner::Closure` parent to the instance unit's bodies; `prism dump-mir --instances` prints them after their parent.

Decisions from `escaping-closures` (planned autonomously on 2026-10-18, revised for compile speed on 2026-10-19, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **Owned captures are operands of the closure value** (D2). Lowering builds `Rvalue::Closure` from `Capture::Owned(Operand::Move)` or `Capture::Owned(Operand::Copy)` for the captures the typed tree records as owned and `Capture::Borrowed(place)` for the others, so stage 1 of the borrow checker sees ordinary moves and copies and drop elaboration needs nothing new. In elaborated MIR `CaptureMode::Owned` keeps one mode per capture local; `Body::ownership_reason` carries the reason for diagnostics; calls and argument locals carry `escaping` flags, which the escape check and the loan flow read.

Decisions from `collections` (planned autonomously on 2026-10-18, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **List operations are built-in calls, elements index places, and list loops share the loop skeleton** (D16). `listOf` and each member are `Call` terminators of `Callee::Builtin`, so allocation and index failures happen at terminators or place accesses. `Projection::Index` is valid on `List<T>` places and never moved out of. `lower_for` runs one skeleton (loop context, fresh scope per iteration, latch) with a plan per iteration: a list loop borrows its iterable into a hidden local once, reads `size` once, skips an empty list, binds `&(*_l)[_i]` (or `&mut`) per iteration and exits when the incremented counter equals the size, which keeps the counter below the size so it never overflows. The loop's own size call and element borrows have the origin `iteration`. The per-element bounds check always passes and is left for Tier 2 to remove.
- **An element target is evaluated before the assigned value** (D21): `lower_assign` evaluates the target first when it reaches an element, so the index is computed before the value, as compound assignments already did.

Decisions from `instance-cache` (planned autonomously on 2026-10-17, implemented and reviewed on 2026-10-18, and logged in `docs/decisions-for-review.md`):

- **A canonical, hand-written binary codec for records and summaries** (D4). `prism_mir::codec` encodes every MIR and typed-tree type a generic record or a file summary holds: fixed-width little-endian integers, LEB128 lengths, indices and positions, length-prefixed UTF-8 strings and a tag byte per variant, with type tables in `NominalId` order and derived indices rebuilt on decode, never encoded. The matches are exhaustive with no wildcard arm, so a MIR construct added later is a compile error in the codec until it is encoded, and a round trip over the elaborated MIR of every fixture catches a field left out. Decoding returns `None` on any malformed input, checks every length against the bytes left before allocating, and a decoded table rejects ids out of order, so a record decodes to exactly what was encoded; the bytes are a function of the record, which is what makes their hash the Monomorphization Hash (`compilation-and-abi`). Rejected: `serde` with `bincode` or `postcard` (a first serialization dependency, derives everywhere, and determinism at the mercy of field types such as a `HashMap`); the text dump as the stored form (no parser, several times larger).
- **Summaries keep each body's calls apart** (D5). A generic's summary holds the generic calls of its function body and, separately, of each default generator, each with the closures lowered inside it, so an instance of the function never requests what only its defaults call.

Decisions from `receiver-lambdas` (planned autonomously on 2026-10-19 for `ui-toolkit`'s Compose-like layout scopes, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **No new construct for receivers and contexts** (D9). A receiver lambda lowers as a closure whose first parameter is its receiver, and a context argument leads a call's operands, before the receiver; a default generator's parameter index skips both, and a default value may read the context.

Decisions from `compose-transform` (planned autonomously on 2026-10-18, reconciled with `compose-runtime`, `receiver-lambdas` and `compose-hot-reload` and implemented on 2026-10-19, refined at review, and logged in `docs/decisions-for-review.md`):

- **A MIR pass after borrow checking, before records and instances** (D2). `prism_compose_transform::compose_file` runs inside `elaborate_file`, turning `MirPhase::Elaborated` into `MirPhase::Composed`, so generic records, cache entries, instances and the backend all see composed MIR and a generic composable is transformed once. The borrow checker never sees the plumbing: the composer and change words are `Int`s only the transform reads. `prism check` runs it too, since records hold composed MIR. Rejected: transforming each instance, rewriting the typed tree (the borrow checker would check the plumbing), generating the protocol only in the backend (nothing to snapshot), composing only in `prism run`.
- **Lowering marks regions; a memoized pre-pass decides which** (D6). Only lowering knows a body's structure and every edge leaving a construct, so it emits `GroupStart` and `GroupEnd` markers, attached to the scope it already opens for the construct, so `exit_scope` ends a region after that scope's drops on every exit, including `return`, `break` and `continue`. A post-order walk of the typed tree marks expressions containing composable calls outside closures, once per node, and only those constructs open regions. A `when`'s region is its branch body, and a `when` whose tests compose is also a region as a whole (review); a loop region records whether a `continue` targets it, shown as `loop 0, continued`. Markers read, write and drop nothing. Rejected: recovering regions from the CFG (dominators, and construct kinds lost), groups for every branch, block-range side tables (blocks are merged after lowering).
- **Composed MIR** (D19). Composable bodies gain `$composer` and `$changed...` arguments after the declared ones; composer operations are `Callee::Composer` calls (`StartRestartGroup`, `StartGroup`, `StartMovableGroup`, `EndGroup`, `EndRestartGroup`, `Skipping`, `SkipToGroupEnd`, `Changed`, `SetSlot`, `Keep`, `KeptParameter`, `Keepable`, `Duplicate`, `CurrentScope` and the composition operations), `Remembered` reads the slot at the cursor with two successors, and `Rvalue::Bits` builds change words. Restart and root content bodies are owned by what they belong to (`BodyOwner::Restart`, `BodyOwner::RootContent`), so inserting a closure never renames them. The transform replays each body's blocks, splitting at markers and operations, builds the prologue as `bb0` and tidies with `merge_goto_blocks`; its temporaries live from entry to every return. `validate.rs` checks the composed phase, and keys carry a label only dumps read.
- **Generic composables are composed once** (D21): records hold the composed body with its restart and adapter bodies, and `instantiate.rs` substitutes the slot types of `Changed`, `SetSlot`, `Keep`, `KeptParameter` and `Remembered`, so nothing about composing depends on type arguments.

Decisions from `state-handles` (planned autonomously on 2026-10-18, reconciled with the archived compose changes and implemented on 2026-10-19, refined at review, and logged in `docs/decisions-for-review.md`):

- **State operations are calls** (D17). `Callee::State` with `Create`, `Read`, `Write`, `BeginRead`, `EndRead`, `Take`, `Put`, `BeginEdit` and `EndEdit`, called by ordinary `Call` terminators whose type argument is the value type, so instantiation substitutes them like any call. A `Copy` read is `state read` and a copy of `*_r`, a place is `*_r`, a write is `state write` after the value, a compound assignment holds the handle in a temporary once, and the closure members are a begin, the closure call and an end. Composed MIR adds `begin_remember`, `end_remember` and `side_effect`; the instance cache's codec encodes every new form.

Decisions from `ui-toolkit` (planned on 2026-10-18 and revised on 2026-10-19 by user direction to follow Jetpack Compose's APIs and modules, implemented and reviewed on 2026-10-19, and logged in `docs/decisions-for-review.md`):

- **Node calls start node groups** (D3). `Node(kind, update, content)` lowers in the transform to `start_node_group` with a key chained from the parent region's key and the call's ordinal among the region's node calls, a call of `update` with the returned node, a call of `content`, and `end_group`; `LeafNode` passes no content lambda, which would cost a group per leaf per pass. Two intrinsics replace Compose's two `ComposeNode` overloads, since Prism has no overloading. Cost: constant per call, one key hash. (Since `compose-library-in-prism` D9, below, `Node` and `LeafNode` are Prism functions with explicit groups and Compose's constant node key.)
- **`runApp` gets a root content adapter** (D15), built from the content where it is called, as `composition` does. (Since `compose-library-in-prism` D4, below, no body gets one: the runtime calls composable content with the force bit.)
- **Unit properties are constructions** (D7; superseded by `core-library-in-prism` D7: `n.dp` and `n.sp` are calls of Prism getters, as every extension property read is). `n.dp` and `n.sp` lower to the aggregates `Dp(n)` and `TextUnit(n)`, so a unit costs a constructor and no call.
- **Default generators borrow only what their default reads** (D26, review). A generator used to borrow the context, the receiver and every earlier argument, so `Modifier.padding(16.dp)` borrowed 27 arguments for its six defaults and the borrow check of a screen of toolkit calls cost about 0.17 ms per call. Its inputs are now decided syntactically (`prism_ast::default_inputs`): an earlier parameter or the context when its name appears, the receiver and the context when `this` or another name appears (a member of the implicit receiver, or a call needing the context), and every input for blocks, closures, `when` and jumps, which bind names or hold statements; a parameter whose type may hold a borrow (a reference, a function type, a type parameter) still takes every input, so the elision rules tie its result as before. Phase 1 stores the answer in the ABI and the checker computes it for the file's own functions, so both sides of a call agree. No program is accepted or rejected differently and no diagnostic changes; the borrow check fell to 0.07 ms per call. Rejected: resolving reads from the typed tree (another file sees only the ABI), skipping loans in the borrow checker alone (every later stage would keep the arguments), inlining constant defaults (a default may call the callee's private declarations).
- **One capture local per captured path** (D7 of `path-captures`). A closure's capture local has the path's type and is named by its path (`p.x`), a place chain in its body maps onto the captured prefix's local and the rest of the chain in one walk, and the enclosing body builds the closure value from each path's place: a borrow of a borrowed path, a copy of a copied one, a move only of a whole binding. The borrow checker needs no new rule, since loans, overlap and capture-mode inference already work on places. Rejected: one capture local per binding with a partial environment, which MIR's types cannot express.

Decisions from `owned-state` (review items A2′, A2‴ and L5 of A4, agreed with the user on 2026-10-20 in `docs/milestone-2-review-notes.md`: `MutableState<T>` an owning state object as in Compose, no stale-state errors in UI code, weak capture declared by the library; the rest decided while proposing, implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **Guards and weak captures in MIR** (D3, D10). A guarded state access lowers to `state begin shared|exclusive` with the state object's borrow, lowered straight into the guard's local, and a borrow of that local of origin `state guard`, whose loan every reference the call gives keeps; the guard's scope ends it with `state end` on every path. A weak capture is a capture local of type `WeakReference<S>` built from `Capture::Weak(place)`, and uses of the path read the `View` projection of that local, never moved or dropped.

Decisions from `strong-skipping` (review item A1, agreed with the user on 2026-10-19 and 2026-10-20 in `docs/milestone-2-review-notes.md`; the rest decided while proposing, implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **Version words after the change words** (D4, D21). The address of a borrowed argument is the argument itself, so only its version is added: one `Int` per parameter that is a borrow, shared or mutable, or a nullable of one, in parameter order, for composable functions and lambdas alike, so a lambda forwards its parameter's identity. Whether a parameter takes one depends on its type's shape alone, never on its referent or mutability, so no in-place conversion of a function value changes a calling convention: a generic body composed once with `&T` and a lambda written for `T = MutableState<Int>` take the same words, and so do a lambda taking `&T` and the `&mut T` function type it is given for (found at review: both mismatches let a callee read a version that belonged to another argument, and a restart read a dead frame). Only a shared borrow of a type other than a state object uses its word as its identity; callers pass `0` for a mutable borrow, and restart functions pass `0` for a borrowed state. The ABI hash is unchanged, since it covers the parameter types. Rejected: a side table keyed by address, fat references, one version per call, versions for functions only.
- **The classification is syntactic and linear** (D5). In a composable body, one scan indexes the assignments of reference locals; a backward worklist from the borrowed arguments of composable calls and the references hidden captures describe visits each local once. A local whose every assignment gives one constant or one given version uses it directly (`const 0`, `const 1`, `copy $version0`); a local derived from a `state read`, or assigned different versions, gets a version local, assigned beside each of its assignments and `0` in the prologue, so the two agree on every path, loops and branches included; a `state version` call on the same state object follows each classified read. Results of calls and destructurings have no identity, a `remember` result is permanent, and a reference borrowed or captured mutably as a whole, or an argument or capture assigned, has none. Rejected: a data-flow analysis (the same answer at a higher cost), reading the version at the call, a version local per reference, identity through calls returning borrows (a follow-up).
- **Hidden version captures** (D6). A composable closure built in a composable body gets one hidden `Int` capture, `$version(<path>)`, per capture holding a reference and per borrowed capture of a place reached through one (or through such a capture of its author), so `key(todo.id) { TodoRow(todo) }` and `Column { ... }` keep identities. A borrowing closure borrows the local holding the version (its author's version local, `$version` argument or hidden capture, or a temporary for a constant), so its environment stays in the creating frame and a value built in an earlier iteration reads a reference and its version as they are now; an owning closure copies it. Closures built outside composable bodies get none. Rejected: owned copies always (one environment allocation per row per pass, found by the benchmark), losing identities inside lambdas, inlining `key`'s content.
- **A kept identity** (D7). `Keep(&T)` of an identity takes the reference, its version and the passed bits, and keeps them in one 16-byte slot of type `&T`; the restart function reads the reference with `KeptParameter` and the version with `KeptVersion`. Rejected: a two-word MIR value (MIR has no pair type), two slots per parameter.
- **Instance requests recorded per body** (found at review while timing `inst`). `Body::requests_instances` records whether a call of the body names a generic with type arguments; the builder, the restart and root-content constructors and the codec's decoder compute it from the body's blocks while they are at hand, every other pass keeps it, and the validator checks it. A file's summary then reads only the bodies that request instances: scanning every 360-byte block of a large composed file outgrew the caches (the `inst` stage of `borrowed-arguments` grew x5.4 and x6.3 per x4).

Decisions from `operator-conventions` (planned autonomously on 2026-10-20 for part L1 of the review's agreed item A4, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`; the conventions themselves are in `operators`):

- **Cursor loops and compound assignments lower to existing shapes** (D14). A cursor loop is a header calling `hasNext` and a body calling `next`, the cursor dropped on exit; a compound assignment through an operator function evaluates its target once. No new MIR form, so the borrow checker and the backend need nothing new.

Decisions from `compose-library-in-prism` (item 10c of the review round, the compose half of the review's agreed item A4, user direction 2026-10-20 for writing the library in Prism over one composer-access primitive with no `unsafe`; planned autonomously on 2026-10-20, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **No root content adapters** (D4). The runtime calls composable content with the composer and the force bit, so `BodyOwner::RootContent` and `<symbol>#root-content` went, and the transform rewrites composable bodies only. Cost: less than before, no adapter per caller and no scan of non-composable bodies.
- **The current composer is a copy** (D3). `currentComposer()` lowers to a copy of `$composer`: no call, no group, and no region needs a group because of it.
- **Explicit-groups bodies** (D5). The annotation reaches the transform as `Body::explicit_groups` (encoded by the codec, dumped as `compose explicit_groups fun`); such a body gets no body group, keep, skipping test or restart closure, and its calls pass its composer and change words as usual.
- **Library composables called as declarations** (D13). The `BuiltinFunction` and `ComposerOperation` variants of the moved declarations were removed and their codec tags retired, never reused; every cache entry is keyed by the compiler identity, so the format version stayed. Dumps show calls of `prism/compose/runtime::composition`, `Node` and `LeafNode` instead, and the group key of a composable lambda given to a library function hashes the callee's declaration path.

Decisions from `comparable-borrowing-lambdas` (review item C8 (c), agreed with the user on 2026-10-21 in `docs/milestone-2-review-notes.md`: a composable keeps a borrowing lambda given to a plain function parameter by its descriptor and captures, compared at the receiving site; the MIR shape decided while proposing, implementing and reviewing the change, and logged in `docs/decisions-for-review.md`; the semantics are in the `compose` Design Rationale):

- **Comparability lives only in composed MIR** (D9). The typed tree already records what each capture is and how the closure takes it (`path-captures`), and whether a closure is comparable depends on the call it reaches, known only after lowering. So the compose transform marks a comparable closure with captures by `Body::capture_identities`, one `CaptureIdentity` (`address`, `value`, `version`) per capture local, its hidden version captures last; instances and the codec carry it, `prism dump-mir --composed` prints `comparable [...]` after the closure's header, and the validator checks one identity per capture local or none. A comparable closure that is not composable gets its hidden capture locals and identities and no other rewrite. Rejected: a typed-tree flag on closures.
- **Three composer operations** (D9). `keepable_lambda(&f) -> Bool` before the restart group, `keep_lambda<F>(composer, &f, bits) -> Int` in the keeping prologue, giving bits as `keep` does, and `kept_lambda<F> slot i (composer) -> F` in restart closures, each naming the parameter's function type so the backend passes its slot type record. Cost: constant per lambda argument; the scan that finds comparable closures is one pass over each composable body's calls and single assignments.

Decisions from `struct-field-defaults` (item 16a of the review round, the first packet of the review's agreed item C9, whose parts the user agreed on 2026-10-21 in `docs/milestone-2-review-notes.md`, Kotlin's default values on struct fields among them; the rest decided while proposing, implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **Field defaults are generators of the constructor path** (D2, D7). Each default is a `BodyOwner::Default` body of `<module>::<Struct>` for the field's index, called as `Callee::Default`, so symbols (`<module>::<Struct>#default(<field>)`), slots, hot-reload contracts, instance planning and the borrow checker's default rule are those of parameter defaults. A construction leaving fields out evaluates its written values in source order, into temporaries when a default borrows them, then calls the omitted fields' generators in field order with shared borrows of the earlier values they read, then builds the struct; one giving every field is lowered as before. Cost: one direct call per omitted field.

Decisions from `shared-references` (C9, agreed with the user on 2026-10-21 in `docs/milestone-2-review-notes.md`: "an `Rc` should really just be a shared reference, mutable or not depends on the referenced struct fields", and capturing a shared value takes a share automatically; the rest decided while proposing, implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **A share is taken by `clone`** (D4, apply): the enclosing body borrows the `Rc` place shared, calls the built-in `clone` into a temporary and moves it into the closure value, so the borrow's accesses are those of any borrow; since no share is taken past a `var` field, it crosses no guarded field. `Rc(value)` is the built-in `RcAllocate` (`builtin Rc<T>`). Rejected: a dedicated share instruction.
