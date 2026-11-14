## ADDED Requirements

### Requirement: Type Ids Survive Reloads
A reload MUST keep the type id of every fingerprint it keeps, and once it is applied the registry MUST give the new load's descriptor for that id. A type whose definition the reload changed has another fingerprint and MUST get another id, while the old id keeps the descriptor it had, so a word tagged before a reload reads as before it. A reload that is prepared and not applied MUST publish nothing.

#### Scenario: An unchanged type keeps its id
- **WHEN** a Rust test links a program from an artifact whose descriptor asks for an id, then prepares and applies a reload from another artifact whose descriptor has the same fingerprint, reading the registry before the reload is applied and after
- **THEN** both loads are given the same tag word, the registry gives the first load's descriptor before the reload is applied and the second load's after, and the first load's descriptor is still readable

#### Scenario: A changed type gets another id
- **WHEN** a Rust test links a program from an artifact whose descriptor asks for an id, then prepares and applies a reload whose descriptor has another fingerprint
- **THEN** the second descriptor is loaded with the tag of another id, and the registry still gives the first load's descriptor for the first id

#### Scenario: A reload that is not applied publishes nothing
- **WHEN** a Rust test links a program from an artifact whose descriptor asks for an id, prepares a reload from an artifact with the same fingerprint, and drops the prepared reload without applying it
- **THEN** the registry gives the first load's descriptor for the id throughout

### Requirement: An Object of a Changed Type Fails the Tests of the New Type
After a reload that changes a type's definition, a word holding an object made before it MUST fail the new code's tests and casts for that type: `is` gives `false`, `as?` gives `null`, and `as` is the class-cast error, which names what it found as `<type> of another definition`. A word holding an object of a type the reload did not change MUST pass them, although its descriptor is the old load's.

#### Scenario: A word holding an object of a changed type
- **WHEN** `struct Ticket { val name: String }`, `fun check(x: &Any) { println(x is Rc<Ticket>) }` and `fun main() { val t: Any = Rc(Ticket("a" + "b")); check(t); println("made"); check(t) }` run with `--check-allocations` under `after line 2: edit main.prism main.prism.v2`, where `main.prism.v2` declares `struct Ticket { val id: Int, val name: String }`, the same `check`, and a `main` that builds `Rc(Ticket(1, "a" + "b"))`
- **THEN** stdout holds `true`, `made` and `false`, and the session exits with status 0: the object made before the reload is dropped as a `Ticket` of one field

#### Scenario: A cast of an object of a changed type
- **WHEN** the program of "A word holding an object of a changed type" runs under the same edit, where `main.prism.v2`'s `check` is `fun check(x: &Any) { println((x.clone() as Rc<Ticket>).name) }`
- **THEN** stdout holds `true` and `made`, and stderr holds `panic: class cast: main::Ticket of another definition cannot be cast to Rc<main::Ticket>`

#### Scenario: A word holding an object of an unchanged type
- **WHEN** the program of "A word holding an object of a changed type" runs with `--check-allocations` under `after line 2: edit main.prism main.prism.v2`, where `main.prism.v2` changes only `check`, to `fun check(x: &Any) { println(x is Rc<Ticket>); println((x.clone() as Rc<Ticket>).name) }`
- **THEN** stdout holds `true`, `made`, `true` and `ab`, and the session exits with status 0
