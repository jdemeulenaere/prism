# Spec Delta: code-generation

## ADDED Requirements

### Requirement: Every Function Returns an Error Word
Every function with a function-table slot (functions, extensions, closure code, default generators, top-level initializers and accessors, hooks, composables and restart functions) MUST return one more 64-bit value after its result: zero when it returns normally, otherwise a reference to the error. No signature, ABI hash, check key, slot contract or type fingerprint MUST depend on whether a body can raise.

#### Scenario: The error word in the IR dump
- **WHEN** `fun half(n: Int): Int = n / 2`, `fun greet(name: String): String = name` and `fun log() {}` are declared and `prism dump-clif main.prism` runs
- **THEN** `half` returns two values, its result and the error word, `greet` and `log` return the error word alone, and each returns zero in it where it returns normally

#### Scenario: A body that starts raising changes no hash
- **WHEN** `lib/math.prism` declares `public fun half(n: Int): Int = n`, `app/main.prism` imports `/lib/math` and prints `half(4)`, the program runs, the body of `half` becomes `n / (n - 4)`, and the program runs again with `--explain-cache`
- **THEN** `prism abi lib/math.prism` prints the same hash before and after, only `lib/math.prism` is checked and compiled again, and the second run ends with the division's error

### Requirement: Calls of Generated Code Test the Error Word
After every call of a function with a slot and of a function value, generated code MUST test the returned error word and, when it is not zero, continue at the call's error block (`mir`) without reading the result. The test MUST be one comparison and branch to a cold block. No call of generated code MUST be left untested.

#### Scenario: The test in the IR dump
- **WHEN** `fun one(): Int = 1`, `fun twice(f: () -> Int): Int = f() + f()` and `fun main() { println(twice(one) + one()) }` are declared and `prism dump-clif main.prism` runs
- **THEN** each of the two calls of `f` in `twice`, and of the calls of `twice` and `one` in `main`, is followed by a branch on its error word to a cold block, and the path on which the word is zero falls through to the code after the call

### Requirement: Run-Time Checks Raise From Cold Blocks
A run-time check that fails MUST call, from a cold block, a runtime entry that makes the error object from the error's kind, detail and location and returns it, and MUST then continue at the error block in effect with that word. The error's message MUST be formatted only when the error is reported. The path on which the check passes MUST be what it was when the check ended the program.

#### Scenario: A bounds check raises
- **WHEN** `fun get(xs: &List<Int>, i: Int): Int = xs[i]` is declared and `prism dump-clif main.prism` runs
- **THEN** the failing branch of the bounds check calls the runtime's list-index raise entry with the index, the size and the location, and returns what it gives as the error word of `get`

### Requirement: Error Blocks Are Cold and Generated on Demand
The blocks of a body's error paths MUST be cold, and one MUST be generated only when a raise site of the body branches to it. A body MUST have at most one block that returns an error, which returns a zero of the result's type and the error word.

#### Scenario: One error return for many raise sites
- **WHEN** `fun g(): Int = 1` and `fun f(a: Int, b: Int): Int { val s = "a" + "b"; return g() + a / b + g() }` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` has one cold block that drops `s`, which both calls of `g` and the division's cold block branch to, and one block after it that returns the error

### Requirement: Raising Entry Points Return the Error Word
A runtime entry point that the runtime's table marks as raising MUST be called with its result, if it has one, written through an address passed first, and MUST return the error word, which the caller tests as after a call of generated code. Calls of entry points not marked as raising, of composer operations and of glue MUST NOT be tested.

#### Scenario: A raising entry point is tested
- **WHEN** the unit of the state library is compiled for a program that writes a state
- **THEN** its call of `prism_compose_check_write` is followed by a test of the word it returns, and the calls of composer operations in a composable of the program are followed by none

#### Scenario: A string's character through an address
- **WHEN** `fun first(s: &String): Char = s[0]` is declared and `prism dump-clif main.prism` runs
- **THEN** `first` passes the runtime's character entry the address of a slot for the character, tests the word the entry returns, and reads the slot only when it is zero

### Requirement: Glue Has No Error Word
Glue functions and environment entries MUST keep signatures without an error word. Where glue or an equality expansion calls a hook or an `equals` operator, it MUST test the word the call returns and, when it is not zero, call from a cold block the runtime entry that reports the error and ends the program (`execution`, "Fatal Errors End the Program Without Cleanup").

#### Scenario: Drop glue around a hook
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `struct Session { val id: Int, val name: String }`, `operator mut fun Session.drop() {}` and `fun f(s: Session) {}`
- **THEN** `main#drop(main::Session)` returns nothing, and after calling the hook through its slot it branches on the hook's error word to a cold block that calls the runtime's fatal entry

### Requirement: Accessors Return Their Initializer's Error
A top-level value's accessor MUST return the error word like any function. When its initializer returns an error, the accessor MUST end the program-code window it opened, leave the value uninitialized, and return that error.

#### Scenario: The accessor's two results
- **WHEN** `fun zero(): Int = 0` and `val LIMIT: Int = 10 / zero()` are declared and `prism dump-clif main.prism` runs
- **THEN** `main::LIMIT#get` returns the value's address and the error word, and on the path where `main::LIMIT#init` returned an error it calls the entry that ends program code, stores the uninitialized state and returns that error

### Requirement: An Error Is an Object of the Runtime
An error MUST be an object with the standard header, allocated by the runtime under a descriptor of the runtime that holds no reference, and the error word MUST be the address of its contents. Whoever handles the error MUST release it. Under the allocation check it MUST be counted like any object, and one still live at exit MUST be reported with the location that raised it as its creation site.

#### Scenario: An error that is never released
- **WHEN** a Rust test of the runtime raises a division by zero at `main.prism:3:9` under the allocation check, keeps the word and finishes the run
- **THEN** the leak report lists `  prism::RuntimeError, created at main.prism:3:9: 1`

#### Scenario: An error reported at a boundary is freed
- **WHEN** the same test hands the word to the function that reports an uncaught error
- **THEN** stderr holds `panic: division by zero` and `  at main.prism:3:9`, and the run reports no leak

### Requirement: Scalars of Very Large Bodies Live in the Frame
When the number of a body's blocks multiplied by the number of its scalar locals live in more than 16 blocks exceeds a fixed budget, those locals MUST be kept in frame slots instead of SSA variables, so that generating code for such a body stays linear. The program's behaviour MUST NOT change, and no body of the bundled library or of the reference apps MUST exceed the budget.

#### Scenario: A body on each side of the budget
- **WHEN** a Rust test compiles one generated body of 2,000 integers live across 2,000 calls with the default budget, and again with a budget no body exceeds
- **THEN** the first keeps the integers in frame slots and the second in variables, and both programs print the same sum

#### Scenario: The reference apps stay under the budget
- **WHEN** a test compiles the counter app, the todo app, its 1,000-item screen and the toolkit tour with the bundled library
- **THEN** no body of any unit is over the budget

### Requirement: Error Returns Add Linear Compile Time
The error mechanism MUST keep every stage near-linear in program size. `compile_timing` MUST hold the shapes `error-edges` (locals that need a drop, live across calls that can raise and moved away in creation order) and `raise-sites` (run-time checks among live locals), and every shape, `live-borrows` and `template-computed-parts` included, MUST keep its growth assertion.

#### Scenario: Timing the error shapes
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` runs
- **THEN** `error-edges` and `raise-sites` grow by at most 4.6 times from 1,024 to 4,096 in every stage, as every other shape does, and `error-edges` has at most one drop on its error paths per local that needs one

## MODIFIED Requirements

### Requirement: Aggregates Are Passed by Address
A parameter whose type is a `String`, a struct, an enum or a nullable laid out with a tag MUST be passed as the address of memory the caller owns for the duration of the call, and such a result MUST be written to memory whose address the caller passes before the other arguments. A function's machine signature MUST NOT depend on the layout of any type.

#### Scenario: Signature of a function over structs
- **WHEN** `struct Point : Copy { val x: Int, val y: Int }` and `fun f(p: Point, n: Int): Point = p` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` takes three machine values, the result's address, the address of `p` and the 64-bit `n`, and returns only the error word

#### Scenario: A field added keeps the signature
- **WHEN** `Point` of that file gains a field `val z: Int`
- **THEN** `prism dump-clif main.prism` shows the same signature for `f`

#### Scenario: Signature of a function over strings
- **WHEN** `fun greet(name: String, n: Int): String = name` is declared and `prism dump-clif main.prism` runs
- **THEN** `greet` takes three machine values, the result's address, the address of `name` and the 64-bit `n`, and returns only the error word

### Requirement: External Functions Are Called by Symbol
A call of an `external fun` MUST call the imported symbol named like the function directly, with the platform's C calling convention and the machine signature its Prism signature gives: scalars by value, other parameters as addresses, a result in memory through an address passed first, none for `Unit` and `Nothing`; a raising entry point differs ("Raising Entry Points Return the Error Word"). It MUST have no function-table slot and no code of its own. A hot reload never changes what it calls.

#### Scenario: A direct call of an external
- **WHEN** the unit of `/prism/system` is compiled for a program that calls `exitProcess(1)`
- **THEN** `exitProcess`'s code calls `prism_rt_exit` directly, passing `status` as a 64-bit integer, and the program's function table has no slot named `prism/system::prism_rt_exit`

### Requirement: Failed Casts Are Raised From Cold Blocks
A cast whose check fails MUST call `prism_rt_raise_class_cast` from a cold block of its own, with the word, the descriptor tested for or null, the name of the cast's type and the cast's location, and continue at the error block in effect with the error it returns. A failed safe cast MUST NOT call it: it gives `null`, after releasing its operand, as a dropped word is released, when the cast consumed it.

#### Scenario: A safe cast in the IR dump
- **WHEN** `struct Todo { val id: Int }` and `fun f(x: Any): Rc<Todo>? = x as? Rc<Todo>` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` calls `prism_rt_object_release` with its parameter and returns 0 on the path where the test fails, returns its parameter on the other, and never calls `prism_rt_raise_class_cast`
