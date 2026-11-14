## MODIFIED Requirements

### Requirement: Unresolved Library Names Suggest Their Import
When a bare name or a type named in an annotation (`E4001`), or a member or extension (`E4006`), is not found, and a package import would bring a visible declaration of that name from the library or an indexed package, the diagnostic MUST carry a help line per such declaration naming its import (`import kotlin.system.exitProcess`). An extension MUST match only when its receiver type constructor is the receiver's, a library type, or a type parameter. A name no package declares MUST get no help.

#### Scenario: An unimported library function
- **WHEN** a file without imports declares `fun main() { exitProcess(1) }`
- **THEN** `prism check` reports `E4001` for `exitProcess` with the help line `'exitProcess' is declared in 'kotlin.system': add 'import kotlin.system.exitProcess'`

#### Scenario: An unimported library extension
- **WHEN** a file without imports declares `fun f(n: Int): Int = n.dp.value` and `fun g(s: &String): Int = s.dp.value`, and another declares its own `struct Composition(val n: Int)` and `fun h(c: &Composition): Bool = c.recompose()`
- **THEN** the `E4006` for `dp` in `f` carries help naming `import androidx.compose.ui.unit.dp`, and those in `g` and `h` carry none, since the library declares no `dp` on `String` and no `recompose` on the file's own `Composition`

#### Scenario: A name the library does not declare
- **WHEN** a file without imports declares `fun main() { printn(1) }`
- **THEN** `prism check` reports `E4001` for `printn` with no help naming an import

#### Scenario: A name of an indexed workspace package
- **WHEN** `shop/models.prism` declares `package shop`, `public struct Order { val price: Int }` and `public fun first(): Order = Order(1)`, and `app/main.prism` declares `package app`, `import shop.first` and `fun total(o: Order): Int = o.price`
- **THEN** `prism check` reports `E4001` for `Order` with the help line `'Order' is declared in 'shop': add 'import shop.Order'`
