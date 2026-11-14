# Spec Delta: generics

## ADDED Requirements

### Requirement: Generic Candidates
A generic function MAY be an overload. It MUST accept an argument for a parameter whose type mentions its type parameters when the argument's type has that type's shape outside them (`List<T>` accepts a `List<Int>`, `T` anything). Its type arguments MUST be inferred once, after it is chosen, with the errors of any generic call. A candidate that is not generic MUST be preferred to a generic one that accepts the same call.

#### Scenario: A generic overload beside a plain one
- **WHEN** a file importing `/prism/collections` declares `fun items(count: Int, content: (Int) -> Int): Int = content(count)`, `fun <T> items(list: &List<T>, content: (&T) -> Int): Int = content(list[0])` and `fun f(names: &List<String>): Int = items(3) { i -> i } + items(names) { name -> name.length }`
- **THEN** the file typechecks, the second call being instantiated with `String` and its lambda checked once, with `name` a `&String`

#### Scenario: A conflict is reported on the chosen candidate
- **WHEN** `fun <T> same(a: &T, b: &T): Int = 1` and `fun same(a: &String, b: Int): Int = 2` are declared and `fun f(): Int = same("a", "b") + same("a", 1)` and `fun g(): Int = same(1, "b")` are checked
- **THEN** `f` typechecks, its calls resolving to the first and the second function, and the type checker emits `E4004` at `"b"` in `g`, as it does for the generic function declared alone
