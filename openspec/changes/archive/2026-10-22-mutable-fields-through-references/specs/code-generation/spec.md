## ADDED Requirements

### Requirement: Accesses Live on a Per-Thread Stack
The runtime MUST keep, per thread, a stack of held field accesses, each with the start and size of its memory and its kind. Beginning an access MUST end the program with `field accessed while borrowed`, located at the access, when it overlaps a held access and one of them is exclusive, and push it otherwise. Ending accesses MUST mark them ended and pop the ended accesses at the top, since a binding's block may hold an access taken after one of its statement's. Struct layouts MUST NOT change.

#### Scenario: Accesses in a Rust test
- **WHEN** a Rust test begins a shared access to 24 bytes at an address, begins a second shared access inside them, then an exclusive access to 8 bytes after them, then restores the depth saved before the first
- **THEN** every begin succeeds, the depth goes from 0 to 3 and back to 0, and an exclusive access inside the first range begun before the restore is refused, which generated code reports as `field accessed while borrowed`

### Requirement: Accesses Cost Constant Work Per Borrow
Beginning an access MUST cost one call, a scan of the held accesses and one push, and ending an access one call. Reads, writes and borrows of `var` fields of `Copy` types MUST make no access call, and code that borrows no guarded field MUST make none but the depth reads around calls whose result holds a reference.

#### Scenario: A loop over a guarded field
- **WHEN** a program declares `struct Bag { var items: List<Int> }` and sums a 1,000-element `bag.items` through a `&Bag` with one `for` loop
- **THEN** the loop begins one access, before its first iteration, and ends it once
