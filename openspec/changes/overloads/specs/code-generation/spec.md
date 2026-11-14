# Spec Delta: code-generation

## ADDED Requirements

### Requirement: Symbols of Overloaded Functions
A function whose name is declared once in its file MUST keep the symbol `m::name`. The functions of a name declared several times MUST be named `m::name(P1, P2)`, their parameter types written as the ABI writes them and a `vararg` parameter as `vararg E`; slots, default generators, closures and restart functions derive from that symbol. An exported function's symbol MUST depend only on the exported functions of its name, a private one's on every function of its name in the file.

#### Scenario: Symbols of two overloads
- **WHEN** `prism dump-clif` runs on a file `main.prism` declaring `fun area(r: Double): Double = r`, `fun area(w: Double, h: Double = 1.0): Double = w * h`, `fun one(): Int = 1` and `fun main() { println(area(2.0) + area(2.0, 3.0)) }`
- **THEN** the unit defines `main::area(Double)`, `main::area(Double, Double)` with the default generator `main::area(Double, Double)#default(h)`, `main::one` and `main::main`, and `main` calls the slots of the two overloads

#### Scenario: A private overload leaves the exported symbol alone
- **WHEN** `lib/geo.prism` exports `public fun area(r: Double): Double = r` and declares the private `fun area(s: &String): Double = area(1.0)`, and `app/main.prism` imports it and calls `area(2.0)`
- **THEN** the unit of `lib/geo` defines `lib/geo::area` and `lib/geo::area(&String)`, and `app/main` calls the slot of `lib/geo::area`
