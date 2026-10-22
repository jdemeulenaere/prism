## ADDED Requirements

### Requirement: Composable Calls Keep What They Pass
In composed MIR, a call of a composable MUST be preceded, for each argument moved into the composition, by an operation keeping the value in the group open at the call and giving its kept address, and, for each argument passed through a share, by an operation keeping the share and giving the contents' address; the call MUST pass those addresses, with the caller's bits saying different for a moved value the operation did not keep. A closure given to a composable MUST be kept the same way.

#### Scenario: A template and a closure kept for a call
- **WHEN** `compose fun Button(label: &String, onClick: &() -> Unit) { }` is declared and `prism dump-mir --composed` runs on `compose fun Screen(n: Int) { Button("count $n") { println(n) } }`
- **THEN** `main::Screen` builds the template into a temporary and keeps it with `composer keep_value<String>`, builds the closure and keeps it with `composer keep_value<() -> Unit>`, and calls `main::Button` with the two kept addresses, the bits of the template saying different (a `String` is never compared) and those of the closure uncertain (its callee compares the kept address)

## MODIFIED Requirements

### Requirement: Skippable Bodies Keep, Compare and Skip
A skippable body MUST keep each argument in a slot of its restart group (a reference as its address, in a slot of its reference type), compare it when its bits are uncertain, test whether it may skip, and on skipping drop what it owns and go to its group's end. It MUST end its restart group with its restart closure, `<symbol>#restart`, which captures nothing, reads the kept arguments and calls the composable with the force bit.

#### Scenario: A skippable body and its restart closure
- **WHEN** `compose fun Badge(n: Int) { println(n) }` is composed
- **THEN** `prism dump-mir --composed` shows `main::Badge` compare its argument with its kept slot of type `Int`, a skip path that ends its restart group, and the body `main::Badge#restart`, without captures, which reads kept slot 0 as an `Int` and calls `main::Badge` with it and the force bit

#### Scenario: A skippable body keeping a borrow
- **WHEN** `compose fun Show(s: &String) { println(s) }` is composed
- **THEN** `prism dump-mir --composed` shows `main::Show` keep `s` in a slot of type `&String` and compare its address when its bits are uncertain, with no version argument and no replaceable path, and the body `main::Show#restart` read kept slot 0 as a `&String` and call `main::Show` with it and the force bit

## REMOVED Requirements

### Requirement: Weak Captures Are Words of the Closure Value
**Reason**: Weak captures are removed.
**Migration**: A kept closure's captures are copies, pointers, shares and moved values (typed-tree, "Kept Arguments and Captures Are Recorded").

### Requirement: Composable Calls Pass the Versions of Their Borrowed Arguments
**Reason**: Versions are removed; kept references are compared by address.
**Migration**: See "Composable Calls Keep What They Pass".

### Requirement: Composable Closures Capture the Versions of Their Borrowed References
**Reason**: Versions are removed; a composable closure's captures of durable places need none.
**Migration**: None.

### Requirement: Attached Values Are Made by Registration
**Reason**: `attached` is removed; a closure given to a composable is kept (see "Composable Calls Keep What They Pass").
**Migration**: None.

### Requirement: Lent Attached Values Are Plain Views
**Reason**: `attached` is removed; a function reference is passed as is.
**Migration**: None.

### Requirement: Skippable Bodies Keep Lambdas
**Reason**: `comparable-borrowing-lambdas` is replaced: a by-value function parameter is owned by the call and never kept, and a function reference (`&() -> Int`) is kept by its address as any reference ("Skippable Bodies Keep, Compare and Skip"); `keepable_lambda`, `keep_lambda` and `kept_lambda` are removed.
**Migration**: "A skippable body keeping a lambda" has no equivalent; "A skippable body keeping a borrow" covers function references.

### Requirement: Comparable Lambdas Capture Versions and Identities
**Reason**: `comparable-borrowing-lambdas` is replaced by closures kept by the caller's group (compose, "The Group of a Call Keeps What the Call Is Given").
**Migration**: None.


## MODIFIED Requirements

### Requirement: Composed MIR
After borrow checking, the MIR of every file MUST be composed. A composable body MUST take the composer and its change words as `Int` arguments after its declared ones, start its body group first and end it before every return, and every composable call MUST pass the caller's composer and change words for the callee. Composed MIR MUST hold no region marker and MUST be well formed.

#### Scenario: Composer passed to composable calls
- **WHEN** `compose fun Label(n: Int) {}` and `compose fun Screen() { Label(1) }` are compiled
- **THEN** `prism dump-mir --composed` shows the call of `Label` passing `Screen`'s composer and a change word marking its argument static

#### Scenario: A composable lambda takes the composer
- **WHEN** `compose fun Column(content: compose () -> Unit) { content() }` and `compose fun Screen() { Column { } }` are composed
- **THEN** the body `main::Screen#closure0` takes a composer and a change word, and `Column`'s call of `content` passes them

### Requirement: State Operations Are Calls
Every state operation MUST lower to `Call` terminators of state operations, each with the value type as its type argument and the state object passed by shared borrow: creating a state; reading it, which gives a shared reference to its value tied to that borrow; writing it; taking a shared or exclusive flag and ending it; moving its value out and putting one back. A state place MUST be the dereference of the reference a read gives.

#### Scenario: A compound assignment through a handle
- **WHEN** `prism dump-mir` runs on `fun f(s: &MutableState<Int>) { s.value += 1 }`
- **THEN** the body borrows `*s` into a temporary once, calls `state read<Int>` with it, adds 1 to a copy of the referent with an overflow check, and calls `state write<Int>` with the temporary and the sum

#### Scenario: An update call
- **WHEN** `prism dump-mir` runs on `fun f(s: &MutableState<Int>) { s.update { n -> n * 2 } }`
- **THEN** the body calls `state take<Int>`, calls the closure value with the taken value moved, and calls `state put<Int>` with the result moved
