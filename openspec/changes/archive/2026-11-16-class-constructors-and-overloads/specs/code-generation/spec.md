## ADDED Requirements

### Requirement: Symbols of Overloaded Members and Constructors
A member function MUST have the symbol `m::m.C.` and its table key without a trailing `()`: `m::m.C.name`, or `m::m.C.name(P1, P2)` for an overloaded name; a private member's carries its own parameter types when another member function of its name exists. A class with several constructors that are not private MUST name them `m::C(P1, P2)` and their initializers `m::C#init(P1, P2)`; with one, `m::C` and `m::C#init`. Generators and slots derive from these.

#### Scenario: The symbols of overloaded members and constructors
- **WHEN** a unit `main` declaring `class Pen(val w: Int) { constructor(s: String) : this(s.length); fun draw(n: Int): Int = n; fun draw(s: String): Int = 0; fun lift(): Int = 1 }` is compiled
- **THEN** it defines the functions `main::Pen(Int)`, `main::Pen(String)`, `main::Pen#init(Int)`, `main::Pen#init(String)`, `main::main.Pen.draw(Int)`, `main::main.Pen.draw(String)` and `main::main.Pen.lift`, each with a slot, the types written as the ABI writes them
