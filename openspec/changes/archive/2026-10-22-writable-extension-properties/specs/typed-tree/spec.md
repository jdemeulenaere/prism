## ADDED Requirements

### Requirement: Extension Property Writes Are Setter Calls
An assignment of a writable extension property MUST be a call of its setter's path, the property's with `#set` after its name (`main::Counter.count#set`), marked as an assignment, whose arguments are the receiver borrowed shared and the value. A compound assignment MUST be a block binding a shared borrow of the receiver to a local, then that call on the local with the getter's read of it combined with the value. `prism dump-typed-tree` MUST print the mark as `operator =`.

#### Scenario: A property write in the typed tree
- **WHEN** `struct Counter { var n: Int }` and `var Counter.count: Int get() = n set(value) { n = value }` are declared and `prism dump-typed-tree` runs on `fun f(c: &Counter) { c.count = 2; c.count += 1 }`
- **THEN** the first statement is `call operator = main::Counter.count#set` with a shared receiver borrow of the dereferenced `c` and the literal `2`, the second a block binding a borrow of the dereferenced `c` whose call of `main::Counter.count#set` adds `1` to a call of `main::Counter.count`, and the body of `main::Counter.count#set` assigns the parameter `value` to the field `n` of `this`
