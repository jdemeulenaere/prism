## MODIFIED Requirements

### Requirement: Reserved Bits of the Count Word
The flags of a count word MUST be: bit 0, static; bit 1, a weak reference exists; bit 2, immutable and shared across threads (reserved); bit 3, being destroyed; bits 4 to 7, reserved (no cycle collector); bit 8, closure in a frame; bit 9 and bit 63, part closure. Bits 10 to 15 MUST be zero. Generated code and the runtime MUST leave bits 4 to 7 and bit 2 zero, and set bit 1 only while a weak cell exists for the object.

#### Scenario: Sharing sets no flag
- **WHEN** a Rust test compiles `fun make(): Rc<Int> = Rc(7)` and `fun both(a: &Rc<Int>): Rc<Int> = a.clone()`, calls `make`, calls `both` on its result and reads the object's count word
- **THEN** it is 131072: a count of two and no flag

#### Scenario: Weak bit set while a weak cell exists
- **WHEN** a Rust test of the runtime creates a weak cell for a live heap object, checks its count word, and then releases the weak cell
- **THEN** bit 1 (`WEAK_BIT`) is set while the weak cell lives and cleared once the last weak cell reference is released

### Requirement: Trace Glue Enumerates the Shares a Value Holds
The trace entry of a type that can hold a strong share or word, and of no other type, MUST be the glue `<unit>#trace(<type>)`, taking a value's address, a visitor and a context word. It MUST call the visitor once with each non-null strong share and reference word in drop order (fields, variant payloads, nullables, boxes, lists), skipping `@Weak` properties. It MUST NOT enter the object a reference refers to, nor a function value's environment.

#### Scenario: Trace glue in the IR dump
- **WHEN** `struct Leaf { val name: String }`, `struct Node { var next: Rc<Node>?, val items: List<Rc<Leaf>>, val name: String }`, `fun leaf(): Rc<Leaf> = Rc(Leaf("l"))` and `fun node(): Rc<Node> = Rc(Node(null, listOf(), "n"))` are declared and `prism dump-clif main.prism` runs
- **THEN** after the file's functions it prints `function main#trace(main::Node)`, which calls its visitor on a path taken only when `next` is not 0 and in a loop over the elements of `items`, and it prints no `main#trace(main::Leaf)`

#### Scenario: Tracing visits each share once
- **WHEN** a Rust test compiles the declarations of "Trace glue in the IR dump" with `fun build(): Rc<Node> = Rc(Node(node(), listOf(leaf(), leaf()), "n"))`, calls `build`, and calls the trace entry of the result's descriptor on the result with a visitor that records its arguments
- **THEN** the visitor is called three times with the context it was given: with the share in `next`, then with the two elements of `items` in order

#### Scenario: Tracing visits words that are references
- **WHEN** a Rust test compiles `struct Slot { val a: Any, val b: Any?, val c: Any, val d: List<Any> }` and `fun build(t: Rc<Int>): Rc<Slot> = Rc(Slot(true, null, 1.5, listOf('x', t)))`, calls `build` with a share, and calls the trace entry of the result's descriptor on the result with a visitor that records its arguments
- **THEN** the visitor is called twice: with the box of `c`, then with the share that is the second element of `d`; it is never called with an immediate or with 0

#### Scenario: Trace glue skips weak properties
- **WHEN** `class Child(@Weak val parent: Child?)` has only a `@Weak` property and no strong references
- **THEN** its descriptor sets `NO_CYCLE_FLAG` with no trace entry, and a class with both strong and `@Weak` properties visits only its strong properties in trace glue and `TraceFieldTable`

## ADDED Requirements

### Requirement: Weak Cells and Destruction Clearing
A weak cell MUST be a 24-byte runtime object (header plus 8-byte target pointer) with `NO_CYCLE_FLAG` and a drop entry that clears `WEAK_BIT` and removes its weak-table entry when the target is live. Destruction MUST clear an object's weak cell before queueing or running any drop entry, adding zero instructions to retains and non-final releases.

#### Scenario: Weak cell allocation, reuse, and clearing on destruction
- **WHEN** a Rust test creates two weak cells for one live object, reads through one, and destroys the object
- **THEN** both share one 24-byte weak cell, reading returns the retained object while live, and reading after destruction returns null without touching the freed object

### Requirement: Weak Reference Entry Points and Inline Reads
Reads of `@Weak` properties and locals MUST lower inline within 12 instructions, yielding an owned nullable target without lending it. The runtime MUST provide `prism_rt_weak_make`, `prism_rt_weak_read`, `prism_rt_weak_make_word`, and `prism_rt_weak_read_word` for weak-cell creation, word-form weak references, and runtime reads.

#### Scenario: Inline weak property read in Cranelift IR
- **WHEN** `class Comment(@Weak val parent: Comment?)` and `fun getParent(c: Comment): Comment? = c.parent` are compiled
- **THEN** `getParent` reads `parent` inline (null check cell, load target, null check target, retain target) with no call to `prism_rt_weak_read`
