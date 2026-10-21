## MODIFIED Requirements

### Requirement: Each Closure Has a Descriptor
Each compiled closure body MUST have one descriptor, static data of its code unit named `<closure symbol>#descriptor`, of five words: the address of the function-table slot of the closure's code; the environment's drop entry, its `#drop-environment` function or null (null for a borrowing closure); the environment equality and duplicate entries ("Keepable Closures Compare and Duplicate Their Environments"); and its kept-lambda record, or null ("Comparable Closures Have a Kept-Lambda Record"). Every value the closure builds MUST point at that descriptor.

#### Scenario: Building a closure names its descriptor
- **WHEN** `fun run(f: () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs on a file holding `fun main() { val a = 1; println(run { a + 1 }) }`
- **THEN** the body of `main` writes the address of the data symbol `main::main#closure0#descriptor` into the closure value it passes to `run`

## ADDED Requirements

### Requirement: Comparable Closures Have a Kept-Lambda Record
A closure composed MIR marks comparable MUST have a record `<closure symbol>#kept-lambda`: its kept form's slot type and three functions, `#identified-environment` (no version capture is `0`), `#equals-kept-environment` (a kept form against an environment, capture by capture) and `#keep-environment` (filling a kept form). A closure capturing nothing MUST use its unit's record without functions, `<unit>#kept-lambda`.

#### Scenario: Entries of a comparable closure
- **WHEN** `compose fun Count(n: () -> Int) {}`, `fun run(f: () -> Int): Int = f()` and `compose fun Screen(items: &State<List<String>>) { val list = &items.value; Count(n = { list.size }); println(run { list.size }) }` are declared and `prism dump-clif main.prism` runs
- **THEN** it prints `main::Screen#closure0#identified-environment`, `main::Screen#closure0#equals-kept-environment` and `main::Screen#closure0#keep-environment`, and none of them for `main::Screen#closure1`

### Requirement: A Kept Lambda Is a Block Holding an Environment
A kept lambda MUST be a slot block holding, in order, the slot type record of the parameter's function type, the closure's descriptor, an environment of the closure's layout and the copies of its value and version captures, so that the descriptor and the block's environment form a function value calling the closure. An address capture's word MUST be the kept address; a value or version capture's word MUST point at its copy in the same block.

#### Scenario: A restarted provider reads its kept captures
- **WHEN** `compose fun Count(n: () -> Int) { println("count ${n()}") }` and `compose fun Screen(items: &State<List<String>>, k: &State<Int>) { val list = &items.value; val base = 10; Count(n = { list.size + base + k.value }) }` are declared and `fun main() { val items = mutableStateOf(listOf("a")); val k = mutableStateOf(0); val c = composition { Screen(items, k) }; k.value = 5; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `count 11`, `count 16` and `true`, one per line, and the exit status is 0
