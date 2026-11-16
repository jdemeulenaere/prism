## ADDED Requirements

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
