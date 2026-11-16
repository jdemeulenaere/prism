## MODIFIED Requirements

### Requirement: A Binding Holds Its Object Until Its Scope Ends
A binding of a counted type MUST hold its reference from its initialization to the end of its scope, unless its last use in the same run of code hands the reference on (a store, a return, an argument of a constructor), after which the receiver holds it; a temporary MUST hold its own to the end of its statement. An object MUST be destroyed when its last reference is released, its properties then in declaration order. A write MUST store the new reference before it releases the old one.

#### Scenario: An object outlives the binding that made it
- **WHEN** `class Node(val id: Int)`, `class Holder { var node: Node? = null }` and `fun fill(h: Holder) { val n = Node(9); h.node = n }` are declared and `fun main() { val h = Holder(); fill(h); println(h.node?.id ?: 0); h.node = Node(1); println(h.node?.id ?: 0) }` runs with `--check-allocations`
- **THEN** stdout is `9` and `1`, one per line, the exit status is 0 and no object is reported leaked or freed twice

#### Scenario: A last use hands the reference on
- **WHEN** `class Node(val id: Int)`, `class Box(val node: Node)` and `fun wrap(): Box { val n = Node(3); return Box(n) }` are declared and `fun main() { println(wrap().node.id) }` runs with `--check-allocations` in every counting mode
- **THEN** stdout is `3`, the exit status is 0, and `prism dump-mir --counted` shows `n` moved into the constructor's argument and not dropped

#### Scenario: A use after a store keeps the binding
- **WHEN** `class Node(val id: Int)` and `class Box(val node: Node)` are declared and `fun main() { val n = Node(4); val b = Box(n); println(n.id + b.node.id) }` runs with `--check-allocations`
- **THEN** stdout is `8`, and `prism dump-mir --counted` shows `n` shared into the constructor's argument and dropped at the end of its scope

## ADDED Requirements

### Requirement: Parameters and Receivers Are Lent
A parameter of a counted type (a class, interface or string value, a word, an array, or a nullable of one) and every receiver MUST be lent by the caller: the object MUST stay alive for the whole call without a reference of the callee's own, and the callee MUST take one only where it keeps the value. Results, and the value parameters of constructors and class initializers, MUST be owned. Nothing about a body MAY change how it is called.

#### Scenario: A lent argument is kept by a store
- **WHEN** `class Node(val id: Int)`, `class Holder { var node: Node? = null }` and `fun keep(h: Holder, n: Node) { h.node = n }` are declared and `fun main() { val h = Holder(); val n = Node(5); keep(h, n); println(n.id + (h.node?.id ?: 0)) }` runs with `--check-allocations`
- **THEN** stdout is `10`, the exit status is 0, and `prism dump-mir --counted` shows `keep`'s `n` lent and shared into the property, and no drop of `h` or `n` in `keep`

#### Scenario: A value read from a var property is retained for the call
- **WHEN** `class Child(val id: Int)`, `class Holder(var child: Child)` and `fun replace(h: Holder, c: Child): Int { h.child = Child(9); return c.id }` are declared and `fun main() { val h = Holder(Child(1)); println(replace(h, h.child)); println(h.child.id) }` runs with `--check-allocations` in every counting mode
- **THEN** stdout is `1` and `9`, one per line, and the exit status is 0: the caller holds a reference to the old child until `replace` returns

#### Scenario: An element given to a call that clears its list
- **WHEN** `class Child(val id: Int)` and `fun clearing(xs: MutableList<Child>, c: Child): Int { xs.clear(); return c.id }` are declared and `fun main() { val xs = mutableListOf(Child(7)); println(clearing(xs, xs[0])) }` runs with `--check-allocations` in every counting mode
- **THEN** stdout is `7`, and the exit status is 0
