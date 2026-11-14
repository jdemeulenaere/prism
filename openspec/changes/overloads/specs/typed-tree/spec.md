# Spec Delta: typed-tree

## ADDED Requirements

### Requirement: Calls Name the Overload They Chose
A call of an overloaded function MUST name the chosen declaration by its path, which carries the function's parameter types when its name is overloaded (`main::area(Double)`), and MUST otherwise be the node a call of a name declared once is: normalized arguments, each written argument's node built once. A read of an overloaded name as a value MUST be a function reference of the chosen path. The path of a function whose name is declared once MUST NOT change.

#### Scenario: Overloads in the tree
- **WHEN** `prism dump-typed-tree` runs on `struct Shape { val side: Double }`, `fun area(r: Double): Double = r * r`, `fun area(s: &Shape): Double = s.side`, `fun one(): Int = 1` and `fun f(s: Shape): Double = area(2.0) + area(s)`
- **THEN** the items are `main::area(Double)`, `main::area(&Shape)`, `main::one` and `main::f`, the first call names `main::area(Double)`, and the second names `main::area(&Shape)` with a shared borrow of the binding `s` as its argument

#### Scenario: A constructor chosen among functions
- **WHEN** `prism dump-typed-tree` runs on `struct Color : Copy { val value: Int }`, `fun Color(red: Int, green: Int, blue: Int): Color = Color(red)` and `fun f(): Color = Color(1, 2, 3)`
- **THEN** the body of the function `main::Color(Int, Int, Int)` is a construction of `Color`, and the body of `f` a call of `main::Color(Int, Int, Int)`
