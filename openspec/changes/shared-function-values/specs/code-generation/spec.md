# Spec Delta: code-generation

## ADDED Requirements

### Requirement: A Function Value Is a Reference to a Closure Object
A value of a function type, composable or not, MUST be one pointer-sized word: a reference to a closure object, which has the 16-byte header of every object (count word, descriptor) followed by its captures at the offsets the closure's code reads them. It MUST be held, passed and returned as a scalar, and a nullable function value MUST be the same word, 0 for `null`.

#### Scenario: Layout of a struct holding a function value
- **WHEN** `prism dump-layout main.prism` runs on a file declaring `struct Task { val run: () -> Unit, val id: Int }` and `fun later(f: (() -> Unit)?) {}`
- **THEN** it shows `Task` with size 16 and alignment 8, `run` at offset 0 and `id` at 8, and `(() -> Unit)?` with size 8 as a nullable pointer

#### Scenario: Signature of a function taking a function value
- **WHEN** `fun call(f: () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs
- **THEN** `call` takes one machine value, the reference `f`, and returns a 32-bit integer

### Requirement: Closure Objects Are Static, in a Frame or on the Heap
A lambda that captures nothing, and a named function used as a value, MUST be a static object of its unit. A lambda with captures MUST be built in the frame of the function that evaluates it, with a count word flagged as in a frame, allocating nothing and running nothing at the end of its scope. One layout MUST serve the three places, so one body of code reads the captures of each.

#### Scenario: A lambda without captures is static data
- **WHEN** `fun run(f: () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs on a file holding `fun main() { println(run { 2 }) }`
- **THEN** `main` passes the address of the data symbol `main::main#closure0#object`, and writes nothing to its frame for the lambda

#### Scenario: A capturing lambda is built in the frame
- **WHEN** `fun run(f: () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs on a file holding `fun main() { val a = 1; println(run { a + 1 }) }`
- **THEN** `main` writes the frame count word, the address of `main::main#closure0#descriptor` and the capture into a stack slot, calls no allocation function, and `prism run --check-allocations main.prism` prints `2` with status 0

### Requirement: Sharing a Function Value Promotes a Frame Object
The share of a value whose static type is a function type MUST read the object's count word: a heap object is counted, a static one left as it is, and one in a frame is promoted by the runtime, which allocates an object of the descriptor's size, copies the captures, takes a share of each captured object, and gives the new reference, the one stored. The frame object MUST stay valid for its frame. A borrowing closure MUST never be promoted.

#### Scenario: A lambda kept by a callee allocates once
- **WHEN** `class Holder(val f: () -> Int)` and `fun main() { val a = 1; val h = Holder({ a + 1 }); println(h.f()) }` run with `--check-allocations`
- **THEN** it prints `2`, the lambda's object is allocated once, by its promotion, nothing is live at exit and the status is 0

#### Scenario: A frame object reaching the generic retain fails a checked run
- **WHEN** a Rust test gives the runtime's retain entry a closure object whose count word has the frame flag, under the allocation check
- **THEN** the runtime stops with a message naming a frame closure retained without promotion

### Requirement: A Closure's Captures Are Described by a Table
The descriptor of a closure whose captures are each one word, or bits compared as they are, MUST point at a static table with one kind per capture (bits of a width, a `Float`, a `Double`, a string, an object, a word, an address, a cell), from which the runtime releases, traces, compares, hashes and promotes its objects: such a closure MUST have no generated glue. A closure holding a single-owner value MUST keep generated drop and equality entries and MUST be allocated where it is built.

#### Scenario: A closure sharing an object has no glue of its own
- **WHEN** `class Model(var n: Int)`, `class Holder(val f: () -> Int)` and `fun make(m: Model, k: Long): Holder = Holder({ m.n + k.toInt() })` are declared and `prism dump-clif main.prism` runs
- **THEN** the dump holds no function named `main::make#closure0#drop-environment`, `#equals-environment` or `#duplicate-environment`, and `main::make#closure0#descriptor` names the runtime's closure entries and a table of an object and 8 bytes of bits

## MODIFIED Requirements

### Requirement: Each Closure Has a Descriptor
Each compiled closure body MUST have one descriptor, static data of its unit named `<closure symbol>#descriptor`: an object type descriptor (size, alignment, flags with the closure flag, drop, trace, equality, hash and text entries), followed at a fixed offset by the address of the slot of the closure's code, the closure's flags (borrowing or not) and its capture table. Every object the closure builds MUST have that descriptor in its header.

#### Scenario: Building a closure names its descriptor
- **WHEN** `fun run(f: () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs on a file holding `fun main() { val a = 1; println(run { a + 1 }) }`
- **THEN** the body of `main` writes the address of the data symbol `main::main#closure0#descriptor` into the header of the closure object it passes to `run`

### Requirement: Calls of Function Values Go Through the Descriptor's Slot
A call of a function value MUST load the descriptor from the object's header, the slot address from the descriptor and the code from that slot, three loads, and call it indirectly with the object's reference as the environment, so that a repointed slot is followed by every value built before. No call of a function value MUST be inlined.

#### Scenario: A call of a function value in the IR dump
- **WHEN** `fun call(f: () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs
- **THEN** the body of `call` loads the descriptor from 8 bytes before `f`, the slot address from the descriptor and the code from the slot, and calls it indirectly passing `f`

#### Scenario: A repointed closure slot is followed
- **WHEN** a program declares `fun run(f: () -> Int): Int = f()` and `fun main() { println(run { 1 }); println(run { 2 }) }`, and before `main` runs the slot of `main::main#closure0` is pointed at the code of `main::main#closure1`
- **THEN** the program prints `2` twice

### Requirement: The Runtime Gives the Equality Glue of Scalars, Callbacks and References
The equality glue of a type whose values are one scalar (one function per width: `Boolean` and `Byte`, `Short`, `Int`, `Char` and an enum class's entry, `Long`, `Float`, `Double`), of every function type and of a kept reference MUST be the runtime's, which every unit's records and comparisons name: no unit, an instance's included, generates it again. A `Float` or `Double` compares as Kotlin's boxed values; two function values as `function-values` says.

#### Scenario: Records name the runtime's glue of scalars, callbacks and references
- **WHEN** a Rust test lowers a file declaring `compose fun Plus(onClick: () -> Unit) {}` and `compose fun Screen(n: Int) { Button(onClick = { println(n) }) {} }`, and a file whose composable remembers a value and keeps an `Int`
- **THEN** the equality entry of `main#type(() -> Unit)` is `prism_rt_function_value_equals_at`, that of `main#type(Int)` is `prism_rt_equals_32`, and neither unit has a function named `main#equals(...)` or `main#identity(...)` for them

## REMOVED Requirements

### Requirement: Function Values Are a Descriptor and an Environment
**Reason**: A function value is one word, a reference to a closure object (D-025, D1); see "A Function Value Is a Reference to a Closure Object".
**Migration**: None in programs; Rust entries that took a function value by address take its reference.

### Requirement: Environments of Borrowing Closures Hold Pointers in the Creating Frame
**Reason**: Every closure with captures is built in its maker's frame, borrowing or owning; see "Closure Objects Are Static, in a Frame or on the Heap".
**Migration**: None.

### Requirement: Dropping a Function Value Runs Its Drop Entry
**Reason**: Dropping a function value is the release of an object; no unit generates `#drop(<function type>)`.
**Migration**: None.

### Requirement: Owned Environments Are One Allocation
**Reason**: An owning closure is allocated by the share that first keeps it, not where it is built; see "Sharing a Function Value Promotes a Frame Object".
**Migration**: None.

### Requirement: Owned Environments Are Freed by Their Drop Function
**Reason**: A closure object is destroyed as any object is, from its descriptor: by the runtime's table-driven entries, or by generated entries for a closure holding a single-owner value.
**Migration**: None.

### Requirement: Small Owned Environments Are Held in the Function Value
**Reason**: One word holds the reference; a kept lambda with one capture is an object like the others (D1's stated cost: one allocation where it is first kept).
**Migration**: None.

### Requirement: Keepable Closures Compare and Duplicate Their Environments
**Reason**: Equality and promotion are the runtime's, from the capture table; see "A Closure's Captures Are Described by a Table".
**Migration**: None.

### Requirement: A Function Reference Is a Pointer to a Function Value
**Reason**: The function reference type `&F` leaves the language.
**Migration**: Write the function type.
