## ADDED Requirements

### Requirement: Composable Calls Keep What They Pass
In composed MIR, a call of a composable MUST be preceded, for each argument moved into the composition, by an operation keeping the value in the group open at the call and giving its kept address, and, for each argument passed through a share, by an operation keeping the share and giving the contents' address; the call MUST pass those addresses, with the caller's bits saying different for a moved value the operation did not keep. A closure given to a composable MUST be kept the same way.

#### Scenario: A template and a closure kept for a call
- **WHEN** `compose fun Button(label: &String, onClick: &() -> Unit) { }` is declared and `prism dump-mir --composed` runs on `compose fun Screen(n: Int) { Button("count $n") { println(n) } }`
- **THEN** `main::Screen` builds the template into a temporary and keeps it with `keep value<String>`, builds the closure and keeps it with `keep value<() -> Unit>`, and calls `main::Button` with the two kept addresses, the bits of the first saying different unless it was kept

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

### Requirement: Comparable Lambdas Capture Versions and Identities
**Reason**: `comparable-borrowing-lambdas` is replaced by closures kept by the caller's group (compose, "The Group of a Call Keeps What the Call Is Given").
**Migration**: None.

