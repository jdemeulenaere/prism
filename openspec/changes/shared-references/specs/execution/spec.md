## ADDED Requirements

### Requirement: Shared Values Are Freed After Their Last Share
A value in an `Rc` MUST be dropped exactly once, with its hooks, when its last share is dropped, wherever the shares are held (locals, fields, list elements, closures, nullables, top-level values), and its allocation freed. A cycle of shares MUST NOT be freed, and `--check-allocations` MUST report its allocations as leaks.

#### Scenario: Shares held by a list and a closure
- **WHEN** a program declares `struct Todo { val title: String }` with `operator mut fun Todo.drop() { println("drop $title") }`, builds `val t = Rc(Todo("a"))`, `val xs = listOf(t.clone(), t.clone())` and `val f = { println(t.title) }`, then prints `"start"`, calls `f()` and returns, with `--check-allocations`
- **THEN** stdout is `start`, `a` and `drop a`, one per line, and the exit status is 0

#### Scenario: A cycle is reported as a leak
- **WHEN** a program declares `struct Node { var next: Rc<Node>? }` and runs `val a = Rc(Node(null)); a.next = a.clone()` with `--check-allocations`
- **THEN** stderr holds `allocation check: allocations still live at exit: 1 (` followed by the allocation's size, and the exit status is 102

#### Scenario: Shares in nullables and top-level values
- **WHEN** a program declares `struct Counter { var n: Int }` and `val GLOBAL = Rc(Counter(5))`, and its `main` runs `GLOBAL.n += 1; val g: Rc<Counter>? = GLOBAL.clone(); val none: Rc<Counter>? = null; println(GLOBAL.n + (g?.n ?: 0) + (none?.n ?: 100))` with `--check-allocations`
- **THEN** stdout is `112`, and the exit status is 0: the top-level share is dropped by the allocation check with the others
