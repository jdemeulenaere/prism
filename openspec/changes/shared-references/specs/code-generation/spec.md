## ADDED Requirements

### Requirement: A Share Is a Pointer to a Counted Allocation
An `Rc<T>` value MUST be a non-null pointer to one allocation holding a count followed by the contents, made through the runtime when the share is constructed, with the count 1. `Rc<T>?` MUST stay one pointer, `null` being 0. Clone glue MUST increment the count. Drop glue MUST decrement it and, when it reaches zero, run the drop glue of `T` on the contents and free the allocation exactly once. Each `Rc` type a unit drops or clones MUST have its own glue, named after it.

#### Scenario: Share glue in the IR dump
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `struct Todo { val title: String }` and `fun f(t: Rc<Todo>): Rc<Todo> { val u = t.clone(); return u }`
- **THEN** it prints `function main#clone(Rc<main::Todo>)`, incrementing the count, and `function main#drop(Rc<main::Todo>)`, calling `main#drop(main::Todo)` and freeing the allocation only on the path where the count reached zero

### Requirement: Shares Compare Their Contents
`==` and `!=` on `Rc<T>` MUST compare the contents with `T`'s equality, as for `Heap<T>`, and a share type MUST have equality exactly when its contents' type does.

#### Scenario: Equal contents of distinct shares
- **WHEN** a program prints `Rc("a" + "b") == Rc("ab")` and `Rc(1) != Rc(1)`
- **THEN** stdout is `true` and `false`
