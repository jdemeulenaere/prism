## ADDED Requirements

### Requirement: Composable Callbacks Are Function References
A callback parameter of a composable MUST be a shared reference to a function type (`onClick: &() -> Unit`), nullable or not: a `Copy` value called, copied, forwarded and captured like any reference. A closure, function name, variant constructor or owned function value given to one MUST be checked against the referent's function type and kept by the composition. A by-value function parameter MUST be an owned value used during the call.

#### Scenario: A callback forwarded and shared
- **WHEN** `compose fun Button(onClick: &() -> Unit) { }` and `compose fun Row(onRemove: &() -> Unit, content: compose () -> Unit) { content(); Button(onClick = onRemove) }` are declared and `compose fun Item(onRemove: &() -> Unit) { Row(onRemove) { Button(onClick = onRemove); Button(onClick = { onRemove(); onRemove() }) } }` is checked
- **THEN** the file typechecks: `onRemove` is copied into each argument and each capture

#### Scenario: A function name given as a callback
- **WHEN** `fun hello() { println("hello") }` and `compose fun Button(onClick: &() -> Unit) { onClick() }` are declared and `fun main() { val c = composition { Button(onClick = hello) } }` runs with `--check-allocations`
- **THEN** stdout is `hello`, and the exit status is 0

## REMOVED Requirements

### Requirement: Attached Parameters Are Part of Function Types
**Reason**: `attached` is removed (user direction 2026-10-21); callbacks are function references.
**Migration**: Replace `attached F` by `&F` in composables and in functions that keep callbacks, which become composables (ui, "Clickable and Toggleable Modifiers").

### Requirement: Attached Function Types Are Copy Handles
**Reason**: A function reference is `Copy` as every shared reference is; no handle table is involved.
**Migration**: `==` between callbacks is no longer available; compare the data they act on.

### Requirement: Function Values Are Attached Where an Attached Parameter Takes Them
**Reason**: Replaced by "Composable Callbacks Are Function References": a closure given to a function-reference parameter of a composable is kept by the composition, and one given to a plain function's is a temporary of its statement, as any argument borrowed implicitly.
**Migration**: "A default value attached at the call" becomes a default of a function-reference parameter, evaluated into a temporary of the call.

### Requirement: Attached Values Are Lent to Plain Parameters
**Reason**: A function reference is passed to a `&F` parameter as is, and a plain by-value function parameter cannot take a reference (a function value is not `Copy`).
**Migration**: Declare the receiving parameter as a reference (`f: &() -> Unit`).
