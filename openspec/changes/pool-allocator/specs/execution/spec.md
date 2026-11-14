# Spec Delta

## ADDED Requirements

### Requirement: The Allocation Check Fills Fresh and Freed Memory
Under `--check-allocations`, the runtime MUST fill an allocation with the byte `0xAA` before the program gets it and with the byte `0xDD` when the program frees it, and a reallocation MUST give a new address, fill what it adds with `0xAA` and the old allocation with `0xDD`. Without the option the runtime MUST fill nothing.

#### Scenario: Fresh and freed memory read as their fills
- **WHEN** a Rust test of `prism-runtime` allocates 40 bytes under the check, reads them, writes them, frees them and reads them again, then does the same with 4,000 bytes
- **THEN** every byte reads `0xAA` at first and `0xDD` after the free

#### Scenario: A reallocation under the check moves
- **WHEN** a Rust test of `prism-runtime` allocates 17 bytes under the check, writes them and reallocates them to 24 bytes, a size of the same class
- **THEN** the new address differs, its first 17 bytes are those written and the other 7 read `0xAA`, and the 17 bytes at the old address read `0xDD`

#### Scenario: A program reads only what it wrote
- **WHEN** `struct Pair { val a: Int, val label: String }` is declared and `fun main() { var xs = listOf<Pair>(); for (i in 0..<100) { xs.add(Pair(i, "p" + i.toString())) }; xs.removeAt(0); val h = Heap(Pair(xs[0].a, xs[0].label.clone())); val r = Rc(xs[1].label.clone()); var sum = 0; for (x in xs) sum += x.a + x.label.length; println(sum); println(h.a + h.label.length); println(r.length) }` runs with `--check-allocations` and the imports of `/prism/collections` and `/prism/core`
- **THEN** it prints `5238`, `3` and `2`, reports no live allocation and exits with status 0

### Requirement: Freed Memory Waits in a Quarantine Under the Check
Under `--check-allocations`, a freed allocation of at most 1 MiB MUST NOT be given to a later allocation while it is among the 1,024 allocations freed last and the memory freed since, itself included, is at most 1 MiB; a larger one is filled and freed at once. The quarantine MUST be emptied when the run ends, and its memory given back to the allocator.

#### Scenario: A freed block is not given again at once
- **WHEN** a Rust test of `prism-runtime` allocates 32 bytes, frees them and allocates 32 bytes again, under the check and then without it
- **THEN** the second allocation has another address under the check, and the same address without it

#### Scenario: The quarantine is bounded
- **WHEN** a Rust test of `prism-runtime` allocates and frees 5,000 blocks of 64 bytes one after another under the check, then ends the run
- **THEN** the pool obtained at most 128 KiB of chunks for them, and the run reports nothing

### Requirement: Writes to Freed Memory Are Reported
Under `--check-allocations`, a freed allocation whose fill was changed MUST be reported as `allocation check: freed memory was written` on stderr with status 102: when the allocation leaves the quarantine, by flushing the output and ending the program at once, and when `main` returns, as a line after the other reports of the check.

#### Scenario: A write to freed memory is reported when main returns
- **WHEN** a Rust test of `prism-runtime` runs a child process that allocates 32 bytes under the check, frees them, writes one byte of them and ends the run
- **THEN** the child's stderr holds `allocation check: freed memory was written` and its exit status is 102

#### Scenario: A write to freed memory is reported when it leaves the quarantine
- **WHEN** a Rust test of `prism-runtime` runs a child process that prints `7`, allocates 32 bytes under the check, frees them, writes one byte of them, and then allocates and frees 2,000 other blocks
- **THEN** the child's stdout holds `7`, its stderr holds `allocation check: freed memory was written`, and its exit status is 102

### Requirement: A Run After a Stopped Run Allocates Anew
Under `prism run --watch`, a run that a runtime error or `exitProcess` stopped MUST leave the allocator usable: the next run allocates and frees as a first run does, and its allocation check counts only its own allocations, not those the stopped run never freed.

#### Scenario: A run after a runtime error passes the allocation check
- **WHEN** `fun zero(): Int = 0` and `fun main() { var kept = listOf<String>(); for (i in 0..<2000) { kept.add("item " + i.toString()) }; println(kept.size); println(1 / zero()) }` run with `--check-allocations` under `after exit: edit main.prism main.prism.v2`, where `zero` returns `1`
- **THEN** stdout is `2000`, then `2000` and `1`, and stderr holds the runtime error, then `watch: the program stopped with a runtime error; waiting for changes`, `watch: running main again` and `watch: main returned with status 0; waiting for changes`

#### Scenario: An app's run after a runtime error passes the allocation check
- **WHEN** an app whose `Screen` remembers `mutableStateListOf<String>()` and shows, in a `Column`, three buttons and a `Text` per name (`fill` adds 300 names, `go` adds `"last " + (10 / zero()).toString()` and `count` prints the list's size), with `fun zero(): Int = 0`, runs headless with `--check-allocations` and the script `click "fill"`, `click "count"`, `click "go"`, `click "fill"` and `click "count"`, under `after exit: edit main.prism main.prism.v2`, where `zero` returns `1`
- **THEN** stdout is `300`, then `300` and `601`, and stderr holds the runtime error, then `watch: the program stopped with a runtime error; waiting for changes`, `watch: running main again` and `watch: main returned with status 0; waiting for changes`
