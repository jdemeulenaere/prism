## ADDED Requirements

### Requirement: A Data Class's Members Are Derived From Its Entry
A data class's ABI entry MUST record that it is a data class, and its generated members' signatures (`copy` with its parameters, defaults and visibility, each `componentK`, and which of `equals`, `hashCode` and `toString` are generated) MUST be derived from that entry and its supertypes' entries alone, by the declaring file and by every importer alike.

#### Scenario: The ABI of a data class
- **WHEN** `prism abi model.prism` runs on a file declaring `public data class Post(val id: Int, private val body: String) { override fun toString(): String = "post" }`
- **THEN** it prints the data class with `copy(id: Int = ..., body: String = ...): Post`, `component1(): Int`, a private `component2(): String`, generated `equals` and `hashCode`, and the declared `toString`

#### Scenario: A body edit rechecks no importer
- **WHEN** a file importing `model` calls `post.copy(id = 2)`, and `model.prism` then changes a member function's body and later adds a constructor property
- **THEN** the first edit leaves the importer's check key unchanged, and the second changes it

### Requirement: Enum, Object and Sealed Entries
An enum class's entry MUST list its entries in order with its constructor and members; an object's entry MUST mark it an object without constructors; a sealed type's entry MUST list its direct subtypes, those another file cannot name counted, so that exhaustiveness in any file reads entries only. A type alias's entry MUST hold its written expansion.

#### Scenario: Adding a subtype rechecks the files that match the type
- **WHEN** `app/main.prism` imports `model` and matches `model`'s `sealed interface State` exhaustively, and `model.prism` adds a private subclass of `State`
- **THEN** `model`'s ABI hash changes, `app/main.prism` is checked again, and it reports `E4009` asking for `else`

### Requirement: Data, Enum and Sealed Declarations Cost Linear Compile Time
The `compile_timing` shapes `data-classes`, `data-class-properties`, `enum-entries`, `sealed-whens`, `objects` and `type-aliases` MUST grow at most x4.6 per x4 in instructions in every stage, at 256, 1,024 and 4,096 declarations, properties, entries, subtypes or aliases.

#### Scenario: The shapes
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` runs
- **THEN** each of the six shapes stays within its bound
