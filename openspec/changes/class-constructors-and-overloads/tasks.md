## 1. Overloaded member functions (D1 to D4)

- [x] 1.1 Registration: member functions of one name and different parameter types are kept as overloads, `E4010` for equal ones (`checker/classes.rs`: `register_members_of`, the member table keyed by D2's keys; `class_function` and `class_member_extension` for a name declared once unchanged).
- [x] 1.2 Keys (D2): computed when the hierarchy is registered, from the supertypes' keys, in the checker (`checker/inheritance.rs`: `table_members`) and from ABI entries (`types.rs`: `table_members_from_abi` and the importer's pass); an override takes the key of the inherited member of its parameter types, with `E4046` for one that overrides nothing and for D4's join; symbols from keys (`DeclarationPath` signature), `tables.rs` unchanged.
- [x] 1.3 Calls (D3): the member set of a name, cached per type; `ExtensionLookup::Overloaded` for a name with several members or a member and an extension; members as the first level of `candidates` for `Source::Extension`, with a generic receiver's type arguments substituted; implicit `this` and operator calls; the refinement of an inferred member in `method_calls.rs` by the chosen member; `E4010` for an extension only when a member of its parameter types exists.
- [ ] 1.4 Fixtures: the scenarios of "Member Functions Overload on Their Parameter Types", "Members of One Name", "Overload Sets Are Inherited and Extended", "Two Supertypes Joining a Name Under Different Parameter Types", "Overriding Is Marked", "Class Members Take Precedence Over Extensions", "Overloaded Members Have Keys of Their Parameter Types", "Symbols of Overloaded Members and Constructors" (members). Verify with `cargo test --workspace`.

## 2. Secondary constructors (D5, D6)

- [ ] 2.1 Grammar: `: super(...)` after a secondary constructor's parameters (`prism-ast` `SecondaryConstructor::delegation` with its kind, `prism-parser`, `prism-formatter`); fixture of "A constructor calling super".
- [ ] 2.2 Constructors as a set: each secondary constructor registered with its signature and visibility (`register_members_of`, `ingest_class` for imported ones); `candidates` lists a class's constructors for `Source::Name`; `C(...)`, a supertype call and `super(...)` chosen among them; symbols with parameter types for several constructors.
- [ ] 2.3 Bodies (D6): an initializer and an allocating function per constructor of a class with secondary constructors; `this(...)` resolved among the class's constructors with `E4044` for a missing delegation and a cycle; `C#initializers` and the super call in a class without a primary constructor, `E4044` for a missing `super(...)`, `E4045` for supertype arguments there and for a use of the object in delegation arguments.
- [ ] 2.4 Fixtures: the scenarios of "Secondary Constructors Delegate", "Delegation Is Required Where a Primary Constructor Exists", "A Class Without a Primary Constructor", "Constructors Overload", "A Subclass Is Constructed After Its Superclass" (several superclass constructors) and the constructors of "Symbols of Overloaded Members and Constructors"; the fixture of "A secondary constructor is rejected" removed. Verify with `cargo test --workspace`.

## 3. The initialization pass over constructor bodies (D7)

- [ ] 3.1 `class_initialization::check` with a starting state and an ending state; `C#initializers` walked once, each constructor that does not delegate from its end state, a delegating constructor's body from everything initialized; `E4042` naming the constructor, `E4003` in a delegating body; proved reads and first writes as today.
- [ ] 3.2 Fixtures: the scenarios of "Every Stored Property Is Initialized by Construction" and "A Direct Read Before Initialization Is Rejected" that name constructors, the raising constructor body among them, executable ones under `--check-allocations`. Verify with `cargo test --workspace`.

## 4. Two fidelity fixes (D9, D10)

- [ ] 4.1 The function type before a `fun interface` for a lambda argument (`checker/overloads.rs`, the tie-breakers); fixture of "A function type and a fun interface"; the `ROADMAP.md` line ticked.
- [ ] 4.2 Members of the other known types and of the declared type after a type test (`checker/smart_casts.rs`, `method_calls.rs`); fixtures of "Two unrelated facts" and "A member of the declared type after a test"; the `ROADMAP.md` line ticked. Verify with `cargo test --workspace`.

## 5. Hot reload and the generator (D8, D12)

- [ ] 5.1 Watch fixtures of "A Member or Constructor That Becomes Overloaded"; the reload's rename line for members and constructors.
- [ ] 5.2 `crates/prism-cli/tests/hierarchy_programs.rs`: overloaded members (inherited, extended, through interfaces, called through each static type) and secondary constructors (delegating, and calling `super` without a primary constructor), with the oracle's answers; run it for several minutes and against Kotlin where it runs offline.

## 6. Measurements and documents

- [ ] 6.1 `compile_timing` shape `overloaded-members`; the whole suite with `PRISM_ASSERT_TIMING=1`, every shape over a bound named in the design.
- [ ] 6.2 The diagnostics catalog (`E4044`, `E4045`, `E4046`), the guide's notes, `ROADMAP.md` (the `class-constructors-and-overloads` line ticked, D4's join as a follow-up); `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, the examples' checks, `openspec validate class-constructors-and-overloads --strict`.
