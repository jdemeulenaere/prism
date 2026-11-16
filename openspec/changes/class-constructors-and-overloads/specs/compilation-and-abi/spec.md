## ADDED Requirements

### Requirement: Overloaded Members Have Keys of Their Parameter Types
A member function's table key MUST be its name alone unless the type that introduces it sees several member functions of its name that are not private; then it MUST be its name with its parameter types as that type writes them. An override MUST take the key of what it overrides. Positions are sorted by key. A key MUST follow from the ABI entries of the type and its supertypes alone, and a private member MUST change none.

#### Scenario: A name overloaded in a sub-interface
- **WHEN** `lib/bags.prism` declares `public interface Bag<E> { fun add(element: E): Boolean }` and `public interface Line<E> : Bag<E> { fun add(index: Int, element: E) }`, and `app/main.prism`, importing it, declares `class Store : Line<String>` overriding both and a `main` that calls each through `Line<String>` and `Bag<String>` and prints what they recorded, with `--check-allocations`
- **THEN** each call runs the override of its parameter types, the program prints what the same program in one file prints, and the exit status is 0

#### Scenario: A private overload changes no other file
- **WHEN** `lib/base.prism` declares `public open class Base { open fun f(x: Int): Int = 1 }`, `app/main.prism` imports it, declares `class Sub : Base() { override fun f(x: Int): Int = 2 }` and prints `Base().f(1) + Sub().f(1)`, the program runs with `prism run --explain-cache app/main.prism`, `Base` gains `private fun f(s: String): Int = 3`, and the program runs again
- **THEN** both runs print `3`, and the second lists `app/main.prism` as `reused`

#### Scenario: An interface that gains an overload rechecks its implementers
- **WHEN** `lib/i.prism` declares `public interface I { fun f(x: Int): Int }`, `lib/mid.prism` a `public open class Mid : I` overriding `f` and declaring `public open fun g(): Int = 7`, `app/leaf.prism` a `public class Leaf : Mid()` overriding both, and `app/main.prism` calls `f` through `I` and `Mid` and `g` through `Mid`, the program runs with `prism run --explain-cache`, `I` gains `fun f(s: String): Int = 5`, the program runs again, and then `main` also calls `f("ab")` through `I` and `f("c")` on a `Leaf`
- **THEN** the first two runs print the same lines, the second lists every file as `checked`, since the key of `f(Int)` carries its parameter types now, and the third prints a fourth line `10` and lists `app/leaf.prism` as `reused`
