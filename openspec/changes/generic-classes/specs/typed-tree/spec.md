## MODIFIED Requirements

### Requirement: Casts Are Unbox Coercions
`e as T` that is not a plain conversion MUST be a coercion node of kind unbox, printed `coerce unbox`, of type `T`, and `e as? T` one of kind unbox-or-null, printed `coerce unbox or null`, of type `T?`. Its operand MUST be read in place when the node's type is `Copy`, and consumed otherwise, a word place by a share. An `as` whose operand is assignable to `T` MUST be the node of that conversion alone.

#### Scenario: Casts in the dump
- **WHEN** `struct Todo { val id: Int }` is declared and `prism dump-typed-tree` runs on `fun f(x: Any, y: Any): Double? { val t = y as Rc<Todo>; val up = 1.5 as Any; return x as? Double }`
- **THEN** the initializer of `t` is a `coerce unbox` of type `Rc<main::Todo>` around a share of the binding `y`, the initializer of `up` is a `coerce box` around the literal, and the returned value is a `coerce unbox or null` of type `Double?` around the binding `x`, read in place

## ADDED Requirements

### Requirement: Type-Parameter Positions Are Crossed by Coercions
Where a value is given to a parameter, property or result that a member of a class or interface declares with one of its type parameters, the typed tree MUST wrap it in a box coercion to the word, and where such a position is read into one of another type, in an unbox coercion to that type. A call MUST keep the member's declared types; a word given to a word needs none.

#### Scenario: A box of a number in the tree
- **WHEN** `class Box<T>(var value: T)` is declared and `fun f(b: Box<Int>): Int { b.value = 2; return b.value + 1 }` and `fun <U> g(b: Box<U>): U = b.value` are checked
- **THEN** in `f` the assigned value is a `coerce box` of type `Any?` around the literal `2` and the read a `coerce unbox` of type `Int` around the property `value` of `b`, and in `g` the read is a `coerce unbox` of type `U`, which each instance of `g` resolves

### Requirement: Overrides Take Their Parameters in the Overridden Member's Form
An override of a member whose introducing declaration gives a parameter or the result a type parameter MUST take that parameter, and give that result, as a word, and MUST bind each written parameter to a local of its written type, unboxed on entry; a call of the override through its own class MUST box as a call through the supertype does.

#### Scenario: An override of a generic member
- **WHEN** `class Descending : Comparator<Int> { override fun compare(a: Int, b: Int): Int = b - a }` and `fun f(d: Descending): Int = d.compare(1, 2)` are checked and `prism dump-typed-tree` runs
- **THEN** the function `main::Descending.compare` takes two parameters of type `Any?` and binds `a` and `b` as `Int` locals initialized by `coerce unbox`, and the call in `f` gives `coerce box` of `1` and of `2`

## MODIFIED Requirements

### Requirement: Generic Declarations Record Their Type Parameters
Every generic function, extension, struct, enum, class and interface in the typed tree MUST record its type parameters, in order, with their bounds and, for a class or interface, their variance. Inside it, a type parameter MUST be a type of its own, distinct from every named type. Each generic struct and enum in the file's types MUST record its type parameters and marker parameters, and its fields or variants with the declared types.

#### Scenario: A generic function and struct in the tree
- **WHEN** `struct Box<T> : Copy { val v: T }` and `fun <T : Copy> wrap(x: T): Box<T> = Box(x)` are declared
- **THEN** the typed tree records `Box` with the type parameter `T` and the marker parameter `T`, and `wrap` with the type parameter `T` bounded by `Copy`, whose parameter `x` and construction of `Box<T>` are typed with that parameter, and `prism dump-typed-tree` prints `fun <T : Copy>` before the function's path

#### Scenario: A generic class in the tree
- **WHEN** `open class Entity(val id: Int)` and `class Repository<out T : Entity>(val first: T) { fun id(): Int = first.id }` are declared
- **THEN** the typed tree records `Repository` with the `out` type parameter `T` bounded by `Entity`, `prism dump-typed-tree` prints `class <out T : main::Entity>` before its path, and `first.id` reads `id` through a `coerce unbox` of `first` to `Entity`
