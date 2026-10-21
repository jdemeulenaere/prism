## ADDED Requirements

### Requirement: Kept Values Live in Stable Storage of Their Group
A value the composition keeps for a call (a moved temporary, a closure, a share) MUST be stored by the compose runtime where it does not move while kept, and the call MUST pass its kept address. A kept closure MUST be a function value owning its environment, compared with a new one through its descriptor's equality entry, pointer captures by address. A released kept value MUST be dropped by its type's drop glue.

#### Scenario: Kept values in a Rust test
- **WHEN** a Rust test of `prism-compose` keeps two values for one group in a pass, runs the group again keeping an equal first value and another second one, and ends the pass
- **THEN** the first value keeps its address and the new equal one is dropped at once, and the old second value is dropped at the end of the pass

### Requirement: A Function Reference Is a Pointer to a Function Value
A value of type `&F` for a function type `F` MUST be the address of a function value, and calling it MUST load the descriptor and environment word from that address and call through the descriptor's slot, with no lookup in any table.

#### Scenario: Calling a callback parameter
- **WHEN** `compose fun Button(onClick: &() -> Unit) { onClick() }` is declared and `prism dump-clif main.prism` runs
- **THEN** the call of `onClick` in `main::Button` loads the descriptor from `onClick`'s address and calls through its slot, calling no compose runtime entry point

## MODIFIED Requirements

### Requirement: Composables Take the Composer and Change Words
The machine signature of a composable function, and the signature of the code of a composable closure, MUST be that of its declared parameters followed by the composer and its change words, each a 64-bit integer. A call of a composable function value MUST pass the environment, the arguments, the composer and the change words, in that order.

#### Scenario: Signature of a composable
- **WHEN** `compose fun Label(n: Int) {}` is declared and `prism dump-clif main.prism` runs
- **THEN** `main::Label` takes three 64-bit integers: `n`, the composer and one change word

#### Scenario: A call of a composable function value
- **WHEN** `compose fun Column(content: compose () -> Unit) { content() }` is declared and `prism dump-clif main.prism` runs
- **THEN** the call of `content` in `main::Column` passes the environment, then `Column`'s composer and a change word

#### Scenario: Signature of a composable taking a borrow
- **WHEN** `compose fun Show(s: &String, n: Int) {}` is declared and `prism dump-clif main.prism` runs
- **THEN** `main::Show` takes four 64-bit integers: the address of `s`, `n`, the composer and one change word, and no version word

### Requirement: Function Values Are a Descriptor and an Environment
A value of a function type, composable or not, MUST be 16 bytes with the alignment of a pointer: the address of its closure's descriptor at offset 0, never null, and at offset 8 its environment word: the address of its environment, null when the closure captures nothing, or the environment itself when it is held inline. It MUST be held, passed and returned in memory like a struct, and a nullable function value MUST be laid out with a tag byte.

#### Scenario: Layout of a struct holding a function value
- **WHEN** `prism dump-layout main.prism` runs on a file declaring `struct Task { val run: () -> Unit, val id: Int }` and `fun later(f: (() -> Unit)?) {}`
- **THEN** it shows `Task` with size 24 and alignment 8, `run` at offset 0 and `id` at 16, and `(() -> Unit)?` with size 24, its tag at offset 0 and its payload at 8

#### Scenario: Signature of a function taking a function value
- **WHEN** `fun call(f: () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs
- **THEN** `call` takes one machine value, the address of `f`, and returns a 64-bit integer

#### Scenario: An escaping parameter is represented alike
- **WHEN** `fun call(f: escaping () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs
- **THEN** `call` takes one machine value, the address of `f`, and returns a 64-bit integer

## REMOVED Requirements

### Requirement: Weak Captures Are Copied Words
**Reason**: Weak captures are removed.
**Migration**: None.

### Requirement: Reading a State's Version Is One Call
**Reason**: Versions are removed.
**Migration**: None.

### Requirement: Attached Function Values Are One Word
**Reason**: `attached` is removed; a callback is a function reference, the address of a function value.
**Migration**: See "A Function Reference Is a Pointer to a Function Value".

### Requirement: Attached Values Are Registered Where They Are Made
**Reason**: Closures given to composables are kept by the caller's group (see "Kept Values Live in Stable Storage of Their Group").
**Migration**: None.

### Requirement: Calls of Attached Values Go Through the Handler Table
**Reason**: A function reference is called through its address.
**Migration**: See "A Function Reference Is a Pointer to a Function Value".

### Requirement: Attached Values Lent to Plain Parameters Call Their Handler
**Reason**: No plain views exist: a function reference is passed as is.
**Migration**: None.

### Requirement: Comparable Closures Have a Kept-Lambda Record
**Reason**: Kept lambdas of `comparable-borrowing-lambdas` are removed; descriptors lose their fifth word.
**Migration**: None.

### Requirement: A Kept Lambda Is a Block Holding an Environment
**Reason**: Kept lambdas of `comparable-borrowing-lambdas` are removed; a kept closure is a function value in its group's storage.
**Migration**: See "Kept Values Live in Stable Storage of Their Group".

