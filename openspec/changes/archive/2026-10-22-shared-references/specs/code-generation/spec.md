## ADDED Requirements

### Requirement: A Share Is a Pointer to the Contents of a Counted Allocation
An `Rc<T>` value MUST be a non-null pointer to the contents of one allocation made through the runtime when the share is constructed, which holds a count word right before the contents, padded to their alignment, set to 1. Reads through a share MUST be those of a box. `Rc<T>?` MUST stay one pointer, `null` being 0. Clone glue MUST increment the count. Each `Rc` type a unit drops or clones MUST have its own glue, named after it.

#### Scenario: Share glue in the IR dump
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `struct Todo { val title: String }` and `fun f(t: Rc<Todo>): Rc<Todo> { val u = t.clone(); return u }`
- **THEN** it prints `function main#clone(Rc<main::Todo>)`, incrementing the count, and `function main#drop(Rc<main::Todo>)`, calling `main#drop(main::Todo)` and freeing the allocation only on the path where the count reached zero

### Requirement: Share Drop Glue Frees After the Last Share
Drop glue of an `Rc<T>` MUST decrement the count and, when it reaches zero, run the drop glue of `T` on the contents, hooks included, and free the allocation exactly once.

#### Scenario: Shares in a generic body
- **WHEN** `struct Todo { val title: String }` with `operator mut fun Todo.drop() { println("drop $title") }`, `struct Holder<T> { val value: T }` and `fun <T> share(x: T): Rc<T> = Rc(x)` are declared and `fun main() { val a = share(Todo("a")); val h = Holder(a.clone()); println(h.value.title) }` runs with `--check-allocations`
- **THEN** stdout is `a` then `drop a`, and the exit status is 0

### Requirement: Shares Compare Their Contents
`==` and `!=` on `Rc<T>` MUST compare the contents with `T`'s equality, as for `Heap<T>`, and a share type MUST have equality exactly when its contents' type does.

#### Scenario: Equal contents of distinct shares
- **WHEN** a program prints `Rc("a" + "b") == Rc("ab")` and `Rc(1) != Rc(1)`
- **THEN** stdout is `true` and `false`

## MODIFIED Requirements

### Requirement: Owned Environments Are Freed by Their Drop Function
Each closure with an environment that is allocated, or held inline with a capture needing a drop, MUST have a function `<closure symbol>#drop-environment` in its code unit, named by its descriptor's drop entry, that drops each owned capture needing a drop, in capture order, and then frees the environment when it is allocated. Dropping the function value MUST run it exactly once.

#### Scenario: The environment's drop function in the IR dump
- **WHEN** `fun make(s: String, n: Int): () -> Int = { s.length + n }` is declared and `prism dump-clif main.prism` runs
- **THEN** it prints the function `main::make#closure0#drop-environment`, which drops a `String` and calls the runtime's free function, and the data `main::make#closure0#descriptor` names it as its drop entry

### Requirement: Small Owned Environments Are Held in the Function Value
When an owned environment's layout fits in one pointer-sized word, the function value MUST hold the environment's bytes in its environment word, and building it MUST NOT allocate. Its descriptor's drop entry MUST be null when none of its captures needs a drop, and otherwise its drop function, which drops the word's capture in place (a share, D5 of `shared-references`).

#### Scenario: A handler capturing one handle allocates nothing
- **WHEN** `struct Handle : Copy { val id: Int }`, `struct Button { val onClick: () -> Int }` and `fun button(h: Handle): Button = Button({ h.id * 2 })` are declared and `prism dump-clif main.prism` runs on a file holding them and `fun main() { val b = button(Handle(21)); println(b.onClick()) }`
- **THEN** no function of the file calls the runtime's allocation function, and `prism run --check-allocations main.prism` prints `42` and exits with status 0

#### Scenario: A handler copying a field through a borrow allocates nothing
- **WHEN** `struct Todo { val id: Int, val count: Int }`, `struct Button { val onClick: () -> Int }` and `fun button(t: &Todo): Button = Button({ t.id * 2 })` are declared and `prism dump-clif main.prism` runs on a file holding them and `fun main() { val t = Todo(21, 3); val b = button(t); println(b.onClick()) }`
- **THEN** no function of the file calls the runtime's allocation function, and `prism run --check-allocations main.prism` prints `42` and exits with status 0

#### Scenario: A handler sharing one value allocates nothing
- **WHEN** `struct Todo { val n: Int }`, `struct Button { val onClick: () -> Int }` and `fun button(t: &Rc<Todo>): Button = Button({ t.n * 2 })` are declared and `prism dump-clif main.prism` runs on a file holding them and `fun main() { val t = Rc(Todo(21)); val b = button(t); println(b.onClick()) }`
- **THEN** `main::button` does not call the runtime's allocation function, `main::button#closure0#drop-environment` calls `main#drop(Rc<main::Todo>)` and frees nothing, and `prism run --check-allocations main.prism` prints `42` and exits with status 0
