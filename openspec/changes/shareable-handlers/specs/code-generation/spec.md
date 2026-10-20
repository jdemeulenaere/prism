## MODIFIED Requirements

### Requirement: Function Values Are a Descriptor and an Environment
A value of a function type that is not `attached`, composable or not, MUST be 16 bytes with the alignment of a pointer: the address of its closure's descriptor at offset 0, never null, and at offset 8 its environment word: the address of its environment, null when the closure captures nothing, or the environment itself when it is held inline. It MUST be held, passed and returned in memory like a struct, and a nullable function value MUST be laid out with a tag byte.

#### Scenario: Layout of a struct holding a function value
- **WHEN** `prism dump-layout main.prism` runs on a file declaring `struct Task { val run: () -> Unit, val id: Int }` and `fun later(f: (() -> Unit)?) {}`
- **THEN** it shows `Task` with size 24 and alignment 8, `run` at offset 0 and `id` at 16, and `(() -> Unit)?` with size 24, its tag at offset 0 and its payload at 8

#### Scenario: Signature of a function taking a function value
- **WHEN** `fun call(f: () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs
- **THEN** `call` takes one machine value, the address of `f`, and returns a 64-bit integer

#### Scenario: An escaping parameter is represented alike
- **WHEN** `fun call(f: escaping () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs
- **THEN** `call` takes one machine value, the address of `f`, and returns a 64-bit integer

### Requirement: Kept Values Are Compared by Equality Glue
Every type with a slot type record, other than a kept borrow's reference type, MUST have equality glue taking the two values' addresses and returning a `Bool`, scalars included, that gives `==` of the type. The equality glue of a function type that is not `attached` MUST compare two values as equal exactly when they have the same descriptor, its environment equality entry is not null, and the entry finds their environments equal; that of an `attached` function type MUST compare their handles. Keeping a borrow MUST call no glue of its referent type.

#### Scenario: A kept value that is never equal to itself
- **WHEN** `struct D : Copy { val v: Double }`, `compose fun Show(d: D) { println("show") }`, `fun screen(v: Double): compose () -> Unit = { Show(D(v)) }` and `fun main() { val nan = 0.0 / 0.0; val c = composition(screen(nan)); c.setContent(screen(nan)); c.setContent(screen(1.0)); c.setContent(screen(1.0)) }` run
- **THEN** `show` is printed three times: on both passes with `NaN`, and on the first pass with `1.0`

#### Scenario: A kept attached argument is compared by its handle
- **WHEN** `compose fun Plus(onClick: attached () -> Unit) {}` is declared and `prism dump-clif main.prism` runs
- **THEN** the unit defines `main#slot-type(attached () -> Unit)` with the size 8, a null drop entry and an equality entry comparing the two words, and `main::Plus` calls no environment equality entry

## ADDED Requirements

### Requirement: Attached Function Values Are One Word
A value of an `attached` function type MUST be one 8-byte, 8-aligned word naming an entry of the compose runtime's handler table, passed to and returned from functions as a word, with no drop or clone glue; a nullable one MUST be laid out with a tag. `prism dump-layout` MUST name the type as written.

#### Scenario: Layout and signature of attached values
- **WHEN** `prism dump-layout main.prism` and `prism dump-clif main.prism` run on a file declaring `fun later(f: attached (() -> Unit)?) {}` and `fun call(f: attached () -> Int): Int = f()`
- **THEN** the layout dump shows `attached () -> Unit` with size 8 and alignment 8, and `(attached () -> Unit)?` with size 16, its tag at offset 0 and its payload at 8, and `call` takes one 64-bit integer and returns one

### Requirement: Attached Values Are Registered Where They Are Made
Making an attached value MUST call the compose runtime's registration entry with the function value. When its closure owns only `Copy` captures and weak handles, its environment MUST be built in the creating frame, so a registration equal to the one its position held calls no allocator; a new entry MUST copy the environment through the closure's duplicate entry. Any other function value MUST be moved into the registration.

#### Scenario: A handler built in the frame
- **WHEN** `fun keep(f: attached () -> Unit) {}` and `compose fun Row(id: Int, n: Int) { keep { println(id + n) } }` are declared and `prism dump-clif main.prism` runs
- **THEN** `main::Row` builds the environment of `main::Row#closure0` in its own stack storage, calls the compose runtime's registration entry and calls no allocation function, and the unit defines `main::Row#closure0#duplicate-environment`

### Requirement: Calls of Attached Values Go Through the Handler Table
A call of an attached value MUST get its closure's descriptor and environment word from the compose runtime by the handle, raise `stale handler` at the call's location when the entry was released, and then call through the descriptor's slot as a call of any function value does.

#### Scenario: A call of an attached value in the IR dump
- **WHEN** `fun call(f: attached () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs
- **THEN** the body of `call` calls the compose runtime's handler entry with `f`'s word, tests its result and raises the error it recorded on failure, then loads the slot address from the descriptor it gave and calls the code indirectly with the environment word it gave

### Requirement: Attached Values Lent to Plain Parameters Call Their Handler
Lending an attached value to a plain function parameter MUST build a function value whose descriptor belongs to glue of the plain function type, `<module>#call-handler(<type>)`, whose code calls the attached value, and whose environment word holds the handle, with a null drop entry, calling no allocator.

#### Scenario: A lent handler in the IR dump
- **WHEN** `fun runNow(f: () -> Unit) { f() }` and `fun g(onClick: attached () -> Unit) { runNow(onClick) }` are declared and `prism dump-clif main.prism` runs
- **THEN** the unit defines `main#call-handler(() -> Unit)`, and `main::g` passes `runNow` a function value naming its descriptor with `onClick`'s word as its environment word, calling no allocation function

## REMOVED Requirements

### Requirement: Handler Ids Compare Through Their Equality Operator
**Reason**: A `HandlerId` is the word of an attached value's handle, and an equal handler made again at the same position keeps its handle (compose, "An Equal Handler Keeps Its Handle"), so two ids compare by their words like any `Copy` struct of an `Int`; the `equals` operator and `prism_ui_handlers_equal` are removed.
**Migration**: None for programs: `==` of `HandlerId`s and of the modifiers holding them keeps its meaning for handlers made at the same position, compared word by word.
