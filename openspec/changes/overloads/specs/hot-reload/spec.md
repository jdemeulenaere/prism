# Spec Delta: hot-reload

## ADDED Requirements

### Requirement: Overloads Have Their Own Slots
Each overload MUST have its own slot, under its own symbol, with the contract of its code: a reload that changes one overload's body MUST repoint that slot only, and one that changes an overload's parameter types removes a symbol and adds another, the removed one keeping its code. When a reload makes a name overloaded, or leaves one declaration of a name that was, it MUST say so on stderr after its `reload: applied` line, naming the old and the new symbol.

#### Scenario: Editing one overload's body
- **WHEN** `fun step(i: Int): Int = i`, `fun step(s: &String): Int = 0` and `fun main() { var i = 0; while (i < 3) { println(step(i) + step("a")); i += 1 } }` run under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` declares `fun step(i: Int): Int = i * 10`
- **THEN** stdout holds `0`, `10` and `20`, and stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`

#### Scenario: A name that becomes overloaded
- **WHEN** `fun step(i: Int): Int = i` and `fun main() { var i = 0; while (i < 3) { println(step(i)); i += 1 } }` run under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` declares `fun step(i: Int): Int = i * 10` and adds `fun step(s: &String): Int = 0`
- **THEN** stdout holds `0`, `1` and `2`, and stderr holds `reload: applied main.prism` and then `reload: main::step is now main::step(Int); code already running keeps calling its previous version`

#### Scenario: Editing an overload's parameter types
- **WHEN** `compose fun Counter(step: Int)` and `compose fun Counter(label: &String)`, each remembering a value whose calculation prints, are composed by `compose fun App() { Counter(1); Counter("a") }` in a `main` that prints `first` and then the result of `recompose()`, under `after line 5: edit main.prism main.prism.v2`, where `main.prism.v2` gives the second the parameters `(label: &String, extra: Int = 0)` and another text to print
- **THEN** the recomposition makes the second composable's remembered value again and keeps the first's, since only the second is another function, and stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`

