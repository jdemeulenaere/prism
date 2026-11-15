# Spec Delta: mir

## ADDED Requirements

### Requirement: Elaborated MIR Has Error Edges
Elaborated MIR MUST say where each error continues. A statement `on_error bbN` names the block for the run-time checks that fail after it in its block, the terminator's operands included; every body starts with one, for its entry check. A call that can return an error names its own error block. The terminator `return_error` returns from the body with the error. MIR as lowered MUST have none of the three.

#### Scenario: Error blocks of calls in the dump
- **WHEN** `fun g(): String = "g"`, `fun k(): String = "k"`, `fun h(a: String, b: String): Int = a.length + b.length` and `fun main() { val n = h(g(), k()) }` are declared and `prism dump-mir --elaborated main.prism` runs
- **THEN** in `main` the call of `g` names an error block that is only `return_error`; the call of `k` names one that drops the temporary holding `g`'s result and continues at that block; the call of `h`, which moves both temporaries, names the first again; and `prism dump-mir main.prism` shows no error block

#### Scenario: A check inside a statement
- **WHEN** `fun ratio(s: String, a: Int, b: Int): Int { val t = "t" + s; return a / b }` is declared and `prism dump-mir --elaborated main.prism` runs
- **THEN** the body of `ratio` holds `on_error` before the division, naming a block that drops `t` and continues at the block that drops `s`, which continues at a block that is only `return_error`

#### Scenario: The entry check's error block releases the owned arguments
- **WHEN** `fun name(s: String): String = s` is declared and `prism dump-mir --elaborated main.prism` runs
- **THEN** `bb0` of `name` starts with `on_error`, naming a block that drops `s` and continues at a block that is only `return_error`: an error raised on entry, before the body runs, frees what the function was given

### Requirement: Error Blocks Drop Exactly What Holds a Value
The blocks an error edge leads to MUST drop each local that needs a drop and holds a value at that edge, once, from the newest to the oldest, and then return the error. For a call's edge that excludes the operands the call moved and its destination. A local that holds a value at some of the edges that pass through its block and not at others MUST be dropped there under its drop flag.

#### Scenario: A value moved before a later call
- **WHEN** `fun take(s: String) {}`, `fun g() {}` and `fun f() { val a = "a"; val b = "b"; take(a); g() }` pass the borrow checker
- **THEN** in the elaborated MIR of `f` the error blocks of both calls drop `b` alone, and neither `a` nor `b` has a drop flag

#### Scenario: A conditionally moved value
- **WHEN** `fun take(s: String) {}`, `fun g() {}` and `fun f(c: Bool) { val s = "s"; if (c) take(s); g() }` pass the borrow checker
- **THEN** the error block of `g` drops `s` only when the flag of `s` is set, and the error block of `take` drops nothing

#### Scenario: Calls share their error blocks
- **WHEN** `fun g() {}` and `fun f() { val a = "a"; g(); val b = "b"; g(); g() }` pass the borrow checker
- **THEN** the first call's error block drops `a`, and the second and third calls name one block, which drops `b` and continues at the first call's

#### Scenario: A hole gets a flag, not a second chain
- **WHEN** `fun take(s: String) {}`, `fun g() {}` and `fun f() { val a = "a"; val b = "b"; g(); take(a); g() }` pass the borrow checker
- **THEN** `f` has one error block for `b`, which the three calls name, and one for `a` after it, which drops `a` only when the flag of `a` is set; the flag is cleared where `a` moves into `take`

#### Scenario: Nothing raises after the return place is assigned
- **WHEN** with the `Noisy` of `execution`'s "Locals run their hooks in reverse order", `fun make(): Noisy { val n = Noisy("n"); return Noisy("r") }` passes the borrow checker
- **THEN** no error block of `make` drops the return place: nothing can raise after it is assigned, since a drop raises nothing

### Requirement: Error Edges Change No Verdict
Error edges MUST NOT be successors for the passes that judge borrows: every file MUST get from them the errors it gets without error edges, and their cost MUST NOT grow with the number of error blocks beyond holding them.

#### Scenario: A drop on an error path is not a use the checker sees
- **WHEN** `fun g() {}`, `fun take(s: String) {}` and `fun f() { var s = "a"; val r = &s; println(r); g(); s = "b"; g(); take(s) }` are checked
- **THEN** no error is reported: the error blocks of the two calls of `g` drop `s`, and no pass that judges borrows follows an edge into them

### Requirement: Error Edges Are Well Formed
In elaborated MIR, every error edge MUST lead, through drops and tests of drop flags only, to a `return_error`. Where a body returns an error, no local that needs a drop MUST still hold a value, and every drop on the way MUST find one. A call whose result is in memory MUST have a destination that holds no value when the call is made.

#### Scenario: Assigning a call's result over a value
- **WHEN** `struct Point : Copy { val x: Int, val y: Int }`, `fun compute(n: Int): Point = Point(n, n)` and `fun f(): Int { var p = Point(1, 1); p = compute(2); return p.x }` are lowered
- **THEN** the MIR of `f` calls `compute` into a temporary and then assigns `p` from it

#### Scenario: Every fixture's error paths balance
- **WHEN** the fixture suite verifies the elaborated MIR of every passing fixture and example
- **THEN** no body returns an error while a local that needs a drop may still hold a value, and no drop on an error path may find nothing

#### Scenario: A chain that loses a value is reported
- **WHEN** a Rust test of the borrow checker removes one drop from an error block of an elaborated body and verifies it
- **THEN** the verifier reports that the body returns an error while that local may still hold a value

### Requirement: Composed MIR Keeps Error Edges
The compose transform MUST keep every error edge and error block of a body it rewrites, and MUST end no group on an error path. The call that a restart function makes of its composable MUST have an error block that returns the error.

#### Scenario: A composable's error path ends no group
- **WHEN** `fun size(s: &String): Int = s.length`, `compose fun Label(n: Int) {}` and `compose fun Row(s: String) { Label(size(s)) }` are declared and `prism dump-mir --composed main.prism` runs
- **THEN** the error block of the calls of `size` and `Label` in `Row` drops `s` and returns the error without ending a group, and the restart function of `Label` calls `Label` with an error block that is only `return_error`

## MODIFIED Requirements

### Requirement: MIR Is Well Formed
The MIR of a file without type errors MUST satisfy: every block ends in a terminator and is reachable, error edges counted, used locals are declared, an assignment's value has its place's type except for an explicit subtyping conversion, projections and call operands are well typed, no operand moves through a dereference or out of a capture local, only values needing a drop are dropped, used locals are storage-live, and a destructuring moves a whole local into one local per non-`Copy` part.

#### Scenario: Error-free MIR
- **WHEN** a file typechecks successfully
- **THEN** its MIR satisfies every structural invariant, and so does its elaborated MIR when it passes the borrow checker
