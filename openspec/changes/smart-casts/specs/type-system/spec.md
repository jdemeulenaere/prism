# Spec Delta: type-system

## MODIFIED Requirements

### Requirement: Compound Assignment Typing
`t op= v` MUST typecheck as `t = t op v` with `t` written once. The target MUST be writable under the rules for `=` (`E4003` otherwise). The operator MUST apply to the target's type and the value's type: built in for `Int` with `Int` and `Double` with `Double` for every compound operator and `String` with `String` for `+=` only, else through an operator function (`operators`). Otherwise the type checker MUST report `E4002`, with help naming the operand types the operator accepts.

#### Scenario: Compound assignment of numbers and strings
- **WHEN** a body runs `var n = 1; n += 2; n -= 1; n *= 3; n /= 2; n %= 2`, `var d = 1.5; d += 0.5; d %= 1.0` and `var s = "a"; s += "b"`
- **THEN** the body typechecks successfully

#### Scenario: Compound assignment through fields and references
- **WHEN** `struct Counter { var count: Int }` and `mut fun Counter.bump() { count += 1; this.count *= 2 }` are declared, and `fun f(r: &mut Int, c: &mut Counter, k: &Int) { *r += k; c.count -= 1 }` is checked
- **THEN** the file typechecks successfully, and the value `k` is read through its reference

#### Scenario: Compound assignment to an immutable target rejected
- **WHEN** `struct P { val x: Int; var y: Int }` is declared and a body of `fun f(r: &Int, q: P)` runs `val n = 1; n += 1`, `var p = P(1, 2); p.x += 1`, `q.y += 1` or `*r += 1`
- **THEN** the type checker emits `E4003` for each but `q.y += 1`, as it does for `=`: `y` is a `var` field, writable through any path, the `val` parameter `q` included (references, "Var Fields Are Writable Through Any Path")

#### Scenario: Compound operator not applicable rejected
- **WHEN** a body of `fun f(a: Int?)` runs `var n = 1; n += "a"`, `var s = "a"; s -= "b"`, `var m = a; m += 1`, `var x = 1; x += 1.0` or `var b = true; b += true`
- **THEN** the type checker emits `E4002` for each, with help saying which operand types the operator accepts; `var m: Int? = 1; m += 1` typechecks, `m` being narrowed by its initializer ("Facts About Var Locals")

#### Scenario: Compound assignment does not consume its value
- **WHEN** `fun take(s: String) {}` is declared and `fun f(t: String) { var s = "a"; s += t; take(t) }` is checked
- **THEN** the file passes `prism check`, because `+=` reads `t` in place

### Requirement: Increment and Decrement Typing
`x++`, `++x`, `x--` and `--x` MUST change their target by one, as `x += 1` and `x -= 1` do and under every rule of compound assignment (a writable target, evaluated once, written through a setter or a `set` operator where it has one), for a target of type `Int`, and by `1.0` for `Double`. Any other target type MUST be `E4002`, with help naming the two types. The expression MUST have the target's type: a postfix one is the target's value before the change, a prefix one its value after.

#### Scenario: Increments typecheck
- **WHEN** `struct Counter { var count: Int }` is declared and a body of `fun f(c: &Counter, xs: &mut List<Int>, i: Int)` runs `var n = 0; n++; ++n; n--; --n`, `var d = 1.5; d++; --d`, `c.count++` and `xs[i]--`
- **THEN** the body typechecks without errors

#### Scenario: An increment has its target's type
- **WHEN** `struct Counter { var count: Int }`, `fun next(c: &Counter): Int = c.count++`, `fun f(): Double { var d = 0.5; return ++d }` and `fun g(xs: &mut List<Int>, i: Int): Int = --xs[i]` are checked
- **THEN** the file typechecks without errors

#### Scenario: Increment of an immutable target rejected
- **WHEN** `struct P { val x: Int }` is declared and a body of `fun f(p: P)` runs `val n = 1; n++` or `p.x--`
- **THEN** the type checker emits `E4003` for each, as it does for `n += 1` and `p.x -= 1`

#### Scenario: Increment of another type rejected
- **WHEN** `struct V : Copy { val x: Int }` and `operator fun V.plus(k: Int): V = V(x + k)` are declared and a body of `fun f(a: Int?)` runs `var s = "a"; s++`, `var b = true; b--`, `var m = a; m++` or `var v = V(1); v++`
- **THEN** the type checker emits `E4002` for each, saying that `++` and `--` apply to `Int` and `Double`; `plus` is not called

## ADDED Requirements

### Requirement: Stable Paths
A fact MUST attach only to a stable path: `this`, a parameter, a `val` local, a top-level `val`, a `var` local ("Facts About Var Locals"), or `a.p` where `a` is a stable path and `p` a `val` field, read through the references, boxes and shares around `a`. A `var` field, a property with a getter, a list element, a call's result, and a binding whose own type is a reference to or a box of a nullable MUST NOT be narrowed.

#### Scenario: Parameters and val locals
- **WHEN** `struct User { val name: String }`, `fun User.greet(): Int = 1`, `fun find(): User? = null`, `fun f(u: User?): Int { if (u == null) return 0; return u.name.length + u.greet() }` and `fun g(): Int { val u = find(); if (u == null) return 0; return u.name.length }` are checked
- **THEN** the file typechecks, `u` having type `User` after each `if`

#### Scenario: A val field of a stable path
- **WHEN** `struct Profile { val bio: String? }`, `struct User { val profile: Profile?, val nick: String? }` and `fun f(u: &User): Int { if (u.nick == null || u.profile == null || u.profile.bio == null) return 0; return u.nick.length + u.profile.bio.length }` are checked
- **THEN** the file typechecks: `u.nick`, `u.profile` and `u.profile.bio` are narrowed through the reference `u`

#### Scenario: A top-level value
- **WHEN** a file declares `val MOTTO: String? = null` and `fun f(): Int = if (MOTTO != null) MOTTO.length else 0`
- **THEN** the file typechecks

#### Scenario: A var field is not narrowed
- **WHEN** `struct User { var nick: String? }` and `fun f(u: &User): Int { if (u.nick != null) { return u.nick.length }; return 0 }` are checked
- **THEN** the type checker emits `E4006` for `u.nick.length`, with help saying that `nick` is a `var` property and suggesting to read it into a `val` first

#### Scenario: A getter, an element and a call are not narrowed
- **WHEN** `struct User { val names: List<String?> }`, `val User.first: String? get() = null` and `fun pick(): String? = null` are declared and a body of `fun f(u: &User): Int` runs `if (u.first != null) { return u.first.length }`, `if (u.names[0] != null) { return u.names[0].length }` or `if (pick() != null) { return pick().length }`
- **THEN** the type checker emits `E4006` for each `length`

#### Scenario: A reference to a nullable is not narrowed
- **WHEN** `fun f(r: &String?): Int { if (r != null) { return r.length }; return 0 }` is checked
- **THEN** the type checker emits `E4006` for `r.length`, while `fun g(r: &String?): Int { val s = r ?: return 0; return s.length }` typechecks

### Requirement: No Stable Path Through a Reference to a Copy Value
A path MUST NOT be stable past a reference (`&T`, `&mut T`) to a value of a `Copy` type: what such a reference reaches may be a `var` field, which has no guard and which any code holding its struct may write between a test and a use. The diagnostic's help MUST say so and suggest reading the value into a `val`. A box, a share and the variable of a `for` loop over a list are not such references, and a `Copy` value held by a binding itself is stable.

#### Scenario: A reference to a Copy value is not narrowed
- **WHEN** `struct Node : Copy { val n: Int? }`, `fun take(n: Int): Int = n`, `fun f(r: &Node): Int { if (r.n != null) { return take(r.n) }; return 0 }` and `fun Node.g(): Int { if (n != null) { return take(n) }; return 0 }` are checked
- **THEN** the type checker emits `E4004` for `r.n` and for `n`, each with help saying that the reference is to a value of the `Copy` type `Node`, which may change between the test and the use

#### Scenario: A Copy value read into a val is narrowed
- **WHEN** `struct Node : Copy { val n: Int? }`, `struct Holder { var node: Node }`, `fun g(r: &Node, h: &Holder): Int { val n = r.n; if (n != null) { h.node = Node(null); return n + 1 }; return 0 }`, `fun own(node: Node): Int = if (node.n != null) node.n + 1 else 0`, `fun sum(xs: &List<Node>): Int { var total = 0; for (x in xs) { if (x.n != null) { total += x.n } }; return total }` and a `main` that prints `g(h.node, h)` for `val h = Holder(Node(41))`, `own(Node(1))` and `sum(listOf(Node(1), Node(null), Node(2)))` run with `--check-allocations`
- **THEN** it prints `42`, `2` and `3` and exits with status 0: the loop's variable refers to an element, which nothing writes during the loop

### Requirement: A Smart Cast Holds Where Its Place Is Read
A place is read where it is used: the target of an assignment or a compound assignment after the assigned value, an indexed list after its index, the subject of a `when` again by each branch. A smart cast in such a place MUST be `E4040` when its binding is assigned between where the place is written and where it is read, with the assignment as a related location.

#### Scenario: An assignment whose value assigns the binding of its target
- **WHEN** `struct P { var count: Int }`, `struct U { val p: Heap<P>? }`, `fun wipe(u: &mut U?): Int { *u = null; return 7 }` and `fun f(a: U?) { var u = a; if (u != null && u.p != null) { u.p.count = wipe(&mut u) } }` are checked
- **THEN** the type checker emits `E4040` at `u.p`, saying that `u` is assigned before it is read here, with `&mut u` as a related location and help saying to move the assignment to a statement before this one

#### Scenario: A compound assignment whose value assigns its target
- **WHEN** `fun clear(n: &mut Int?): Int { *n = null; return 1 }` and `fun f(a: Int?): Int { var n = a; if (n == null) return 0; n += clear(&mut n); return n }` are checked
- **THEN** the type checker emits `E4040` at the target `n`

#### Scenario: An index that assigns its list
- **WHEN** `fun wipe(xs: &mut List<Int>?): Int { *xs = null; return 0 }` and `fun f(a: List<Int>?): Int { var xs = a; if (xs == null) return 0; return xs[wipe(&mut xs)] }` are checked
- **THEN** the type checker emits `E4040` at `xs`

#### Scenario: A guard that assigns a narrowed subject
- **WHEN** `enum Shape { Dot, Named(String) }`, `fun wipe(s: &mut Shape?): Boolean { *s = null; return false }` and `fun f(a: Shape?): Int { var s = a; if (s == null) return 0; return when (s) { Shape.Dot if wipe(&mut s) -> 0; Shape.Dot -> 2; Shape.Named(val t) -> 3 } }` are checked
- **THEN** the type checker emits `E4040` at the subject `s`, once

### Requirement: Facts Narrow Only Where the Narrowed Type Is Needed
A place whose declared type is the type expected of it, the left operand of `?:`, the receiver of `?.`, an operand of `==` or `!=` that holds no pointer, and the subject of a `when` with an `else` branch and no binding at the top of a branch MUST be read at the declared type, so that no fact is needed and none can be impossible. A safe call's result is nullable whatever is known of its receiver.

#### Scenario: Nullable uses of a local that a loop assigns
- **WHEN** `fun show(n: Int?) {}`, `fun next(): Int? = null`, `fun Int.twice(): Int = this * 2`, `fun f(): Int { var n: Int? = 1; var sum = 0; var last: Int? = null; var i = 0; while (i < 3) { show(n); if (n == 1) { sum += 10 }; sum += n ?: 100; sum += n?.twice() ?: 1000; when (n) { 1 -> sum += 5; else -> sum += 7 }; last = n; n = next(); i += 1 }; return sum + (last ?: 1) }` and a `main` that prints `f()` run with `--check-allocations`
- **THEN** it typechecks, although the initializer made `n` non-null before the loop that assigns it, and prints `2233`

#### Scenario: Nullable uses of a local that a lambda assigns
- **WHEN** `fun show(s: &String?) {}`, `fun take(n: Int?) {}`, `fun run(f: () -> Unit) { f() }` and `fun f(): Int { var s: String? = "a"; var n: Int? = 1; run { s = null; n = null }; show(s); take(n); val m: Int? = n; return (s ?: "none").length + (n ?: 7) + (m ?: 0) }` are checked
- **THEN** the file typechecks

#### Scenario: A safe call on a narrowed receiver is nullable
- **WHEN** `fun f(s: String?): Int { if (s == null) return 0; val a = s?.length; return a + 1 }` is checked
- **THEN** the type checker emits `E4002` for `a + 1`, with help saying that `a` may be null, as Kotlin does

#### Scenario: A fact handed on by an assignment
- **WHEN** `fun f(a: Int?): Int { if (a == null) return 0; val b: Int? = a; var c: Int? = null; c = a; return b + c }` is checked, and `fun run(f: () -> Unit) { f() }` with `fun g(a: Int?): Int { var x = a; if (x == null) return 0; val b: Int? = x; run { x = null }; return b + 1 }`
- **THEN** the first typechecks, `b` and `c` being non-null as `a` is, and the second reports `E4040` at `x` in the declaration of `b`: a lambda assigns `x`, whose fact `b` was given

#### Scenario: A fact from before a loop is not handed on
- **WHEN** `fun f(a: Int?): Int { var x = a; if (x == null) return 0; var n = 0; while (n < 3) { val b: Int? = x; n += b + 1 }; return n }` is checked
- **THEN** the type checker emits `E4002` for `b + 1`, with help saying that `b` may be null: the rest of the loop may assign `x`

### Requirement: Null Tests Give Facts
`p != null` MUST make the stable path `p` non-null where it is true, and `p == null` where it is false, with `null` on either side. `!c` MUST swap what `c` gives. `a && b` MUST give, when true, what both give, `b` being checked under what `a` gives when true; `a || b` MUST give, when false, what both give when false, `b` being checked under what `a` gives when false.

#### Scenario: The branches of an if
- **WHEN** `fun f(s: String?): Int = if (s != null) s.length else 0`, `fun g(s: String?): Int = if (s == null) 0 else s.length` and `fun h(s: String?): Int = if (null != s) s.length else 0` are checked
- **THEN** each typechecks

#### Scenario: Conjunction and disjunction
- **WHEN** `fun f(a: String?, b: String?): Int = if (a != null && b != null) a.length + b.length else 0`, `fun g(a: String?): Boolean = a != null && a.length > 0` and `fun h(a: String?): Boolean = a == null || a.length == 0` are checked
- **THEN** each typechecks, the right operand of `&&` seeing `a` non-null and that of `||` seeing it non-null too

#### Scenario: Negation
- **WHEN** `fun f(a: String?): Int = if (!(a == null)) a.length else 0` is checked
- **THEN** the file typechecks

#### Scenario: A fact of one branch does not hold in the other
- **WHEN** `fun f(a: String?): Int = if (a != null) 0 else a.length` or `fun g(a: String?, b: String?): Int = if (a != null || b != null) a.length else 0` is checked
- **THEN** the type checker emits `E4006` for `a.length` in each

### Requirement: A Tested Chain Narrows Its Receivers
A test against `null` of a safe navigation `a?.p` or `a?.f(…)` MUST give, where the chain's value is non-null, the non-null fact to every stable receiver of the chain, and to the chain's own path when it is stable.

#### Scenario: A tested safe navigation
- **WHEN** `struct Profile { val bio: String? }`, `struct User { val profile: Profile? }` and `fun f(u: User?): Int { if (u?.profile?.bio != null) { return u.profile.bio.length }; return 0 }` are checked
- **THEN** the file typechecks: `u`, `u.profile` and `u.profile.bio` are non-null in the branch

### Requirement: A Narrowed Path Has Its Non-Null Type
Where a fact makes a stable path of type `T?` non-null, a read of it MUST have type `T`: its members and extensions are used with `.`, it is passed, returned and compared as a `T`, and a `when` over it needs no `null` branch. The place an assignment replaces and the operand of `&mut` MUST keep the declared type ("A Test Against Null Reads the Declared Type" lists the other reads that do).

#### Scenario: Uses of a narrowed value
- **WHEN** `enum Shape { Dot, Line(Int) }`, `fun size(s: &String): Int = s.length` and `fun f(s: String?, p: Shape?): String { if (s == null || p == null) return ""; val n = size(s) + when (p) { Shape.Dot -> 0; Shape.Line(val k) -> k }; return s }` are checked
- **THEN** the file typechecks, `s` being lent to `size` as a `&String` and returned as a `String`

#### Scenario: Assigning a narrowed local
- **WHEN** `fun f(a: String?): Int { var s = a; if (s != null) { s = null; return 1 }; return 0 }` is checked
- **THEN** the file typechecks: the assignment target `s` has its declared type `String?`

#### Scenario: A compound assignment of a narrowed number
- **WHEN** `fun f(a: Int?): Int { var n = a; if (n == null) return 0; n += 1; return n }` is checked
- **THEN** the file typechecks, `n += 1` reading `n` as an `Int`

### Requirement: A Test Against Null Reads the Declared Type
The operand of `== null` and `!= null`, and the subject of a `when` with a `null` pattern, MUST be read at its declared type whatever is known of it, so that testing a path again is not an error. A place lent to a parameter of type `&T?` or `&mut T?` MUST be lent at its declared type, since references are invariant.

#### Scenario: A path tested again
- **WHEN** `fun f(s: String?): Int { if (s == null) return 0; if (s != null) { return s.length }; return when (s) { null -> 1; else -> s.length } }` is checked
- **THEN** the file typechecks: the second test and the `when` read `s` as a `String?`

#### Scenario: A narrowed place lent as a nullable
- **WHEN** `fun show(s: &String?) {}` and `fun f(s: String?) { if (s == null) return; show(s) }` are checked
- **THEN** the file typechecks, `show` being lent the place `s` itself, of type `String?`

### Requirement: Facts Hold Where Every Path Agrees
After an `if`, a fact MUST hold only if it holds at the end of every branch that reaches the code after it, a missing `else` being an empty branch that sees what the condition gives when false. A branch that exits (`return`, `break`, `continue`, a call returning `Nothing`) MUST NOT count. A fact a branch learned MUST NOT hold in its sibling branch.

#### Scenario: A guard clause
- **WHEN** `fun f(s: String?): Int { if (s == null) return 0; return s.length }` and `fun g(s: String?): Int { if (s == null) { println(0); return 0 }; return s.length }` are checked with `import /prism/core`
- **THEN** both typecheck: the branch that exits is a block whose last statement is the `return`

#### Scenario: The other branch exits
- **WHEN** `fun f(a: String?, b: String?): Int { if (a != null) { if (b == null) return 1 } else { return 0 }; return a.length + b.length }` is checked
- **THEN** the file typechecks: the facts the first branch ends with hold after the `if`

#### Scenario: Both branches learn the fact
- **WHEN** `fun f(a: String?, c: Boolean): Int { if (c) { if (a == null) return 0 } else { if (a == null) return 1 }; return a.length }` is checked
- **THEN** the file typechecks

#### Scenario: Only one branch learns the fact
- **WHEN** `fun f(a: String?, c: Boolean): Int { if (c) { if (a == null) return 0 }; return a.length }` is checked
- **THEN** the type checker emits `E4006` for `a.length`

#### Scenario: A call that never returns
- **WHEN** a file importing `/prism/system` declares `fun f(s: String?): Int { if (s == null) { exitProcess(1) }; return s.length }`
- **THEN** the file typechecks

### Requirement: Operands That Exit Give Facts
`p ?: e` MUST make the stable path `p`, and each stable receiver of a chain `p`, non-null after the expression when `e` exits. `c || e` MUST leave what `c` gives when true, and `c && e` what it gives when false, when `e` exits. The right operand of `&&`, `||` and `?:` and the arguments of a `?.` call MUST be checked under the facts their evaluation implies, and what they learn MUST NOT hold after them otherwise.

#### Scenario: Elvis with a return
- **WHEN** `struct User { val nick: String? }` and `fun f(u: User?): Int { val n = u?.nick?.length ?: return 0; return n + u.nick.length }` are checked
- **THEN** the file typechecks, `n` being an `Int` and `u` and `u.nick` non-null after the declaration

#### Scenario: Disjunction with a return
- **WHEN** `fun f(s: String?): Int { s != null || return 0; return s.length }` is checked
- **THEN** the file typechecks

#### Scenario: The arguments of a safe call
- **WHEN** `fun String.at(n: Int): Int = n` and `fun f(s: String?): Int? = s?.at(s.length)` are checked
- **THEN** the file typechecks, the argument reading `s` as a `String`

### Requirement: Facts About Var Locals
A fact about a path that starts at a `var` local MUST end at the next assignment of that local that can reach the use, and not at one in a branch the use is not after. An assignment or a declaration with a written nullable type whose value is non-null MUST make the local non-null. After a join, such a fact MUST hold when it holds at the end of every branch that reaches it.

#### Scenario: From the test to the next assignment
- **WHEN** `fun next(): String? = null` and `fun f(): Int { var s = next(); if (s == null) return 0; val n = s.length; s = next(); return n + s.length }` are checked
- **THEN** the type checker emits `E4006` for the second `s.length` only

#### Scenario: An assignment in a sibling branch
- **WHEN** `fun f(a: String?, c: Boolean): Int { var s = a; if (s == null) return 0; if (c) { s = null } else { return s.length }; return 0 }` is checked
- **THEN** the file typechecks: the `else` branch does not see the other branch's assignment

#### Scenario: An assignment in a branch that exits
- **WHEN** `fun f(a: String?, c: Boolean): Int { var s = a; if (s == null) return 0; if (c) { s = null; return 1 }; return s.length }` is checked
- **THEN** the file typechecks

#### Scenario: An assignment in a branch that continues
- **WHEN** `fun f(a: String?, c: Boolean): Int { var s = a; if (s == null) return 0; if (c) { s = null }; return s.length }` is checked
- **THEN** the type checker emits `E4006` for `s.length`

#### Scenario: A non-null value assigned
- **WHEN** `fun f(c: Boolean): Int { var s: String? = null; if (c) { s = "a" } else { s = "b" }; val t: String? = "c"; return s.length + t.length }` is checked
- **THEN** the file typechecks

#### Scenario: Reassigned in one branch, kept in the other
- **WHEN** `fun cut(s: &String): String = "x"` and `fun f(a: String?, c: Boolean): Int { var s = a; if (s == null) return 0; if (c) { s = cut(s) }; return s.length }` are checked
- **THEN** the file typechecks: `s` is non-null at the end of both branches

### Requirement: Writes Through a Local End Its Facts
While references exist, a write through a local (`*r = v`), a mutable borrow of it or of what it refers to (`&mut x`, the receiver of a `mut fun`, a `&mut` binding passed to a call) MUST end the facts of every path that starts at the local, as an assignment does. A shared borrow, a read and a write to a `var` field MUST NOT end any.

#### Scenario: A mutable borrow ends the facts
- **WHEN** `struct User { val nick: String? }`, `fun reset(u: &mut User) {}` and `fun f(u: &mut User): Int { if (u.nick == null) return 0; reset(u); return u.nick.length }` are checked
- **THEN** the type checker emits `E4006` for `u.nick.length`, with help saying that `u.nick` may be null here

#### Scenario: A shared borrow keeps them
- **WHEN** with that `User`, `fun show(u: &User) {}` and `fun f(u: &mut User): Int { if (u.nick == null) return 0; show(u); return u.nick.length }` are checked
- **THEN** the file typechecks

#### Scenario: A write through the local
- **WHEN** with that `User`, `fun f(u: &mut User, v: User): Int { if (u.nick == null) return 0; *u = v; return u.nick.length }` is checked
- **THEN** the type checker emits `E4006` for `u.nick.length`

### Requirement: Loops and Facts
Inside a loop, a read that a fact from before the loop narrows MUST be `SmartCastImpossible` (`E4040`) when the loop assigns the fact's local, naming the assignment. What a `while` condition gives when true MUST hold in its body, and what it gives when false after a `while` that no `break` leaves. Facts learned in a loop body MUST NOT hold after the loop.

#### Scenario: A loop that assigns the local
- **WHEN** `fun next(): String? = null` and `fun f(a: String?): Int { var s = a; if (s == null) return 0; var n = 0; while (n < 3) { n += s.length; s = next() }; return n }` are checked
- **THEN** the type checker emits `E4040` at `s.length`, saying that `s` is assigned by this loop, with the assignment as a related location

#### Scenario: A loop that only reads
- **WHEN** `fun f(a: String?): Int { var s = a; if (s == null) return 0; var n = 0; while (n < 3) { n += s.length }; return n }` is checked
- **THEN** the file typechecks

#### Scenario: A while condition
- **WHEN** `fun next(s: &String): String? = null` and `fun f(a: String?): Int { var s = a; var n = 0; while (s != null) { n += s.length; s = next(s) }; return n }` are checked
- **THEN** the file typechecks, `s` being a `String` in the body up to its assignment

#### Scenario: After a while without break
- **WHEN** `fun next(): String? = "a"` and `fun f(): Int { var s: String? = null; while (s == null) { s = next() }; return s.length }` are checked, and the same body with `if (false) break` in the loop
- **THEN** the first typechecks and the second reports `E4006` for `s.length`

### Requirement: Lambdas and Facts
A local that a lambda assigns MUST never be narrowed: a read of it that a fact narrowed is `E4040`, wherever the lambda is. Inside a lambda, a fact from outside MUST hold only when its path starts at a `val` that is not a mutable reference; a test inside the lambda gives facts as anywhere. Facts learned inside a lambda MUST NOT hold outside it.

#### Scenario: A lambda that assigns the local
- **WHEN** `fun run(f: () -> Unit) { f() }` and `fun f(a: String?): Int { var s = a; if (s == null) return 0; val n = s.length; run { s = null }; return n }` are checked
- **THEN** the type checker emits `E4040` at `s.length`, saying that `s` is assigned in a lambda, with the assignment as a related location and help suggesting a `val` copy

#### Scenario: A val is narrowed inside a lambda
- **WHEN** with that `run`, `fun f(s: String?): Int { if (s == null) return 0; var n = 0; run { n = s.length }; return n }` is checked
- **THEN** the file typechecks

#### Scenario: A var is tested again inside a lambda
- **WHEN** with that `run`, `fun f(a: String?): Int { var s = a; if (s == null) return 0; var n = 0; run { n = s.length }; run { if (s != null) { n = s.length } }; return n }` is checked
- **THEN** the type checker emits `E4006` for the first `s.length` only

#### Scenario: A fact learned in a lambda stays there
- **WHEN** with that `run`, `fun f(s: String?): Int { run { if (s == null) return }; return s.length }` is checked
- **THEN** the type checker emits `E4006` for `s.length`

### Requirement: Functions Annotated With Facts
A call of a function annotated `@Asserts` (`standard-library`) MUST, once it has returned, give what its first argument gives when true when that parameter is a `Boolean`, and make its first argument non-null when the parameter is a nullable or a reference to one. A call of a function annotated `@TrueForNull` MUST give, when false, that its first argument is non-null. A call whose later arguments may assign MUST say nothing of a first argument that is a value.

#### Scenario: Asserting a condition and a value
- **WHEN** a library test module `/prism/test` declares `@Asserts public fun require(value: Boolean): Unit {}` and `@Asserts public fun <T> requireNotNull(value: &T?): Unit {}`, and a workspace file importing it declares `fun f(a: String?, b: String?): Int { require(a != null); requireNotNull(b); return a.length + b.length }`
- **THEN** the file typechecks

#### Scenario: A later argument that assigns
- **WHEN** a library test module declares `@Asserts public fun requireValue(value: Int?, other: Int): Unit {}`, and a workspace file declares `fun clear(n: &mut Int?): Int { *n = null; return 0 }`, `fun take(n: Int): Int = n` and `fun f(a: Int?): Int { var n = a; requireValue(n, clear(&mut n)); return take(n) }`
- **THEN** the type checker emits `E4004` for `n` in `take(n)`: `n` was read for the first argument before the second assigned it, while `requireValue(n, k)` with a parameter `k` leaves `n` non-null

#### Scenario: A test that is true for null
- **WHEN** that module declares `@TrueForNull public fun isNullOrEmpty(value: &String?): Boolean = true`, and a workspace file declares `fun f(s: String?): Int = if (isNullOrEmpty(s)) 0 else s.length` and `fun g(s: String?): Int = if (!isNullOrEmpty(s)) s.length else 0`
- **THEN** both typecheck, while `if (isNullOrEmpty(s)) s.length else 0` reports `E4006`

### Requirement: A Nullable That Is Not Narrowed Says Why
When a value of type `T?` is used where a `T` is needed, the diagnostic (`E4006`, `E4002`, `E4004`, `E4005` or `E4026`) MUST carry help: for a stable path, that it may be null here, with the test to write; for a `var` field or a property with a getter, that it is not smart cast and why, suggesting a `val`; for any other expression, to bind it to a `val` and test it. No such help MUST mention a payload, a move or a borrow.

#### Scenario: Help for a stable path
- **WHEN** `struct User { val name: String }` and `fun f(u: User?): Int = u.name.length` are checked
- **THEN** the type checker emits `E4006` with help saying that `u` may be null here and suggesting `if (u != null)` or `?.`

#### Scenario: Help for an argument
- **WHEN** `fun take(s: String): Int = 1` and `fun f(s: String?): Int = take(s)` are checked
- **THEN** the type checker emits `E4004` with the same help for `s`

### Requirement: Smart Casts Cost Linear Compile Time
Tracking facts MUST cost a constant number of steps per test, assignment, branch and read, with a near-constant factor, and a join the facts of its smaller branch, plus one step per fact about an assigned local that outlives a join. A body that tests no value against `null` MUST cost one comparison per place it reads. No step MUST copy the facts of a body, nor grow with nesting depth for a fact that no assignment ends.

#### Scenario: Many paths
- **WHEN** a test of `compile_timing` checks the shape `smart-cast-paths` at 256, 1,024 and 4,096 paths
- **THEN** the `type` stage grows near-linearly with the number of paths

#### Scenario: Deep nesting
- **WHEN** a test of `compile_timing` checks the shape `smart-cast-nesting` at depths 30, 60 and 120
- **THEN** every stage of at least 5 ms grows at most x2.5 per doubling of the depth, as the other shapes of `LINEAR_DEPTH` do

#### Scenario: Assigned locals
- **WHEN** a test of `compile_timing` checks the shape `smart-cast-assignments` at 256, 1,024 and 4,096 locals
- **THEN** the `type` stage grows near-linearly with the number of locals

#### Scenario: The pass agrees with copied maps
- **WHEN** a test of the type checker checks generated bodies with the pass and with a reference that copies every fact at every branch
- **THEN** the two narrow the same reads and report the same `E4040`s
