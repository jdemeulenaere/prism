## ADDED Requirements

### Requirement: Share Captures Are Recorded
A capture that an owning closure takes as a share MUST be recorded with the mode share and the path of the `Rc` it shares, and `prism dump-typed-tree` MUST print it as `share` followed by that path.

#### Scenario: A share capture in the tree
- **WHEN** `struct Todo { val title: String, var done: Bool }` and `struct Button { val onClick: () -> Unit }` are declared and `prism dump-typed-tree` runs on `fun f(t: Rc<Todo>, c: &Rc<Todo>): Button = Button({ t.done = c.done })`
- **THEN** the closure's captures print as `share t` and `share *c`, with the reason "stored in a field here"
