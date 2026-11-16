## ADDED Requirements

### Requirement: Objects and Enum Values Are Kept
A composable parameter of a class, interface, object or data class type, or its nullable, MUST be kept by a share of the argument, and the call MUST skip when the new argument is the same object, or, for a data class all of whose constructor properties are `val`, when it is `==` to the kept one. An enum class parameter MUST be kept as its value and compared by it.

#### Scenario: A model passed again, an equal copy and a changed one
- **WHEN** `data class Row(val id: Int, val title: String)`, `class Item(var n: Int)` and the composables `ShowRow(row: Row)` and `ShowItem(item: Item)`, each printing its name, are composed with a `Row` and an `Item`, then recomposed with the same objects, then with `row.copy()` and an `Item` of the same `n`, then with `row.copy(title = "b")`, with `--check-allocations`
- **THEN** both run on the first pass, both skip on the second, `ShowRow` skips and `ShowItem` runs on the third, and `ShowRow` runs on the fourth; the exit status is 0

#### Scenario: An enum parameter
- **WHEN** `enum class Filter { All, Done }` and a composable `Chip(f: Filter)` printing `chip` are composed with `Filter.All`, then with `Filter.All`, then with `Filter.Done`
- **THEN** `chip` is printed on the first and third passes only

## MODIFIED Requirements

### Requirement: Parameters That Can Be Kept
A parameter, receiver and context ones included, MUST be keepable when its type is `Copy` without borrows by declared markers (a type parameter only if bounded by `Copy`), a `String`, an enum class, or a class, interface, object or data class type, each kept as a reference to it, or a shared reference `&T` to any type, a function type included, each also nullable. A by-value parameter of any other type (an owned function value, composable content) and a `&mut` reference MUST NOT be keepable.

#### Scenario: Which composables are skippable
- **WHEN** `prism dump-mir --composed` runs on a file declaring `struct Point : Copy { val x: Int }`, `class Model(val n: Int)`, `enum class Mode { On, Off }` and the composables `A(n: Int, p: Point)`, `B(s: String)`, `C(r: &Int)`, `D(content: compose () -> Unit)`, `<T> E(x: T)`, `<T : Copy> F(x: T)`, `G(onClick: escaping () -> Unit)`, `H(): Int`, `I(s: &State<Int>, m: &MutableState<String>)`, `J(onClick: &() -> Unit)`, `K(s: MutableState<Int>)`, `L(s: (&String)?, p: &Point)`, `M(r: &mut Int)` and `N(m: Model, mode: Mode?)`
- **THEN** the headers of `A`, `B`, `C`, `F`, `I`, `J`, `L` and `N` are marked `skippable`, and those of the others are not

#### Scenario: A handler owning a String kept by its handle
- **WHEN** `compose fun Plus(onClick: &() -> Unit) { println("plus") }` and `compose fun Screen(tick: &State<Int>) { println("screen ${tick.value}"); val s = "a" + "b"; Plus(onClick = { println(s) }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1` and `true`, one per line, and the exit status is 0: the rebuilt closure holds a string equal to the kept one's, so it is equal to the kept closure, which stays, and `Plus` is skipped

#### Scenario: A plain function parameter makes a composable skippable
- **WHEN** `prism dump-mir --composed` runs on a file declaring the composables `N(f: &() -> Int)`, `O(f: (&() -> Int)?)`, `P(f: compose () -> Int)`, `Q(n: Int, f: &(Int) -> Bool)` and `R(f: () -> Int)`
- **THEN** the headers of `N`, `O` and `Q` are marked `skippable`, since a function reference is kept by its address, and those of `P` and `R`, whose function values are owned by the call, are not

#### Scenario: A string parameter is kept and compared with ==
- **WHEN** `compose fun Label(text: String) { println("label $text") }` and `compose fun Screen(n: &MutableState<Int>) { println("screen"); Label("n is ${n.value / 10}") }` are declared and `fun main() { val n = mutableStateOf(1); val c = composition { Screen(n) }; n.value = 2; c.recompose(); n.value = 10; c.recompose() }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `label n is 0`, `screen`, `screen` and `label n is 1`, one per line, and the exit status is 0: the second pass gives an equal string and `Label` is skipped
