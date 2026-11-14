# Spec Delta

## ADDED Requirements

### Requirement: Small Allocations Come from a Per-Thread Pool
The runtime's allocation functions MUST serve a request of 1 to 1,024 bytes aligned to at most 16 from the calling thread's pool: free lists of blocks by size class, every 16 bytes up to 256 and four classes per doubling above (320 to 1,024), carved from 64 KiB chunks obtained from the system, each holding blocks of one class. A block MUST be aligned to 16 and have no header: its free finds its class from the size it is given. Any other request MUST go to the system allocator.

#### Scenario: Requests map to size classes
- **WHEN** a Rust test of `prism-runtime` asks the pool for the class of every size from 1 to 1,024
- **THEN** each size gets the smallest class that holds it: 1 and 16 the 16-byte class, 17 the 32-byte class, 256 the 256-byte class, 257 the 320-byte class and 1,024 the 1,024-byte class; and a request of 1,025 bytes, or of 64 bytes aligned to 32, is not pooled

#### Scenario: Blocks have no header
- **WHEN** a Rust test of `prism-runtime` runs a child process that allocates 64 blocks of 16 bytes aligned to 8 in a row, before anything else uses the pool, and writes all 16 bytes of each
- **THEN** every address is a multiple of 16, each block is 16 bytes after the previous one, and every block still holds what was written

#### Scenario: Blocks of a class are next to one another
- **WHEN** a Rust test of `prism-runtime` runs a child process that allocates, sixty times in turn and before anything else uses the pool, a block of 24 bytes, one of 200 and one of 1,000
- **THEN** each block of a size is next to the previous block of that size, at the distance of its class (32, 208 and 1,024 bytes), and the pool obtained three chunks

#### Scenario: Allocations of every size class
- **WHEN** `fun main() { var kept = listOf<String>(); var s = ""; for (i in 0..<1100) { s = s + "x"; kept.add(s.clone()) }; var total = 0; for (k in kept) total += k.length; println(total); println(kept[15].length + kept[16].length + kept[1023].length + kept[1024].length) }` runs with `--check-allocations` and the imports of `/prism/collections` and `/prism/core`
- **THEN** it prints `605550` and `2082`, reports no live allocation and exits with status 0

### Requirement: A Freed Block Is the Next One Given
A freed pooled block MUST go to the free list of its class on the thread that frees it, and an allocation MUST take the block its thread freed last in that class before any other. A reallocation between two sizes of one class MUST keep the address.

#### Scenario: A loop reuses one block
- **WHEN** a Rust test of `prism-runtime` allocates 48 bytes and frees them a million times on one thread
- **THEN** every allocation after the first gives the first one's address, and the pool obtains no chunk after the first

#### Scenario: A reallocation within a class keeps the address
- **WHEN** a Rust test of `prism-runtime` reallocates a block of 33 bytes to 48 bytes, then to 49, then to 2,000 and to 4,000
- **THEN** the first reallocation gives the same address, the others move the block, and its first 33 bytes are kept throughout

#### Scenario: A list grows out of the pool
- **WHEN** `fun main() { var xs = listOf<Int>(); for (i in 0..<5000) { xs.add(i) }; var sum = 0; for (x in xs) sum += x; println(sum); var ys = listOf<String>(); for (i in 0..<300) { ys.add(i.toString()) }; println(ys[299]) }` runs with `--check-allocations` and the imports of `/prism/collections` and `/prism/core`
- **THEN** it prints `12497500` and `299`, reports no live allocation and exits with status 0

### Requirement: A Block Is Freed on Any Thread
A pooled block MUST be freeable on a thread other than the one that allocated it, and MUST then serve that thread's allocations. A thread MUST keep at most a bounded list per class (256 KiB of blocks, between 64 and 4,096 blocks): a list at its limit gives half of its blocks to a pool all threads share, from which a thread whose list is empty takes before it obtains a chunk.

#### Scenario: A block freed on another thread is reused
- **WHEN** a Rust test of `prism-runtime` allocates 100,000 blocks of 48 bytes on one thread, frees them all on a second thread, which then ends, and allocates 100,000 blocks of 48 bytes on the first thread again
- **THEN** every block holds what its thread wrote until it is freed, and the pool obtains no chunk for the second round

#### Scenario: A thread that only frees keeps a bounded list
- **WHEN** a Rust test of `prism-runtime` allocates 100,000 blocks of 48 bytes on one thread, frees them all on a second thread, which stays alive, and allocates 100,000 blocks of 48 bytes on the first thread again
- **THEN** the pool obtains at most 256 KiB of chunks for the second round

### Requirement: A Thread That Ends Gives Its Free Memory to the Others
When a thread ends, its free blocks and the unused ends of its chunks MUST go to the shared pool. A thread that still allocates or frees after that, as the destructors of its other thread-local values may, MUST work from the shared pool. The program's thread, parked after a runtime error or an exit under `--watch`, MUST give its free memory the same way.

#### Scenario: A thread's memory serves the next thread
- **WHEN** a Rust test of `prism-runtime` runs, one after another, ten threads that each allocate 10,000 blocks of 64 bytes, free them and end
- **THEN** the pool obtains chunks for the first thread only

#### Scenario: A parked thread's memory serves the next run
- **WHEN** a Rust test of `prism-runtime` runs a thread that allocates 10,000 blocks of 64 bytes, frees them, releases its cache as the program's thread does before it parks, and stays alive, and then a second thread that allocates 10,000 blocks of 64 bytes
- **THEN** the pool obtains no chunk for the second thread, and the first thread still allocates and frees afterwards

#### Scenario: A destructor allocates after the pool's own
- **WHEN** a Rust test of `prism-runtime` runs a thread whose thread-local value, registered before the thread's first allocation, frees a pooled block and allocates another in its destructor
- **THEN** the destructor's free and allocation work from the shared pool, and a block of that size allocated afterwards on another thread obtains no chunk

### Requirement: The Pool Keeps Its Memory
The pool MUST NOT return a chunk to the system, and a free block MUST stay in its size class: the memory a program frees serves its later allocations of that class. Memory obtained from the system allocator for a request the pool does not serve MUST be returned to it when freed, as before.

#### Scenario: Freed memory serves the next allocations
- **WHEN** a Rust test of `prism-runtime` allocates 100,000 blocks of 64 bytes, frees them all and allocates 100,000 again, on one thread
- **THEN** the pool obtains no chunk for the second round, and the bytes of the chunks it obtained never decrease

### Requirement: The prism Executable Allocates from the Pool
The `prism` executable's global allocator MUST be the pool, by the same rules, so that the compose and UI runtimes and the compiler allocate from it. `--frame-stats` MUST count as before: one allocation and one free per allocation and free of the program thread, whether generated code or a runtime made it, a reallocation as one of each, and the chunks the pool obtains not at all.

#### Scenario: Runtime allocations are counted once
- **WHEN** a Rust test of `prism-runtime` whose global allocator is the counting allocator enables counting and, on a fresh thread, makes one allocation, one reallocation and one free through the runtime's allocation functions, then boxes a value and drops it
- **THEN** the thread's counts are 3 allocations and 3 frees

#### Scenario: Frame statistics count a handler's allocations
- **WHEN** a test of `run_cli_tests.rs` runs headless with `--frame-stats` an app whose button's handler builds a list of 1,000 strings, each `"s" + i.toString()`, and drops it, with the script `frame`, `click "go"`, `frame`, `click "go"` and `frame`
- **THEN** the report's median and largest frames each count at least 3,000 allocations and fewer than 3,100, and the live allocations after the frames differ by fewer than 100

### Requirement: Allocation Cost Target
On a release build, a pooled allocation and its free made by a Prism program SHOULD take under 6 ns together for a 32-byte box, whether each allocation is freed before the next or a thousand are made and then freed, and under 8 ns for a 128-byte box, whose value is also copied into it. The allocation benchmark MUST measure and report it.

#### Scenario: Allocation benchmark
- **WHEN** `crates/prism-cli/tests/allocation_timing.rs` runs on a release build
- **THEN** it reports the cost of an allocation and its free for boxes of 32 and of 128 bytes, and for bursts of 1,000 boxes of 32 bytes, each as the difference with the same loop without the box, and passes only if the 32-byte ones are under 6 ns and the 128-byte one under 8 ns
