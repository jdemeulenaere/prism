# Spec Delta: code-generation

## ADDED Requirements

### Requirement: Calls Carry No Error
A function MUST return only its result, and a call of generated code MUST be followed by no test for an error: an error leaves a call by unwinding ("A Raise Unwinds to the Nearest Protected Call"). No signature, ABI hash, check key, slot contract or type fingerprint MUST depend on whether a body can raise.

#### Scenario: No error in the IR dump
- **WHEN** `fun half(n: Int): Int = n / 2`, `fun twice(f: () -> Int): Int = f() + f()` and `fun main() { println(twice({ half(4) })) }` are declared and `prism dump-clif main.prism` runs
- **THEN** `half` returns one value, its result, and neither call of `f` in `twice` nor the call of `twice` in `main` is followed by a branch on a value it returned

#### Scenario: A body that starts raising changes no hash
- **WHEN** `lib/math.prism` declares `public fun half(n: Int): Int = n`, `app/main.prism` imports `/lib/math` and prints `half(4)`, the program runs, the body of `half` becomes `n / (n - 4)`, and the program runs again with `--explain-cache`
- **THEN** `prism abi lib/math.prism` prints the same hash before and after, only `lib/math.prism` is checked and compiled again, and the second run ends with the division's error

### Requirement: Frames Record What They Hold
A body that holds a value needing a drop across a point that can raise MUST keep a shadow frame in its stack frame: a link to the previous one, the address of a static table naming each record's drop glue and kind, and one word per record, set when its value is written whole and cleared when it is moved or dropped. The table MUST list the records in the order a `return` drops them. A body that holds no such value MUST keep none.

#### Scenario: A frame and its records in the IR dump
- **WHEN** `fun g() {}` and `fun f(s: String) { val t = s + "!"; g(); println(t) }` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` links a shadow frame whose table has records for `t` and `s`, sets the record of `t` after the concatenation, clears it before `t`'s drop, and unlinks the frame before it returns

#### Scenario: No frame without a value to release
- **WHEN** `fun half(n: Int): Int = n / 2` and `fun first(xs: &List<Int>): Int = xs[0]` are declared and `prism dump-clif main.prism` runs
- **THEN** neither function links a shadow frame nor defines a table

#### Scenario: A temporary moved before anything can raise
- **WHEN** `fun take(s: String): Int = s.length` and `fun f(): Int = take("a" + "b")` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` keeps no record for the concatenation's temporary, which `take` owns from the call on

### Requirement: Owned Arguments Are Recorded Before the Entry Check
A body MUST link its shadow frame and set the records of the arguments it owns before its stack check, so that an error raised at its entry releases them. A body whose only records are its arguments and that has no point past its entry that can raise MUST link its frame only on the failing path of that check.

#### Scenario: An argument released by an error at the entry
- **WHEN** `fun name(s: String): String = s` is declared and `prism dump-clif main.prism` runs
- **THEN** `name` links a shadow frame recording `s` only in the cold block where its stack check fails, before raising, and its other path stores nothing for it

### Requirement: Runtime Calls of Generated Code Are Protected
Every call that the runtimes make of generated code that can raise (the program's entry and every call of a function value) MUST go through the protected call, which returns the error a raise inside it unwound to, or none. Glue entries, which never raise, MAY be called directly. A test MUST list every place the runtimes call generated code and fail on one that is neither a protected call nor a glue entry.

#### Scenario: The calls of generated code are listed
- **WHEN** the test that reads the sources of the runtime crates runs
- **THEN** every conversion of a code address into a callable function is in its table, each named as a protected call or a glue entry, and the test fails on a new one that is not

#### Scenario: A handler's error comes back as a value
- **WHEN** a Rust test calls, as a function value, generated code that divides by zero
- **THEN** the call returns the error object, the test's frame and every Rust frame below it continue, and the shadow frames are those of before the call

### Requirement: A Raise Unwinds to the Nearest Protected Call
Raising an error MUST release, newest frame first, the set records of every shadow frame above the innermost protected call, end the field accesses those frames began, restore that call's saved registers and return from it with the error. A raise while records are being released, or with no protected call, MUST be fatal.

#### Scenario: Registers survive a raise
- **WHEN** a Rust test sets every callee-saved register to a known value, makes a protected call of code that raises through three frames, and reads the registers after the call returns the error
- **THEN** every register holds the value it was set to

#### Scenario: A raise from a drop hook during a raise
- **WHEN** with `fun zero(): Int = 0`, `struct Bomb { val n: Int }` and `operator mut fun Bomb.drop() { println(n / zero()) }`, `fun main() { val b = Bomb(1); println(1 / zero()) }` runs with `--check-allocations`
- **THEN** stderr holds the hook's `panic: division by zero` located in the hook, and the exit status is 101 with no allocation check

### Requirement: Runtime Entries Raise as Their Last Action
A runtime entry that fails (the raise entries of run-time checks, a string's character, the state checks, and the composition's driving entries) MUST return through its own frames and raise only when no frame of the runtime holds anything, so that no frame of the runtime is left by a raise. An entry's symbol MUST have one address.

#### Scenario: A pass's error is raised after the pass ended
- **WHEN** `fun zero(): Int = 0`, `@Composable fun Bad() { println(1 / zero()) }` and `fun main() { val t = "c" + "d"; val c = composition { Bad() } }` run with `--check-allocations`
- **THEN** the composition's entry returns through the runtime's frames, disposes the composition and then raises, stderr holds only the division's error, and the exit status is 101 with no leak

### Requirement: Glue Calls User Code Through a Protected Call
Glue, an equality expansion and a class descriptor's adapters MUST call a hook, an `equals` operator or an override of `equals`, `hashCode` or `toString` through the protected call and, when it returns an error, call the runtime entry that reports it and ends the program (`execution`, "Fatal Errors End the Program Without Cleanup").

#### Scenario: Drop glue around a hook
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `struct Session { val id: Int, val name: String }`, `operator mut fun Session.drop() {}` and `fun f(s: Session) {}`
- **THEN** `main#drop(main::Session)` returns nothing, calls the hook through the protected call, and branches on its result to a cold block that calls the runtime's fatal entry

### Requirement: Accessors Call Their Initializer Through a Protected Call
A top-level value's accessor MUST call its initializer through the protected call. When the initializer raises, the accessor MUST end the program-code window it opened, leave the value uninitialized, and raise the error again in the reader.

#### Scenario: The accessor of a value whose initializer raises
- **WHEN** `fun zero(): Int = 0` and `val LIMIT: Int = 10 / zero()` are declared and `prism dump-clif main.prism` runs
- **THEN** `main::LIMIT#get` calls `main::LIMIT#init` through the protected call and, on the path where it returned an error, calls the entry that ends program code, stores the uninitialized state and raises that error

### Requirement: An Error Is an Object of the Runtime
An error MUST be an object with the standard header, allocated by the runtime under a descriptor of the runtime that holds no reference, whose creation site is the location that raised it. Whoever handles the error MUST release it. Under the allocation check it MUST be counted like any object, and one still live at exit MUST be reported with that location.

#### Scenario: An error that is never released
- **WHEN** a Rust test of the runtime makes the error of a division by zero at `main.prism:3:9` under the allocation check, keeps it and finishes the run
- **THEN** the leak report lists `  prism::RuntimeError, created at main.prism:3:9: 1`

#### Scenario: An error reported at a boundary is freed
- **WHEN** the same test hands the error to the function that reports an uncaught error
- **THEN** stderr holds `panic: division by zero` and `  at main.prism:3:9`, and the run reports no leak

### Requirement: The Protected Call Is Written per Target
The protected call and its resume MUST be written for each target the runtime is built for: aarch64 with Mach-O or ELF objects. Building the runtime for any other target MUST fail with a message naming the protected-call trampoline, never fall back to another mechanism.

#### Scenario: A target without the trampoline
- **WHEN** `cargo build -p prism-runtime --target wasm32-unknown-unknown` runs
- **THEN** it fails with an error saying that the protected-call trampoline of `prism-runtime` is not written for this target

#### Scenario: The ELF form assembles
- **WHEN** `cargo build -p prism-runtime --target aarch64-linux-android` runs
- **THEN** it succeeds: the trampoline's ELF form assembles

### Requirement: Generated Code Runs on the Program's Thread
One thread at a time MUST run generated code: the thread that holds the program role. A run's thread MUST hold it from before the heads are reset, when the run starts, until the run has ended; a fatal error that parks the thread under `--watch` MUST give it up. A runtime call of generated code on a thread without the role MUST take it for the call, waiting while another thread holds it.

#### Scenario: A call from another thread
- **WHEN** a Rust test holds the program role and makes a protected call of a compiled function that divides by zero from a second thread
- **THEN** the call waits until the role is given back, and then gives the error

### Requirement: A Raise Checks That Its Frames Are Its Thread's
A raise that finds a protected record or a shadow frame of another thread than its own MUST end the program with `panic: internal error: generated code called from a thread that is not the program's` before anything is released.

#### Scenario: Two threads in generated code at once
- **WHEN** a Rust test holds the role and raises inside a protected call while a second thread, which does not hold it, is inside a call made through the trampoline itself
- **THEN** the raise ends the program with that internal error

### Requirement: Errors Add Linear Compile Time
Keeping records MUST add at most one pass over each body's statements and work per record, and no work to the borrow-checking stage. `compile_timing` MUST hold the shapes `error-edges` (values that need a drop, live across calls that can raise and moved in creation order) and `raise-sites` (run-time checks among live values), and every shape MUST keep its growth assertion.

#### Scenario: Timing the error shapes
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` runs
- **THEN** `error-edges` and `raise-sites` grow by at most 4.6 times from 1,024 to 4,096 in every stage, as every other shape does

## MODIFIED Requirements

### Requirement: Stack Checks Are Reload Points
The stack check on entry to every compiled body and to glue MUST, on its cold path, call the runtime with the stack pointer it compared: a body calls `prism_rt_stack_check_raise` with its unit's location record of its file and its declaration's line and column, glue calls `prism_rt_stack_check_failed`. When the limit held the reload interrupt, that call MUST restore the limit, apply the pending reload and return, and the function MUST continue; otherwise a body's call raises "stack overflow" (or the injected error) at the declaration and never returns, and glue's returns 1 and the program ends. The fast path MUST stay one load, one comparison and one branch.

#### Scenario: The cold path of a stack check
- **WHEN** `prism dump-clif main.prism` runs on `fun helper(): Int = 1` and `fun main() { println(helper()) }`
- **THEN** the entry block of `main::main` loads `prism_rt_stack_limit`, compares the stack pointer with it, and branches to a cold block that calls `prism_rt_stack_check_raise` and jumps back to the body

#### Scenario: An interrupt does not end the program
- **WHEN** a Rust test runs `fun value(): Int = 1` and `fun main() { var n = 0; while (value() == 1) { n += 1 } }`, and stores the reload interrupt into the stack limit with a pending reload that makes `value` return `2`
- **THEN** `main` returns, and the program exits with status 0 and no runtime error

### Requirement: Failed Casts Are Raised From Cold Blocks
A cast whose check fails MUST call `prism_rt_raise_class_cast`, which never returns, from a cold block of its own, with the word, the descriptor tested for or null, the name of the cast's type and the cast's location. A failed safe cast MUST NOT call it: it gives `null`, after releasing its operand, as a dropped word is released, when the cast consumed it.

#### Scenario: A safe cast in the IR dump
- **WHEN** `struct Todo { val id: Int }`, `fun make(): Any = Rc(Todo(1))` and `fun f(): Rc<Todo>? = make() as? Rc<Todo>` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` calls `prism_rt_object_release` with the call's result and returns 0 on the path where the test fails, returns the result on the other, and never calls `prism_rt_raise_class_cast`
