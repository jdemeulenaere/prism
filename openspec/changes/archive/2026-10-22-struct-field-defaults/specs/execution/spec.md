## ADDED Requirements

### Requirement: Field Defaults Run at Each Construction
A construction omitting fields with defaults MUST run each omitted field's default exactly once, after its given arguments and in field order, and the struct MUST own the values the defaults make, dropped once with it.

#### Scenario: Defaults run once per construction
- **WHEN** a program declares `struct Model { val name: String, val label: String = "model " + name, val count: Int = 3 }` and prints `Model("a").label`, `Model("b", count = 5).count` and `Model(name = "c", label = "x").label` with `--check-allocations`
- **THEN** stdout is `model a`, `5` and `x`, one per line, and the exit status is 0

#### Scenario: A generic field default
- **WHEN** a program declares `struct Bag<T> { val items: List<T> = listOf() }` and runs `val b = Bag<String>()`, `println(b.items.size)` with `--check-allocations`
- **THEN** stdout is `0`, and the exit status is 0
