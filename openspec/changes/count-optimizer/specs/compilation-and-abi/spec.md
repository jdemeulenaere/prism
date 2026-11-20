## ADDED Requirements

### Requirement: Constructs Have a Recorded Compile Cost
`compile_timing` MUST record what one item of each of a set of constructs costs to compile: the instructions of its stages from lexing to Cranelift (the count pass counted once), at 64 and at 256 items, fewest of five runs, their difference over 192. The set MUST cover a function of three statements, each form of loop over a list, a class with members, a skippable composable and a lambda.

#### Scenario: The constructs and their stages
- **WHEN** `cargo test --release -p prism-cli --test compile_timing constructs_compile_at_their_recorded_cost -- --ignored --nocapture` runs
- **THEN** it prints, for a function of three statements over a `List<Int>`, a `while` and a range loop over its indices, a `for` loop over an `ArrayList<Int>`, a `List<Int>`, a `List` of a class and a `List<String>`, `class-objects`, `many-composables` and `many-closures`, the instructions one item adds to each stage and in all, against its record

### Requirement: A Construct's Compile Cost Is Held to Its Record
With `PRISM_ASSERT_TIMING=1`, on arm64 macOS, a construct whose cost per item is more than 2 % from its record, heavier or lighter, MUST fail the benchmark. A record MUST move only in a commit that says why: down when a change makes the construct lighter, never up to pass.

#### Scenario: Every construct within 2 % of its record
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing constructs_compile_at_their_recorded_cost -- --ignored --nocapture` runs on an arm64 Mac
- **THEN** it fails if any construct is heavier or lighter than its record by more than 2 %

#### Scenario: A constant cost is seen
- **WHEN** a change adds 3 % to the compilation of every loop over a `List<Int>`, every stage still growing linearly with the number of loops
- **THEN** the construct `list-loop` misses its record, though no growth bound of `compile_timing` does
