## ADDED Requirements

### Requirement: An Object Is Released by the Descriptor It Was Made With
An object made before a reload MUST keep the type descriptor it was made with. Its last release, by whatever code, MUST run that descriptor's drop entry and free the size that descriptor gives, even when the reload changed the definition of its type, so that no object is ever dropped by the glue of another layout. Hooks that the entry calls MUST still run the current code of their slots.

#### Scenario: An object outlives a reload that changes its type
- **WHEN** `struct Ticket { val name: String }` and `fun main() { val t = Rc(Ticket("a" + "b")); println("made"); println(t.name) }` run with `--check-allocations` under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` declares `struct Ticket { val id: Int, val name: String }`, `operator mut fun Ticket.drop() { println("hook") }` and a `main` that builds `Rc(Ticket(1, "a" + "b"))`
- **THEN** stdout holds `made` and `ab` and no `hook`, and the session exits with status 0: the object made before the reload is dropped as a `Ticket` of one field, and nothing is leaked or freed with another size

#### Scenario: A release by code that does not know the type
- **WHEN** a Rust test compiles `struct T { val name: String }` and `fun make(): Rc<T> = Rc(T("a" + "b"))`, calls `make`, applies a reload in which `T` is `struct T { val id: Int, val name: String }`, and then releases the object through `prism_rt_object_release`, under the allocation check
- **THEN** the string's buffer and the object's allocation of 48 bytes are freed, no allocation is live and no free was invalid

## MODIFIED Requirements

### Requirement: Old Code Stays Mapped
The code and data of every JIT module MUST stay mapped for as long as the program runs: its string literals' data, its closures' descriptors, its type descriptors and its glue included. So running frames, function values, objects, drop entries, slots and strings made by old code stay valid. A module MUST be freed only with its program, when the process exits or `main` runs again in a fresh program.

#### Scenario: A string literal of old code outlives its reload
- **WHEN** `fun greeting(): String = "hello"` and `fun main() { val g = greeting(); println(g); println(g); println(greeting()) }` run with `--check-allocations` under `after line 1: edit main.prism main.prism.v2`, where `greeting` returns `"bye"`
- **THEN** stdout holds `hello`, `hello` and `bye`, and the session exits with status 0
