# Design: interfaces-and-inheritance

## Context

See `proposal.md`. This is packet 9 of [`docs/design/surface.md`](../../../docs/design/surface.md), on top of `classes` (packet 8). Every decision here is the owner's ([D-003](../../../docs/decision-log.md)). Samples use the path imports of [D-013](../../../docs/decision-log.md) and the private default of [D-012](../../../docs/decision-log.md).

**Baseline.** `main` at `5c7681de` (2026-11-15): `classes` merged (`4c92952e`) and under review, unarchived; `uniform-words`, `smart-casts`, `overloads` archived; `error-returns` and `numeric-tower` proposed; `explicit-file-imports` in a worktree. The first task reconciles with what has landed since. Three probes on the release binary of 12:53 that day confirmed what follows says of today: `open class` is `E2001` ("'open' classes and members are not supported yet"), a member named `toString` is `E4044`, and an `Any` passed twice is `E5001`.

What the code does today, where this packet touches it:

- **Classes** (`classes`, with its "What the apply changed"). `Type::Class { id, arguments }` in the checker; from MIR on a class value is `Rc<Struct { id }>`, its contents a struct definition plus a side record (`ClassDef`). Members are functions with the class as a by-value receiver, found in one table per class (`ClassInfo::members`, `checker/classes.rs`). A constructor is one function, `m::C`. The parser rejects supertype lists, `open`, `abstract`, `override`, `protected`, `object` and type parameters on a class (`UNSUPPORTED_MODIFIERS`, `parser/classes.rs`). Secondary constructors are not applied yet.
- **Calls.** Every call loads its code from the callee's slot of the function table, whose address is a constant of the code, and calls it indirectly (`code-generation`, "Calls Go Through the Function Table"). Extensions and operators are resolved statically by name (`method_calls.rs`). A function value's call loads the slot's address from the closure's descriptor, a relocation to `<symbol>#slot` (`UnitContext::descriptor`, `unit.rs`).
- **Descriptors.** `prism_object::TypeDescriptor`, 120 bytes: size, alignment, flags (bit 0 no cycle, bit 1 box, bit 3 class, bit 2 reserved for "the equality entry takes any word"), the drop, trace, equality, hash and text entries, a null word "reserved for method tables" at offset 56, name, fingerprint, tag. One per unit that needs it; an object points at the descriptor of the unit that constructed it and keeps it across reloads (`object-headers` D10). A class's fingerprint is nominal.
- **`is` and `as`** test a word: an immediate by its tag, a box or a share by its descriptor's address, with `prism_rt_word_is` out of line when the address differs (another unit's record of the same type). A unit that tests for another unit's class defines a descriptor only to be matched against. No test gives a fact: `Fact::types` (`flow.rs`) is "empty until `interfaces-and-inheritance`".
- **`Any`** has two members, extensions in the member file over the runtime's word entries; a class's `toString`, `hashCode` or `equals` is `E4044`. `==` on two class values compares the words.
- **Layout across files.** A unit reads another unit's property at an offset loaded from a cell the linker fills from the declaring unit's `ClassLayout`; a reload that changes a layout fingerprint runs `main` again (`classes` D18, D20).
- **`@Embedded`** (`checker/embedded.rs`) makes a borrow of `MutableState<T>` convert to a borrow of its `State<T>` field: the one stand-in for subtyping in the library.

## Reconciliation

**2026-11-16, the first task of the apply**, against `main` at `9698905a` (`classes` and `explicit-file-imports` archived; `error-returns` and `numeric-tower` being applied in other worktrees, not landed; `strings-as-objects` proposed).

- **Codes.** `E4045` to `E4048` are the next free codes of the type checker's range (`E4044` is `classes`' last). Neither `error-returns`, `numeric-tower` nor `strings-as-objects` claims a code of that range: `error-returns`' `diagnostics` delta only edits the header requirement, and the other two have no `diagnostics` delta. They are re-checked after every rebase.
- **The descriptor.** Bit 2 of `TypeDescriptor::flags` is still reserved and the word at offset 56 (`methods`) still null in every record (`crates/prism-object/src/lib.rs`, `define_type_descriptor` in `crates/prism-codegen/src/unit.rs`).
- **No requirement is added twice.** No requirement this change adds exists in a main spec or in the delta of `error-returns`, `numeric-tower` or `strings-as-objects`; `inheritance` is a new spec. Every requirement the deltas name as MODIFIED or REMOVED exists in its main spec under that name.
- **Blocks recopied from the archived `classes` and today's specs (task 1.2).** Each MODIFIED block was compared scenario by scenario with its main requirement (`classes`: "Equality of Class Values Is Identity", "Property and Member Declarations Are Checked", "A Class Value Is an Any"; `syntax`: "Class Forms That Are Not Supported Yet Are Rejected"; `hot-reload`: "Reloads That Keep Every Layout Keep the Program"; `code-generation`: "Type Descriptors Describe a Type to the Runtime" and the removed "Class Descriptors Match by Fingerprint"; `type-system` and `standard-library`). The review of `classes` added no scenario to them, and every main scenario is kept; the scenarios that differ are this change's edits. Two blocks were behind `main`: `standard-library`'s "Any Is a Built-In Type With Members in a Member File" still named the member file `kotlin/Primitives.prism`, which `explicit-file-imports` moved to `prism/core/primitives.prism` (its text, its ABI scenario and the symbols `prism/core/primitives::Any.toString` are now today's); and `syntax`'s rejected forms had dropped "or a member function" from "a type parameter list on a class": type parameters of member functions stay rejected, as `classes` has them, since D12's "type parameter of an overridable member" is the body form of group 9 and of `generic-classes`. `openspec validate interfaces-and-inheritance --strict` is clean and prints no "Archive would refuse" line.
- **What `classes` changed that this design relies on** ("What the apply changed" and R1 to R8): a class's contents are a `TypeDef::Struct` with a side record (`ClassDef`), not a `TypeDef::Class`, so D2's hierarchy record extends `ClassDef`; members are kept under `name()` beside properties under `name`, so D10's key of a function is that key; the initialization pass walks arguments in evaluation order (R1) and is extended, not replaced, by D14; the layout fingerprint covers property names and mutability (R3), and D13's own-part fingerprint keeps both; an extension sees no private member (R4), and D6's walk keeps that rule at every level; bare `toString()` and `hashCode()` resolve on implicit receivers (R5), which D15's members of `Any` keep.
- **Paths of today.** The member file of `Any` is `library/prism/core/primitives.prism` (D15, task 6.1); new library code goes in small files, one concept each, under `library/prism/...`.
- **Secondary constructors and overloaded members have not landed** (`classes` group 9, `ROADMAP.md`'s `class-constructors-and-overloads`). So a class has one constructor, its primary one, and a supertype's constructor is that one: D4's "chosen by the arguments as any overloaded call" and task 5.1's overload choice wait for that follow-up, which then makes the super call a call of the chosen constructor's `#init` (D14 names them `m::C(Int)#init` already). Two member functions of one name stay `E4010`, so a member's key (D10) is its name and its written parameter types without an overload to tell apart; when overloaded members land, keys already carry parameter types.
- **`generic-classes` has not landed.** Group 9 builds D12's word form of type parameters for interfaces only, if it stands on its own; otherwise it waits for that packet (task 1.3).

## What the apply changed

Each line is a difference from the decisions below, with its reason and its cost.

- **Groups 2 and 3, an interface is a class declaration of another kind.** `prism_ast::ClassDecl` gains `kind` (`Class`, `Interface`, `FunInterface`) and `type_parameters`, and the parser makes an interface a `Declaration::Class` without a constructor, whose members are functions and properties. There is no `InterfaceDecl` and no `Declaration::Interface`, and in the ABI no `ExportedSymbol::Interface`: an interface's entry is an `AbiClass` of its kind, with no constructor (`NominalKind::Interface` marks references to it). The checker keeps an interface's members in a `ClassInfo` as a class's, and the type table its record (`InterfaceDef`) beside the classes', with no `TypeDef::Interface`. Every walk over classes (registration, entries, reachable definitions, the formatter, members and their lookup) then covers interfaces with no second copy; what an interface may not have is checked where the kind is known. Cost: none.
- **Group 3, the hierarchy queries walk the records.** `TypeTable::superclass_chain`, `implemented_interfaces`, `class_table` and `implementation` (`crates/prism-typed-tree/src/hierarchy.rs`) are functions of the records, recomputed when asked; `Hierarchy::is_nominal_subtype` walks a superclass chain or the interfaces. The checker memoizes the member lookup per type and name (`member_owners`), so a chain of depth *d* costs *d* probes once per name (D6). A subtype test happens only when two different class or interface types meet, and costs the depth of the chain; the depth shapes of group 10 say whether the display of D16 is needed in the checker too.
- **Group 3, a member found in a supertype is used on a share of the receiver.** D6's "the receiver upcast to that supertype" is a consumed receiver (a share of a place) under an `Upcast` coercion, not a re-typed place: MIR has no projection that changes a class's type. An inherited property's read costs a count pair until stage 5 removes counts; the subclass's own properties, which D24's `dispatch_subclass_reads` measures, cost nothing more.
- **Group 3, `Upcast` lowers to `Rvalue::Subtype`, or to a use** where the two types lower alike (an interface to a super-interface or to `Any`, both `Any` in MIR). No `Rvalue::Upcast` is added: `Subtype` is already the copy of an operand to a type it converts to without a change of representation, which every later stage handles.
- **Group 3, an override's result may be narrower only between objects.** Until conventions (D11, group 9), a covariant result must be a class or interface type for a class, interface or `Any` result: its value is then the same word. A scalar result for an `Any` is `E4046`.
- **Group 3, an override without a written visibility takes the overridden member's,** as in Kotlin: `override fun onCleared()` under `protected open fun onCleared()` stays protected (the scenario "A protected hook" relies on it).
- **Group 3, `protected` is checked by the class around the access only:** a member is visible in the bodies of its class and of its subclasses. D5's further rule, that the receiver's type is the class where the access is written or a subtype of it, is not checked yet.
- **Group 3, `super` before a property** is `this` as the superclass, as the one interface a class without a superclass lists, or as the type `super<T>` names; before a call it is resolved by the member, as D5 says. Its receivers are recorded in the body (`BodyBuilder::super_receivers`) for group 4, which calls their members directly.
- **Group 3, `prism abi` binds no import**, as it never did: a supertype of another file prints unqualified (`ViewModel()`), and the scenario "The printed entry of a subclass" is tested on the printed text.
- **Group 3, until group 9 type parameters on an interface are `E4044`** ("not supported yet"), and the scenarios that write them check that error.
- **Group 3, until group 4 a file with a supertype or an interface checks and is not compiled** (`E6001`, "the hierarchy of 'Name'"), and `Callee::Virtual` and `Callee::Interface` are added with the calls that build them (task 4.2).
- **Group 4, one dispatched callee.** `Callee::Dispatched(Dispatch { member, kind, position })`, with `DispatchKind::Virtual { class }` or `Interface { interface }`, in the typed tree and in MIR, instead of two variants: every stage that only needs "a call of this member" treats the two alike, and the dumps print `call virtual <path>` and `call interface <path>` (`[position]` in MIR).
- **Group 4, ids hash names.** A class's or an interface's id is the first eight bytes of a hash of `type id`, its module and its name (`crates/prism-codegen/src/tables.rs`), not of its type fingerprint: an interface type's fingerprint is the word's, which names nothing. A unit's artifact lists each id its code and tables hold with its type's qualified name (`UnitArtifact::type_claims`), and the linker claims them in the runtime's registry (`type_registry::claim`) before it defines the unit, failing with both names for a collision.
- **Group 4, every class that is not abstract has tables**, so that group 6's tests can read any class's display; `prism dump-layout` prints them only for a class in a hierarchy (open, or with a supertype), so the layouts of the classes of `classes` print as before. Positions 0 to 2 of a class that overrides none of `Any`'s members are empty until group 6 fills them with the library's defaults; nothing calls them before, since a typed call of `toString()` on such a class is the call of `Any`'s member.
- **Group 4, `open` and `override` stored properties get accessors.** Before a file is checked, such a property with default accessors is given `get() = field` and `set(value) { field = value }`, and a constructor property with an inheritance modifier becomes a plain parameter and the first member property, initialized from it (`checker/overridable_properties.rs`). Their reads and writes are then calls of accessors that a table can hold. The ABI is extracted from the text as written; an importer knows such a property from its modifiers (group 7).
- **Group 4, D9's rule 3 is not applied** (a call on a constructor's result in place stays virtual), and a member of an interface called on a class value is an interface call through the class value boxed to the interface, not a call through the class's table: correct, and 0.25 ns slower. Rule 4 makes the open members of a class private to its file direct, so the scenario "The three calls in a dump" declares its types `public` to show the dispatched calls.
- **Group 4, until group 5 a class with a superclass is not compiled** (`E6001`, "the subclass 'Name'"): its layout and its construction need group 5. Group 5 narrows this to a class with a superclass of another file, whose own part needs the base cell of group 7.
- **Group 5, an initializer takes the object last**: `S#init(parameters..., this)`, so that a default value's inputs and a `vararg` keep their positions among the parameters; the spec's "with the object and `4`" names the arguments, not their order.
- **Group 5, the allocating constructor of an open class allocates as its initializer's pass says**: zeroed when the pass needs it (or when the class has a superclass, whose construction may call an override that reads a property not yet written), not zeroed otherwise, as `object(Shape)` in the MIR scenario. A subclass's object is always zeroed, so a superclass's initializer, whose pass sees only its own class, is safe on it.
- **Group 5, a superclass argument that reads the object is not checked further** after `E4045`, so that the names it uses are not also reported as unresolved. A secondary constructor does not exist yet, so the superclass's constructor is its primary one, not chosen among several.
- **Group 5, `execution/a-hierarchy-holding-strings-and-objects` is written without its object expression and its `is` test** until groups 6 and 8, which restore the scenario's program.
- **Group 6, the inherited bodies are `internal` extensions of `Any` in the member file**: `Any.identityEquals` (`this === other`), `Any.identityHashCode` and `Any.defaultToString`, over the runtime's new `prism_rt_word_identity_hash` and `prism_rt_word_default_text`. The default text uses `hashCode()` as Kotlin's does, so a class that overrides `hashCode` alone prints its own hash. A class's default hash is the identity hash even when it overrides `equals` alone (bit 3 of the flags), as in Kotlin.
- **Group 6, a typed call of a member of `Any` on a class that declares no override in its chain stays the call of `Any`'s member** (a box and the runtime, which reaches an override below through the entries), not D15's virtual call at positions 0 to 2. It is correct, and only slower; a class that declares an override anywhere in its chain gets the member call of D9. `super.f()` that reaches `Any` calls the inherited body directly.
- **Group 6, `===` and `!==` are their own operators in the typed tree and MIR** (`BinaryOperator::Identical`, `NotIdentical`), so that `==` on a class value can call `equals` while `===` compares references; on words they call the runtime's new `prism_rt_word_identical`, which keeps `uniform-words`' rule that two boxes of one number are one value but never asks an override.
- **Group 6, `==` on a class value calls position 0 of the left object's table directly** where its equality entry is set, as D15 says; the runtime's word operations call the adapters (`crates/prism-codegen/src/adapters.rs`), whose symbols are `<unit>#adapter(equals)`, `(hashCode)` and `(toString)`. Whether an override can exist is decided per class (`TypeTable::may_override_equals`: open, abstract, or overriding); D9's rule 4 is not applied to it.
- **Group 6, a type fact narrows a read to the checked cast of D16**, an unbox that cannot fail there (one test and one share of the object), rather than to a re-typed place: MIR has no projection that changes a place's type to a subtype. Facts are recorded with the tested class's superclasses, so that two branches meet at the common superclass by intersection (D17's third point) with no hierarchy in `flow.rs`; the narrowed type is the most specific one, else the one tested last. The operand of a test is read at its declared type, so that a second test of a narrowed path still records its fact. The `smart-casts` generator was not extended.
- **Group 6, an interface stays itself where a test or a cast names it in MIR** (`is _2 main::Named`, printed without the word `interface`), and a cast to an interface unboxes into a temporary of the interface type, moved into the word-typed destination; the MIR validator accepts that move and an interface receiver of an interface call.
- **Group 6, the help for two unrelated facts** (`(x as Shape).area()`) and the help of an open property that is not narrowed are not written: the errors are the ones the scenarios name. `execution/tests-through-a-superclass-and-an-inherited-interface` needs a subclass of another file's class and waits for group 7.
- **Group 4, MIR prints an upcast as `subtype`**, the rvalue it is (D2's line above).
- **Group 7, the generator found seven bugs, fixed with fixtures** (commit "Fix super calls, interface text and narrowed types"): a member call among a `super` call's arguments was made direct too; a `super` call named the first supertype that declares the member rather than the implementation the named supertype inherits (`TypeChecker::super_implementer`); `super<T>` in an interface's default body was `E4046`; `super.toString()` beside interfaces was ambiguous; an interface value had no text form; two unrelated class facts narrowed to a superclass of the type tested last; and, in group 7's importers, a property a subclass may replace was read from another file as a field (`AbiProperty::is_overridable`: open, abstract, an override, without a body, or an interface's, is read and written through its accessors). The translation is one final class `Obj` holding a tag and every property as a `var`, rather than one final class per concrete class: the bodies and dispatchers need one receiver type. The suite runs 200 programs; on 2026-11-16 a debug build ran 57,846 programs in 360 s without a difference, a third of them in each of one, two and three files.
- **Group 7, an own part below another unit's class is laid out from 0, aligned to 8**, and reached at `object + [cell] + offset`, where the cell is the nearest superclass of another unit, `TypeTable::foreign_base`: a class of the unit under a class of the unit under another unit's class shares its superclass's cell, its static offsets counting the part of the unit's classes between. `ClassLayout` gains `base` (that superclass) and `size` (from the base), the linker computes each base down the hierarchy when the load is finalized, from the layouts of the load or of the running program, and defines the sized descriptors then rather than in `define_artifact`, patching their size. An object below another unit's class is always zeroed by the runtime, since its size is not a constant of the code.
- **Group 7, every open or abstract class of a file has `<class>#drop` and `#trace` with slots**, private ones included: the type table records no class's visibility, and the cost is two functions of a few instructions per open class. Their contract is their symbol's: what they do to an object is the class's layout, whose change restarts.
- **Group 7, the tables fingerprint does not hash conventions; `ClassLayout` lists the symbols that fill the tables**, and a reload that splits the slot of one of them (its contract, which covers its signature, changed) restarts naming each class whose tables hold it. A unit does not know the contract of a filler another unit compiles, so a convention changed by an edit of a base (a parameter's struct gaining a field) is seen where the split happens, and every class of the running program whose tables hold the symbol is named. A class whose layout also changed is named once, by the layout line.
- **Group 7, "A private property added to another unit's superclass"** is a `cache_tests.rs` test that the subclass's unit is reused after the edit and prints `8`; reuse is what makes its artifacts identical. The base cells' names are checked by `crates/prism-codegen/tests/hierarchy_link_tests.rs`, with the six orders of "Three levels in three units" and the link error for a superclass no unit lays out.
- **Group 7, the hot-reload scenario "An old object tested by new code" tests `x !is Int`** where it wrote `x !is String`: a `String` is not an object yet (`E4039`), until `strings-as-objects`.
- **Group 10, the shapes found four quadratic steps in the type checker, now linear**: the keys of `E4047`'s check were deduplicated by a search of a list, and `TypeTable::class_table` tested each member against the positions so far by a search (sets now); `overridden` and `declaring_types` scanned every member of each supertype for a key (one probe now, `member_with_key`); and `member_callee` ordered a type's whole table for each call (memoized per type, `TypeChecker::table_positions`). `wide-interfaces` grew x13.5 per x4 in `type` before. A class table is now computed once per class from its superclass's, kept in the type table (`TableCache`, emptied when a record changes): an inherited position keeps the superclass's implementation unless the class declares the member or that implementation is not a class's body, so a chain of depth `d` costs its `d^2 / 2` positions and no walk of the chain per position. `E4047`'s check is skipped for a class below a concrete superclass that lists no interface and declares no abstract member, which implements everything its superclass does. Cost: one map per class, cleared by every record write; the cache compares equal and clones empty, so it changes no table's identity.
- **Groups 8 and 9 were left by the session that applied groups 7 and 10**, for lack of room, and applied by a third session (below). Group 9 then left the change for `generic-classes`.
- **Group 8, an object expression is a class declaration the checker writes** (`checker/object_expressions.rs`): a private final `ClassDecl` named `<declaration>#object<i>` (nested in the class whose member, accessor or constructor encloses it, `Screen.listener#object0`, `Holder.init#object0`, so that its bodies see that class's private members as Kotlin's do; the index counts per enclosing name), with the expression's supertypes and members and one constructor parameter per capture. It is registered by `register_class_names` and `register_class_members` over a file of that one class where the expression is checked (its symbol defined in the module scope, `ScopeStack::define_in_module`, since no source names it), so that the expression's type has its members at once; its bodies are checked after the file's (`check_object_classes`), and its items follow the file's. The expression is the construction of the class, checked as any call, so a capture is a consumed argument: a class or interface value shared, a `Copy` value copied, anything else moved (an `E5001` on a later use, as an owning closure's). A second check of the same expression (an initializer inferred before its constructor is checked) constructs the class it declared, by its span. Cost: one walk of the expression's members, and a class as D18 says.
- **Group 8, captures are found by one walk of the members over the names they bind, and renamed.** Kotlin resolves a local of the enclosing function before any member of an implicit receiver, the object's own included (Kotlin 2.1: `val x = 1; object { val x = 2; fun g() = x }.g()` is `1`), so every free name the enclosing scope binds to a local is captured into a private `val` named `<name>@capture`, and its uses are renamed to it; `@` keeps it from every other receiver, so a lambda with a receiver in the object's body cannot take it. A free name that is no local, no member of the object or its supertypes and that a receiver in scope has captures that receiver into `this@outer<position>` (the object of a lambda's receiver, which borrows it, shared); in the object's bodies, `implicit_this_field` and `implicit_this_callee` try the captured receivers after every receiver in scope (`outer_receiver_member`), through as many objects as are nested. A name used only by the superclass's arguments is a plain constructor parameter. The written types of the constructor's parameters are names (`@type0`) that `lower_type` maps to the captured types, so a capture whose type the file cannot name still works. A capture of a reference, or of a value of a type parameter's type, is `E4044` (not supported yet); a captured `var` is `E4028` with the help of the `inheritance` scenario, a new `OwnershipReasonKind::ObjectExpression`, and its property is a `var` so that its writes report nothing more.
- **Group 8, D9's rule 4 asks of the file's object expressions before any body is checked.** A class an object expression extends is declared only when the expression is checked, after bodies that call the superclass's members may have been made direct: `record_object_superclasses` walks the file once, when it declares a private class that is open or abstract, and keeps rule 4 off for the superclass of each object expression and its ancestors (for every class of the file when such a superclass is named by a name of a class's scope). Cost: one walk of such a file before its bodies.
- **Group 8, SAM conversion writes an `ObjectExpr`** with one member, the abstract function, overriding it with the lambda's body (a function returning `Unit` ignores the lambda's last value) and its parameters (`it` when the lambda has no header and the function one parameter); `Name(f)` captures the value into `function@capture`, an `escaping` parameter, and calls it. `Name { ... }` and `Name(...)` are intercepted where a class's name is constructed (`infer_construction`), a lambda against an expected interface in `check_expr_kind`, a nullable one included. A lambda where an interface that is not a `fun interface` is expected is `E4004` with the help of the scenario, its body not checked. A lambda among the arguments of an overloaded call is converted only once a candidate is chosen, as any argument checked against its parameter type.
- **Group 8, the dump prints a capture property as `capture <i> <source>: <type> <mode>`** (`ClassProperty::capture`), where the source is the captured local or receiver's name, the mode `shared` for an object, `copied` for a `Copy` value, `moved` otherwise.
- **Group 8, `{ object : Listener { ... } }` is a lambda whose body is an object expression** (`is_closure_with_arrow_ahead`): `object` followed by `:` right after a lambda's `{` was read as a parameter with a type. Kotlin reserves the word, so nothing it accepts is lost.
- **Group 9 leaves this change** (the owner, 2026-11-16): its requirements, scenarios, tasks and `E4048` are taken out, and what the third session found it needs is in "For `generic-classes`" below.
- **Group 8, the symbols of an object expression's members are a member's**, `main::main.make#object0.fire`, its class named with its module as every class's member is; the `code-generation` scenario names it so.


**Measured for this design.** A scratch Rust model of objects, descriptors, slots and the candidate tables, `measurements/dispatch.rs` in this directory, built with `rustc -C opt-level=3` without the vectorizer and run on the reference machine (M4 Pro) on 2026-11-15 while other agents built: load averages 4.0 to 4.3 and 72% to 74% idle for the run quoted, 8.4 at the end of the one recorded in `measurements/results.txt`, which agrees within 0.01 ns. Each figure is the best of 15 interleaved rounds of 102 million operations, on a thread in the user-interactive class. They are `rustc`'s code, not Cranelift's: the last task group measures the compiler (`dispatch_timing`). D24 has the tables.

## For `generic-classes`: generic interfaces, conventions and thunks

Group 9 of this change, moved out by the owner on 2026-11-16 to the one packet that brings generic classes. This section is for that packet's proposer to lift: D11 and D12 as this change decided them, then what the apply found they need in the code of the day. The requirements and scenarios that went with them (in `inheritance`: "Generic Interfaces Are Compiled Once" with "A comparator over numbers and over objects", "A Type Argument of an Interface Is an Object or a Scalar" with "A string as a type argument", and the generic scenario of "One Member May Implement Members of Several Supertypes"; in `code-generation`: "Functions Take Their Parameters in the Introducing Declaration's Form" with "A thunk between a class and a generic interface"; in `typed-tree`: "Overrides Take Their Parameters in the Overridden Member's Form" with "An override of a generic member"; in `mir`, a value of a type parameter's type in a body compiled once being `Any`) are in this change's history, as they stood before the commit "Move generic interfaces out of interfaces-and-inheritance". `E4048` (`TypeArgumentNotAnObject`) was never reported and is free.

### G1 (was D11). An override takes the convention of the member it overrides

The convention of a member is read from its introducing declaration: each parameter and the result is a raw scalar, an object pointer (a class type) or a word (a type parameter, an interface, `Any`, a nullable scalar). The receiver is the reference, which is also its word, in both kinds of table.

- An override's function has the introducer's convention whatever types it writes: `class Ascending : Comparator<Int> { override fun compare(a: Int, b: Int): Int }` takes two words, unboxes them on entry with the checked unbox, and returns a raw `Int` because `compare` declares `Int`. A narrower result (`override fun make(): Circle` over `make(): Shape`) is returned in the introducer's form. So there are no bridge methods (`generics.md` 3.3).
- A call through the overriding class's type uses the same convention: it boxes where the introducer has a word.
- **Two introducers with different conventions** (a superclass's `open fun compare(a: Int, b: Int)` and `Comparator<Int>`'s, or an inherited member that implements an interface's): the function has the first one's convention, the superclass's before interfaces in written order, and the class that joins them gets a **thunk** for each other one, `<class>.<member>#as(<interface>)`: a function with a slot that converts and calls the member, through the object's class table when the member has a position there and directly when it does not. A subclass that overrides the member inherits the thunk.

**Run-time cost.** A tag or untag per word parameter (0.01 to 0.18 ns, `generics.md`), a box per 64-bit one. A thunk is one more call. **Compile-time cost.** A comparison of two conventions per member with two introducers; a thunk is a function of a few instructions.

### G2 (was D12). Generic interfaces are compiled once

`interface Source<T> { fun next(): T; fun orElse(default: T): T = ... }`:

- A type parameter of an interface is invariant here (`out`, `in`: `generics-surface`). A type argument must have a word form (`uniform-words` D5: scalars, class and interface types, `Rc`, `Any`, and their nullables); a `String`, a list, a struct, an enum or a function type is `E4048` (`TypeArgumentNotAnObject`), which stage 3 retires.
- A member has one position and one body. In its signature a type-parameter position is a word; a call checks the arguments against the substituted types and inserts `CoercionKind::Box` for them and the checked `Unbox` for the result.
- In a default body, a value whose type is a type parameter is a word: `Type::Parameter` of a declaration compiled once is `Type::Any` from MIR on, shared like an interface value (D3), compared by the word's `==`, and never tested (`is T` stays `E4039`).
- **A type parameter of an overridable member** (`open fun <R> fold(...)`, a generic function of an interface) is a word by the same rule: the member has one body, no instance, and a call passes no type argument.
- **A call on a bound** (`<T : Comparable<T>>`, whose syntax is `generics-surface`'s): in a body compiled once the receiver is a word and the call is D9's interface call, immediates included; in an instance or an inline expansion the receiver's type is known and the call is direct or virtual.

This is the body form `generic-classes` needs for a property declared `T`; whichever packet lands second reuses it.

**Compile-time cost.** A constant per coercion; nothing per type argument in use.

### G3. What the apply found they need

From reading the code at the third session of the apply: (1) `lower_type` giving an interface its type arguments (`bind_type_name` returns `object_type(id)` without them, and its `Some(other) => other` arm drops the written ones), with their count checked and `E4048` for one without a word form; (2) an interface's type parameters in scope while its members are registered (`register_members_of` under `with_type_parameters`), kept in `InterfaceDef::parameters` (a field already) and read back from the ABI entry, and the `E4044` of `register_members_of` ("type parameters on an interface are not supported yet") removed; (3) supertype lists keeping their arguments: `ClassInfo::interfaces`, `ClassHierarchy::interfaces` and `InterfaceDef::supertypes` hold ids only, so `Ascending <= Comparator<Int>` needs the arguments recorded and substituted down the hierarchy (`is_assignable_in` compares only argument-free nominal types today); (4) a member call through `Comparator<Int>` checking its arguments against the signature with the receiver's arguments substituted, and keeping the declared word types in the call node, `Box` on each argument and the checked `Unbox` on the result (`method_call_on`); (5) D11's convention: an override of a member introduced with a type parameter registered with the introducer's types, its body unboxing the parameters into locals of the written types, so that a call through the class boxes as a call through the interface does (the member's `Extension` then needs its convention beside its written view, and an importer reads the convention from the introducer's entry); (6) in `tables.rs`, the conventions of a position's introducers compared and the thunks `<class>.<member>#as(<supertype>)` defined with slots; (7) the generator's one generic interface, and the fixtures of task 9.2. Object expressions and SAM conversion go through `register_class_members` and the checks of a class, so `object : Comparator<Int>` and a generic `fun interface` follow once 1 to 5 hold.

## Review

A fresh adversarial review on 2026-11-16 (the agent workflow's review step), after groups 1 to 8 and 10 had landed: about 150 `.prism` probes over the list of "What a reviewer should attack", probes under `--watch`, under injected errors with the error word on, Kotlin 2.1.10 run offline from the local Maven cache as the oracle for the fidelity questions, and the generator extended and run. Each fix has its own commit ("Fix ... in interfaces-and-inheritance") and fixture.

- **R1. An open or overriding stored property with one written accessor called a function that was never defined.** `override var n: Int = 3; set(value) { field = value + 1 }` got no default getter, because `overridable_properties.rs` gave accessors only to a property with neither written; its table position named `<class>.n`, which no unit defined, so a read through the superclass or from the superclass's initializer ended in `called a function that is not linked`. The missing accessor is now written beside the written one. *Cost:* none. Fixture `inheritance/stored-computed-and-constructor-overrides--a-written-setter-beside-the-default-getter`.
- **R2. The name of an open constructor property read the parameter in the class's initializers; Kotlin reads the property.** `open class Base(open val n: Int) { init { println(n) } }` under `class Derived(override val n: Int) : Base(5)` printed `5`; Kotlin 2.1 prints `0` (the subclass's getter, before its field is written): both compiled, with different output. The rewrite that makes such a property a plain parameter and a member property now also rewrites the uses of the name in the class's own initializers, `init` blocks and members as `this.n` (one walk of the class's members, `object_expressions::read_as_properties`), leaving the supertype's arguments and the parameters' defaults to the parameter, as Kotlin does. *Cost:* one walk of the members of a class with such a property. Fixture `...--a-constructor-property-read-in-initializers`, checked against Kotlin.
- **R3. Type facts did not end in loops and lambdas.** A read narrowed by an `is` fact was not recorded as a null fact's read is (`flow.narrowed`), so `if (y is Circle) { while (...) { n += y.r; y = Shape() } }` and a lambda assigning `y` were accepted, where the requirement says type facts follow every rule of null facts and Kotlin rejects them. The checked unbox of D16 kept it memory-safe (a class-cast error at run time); it is `E4040` now. *Cost:* one record per narrowed read. Fixtures `type-system/a-fact-ends-where-a-null-fact-would--a-loop-assigns`, `--a-lambda-assigns`, `--a-loop-tests-again`.
- **R4. An object expression nested in another's body captured the enclosing object to reach its captures, a cycle when stored there.** `object : Shape { val inner = object : Shape { override fun f() = a.f() } }` leaked both objects: `a` had been renamed `a@capture` in the outer object, which the inner one reached through `this@outer0`. A name `<x>@capture` of the innermost receiver's object is now captured again by value. *Cost:* none. Fixture `inheritance/capturing-a-model-and-a-number--an-object-made-in-an-object-s-initializer`.
- **R5. A member of an enclosing receiver named in an object expression's supertype arguments was unresolved** (one of the gaps the apply reported): `object : Base(size * 2)` in a member of `Screen`. Those arguments are checked in the constructor without `this`, so the name is read through the captured receiver there (`this@outer0.size`); the object's own members no longer hide the enclosing scope's names in its supertype arguments (`object : Base(n)` in a `Base` subclass's member reads the outer `n`, as Kotlin does); and a nested object's supertype arguments no longer count as the enclosing object's (its captures were not stored). *Cost:* none. Fixture `...--the-receiver-in-the-superclass-s-arguments`.
- **R6. A local borrowing an object was refused as a capture** (`E4044`, "a reference"), so a `fun interface` lambda in a composable could not use a `remember`ed class object. The object is shared, as a lambda's receiver already was; a borrowed state (a struct until stage 4) is still refused, with help to take a function type. The untested gap "a `fun interface` used as a UI handler" is the headless fixture `inheritance/three-ways-to-convert--a-ui-handler-with-remembered-objects`, with an interface's composable member. *Cost:* none.
- **R7. The help of a value moved into an object expression said "clone it where it moves"**, which cannot be written there; it says to clone it into a `val` before the object expression (`moves_into_object_expression`, `prism-borrowck`). Fixture `...--a-list-moved-into-the-object`.
- **R8. A member inherited from a supertype whose file is not imported was "unknown"** (`E4006`, "no field or extension function ... is declared"). It is `E4014` naming the supertype and its import, as "Members of a Type Require Importing Its Module" says of any member of an unimported type; the checker keeps the member names of a class known for its contents alone. The scenario "An inherited member needs its supertype's import" is added to that main requirement. *Cost:* one set of names per such class, read on error paths.
- **R9. Two help texts the deltas require were not written** (the apply listed them): the cast for two unrelated facts, `(x as Shape).area()`, and, for an open property that a test does not narrow, that a subclass may give it a getter. Both are written, from a side record of what a narrowed read lost (`narrowed_alternatives`) and from the accessor call. Fixtures `type-system/two-unrelated-facts--the-help-names-the-cast`, `a-final-and-an-open-property--the-help`.
- **R10. An open property of a lent type was `E4017` on its hidden backing field** (`this.items#field.clone()` as help). It is `E4044` at the property, saying it is not supported yet and to make it final; the scenario "An open property of a lent type" and the catalog row say so. After `strings-as-objects` a `String` property is no longer lent and needs nothing. The run-time error of an open property read early named `pet#field`; it names `pet`.
- **R11. Type arguments inferred from two classes joined at `Any`.** `listOf(Q(1), R(2))` and `pick(Q(3), R(4))` were a `List<Any>` and an `Any`, where D2 joins two classes at their nearest common superclass, as an `if` already did and Kotlin does: the inference joined its lower bounds without the hierarchy. `Unknowns::solve_in` and `partial_in` take it. *Cost:* the subtype walk of D2, only where two different class types meet. Fixture `type-system/the-join-of-two-branches--a-type-argument-inferred-from-two-classes`.
- **R12. `==` on an open class tested a left operand that is not nullable for null** before asking its descriptor's entry; two instructions fewer (D24's missed `dispatch_equals_open`, below).
- **Group 9 left the change** (the owner): an interface with type parameters is `E4044` with a requirement and a fixture, its implementing classes no longer also reported for their overrides (`E4046` cascaded before); "For `generic-classes`" above holds what the packet needs.

**Confirmed, not bugs.** Initialization: an override read by a superclass initializer, a stored lambda, `this` passed out, an inherited default method, an object expression made in a constructor, a superclass property initializer, across files, for `String`, list, class and number properties, gives Kotlin's zero or the `uninitialized property` error, never garbage; an override reading the superclass's own unwritten property is checked too. Layouts: private properties added, removed and reordered in another file's superclass under a reused subclass unit, three levels in three files, drop and trace of inherited strings and shares (no leak, no double release, cycles named). Tables and ids: twelve interfaces through a superclass of another file and through super-interfaces, a class of depth twelve (past the display), a member added to an interface of a file the caller does not import (the reachable entry rechecks it). Reloads: an override added and removed, a member made open, a default body gained, a supertype removed, a super-interface added, a `fun interface` lambda's body, a member moved between a superclass and an interface of another file: each restarts or swaps as D20 says. Dispatch: rule 4 against subclasses declared after the call, nested in classes, object expressions in lambdas, interface defaults, properties and `super` calls. Equality and `Any`: `==` with and without overrides, null on either side, through `Any` and interfaces, in lists, recursive and raising overrides, templates. Kotlin 2.1.10 agreed on a program of three-level construction order with side effects, `super` in a diamond of interfaces, resolution in an object expression (a local before a receiver's member, its own property), and `super` in an object expression. The two fixtures whose expectation the switch changed (`inheritance/an-override-reading-an-object-early--through-a-lambda-the-superclass-stores`, 102; `execution/a-listener-that-holds-its-holder--released-while-it-runs`, "leaves a cycle") hold the programs' own cycles: the first leaks the same object with no error raised at all (a lambda stored in the object it captures, whose cycle the report does not name: `shared-function-values`), and in the second an error at `fire`'s entry keeps the code that breaks the cycle from running.

**Found and left, with options.**
- *Narrowing to an interface loses the declared type's members.* `fun g(x: Shape) = if (x is Named) x.id() + x.area() else 0` is rejected (`area` of `Named`), as D17's "the type tested last" says; Kotlin accepts it (an intersection type). Options: (a) keep, with R9's help naming the cast; (b) look a member up in the declared type and the other facts after the narrowed type, which costs a lookup per failed member and makes a narrowed path several types for members only; (c) intersection types. Recommendation: (b), a change of what users write, for the orchestrator.
- *Overloads that differ by a `fun interface` and a function type.* `apply { it * 10 }` with `apply(a: Action)` and `apply(f: (Int) -> Int)` is `E4041`; Kotlin prefers the candidate that needs no SAM conversion. A rejection, not a different result; `ROADMAP.md`.
- *A running frame keeps a direct call that rule 4 made.* A reload that adds an override of a private class's member keeps the class's tables, so it swaps; a frame of old code that runs across it still calls the member directly on an object of the new subclass (the override is skipped, never another signature). Making D9's rule-4 decisions part of the tables fingerprint would restart instead; `ROADMAP.md`.

**The generator** (`hierarchy_programs.rs`) gained private properties that only lay objects out (an `Int` before every property, or a `String` and an `Any?` after the first), which move the own part of every subclass, often another unit's. Two runs of 300 s (seeds from 7,000,000 and 31,000,000, a debug build on a machine at load 20 to 30) checked 32,790 and 25,705 programs, a third in each of one, two and three files, without a difference. What it still cannot write: properties overridden with written accessors (R1's shape), open constructor properties read in initializers (R2's), `is` facts across loops (R3's), objects nested in objects (R4's) and imports that leave a supertype's file out (R8's); the fixtures of those fixes cover each.

**The three missed targets** (D24), judged in instructions, the machine being at load 20 to 30 throughout.
- `dispatch_equals_open` (+0.43 to +0.63 ns against 0.3): the path that compares two different objects of an open class is, over the baseline's compare and branch, the inverted compare, two dependent loads (the descriptor, its equality entry) and a test, about six instructions after R12 (eight before), roughly 1.5 cycles at full issue: 0.3 ns. The target sits at the design's own floor; the figure measured under load is the loop reloading both objects from their stack slots around the loads. The design is right (D15's two loads); the target should be 0.5 ns, or the entry test hoisted out of loops (an optimizer's work). `ROADMAP.md`.
- `dispatch_construction` (+3.3 to +3.7 ns against 2.5): two `#init` calls, each taking `this` with a count pair and releasing it, a zeroed allocation, and two levels of drop glue. Nothing cheap is left without a change of convention: an initializer borrowing `this` instead of owning it saves both count pairs (about 1.2 ns), and stage 5 removes counts anyway; D14's inline expansion within a file saves the calls. The target is reachable only with one of them; `ROADMAP.md` names both with the figure.
- `dispatch_objects` (+6.5 ns against 1.0): the object is a class (D18) and pays what a class with a class-typed constructor property pays, which a lambda's environment does not: the property's storage is checked (`Rc<Model>?`), its write shares the parameter and the constructor releases the parameter (a count pair and an out-of-line release that a move would save; `classes` does the same for every class property), the member's read tests the storage, and the call is an interface call. The target compares the wrong things: an object expression costs a class's construction, and should be measured against a final class holding the same capture (the existing `ROADMAP.md` lines on unchecked captures and on stage 5's counts cover the difference).

`compile_timing` (`PRISM_TIMING_SHAPES=hierarch,interface,overrides,object`, release, after the fixes, at loads of 17 % to 95 % of the cores) grew per x4 in instructions as the apply measured: `deep-hierarchies` x4.00 to x4.29, `wide-interfaces` x3.99 to x4.02, `many-overrides` x3.81 to x3.95, `interface-calls` x4.00 to x4.32, `object-expressions` x3.99 to x4.12, `hierarchy-depth` x3.44 (`lower`) and x2.00 per x2; `interface-calls`' `type` missed x4.6 in time once (x4.61, its instructions x4.32) and met it on a rerun (x4.54). The frame records (`app_frame_timing`, `PRISM_FRAME_RUNS=1`) were all met: frame instructions +0.0 % to +1.2 % of the recorded counts, allocations exact.

## Goals / Non-Goals

**Goals:**
- A Kotlin hierarchy (`: ViewModel()`, `: Exception(message)`, a repository interface, a listener object) compiles and behaves as in Kotlin.
- A call never reaches a function of another signature than the one the checker resolved, whatever is reloaded.
- No number in a dependent's code that a private member of another file can move.
- Costs stated and bounded: a virtual call, an interface call, a subtype test; and the compile time of a class linear in the tables it gets.
- Nothing built that `data-enum-sealed`, `generic-classes`, `stdlib-core` or stage 4 must redo.

**Non-Goals:**
- Sealed, data, enum and value classes, `object` and `companion object` declarations, Kotlin's `when` (`data-enum-sealed`); generic classes (`generic-classes`); interface bounds, variance and `where` (`generics-surface`); member extensions and `@DslMarker` (`member-extensions`); class delegation and local classes (never, `surface.md` §7).
- The exception classes, `ViewModel`, the collections and the port of the state library.
- Inline caches, devirtualization across files, removing counts.

## Decisions

### D1. Grammar: Kotlin's, through words that stay identifiers

```
[visibility] [fun] interface Name [<T, ...>] [: Supertype, ...] [{ members }]
[visibility] [open | abstract] class Name ... [: Supertype, ...] [{ members }]
supertype:   Name[<types>](arguments)  |  Name[<types>]        the form with arguments names the superclass
member:      [visibility | protected] [open | abstract | override | final]... (val | var | fun) ...
parameter:   [visibility | protected] [override] [open | final] (val | var) name: Type
expression:  super.name | super<Name>.name | object [: Supertype, ...] { members }
```

- `interface`, `open`, `abstract`, `override`, `final`, `protected` and `object` are words where a declaration, a member or a constructor parameter may start, as `class` is (`classes` D1); `fun interface` is `fun` followed by the word `interface`. `object` starts an expression only when followed by `:` or `{`. `super` is a word in the body of a class, an interface or an object expression when followed by `.` or `<`; a binding named `super` cannot be declared there (`E2001`).
- An interface member is a function or a property; a property takes no initializer and no backing field. `init`, constructors and nested declarations in an interface are `E2001`.
- Still rejected with `E2001`, each naming its packet: `sealed`, `data`, `enum class`, `value`, `inner`, `annotation`, `lateinit`, `inline`, `infix`, `suspend`; `object` and `companion object` declarations; type parameters on a class; `out` and `in` on an interface's type parameters; `by`; members with a receiver; a class in a function body; `this@Label`.

**Compile-time cost.** One comparison of an identifier's text where a declaration or a member starts.

Rejected: **reserving the words now** (`old-surface-removal`'s kind of change; all but `super`, `interface` and `object` are soft keywords in Kotlin too).

### D2. Types: a class value is still a pointer, an interface value is a word

- `Type::Interface { id, arguments }` is new in `prism_typed_tree::Type`. From MIR on it is `Type::Any`, as a class is `Rc<Struct>`: `TypedFile::with_lowered_classes` maps it, so layout, glue, the borrow checker and the compose transform see a word and gain no arm. Diagnostics and `prism dump-typed-tree` print the interface.
- **The subtype relation** is the checker's, over the hierarchy records of the file's type table (`ClassDef` gains its superclass, depth and the set of every interface it implements; an interface record its super-interfaces): a class is a subtype of each ancestor (one indexed comparison: the ancestor list at the ancestor's depth), of each interface in its set (one hash probe), and of `Any`; an interface of its super-interfaces and of `Any`. `TypeRelations::is_assignable_to` and `join` take the hierarchy as an argument. `join` of two classes is their nearest common ancestor, else `Any`; no join invents an interface.
- **Conversions are explicit nodes, never reinterpretations the backend guesses.** Subclass to superclass is `CoercionKind::Upcast`, which changes the type and no bit. Class to interface, and anything to `Any`, is the existing `CoercionKind::Box`, which for a reference is the reference. Interface or `Any` to class is a cast (D16).
- **The invariant everything rests on:** a value of class type `C` refers to an object whose descriptor was built for `C` or a subclass of `C`. It holds because objects are made only by constructors, upcasts keep the object, and every way down is checked (D16). A value of interface type promises nothing: `generics.md` 3.2 leaves the unbox to an interface unchecked, so an interface call checks (D9). A word entering a non-null interface position is checked for null where it enters, as for `Any`.

**Compile-time cost.** A subtype test is constant; the records are built once per class, linear in its supertypes.

Rejected:
- **An interface value as two words** (object and table, Rust's and Go's shape): no lookup at the call, but a `List<Listener>` element, an `Any` and a type parameter must be one word (D-009), so every conversion from them would need the lookup anyway, and every field of interface type would double.
- **Interface types through MIR.** About as many sites as `Any` has, for a type that behaves identically there.

### D3. Interface values are shared like class values; receivers stay owned

A place of interface type is never moved: a consuming use takes a share (`ExpressionKind::Share`, `Rvalue::Share` over a word, which retains behind the test for an immediate). So `E5001`, `E4017` and `E4037` do not name interface values, by the rule and the argument of `classes` D3 and D8: the translation of an interface value is an `Any` cloned at each use. `Any` itself keeps today's rule (moved, `.clone()`), because changing it changes when existing programs release.

A parameter or receiver of interface type is owned, as one of class type is (`classes` D5): `this` in a default method is a word the callee releases.

**Run-time cost.** A count pair per use, 0.57 ns, until stage 5. **Compile-time cost.** One node per share.

### D4. Supertypes

A class lists at most one class, written with its constructor arguments, and any number of interfaces, in any order. An interface lists interfaces. `E4045` (`InvalidSupertype`), at the supertype:

- a class that is not `open` or `abstract`; a second class; a class written without arguments or an interface written with them; a supertype repeated; a cycle;
- a supertype less visible than the declaration (Kotlin's "exposes its supertype"), so every supertype an export reaches has a full ABI entry (D19);
- an argument of the superclass's constructor that reads `this` or a member of the class: the object's own properties are not initialized yet;
- constructing an abstract class or an interface is `E4047` (D5).

The superclass's constructor is chosen by the arguments as any overloaded call (`overloads`); it must be visible, where `protected` counts (`E4007`).

**Compile-time cost.** Linear in the supertype list.

### D5. Overriding

Kotlin's rules, checked in Phase 2 against the supertypes' entries (the file's own declarations or the ABI):

- A member is final unless `open`, `abstract` or `override`; an `override` is open unless marked `final` or in a class that is not `open` or `abstract`. An interface's members are open; one without a body is abstract.
- A member that has the name and parameter types of an inherited member must be marked `override`; `override` on a member that overrides nothing, an override of a final member, a result type that is not a subtype of the overridden one, a `var` overridden by a `val`, a property overriding a function, a narrower visibility, `abstract` with a body or outside an abstract class or interface, and a private member marked `open` are `E4046` (`InvalidOverride`), with the overridden declaration as a related location.
- An override's parameter types are the overridden member's, with the supertype's type arguments substituted. Its written result type may be narrower (D11 says how it is returned).
- A class that is not abstract, and an object expression, must have one implementation of every member: an abstract member left unimplemented, and a member inherited with a body from two supertypes and not overridden, are `E4047` (`AbstractMemberNotImplemented`), at the class, naming each member and its supertype. A member a class inherits from its superclass implements an interface's member of the same signature, as in Kotlin.
- `protected` is visible in the bodies of its class and of the subclasses, lambdas and nested classes included, on a receiver whose type is the class where the access is written or a subtype of it; elsewhere `E4007`. Interface members are visible as the interface, or `private` with a body.
- `super.name` calls the implementation the class inherits: the superclass's, or the one interface that provides a body. With several, or to name an interface's default, `super<T>.name`. A `super` call of an abstract member, an ambiguous one, and `super<T>` naming something that is no direct supertype are `E4046`.
- A composable member may be open, abstract or an interface's: the composer and the change words are part of the member's convention, the call's group is the call site's, and the body's group is the implementation's own.

**Compile-time cost.** Per class: one memoized probe per `override` (D6), and one pass over the abstract members it inherits, which is a walk of the tables it gets (D10).

### D6. Member lookup walks the hierarchy once per class and name

`value.name` on a class or interface value resolves: a visible member of the type; then of its superclass chain, nearest first; then of its interfaces; then a member of `Any`; then a receiver function value; then an extension (`classes` D9 with the middle steps added). The answer for a pair (type, name) is memoized in the checker, so a chain of depth *d* costs *d* probes once, not per use.

A member found in a supertype is used on the receiver upcast to that supertype (D2), so "the properties of `Base`" are always read through `Base`'s own record, and a subclass's contents hold only its own stored properties (D13).

**Compile-time cost.** One hash probe per use; one walk per distinct (type, name).

Rejected: **a flattened member table per class**: a chain of depth *d* with *m* members a level would copy *d²m* entries to answer lookups that mostly never happen.

### D7. A class and an interface have a 64-bit id, a constant derived from its name

The id of a class or an interface is the first eight bytes of its nominal type fingerprint (module and name; type arguments are erased), read little-endian. It is a constant in every unit that mentions the type: in the display and the directory of a class's tables (D8) and in the code of a test or an interface call.

Two types of one program must not share an id, and none may be zero (the empty entry). The linker enforces it: an artifact lists the id and the fingerprint of each class it declares and of each type whose id its code or tables hold (`UnitArtifact::type_claims`), and `Linker::define_artifact` claims each in the runtime's registry (`type_registry::claim`). A second fingerprint for one id fails the link with a backend error naming both types and asking to rename one. The chance for a program of 100,000 types is 3 in 10 billion; when it happens it is a reproducible property of two names, reported before any code runs.

**Run-time cost.** None: a comparison with an immediate. **Compile-time cost.** None in the compiler; one map probe per claimed id per unit at link.

Rejected:
- **Dense ids from the registry, filled at link** (as value classes' tags are): every test and interface call loads the id from a cell (the dense variant measured 0.15 ns more than a direct call where the chosen one measures 0.00 without its tests), and a class's directory would have to be built by the linker.
- **The descriptor's address as the id**, as `is` uses today: a unit has its own descriptor of another unit's class, so a miss needs the out-of-line fingerprint comparison, and a subtype test would need the superclass's descriptor from another unit, a data dependency units do not have.
- **Comparing fingerprints**: four words per test.

### D8. Tables sit at fixed offsets around the class's descriptor

A class that is not abstract has one data object in its unit, `<unit>#type(<class>)`, laid out around the descriptor's address `D`, which is what object headers hold:

```
D - 16 * (j + 1)    directory entry j: (interface id, address of the class's table for it); id 0 when empty
D .. D + 120        the TypeDescriptor; its word at offset 56 is the directory word:
                    0 for a type without tables, else bit 7, a shift in bits 0 to 5, a mask from bit 8
D + 120             depth (32 bits), length of the class table (32 bits)
D + 128 .. D + 192  display: the ids of the class's ancestors from the root at [0] to the class at [depth], 0 beyond
D + 192 ..          the class table: one address of a function-table slot per position (D10)
                    then, for a class deeper than 7, the ids of its ancestors from depth 8
```

- **The class table holds slot addresses, not code**: relocations to `<symbol>#slot`, as a closure's descriptor has. A reloaded body is followed by every object, old or new, with no table rewritten.
- **The directory** has `mask + 1` entries, a power of two. Entry `(id >> shift) & mask` holds an interface or is empty, so a lookup is one probe. The unit that declares the class chooses the smallest size, and for it the first shift of 0, 4, …, 60, that puts the class's interfaces (all of them, inherited ones included) in distinct entries; a class without interfaces has one empty entry. Ids are hashes, so no arithmetic is needed to spread them.
- **An interface table** is `<unit>#table(<class> as <interface>)`: one slot address per member of the interface (D10).
- **The display** is Cohen's: a class at depth `k` is an ancestor of an object exactly when the object's display holds its id at `[k]`.
- `prism-object` gains the record (`ClassTables`, the offsets and the directory word's fields) and `OBJECT_LAYOUT_VERSION` 3; the descriptor's `methods` field becomes `directory`. The unit-only "matched against" descriptors of `classes` D19 go: nothing compares class descriptors any more.
- An abstract class and an interface have no descriptor and no table: no object is theirs.

**Why this shape (measured, D24).** With its branch predicted, a virtual call costs what a direct call costs wherever the table is, and an interface call's probe costs nothing either. What differs is the unpredicted megamorphic call, whose cost is the chain of dependent loads to the branch target: 5.9 ns with the table after the descriptor, 6.5 ns with it behind a pointer in the descriptor. Fixed offsets cost nothing and save a load on every such call and test (`is` of a class: 0.28 ns against 0.44).

**Run-time cost.** D24. Memory per class: 72 bytes, 8 per table position, 16 per directory entry (at most four times the interfaces, in practice one to two), 8 per interface member.

**Compile-time cost.** Linear in the table positions and interface members of the class; the directory search tries at most 16 shifts per size over a handful of ids.

Rejected, with the model's figures over a direct call (0.76 ns):
- **A searched list of (id, table)** per class: +0.00 to +0.06 ns for one interface, +0.77 for the fourth of four, +1.78 for the eighth of eight: 0.25 ns per entry passed. `ArrayList` will implement seven.
- **A dense index** (registry ids, a per-class array from the smallest to the largest id it implements): +0.15 ns, a cell load and two tests, and tables whose size depends on link order.
- **An inline cache per call site** in front of a search: +0.00 predicted and the best when unpredicted (4.9 ns), but 16 writable bytes and a slow path per call site, and two words that a second thread (isolates) could read torn. It can be added later in front of the probe, invisibly.
- **Tables behind the descriptor's pointer** (the word as `object-headers` reserved it): above.
- **Code addresses in the class table**: 0.00 ns faster predicted, one load shorter unpredicted, and every table of every loaded module to rewrite at each reload.
- **A fixed-size directory indexed without a mask**, colliding interfaces sent to a runtime search: one load shorter, but whether an interface call is fast would depend on a hash of two names.

### D9. Three kinds of call

| Call | When | Code |
|---|---|---|
| **direct** | the callee is known (below) | today's: the slot is a constant |
| **virtual** | an open member on a receiver of class type | `d = [object - 8]; slot = [d + 192 + 8 * position]; call [slot]` |
| **interface** | a member of an interface on a receiver of interface type | below |

An interface call on the word `w`, for the member at `position` of the interface with id `I`:

```
if w & 1: d = prism_rt_word_descriptor(w)        cold: an immediate's descriptor, from the registry
else:     d = [w - 8]
dw = [d + 56];  if dw == 0: fail
e  = d - 16 * (((I >> dw) & (dw >> 8)) + 1)
if [e] != I: fail
table = [e + 8];  slot = [table + 8 * position];  call [slot]
```

`fail` is a cold block that raises the failed cast `class cast: <found> cannot be cast to <interface>` (`prism_rt_class_cast_failed`, a panic today, raised with `error-returns`, `ClassCastException` with `exceptions-surface`). A virtual call has no test: D2's invariant. Both are calls of generated code under `error-returns`' convention. In the typed tree and MIR they are `Callee::Virtual { class, position, member }` and `Callee::Interface { interface, position, member }`, the member's declaration path kept for dumps, contracts and the compose transform.

A member of an interface called on a receiver of **class** type is a call of the class's member, direct or virtual: the directory is used only when the receiver's static type is an interface.

**Direct calls: what is known within a file.** Nothing is devirtualized across files: a call of an open member of another file's class is virtual even when that file has no override. Within a file a call is direct when:

1. the member is final (not `open`, `abstract` or an open `override`), or its class is final: the default, and what other files see in the ABI, so this holds across files too;
2. it is a `super` call;
3. the receiver's class is an object expression's or a constructor call's result used in place;
4. the receiver's class is private to the file and no class of the file overrides the member below it. A private class has no subclass elsewhere, so the file's classes are all of them.

**Compile-time cost.** Rules 1 to 3 read the declaration. Rule 4 is one set per file: each `override` inserts its (ancestor, member) pairs, a walk of its superclass chain, and a call probes once.

**Run-time cost.** D24: virtual +0.00 ns predicted; interface +0.25 ns, all of it the two tests a word needs (+0.00 without them).

Rejected: **devirtualizing by whole-program knowledge at link**: a file's code would depend on files it does not import.

### D10. Table positions follow from ABI entries, in a canonical order

**A member's key** is its name and the parameter types its introducing declaration writes, as an overload's symbol spells them (`area()`, `compare(T,T)`); a property's getter is `name`, its setter `name#set`.

**The class table** of `C` is: `equals(Any?)`, `hashCode()` and `toString()` at 0, 1 and 2; then the positions of its superclass's table; then the members `C` **introduces**, sorted by key. `C` introduces the open and abstract members it declares that override no member with a position already, and, when `C` is itself `open` or `abstract`, the members of its interfaces that have none. A final class introduces nothing: its members are called directly.

**An interface's table** lists every member of the interface that is not private, inherited ones included, each once, sorted by key.

Both are functions of the entries a dependent already has (D19), so **nothing about positions is resolved at link**. A private member has no position, so adding one moves nothing and rechecks nothing. Adding, removing or retyping an overridable member changes its file's ABI hash, so every unit that could hold a position of that table is regenerated; reordering members changes neither. A member whose type is not written (`classes` D14) has a key and a position, since its parameters are always written; other files cannot call or override it (`E4043`) and only copy its slot.

**Compile-time cost.** Each table is built once per class or interface per unit that needs it, from its parent's (memoized), linear in its length. A chain of depth *d* that adds a member per level has *d²/2* positions in all: inherent to tables with a prefix per ancestor, 2,080 words at depth 64.

Rejected:
- **Positions as cells filled at link**, as property offsets are. Offsets need it because private properties move them. Positions do not depend on anything private, and a cell would add a load to every virtual call.
- **Declaration order.** The ABI hash does not cover order (`classes` D17), so a reordered base would renumber under dependents that are not recompiled: a call into the wrong function.
- **One table per declaring interface** (a class's `List` table holding only what `List` adds): a call through `List` of a member `Collection` declares would need a second probe or a second position.

### D11 and D12. Moved to "For `generic-classes`"

Conventions of overrides (D11) and generic interfaces compiled once (D12) are not in this change (the owner, 2026-11-16): they are in the section "For `generic-classes`: generic interfaces, conventions and thunks" below, for the packet that brings generic classes. In this change every override has the convention of what it overrides because no introducer has a type parameter, and an interface with type parameters is `E4044`.

### D13. A subclass's object is its superclass's contents, then its own part

- The contents of a subclass are the superclass's contents followed by the stored properties the subclass declares, its **own part**, at the superclass's size rounded up to 8. The checker's record of a class holds its own properties only (D6).
- **Same unit:** the base is a constant.
- **Superclass of another unit:** the unit cannot know the superclass's size (private properties, `classes` D18). It declares one **base cell** per such superclass, `<unit>#base(<superclass>)`, 4 bytes, and reaches an own property at `object + [cell] + offset`. The descriptor's size is zero in the artifact; the artifact lists the descriptor with its own part's size (`UnitArtifact::sized_descriptors`), and `Linker::define_artifact` writes the sum, as it writes type-id tags. `ClassLayout` gains the superclass and the own part's size, its offsets become own-part offsets, and the linker resolves bases down each hierarchy before it fills cells.
- **Drop and trace.** A subclass's glue handles its own part and calls the superclass's for the rest, superclass first. In the same unit that is a direct call of glue. Across units, an `open` or `abstract` class that is not private has two functions with slots, `m::C#drop` and `m::C#trace`, which a subclass's glue calls through the function table, as glue calls hooks. Bit 0 of the flags (no cycle) is clear when the superclass is another unit's.
- An object of a class with a superclass other than `Any` is always allocated zeroed: the superclass's constructor may run any override before the own part is written.
- A class's layout fingerprint covers its own part and its superclass's id. A changed superclass layout is that class's own changed fingerprint: `classes` D20 restarts.

**Run-time cost.** One load from the unit's data per own-property access in a class with a foreign superclass (`class_timing` measured the same shape, the offset cell, at +0.01 ns). One call per level at destruction across units: bound 1 ns.

**Compile-time cost.** One cell per foreign superclass per unit; at link one lookup per class with a superclass.

Rejected: **the superclass's size as a constant, with its layout in the subclass's code key**: a private property added to `ViewModel` would regenerate every view model. **Own properties before the superclass's**: an upcast would move the pointer.

### D14. Construction: an initializer function per constructor that a subclass can call

A class that is `open` or `abstract` gets, for each constructor, an initializer `m::C#init` (`m::C(Int)#init` when overloaded): it takes `this` and the constructor's parameters and runs `classes` D12's steps 2 and 3 on an object that exists. `m::C` allocates and calls it. A final class keeps one function, and calls its superclass's initializer inline in its own steps:

1. the caller evaluates the arguments;
2. the most derived constructor allocates the object, zeroed, from **its** descriptor: `this` is an object of the constructed class from here on, so calls dispatch to its overrides, as in Kotlin;
3. the superclass's constructor arguments are evaluated (`this` not in scope, D4) and its initializer is called, which does the same for its own superclass first;
4. the class's constructor properties are stored, then its initializers and `init` blocks run in order.

**The early read.** A superclass initializer that calls an override, passes `this` or captures it lets code run before step 4 of the subclass. What it reads of the subclass is what `classes` D13 defines for any early read: zero, `false` or `null` where that is a value of the type, else the `uninitialized property` error, because every read of a checked property outside the proved ones keeps its check. `classes`' pass runs per class over its own properties, starting after the super call with nothing initialized; a read of an open property is a call and proves nothing. Captures of an object expression are written before step 3 (D18).

**Run-time cost.** One call per level of the hierarchy and a count pair for `this` per call (owned receivers, `classes` D5); the zero fill. `dispatch_timing` reports a subclass constructed and dropped.

**Compile-time cost.** One more function per constructor of an open or abstract class.

Rejected: **lowering each constructor's steps twice** (once allocating, once not) to save the call: doubles the code of every open class's initializers.

### D15. `equals`, `hashCode` and `toString` are members of every class

`Any` declares `open fun equals(other: Any?): Boolean`, `open fun hashCode(): Int` and `open fun toString(): String`. They hold positions 0 to 2 of every class table. A class overrides them as any member (`override fun toString() = ...`), calls `super.toString()`, and a member with one of their signatures and no `override` is `E4046` (it was `E4044`).

- **The defaults** are three functions of `Any`'s member module, with slots, that do not dispatch: identity, the identity hash and `<class>@<hash>`. They fill the positions of a class that overrides nothing, and are what `super` reaches at the root.
- **Typed calls** (`a.toString()`, `"$a"`, `a.hashCode()` on a class type) are ordinary member calls: direct when D9 knows the callee, else virtual, with the error word.
- **`==` on class values** is Kotlin's `a?.equals(b) ?: (b === null)`. Where no class of the operand's static type or below can override `equals` (D9's rules 1 and 4 applied to `equals`), it is the comparison of two words, as today. Otherwise the code loads the object's descriptor and its equality entry: null means no override in the object's class, and the words are compared; else it calls position 0. Operands must be related by subtyping, or one of them an interface or `Any`, which compares words (`uniform-words` D11).
- **Words.** The runtime's `prism_rt_word_equals`, `prism_rt_word_hash` and `prism_rt_word_to_string`, which `Any`-typed code, `println`, templates and the runtime itself call, reach an override through the descriptor's entries. A class whose table holds an override at position 0, 1 or 2 has the matching entry: the unit's **adapter**, glue with the entry's C signature that retains the receiver, loads the position from the object's own table and calls it. One trio per unit serves all its classes. A class with the equality adapter sets bit 2 of the flags, "the equality entry takes any word as its second argument", and `prism_rt_word_equals` then calls the left object's entry with the right word, whatever it is.
- A class without an override keeps null entries: the runtime's defaults, and no glue.

**What the entries cannot do.** Glue has no error word (`error-returns` D15): an error that escapes an override reached through an entry is fatal, as for `equals` operators run by glue today. Typed calls propagate. Making the three word operations raising entries is `exceptions-surface`'s, and changes no table.

**Run-time cost.** `==` on an open class without an override: two loads and a test over the comparison. Through an entry: the adapter's call and two count pairs. **Compile-time cost.** Three table positions per class; three small functions per unit that has an override.

Rejected:
- **Only the descriptor's entries, no table positions**: typed `a.toString()` would go through the runtime and lose its error; `super.toString()` would need a second mechanism.
- **An entry per class naming its override's slot**: glue per class instead of per unit, for the same call.
- **Calling `equals` on every `==`**: a virtual call and two count pairs where Kotlin's default is a comparison.

### D16. `is` and `as` test ids

`e is T`, `e as T` and `e as? T` accept an operand of class or interface type besides `Any`, and a class or interface as `T`. Where the operand's type is a subtype of `T` the test is constant and the cast a conversion (`uniform-words` R3). Otherwise:

| Target | Operand of class type | Operand that is a word |
|---|---|---|
| a class at depth `k` < 8 | `[[o - 8] + 128 + 8k] == id` | not 0, bit 0 clear, `[d + 56] != 0`, then the same |
| a class at depth 8 or more | `prism_rt_class_is(word, id, k)`, which reads the ancestors after the class table | the same call |
| an interface | D9's probe without the call: `[e] == I` | not 0, bit 0 clear (an immediate through the registry), then the probe |

A test of two classes neither of which is an ancestor of the other is accepted and constant `false`, as Kotlin only warns. A failed `as` is `class cast: <found> cannot be cast to <type>`, `<found>` being the name in the object's descriptor. A cast from a place of class or interface type shares the operand, as a cast of an `Any` place to a class does since `classes`.

In MIR these are `Rvalue::IsType`, `Unbox` and `UnboxOrNull` with class and interface targets; `prism_rt_word_is` and the descriptor comparison stay for `Rc<T>` and boxes.

**Run-time cost** (D24): a class test on a class value 0.02 ns over a field read, on a word 0.15 ns; an interface test 0.26 ns, hit or miss, for one interface or seven; a checked downcast then a read, 0.09 and 0.19 ns over the read.

**Compile-time cost.** A constant per test: the depth and the id are read from the hierarchy record.

Rejected: **walking superclass links** (a loop per test, and a pointer to another unit's descriptor); **a search of the interfaces** (D8's figures: 2.3 ns for a miss among eight).

### D17. `is` facts: what `smart-casts` needs, and gets

The record and the pass exist (`Fact::types`, `flow.rs`; `ExpressionKind::SmartCast`). This packet adds:

1. **Sources.** `p is T` gives `p` the type `T` when true, `p !is T` when false; `p as T` gives it to the code after it. A non-null `T` also gives `not_null`. `record_type_test` beside `record_null_test` (`checker/smart_casts.rs`).
2. **The narrowed type** of a path with declared type `D` is the one known type that is a subtype of all the others and of `D`; when none is (`x is Shape && x is Named`), the type tested last, and a member of the other needs a cast. Prism has no intersection types.
3. **Joins.** A type both sides have is kept; a type one side has and a supertype the other has meet as the supertype (the question `smart-casts` left open). One subtype test per pair; the lists are almost always one long.
4. **The node.** `SmartCast { place }` with an operand of the declared type and the narrowed type as its own. To a class or interface it is the same word, re-typed: no code. To a scalar from an `Any` it is the checked unbox, whose test the condition already passed: one lowering instead of two, for 0.01 ns. The validator accepts an operand whose type the node's type is a subtype of.
5. **Stable paths** gain the word "final": a `val` property that is `open`, an `override` that is open, or an interface's has a getter a subclass can replace and is not narrowed; the help says so. The ABI already records whether a property has default accessors; it now records whether it is open (D19).
6. **Loops.** An entry written by a test inside a loop holds what the test gives alone (`smart-casts` D7). An `is` test gives its type and, for a non-null type, `not_null`, in that one entry, so no per-piece depth is needed.
7. `when` branches written `is T ->` are Kotlin's `when`, with `data-enum-sealed`.

**Compile-time cost.** As for null facts: constant per test and per narrowed read.

### D18. An object expression is an anonymous final class that captures as an owning closure

`object : Listener { override fun onClick() { count.value += 1 } }` declares a final class in its file and constructs it:

- **Identity.** `<enclosing symbol>#object<i>`, as closures are `#closure<i>`; its members and its descriptor derive from it. Its type is the anonymous class, assignable to its supertypes; a local keeps it, so `val o = object { val x = 1 }; o.x` works. Leak reports print the symbol and the expression's location.
- **Captures.** Every local, parameter and enclosing `this` its bodies and initializers use is captured by the rules of a closure that owns its captures (`decide_captures`): a class or interface value by share, a `Copy` path of `val`s by copy, anything else by moving or copying the binding, and a captured `var` local is `E4028` until captured variables are cells (`inline-functions`). Each capture is a hidden `val` property, written right after allocation and before the superclass's initializer, so an override that the superclass's constructor calls sees it.
- **SAM conversion** is an object expression the compiler writes. `Listener { ... }`, and a lambda where a `fun interface` type is expected, become `object : Listener { override fun <the one abstract member>(...) = <the lambda's body> }`: no function value is built or stored, and the member has the interface's convention (D11), generic interfaces included. `Listener(f)` with a function value captures `f` and calls it. A `fun interface` with other than one abstract function is `E4044`.

**Run-time cost.** An allocation per evaluation, 2.6 ns, as for a closure that owns a capture. A SAM lambda that captures nothing could be allocated once; left for the count optimizer's stage, invisibly.

**Compile-time cost.** A class per object expression or converted lambda: its descriptor, its tables and its functions.

Rejected: **one adapter class per `fun interface` holding a function value**: a second call per use, a stored function value (which cannot be shared before `shared-function-values`), and no answer for a generic interface before function values have their uniform entry.

### D19. The ABI

- **A class's entry** gains: whether it is `open` or `abstract`; its supertypes as written, the superclass first, with type arguments; for each member that is not private, its modifiers (`open`, `abstract`, `override`, `final`) and `protected` among the visibilities; for each property, whether it is open.
- **An interface's entry**, `ExportedSymbol::Interface`: name, visibility, type parameters, whether it is a `fun interface`, its super-interfaces, and its members that are not private, each with whether it has a body. No body's text.
- **Phase 1 stays syntactic**: both are read from the declaration alone, `override` members included, whose types are the overridden member's and are filled in Phase 2 from the supertype's entry.
- **Supertypes a file reaches.** A file's ABI records, among its reachable definitions, the entry of every supertype its exported classes and interfaces have, transitively, each from its defining file's declarations: the mechanism structs have (`compilation-and-abi`, "Definitions of Reachable Types in the ABI"). The ABI hash covers them. So a changed signature in `ViewModel` changes the hash of every file that exports a subclass of it, and with it rechecks their users; a file that only uses an unrelated declaration of the base's file is rechecked only if it imports that file, as today.
- **The hash does not cover**: bodies, default bodies, initializers, private members, constructor arguments of the supertype call, the order of members or of anything but the supertype list.

**Compile-time cost.** Phase 1: linear in the members. Assembling reachable supertypes: linear in their number, from ABIs already loaded.

### D20. Hot reload: bodies are swapped, a changed table runs `main` again

A class's unit computes a **tables fingerprint** per class: the superclass's id, every table position with its member's key, the slot contract of its convention (`contract.rs`) and the symbol that fills it, the directory's interfaces with theirs, and the three entries. It is listed beside the layout fingerprint in the unit's artifact.

- **Swapped, the program keeps running:** the body of an override, a default method, an initializer, a thunk's target; a final member added, removed or changed (a changed signature gets a new slot, as any function); a class or an interface added or removed; an object expression's body.
- **`main` runs again**, by `classes` D20's mechanism and with its own line (`reload: the supertypes or overridable members of <class> changed; running main again`): a class whose tables fingerprint differs from the running program's. That is a supertype added or removed, an overridable member added, removed or retyped anywhere above the class, an override added or removed, a member opened or made final.

Why a restart: an object keeps the descriptor, and so the tables, it was made with (`object-headers` D10). Code compiled after the reload uses the new positions and conventions on every object of the class, since the class's fingerprint is nominal and no contract separates old objects from new code. A stale table is a call into the wrong function, so no object of the old tables may meet code of the new ones. An added override is the mild case (old objects would only keep the inherited body), and it restarts too, for one rule.

Ids do not change across a reload: they are names. A subtype test compiled before or after gives the same answer on an old object, and a hierarchy change that would make it differ restarts.

**Cost.** One comparison per class per reload. State is lost on such an edit.

Rejected:
- **Rewriting the tables of live modules** on reload (tables as writable data, a write per changed position in `ReloadWrites`): right for added overrides, but it does not help a changed position count or convention, and it needs every module's tables indexed by class. It can follow with `class-layout-reloads`.
- **A slot per class and position**, aliased to the inherited implementation until overridden: adding an override would then be a repoint, at the price of classes times positions slots and of re-aliasing every subclass when a base body is reloaded.

### D21. Sealed types and what else comes next

- **`data-enum-sealed`** gets: abstract classes (a sealed class is one); the supertype list in entries, from which a sealed type's file computes its subtypes, to be recorded in the sealed type's own entry; ids and the display for `is` branches; `equals`, `hashCode` and `toString` as positions 0 to 2, which a data class fills with generated functions and entries without an adapter; `E2001` naming `sealed` as the only thing to remove in the parser. Singletons (`object`, `data object`, `companion object`, enum entries) are that packet's: one object per declaration, made on first use.
- **`generic-classes`** gets G2's body form and G1's conventions ("For `generic-classes`" above); a generic class's tables do not mention type arguments.
- **`member-extensions`** (new, small): extension members of classes and interfaces (`RowScope`'s `Modifier.weight`) and `@DslMarker`, which `classes` assigned to this packet and which need nothing of dispatch but a second receiver in D10's keys.
- **`exceptions-surface`**: `Throwable` and its subclasses are ordinary open classes; a `catch` clause is D16's class test on the error word; the failed cast becomes `ClassCastException`.
- **`stdlib-core`**: the collection interfaces; tables for the descriptors of immediates and boxes (`Int : Comparable<Int>`), which D9's cold path already reads; `interface-tables` of `generics.md` is this packet's `wide-interfaces`.
- **Stage 4** ports the state library: `interface State<out T>`, `interface MutableState<T> : State<T>` and one class implementing it. `@Embedded` (`checker/embedded.rs`, 180 lines, `Adjustment::Embedded`, two `type-system` requirements) then has no client and is deleted with the structs it serves. Nothing else stood in for subtyping: the cursor and operator conventions resolve by name and keep doing so on interface members.
- **Interoperability.** A Rust type that implements a Prism interface defines the same record with `prism-object`; its ids come from the binding record's names.

### D22. Errors

New codes, the next free of the type checker's range (`E4044` is `classes`'; `error-returns` and `numeric-tower` take none there); the first task re-checks.

- `E4045` `InvalidSupertype`: D4's cases.
- `E4046` `InvalidOverride`: D5's cases of `override`, the modifiers and `super`, and a member that hides a member of `Any`.
- `E4047` `AbstractMemberNotImplemented`: a class or object expression without an implementation of a member, or with two inherited ones; constructing an abstract class or an interface.
- `E4048` `TypeArgumentNotAnObject` was for a type argument of a generic interface without a word form (G2); it left with group 9, was never reported, and is free.

Existing codes gain cases: `E4044` (an interface declaration that breaks a rule of its form; a `fun interface` without exactly one abstract function; it loses the member that hides one of `Any`); `E4007` (`protected`); `E4039` (it loses "the operand is not a word" for class and interface operands); `E4006` help for a property that is open; `E2001` (D1). No message uses the words owner, borrow, move or lifetime.

### D23. Costs in one place

| | Run time | Compile time |
|---|---|---|
| A call of a final member | as today | as today |
| A virtual call | two loads; +0.00 ns predicted, 5.9 ns unpredicted | a table position |
| An interface call | two tests, a probe, four loads; +0.25 ns predicted, 7.0 ns unpredicted | a position and an id |
| `is` or `as` to a class | 0.02 to 0.19 ns | a depth and an id |
| `is` or `as` to an interface | 0.26 ns | an id |
| `==` on a class that may override `equals` | two loads and a test, or a virtual call | none |
| An own property of a class with a foreign superclass | one more load | a cell per superclass per unit |
| A subclass constructed | a call and a count pair per level; zero fill | a function per constructor of an open class |
| A class declaration | 72 bytes, 8 per position, 16 per directory entry | linear in its tables |
| An object expression or SAM lambda | an allocation | a class |
| A reload that changes a table | the program runs again | a comparison per class |

### D24. Measurements

**The model** (`measurements/`, the conditions under "Context"). Nanoseconds per operation; calls are a loop over 1,024 objects of one class unless said, the callee reading a field.

| Call | One class | Four classes at random over 65,536 objects |
|---|---|---|
| direct, through a slot (today) | 0.76 | 0.76 |
| virtual, table after the descriptor (**chosen**) | 0.76 | 5.92 |
| virtual, table behind the descriptor's pointer | 0.77 | 6.51 |
| virtual, table of code addresses | 0.77 | |
| interface, hashed directory around the descriptor, a word's tests (**chosen**) | 1.02 | 6.98 |
| the same without the two tests | 0.76 | |
| interface, hashed directory behind the pointer | 0.82 | 7.57 |
| interface, searched list: one interface; fourth of four; eighth of eight | 0.83; 1.53; 2.54 | 5.32 |
| interface, dense index from a cell | 0.91 | 8.07 |
| interface, inline cache then search | 0.77 | 4.90 |

An unpredicted call costs its chain of dependent loads: about 0.55 ns per load. The searched list and the cache look good at random only because their comparisons resolve early and feed the predictor; the list pays 0.25 ns per entry everywhere else.

| Test (chosen layout) | ns | Over a field read (0.26) |
|---|---|---|
| `is` class, operand of class type | 0.28 | +0.02 |
| `is` class, operand a word | 0.41 | +0.15 |
| `as` class then a read: class operand; word | 0.35; 0.45 | +0.09; +0.19 |
| `is` interface, hit; miss; class of seven interfaces | 0.52; 0.52; 0.52 | +0.26 |
| `is` class, today's (own descriptor's address) | 0.29 | |
| `is` interface by search: one; hit at the eighth; miss among eight | 0.60; 2.53; 2.36 | |

**`crates/prism-cli/tests/dispatch_timing.rs`**, built like `class_timing.rs` (ignored, release, each program against a baseline, medians of 15 interleaved runs):

| Program | Reports | Target |
|---|---|---|
| a call of an open member, against a final one | the virtual call | at most 0.3 ns more |
| a call through an interface, against the final member | the interface call | at most 0.6 ns more |
| the same over four classes in a fixed shuffle | the unpredicted calls | reported |
| `is` and `as` to a subclass and to an interface, against a property read | D16 | at most 0.3 and 0.5 ns |
| `==` on an open class without and with an override, against a final class | D15 | at most 0.3 ns without; reported with |
| an own property of a subclass of another file's class | the base cell | at most 0.4 ns over a final class's |
| a subclass of depth 2 constructed and dropped, against a final class | D13, D14 | at most 2.5 ns more |
| an object expression evaluated and called, against a lambda that owns a capture | D18 | at most 1.0 ns more |

**Measured on 2026-11-16** (release build, the reference machine, busy: load averages 13.9 to 15.3 for the first run and 20 to 23 for the second, 0.4% idle; another project of the user's and other agents' builds were running, so every wall-clock figure here is an upper bound to retake on an idle machine). Medians of 15 interleaved runs, nanoseconds per iteration over the baseline:

| Program | First run | Second run | Target |
|---|---|---|---|
| `dispatch_virtual`: an open member, over a final one | +1.95 (an inherited property read in the override, fixed before the second run) | +0.24 | at most 0.3: met |
| `dispatch_interface`: an interface member, over a final one | +0.34 | +0.48 | at most 0.6: met |
| `dispatch_shuffled`: four classes in a fixed shuffle, over one | +8.69 | +6.17 | reported (the model: 5.92 over a direct call) |
| `dispatch_tests_class`: `is` to a subclass, over a property read | +0.27 | +0.16 | at most 0.3: met |
| `dispatch_tests_interface`: `is` to an interface, over a property read | +0.34 | +0.25 | at most 0.5: met |
| `dispatch_equals_open`: `==` on an open class without an override, over a final class | +0.63 | +0.43 | at most 0.3: **missed** in both runs |
| `dispatch_equals_override`: `==` through an override | +5.32 | +4.12 | reported |
| `dispatch_subclass_reads`: an own property below another file's class, over a final class's | +0.05 | +0.05 | at most 0.4: met |
| `dispatch_construction`: a subclass of depth 2 made and dropped, over a final class | +3.74 | +3.33 | at most 2.5: **missed** in both runs |
| `dispatch_objects`: an object expression capturing one object, made and called, over a lambda that owns the same capture | +6.52 (third run, below) | | at most 1.0: **missed** |

**Third run, 2026-11-16, after group 8** (release build, load averages 25.7 at the start and 22.4 at the end, the machine at 0 % idle): the earlier figures again within their spread (+0.25, +0.45, +6.18, +0.20, +0.25, +0.45, +4.14, +0.05, +3.34), and `dispatch_objects` +6.52 ns (124.1 ms against 58.9 ms for 10 million objects), against a target of 1.0: **missed**. The object's code is a class's: its constructor allocates, takes a share of the captured object for the field and releases the parameter it was given (a count pair and an out-of-line release a move would save), its member's read of the capture is a checked read (a null test: an object-typed property is stored checked, D13 of `classes`, though a capture is written before anything can read it) and releases the receiver it was given, and its drop releases the capture through the class's glue; the lambda's closure does none of this. Every one of those but the checked read is the count work stage 5 of the memory model removes; storing captures unchecked would save the test and is left for the reviewer, with the figure.

The two misses are reported with their figures and not loosened: `==` on an open class is two loads and a test over the comparison of two words, and the construction of a class of depth 2 is two initializer calls, each taking `this` with a count pair, a zeroed allocation and two levels of drop glue; whether the figures stay over their targets on an idle machine is for a quiet rerun to say, and the two decisions they could reopen are D14's initializer per level (against an inline expansion of the superclass's steps in a subclass of the same file) and D15's entry test.

`compile_timing` (`PRISM_TIMING_SHAPES=hierarch,interface,overrides,class,ui-calls,kept-callbacks`, load 16.8 at the start and 6.4 at the end) grew, per x4 in instructions on average: `deep-hierarchies` `type` x4.15, `mir` x4.03, `borrow` x4.01, `lower` x4.29, `clif` x4.00; `wide-interfaces` x4.00, x4.00, x3.99, x4.02, x4.01; `many-overrides` x3.81, x3.88, x3.91, x3.95, x3.88; `interface-calls` x4.32, x4.04, x4.01, x4.31, x4.00, all within x4.6. `hierarchy-depth` grew x3.43 per doubling in `lower` and x2.00 in `clif`; its `type`, `mir` and `borrow` take under 5 ms at depth 64 (4.0, 0.6 and 1.2 ms) and are not judged. In time, with other processes using 21% to 24% of the cores, `deep-hierarchies` `type` (x4.77) and `mir` (x4.61), `wide-interfaces` `mir` (x4.63), `interface-calls` `type` (x4.62) and `class-members` `lower` (x4.61, a shape of `classes`) were just over x4.6 while their instructions were x4.00 to x4.32: the working set, to be judged on an idle machine. `class-objects` (x4.14, x4.05, x4.02, x4.12, x4.00 in instructions), `class-members`, `ui-calls` and `kept-callbacks` did not move. `app_frame_timing` met all 29 of its decided targets (frame instructions within +1.07% of the records, every allocation record), the cold first frame undecided under load; `class_timing` met its targets but "an object constructed and dropped" (+1.55 ns against 1.5 at load 12.6, a final class whose code this change does not touch); `word_timing` met both (0.02 and 2.05 ns).

`object-expressions` (group 8: `n` object expressions capturing an object and a number, and `n` lambdas converted to a `fun interface`, each in a function of its own; release build, 2026-11-16, load averages 41.8 at the start and 27.7 at the end, other processes on 89 % of the cores) grew per x4 in instructions on average `type` x4.11, `mir` x4.01, `borrow` x4.01, `lower` x4.12, `clif` x4.00, and in time x4.32, x4.29, x4.19, x4.10, x4.17, all within x4.6; at 4,096 of each its `type` stage takes 439 ms, about 54 µs per object class registered, checked and itemized. `class-objects` (x4.15, x4.05, x4.04, x4.13, x4.00) and `interface-calls` (x4.31, x4.03, x4.01, x4.31, x4.00) did not move in instructions.

**`compile_timing.rs`** gains: `deep-hierarchies` (n chains of depth 8, each level overriding one member and adding one, each leaf constructed and called); `wide-interfaces` (an interface of n members, four classes implementing it, each member called once through the interface); `many-overrides` (one open class of 16 members, n subclasses overriding all of them); `interface-calls` (n interfaces of one member, n classes each implementing four, n calls); and, in the depth series, `hierarchy-depth` (one chain of depth 8 to 64). Each stage must grow at most x4.6 per x4; `hierarchy-depth` at most x2.5 per doubling in `type`, `mir` and `borrow`, and x4.4 in `lower`, where it emits D10's *d²/2* positions. `class-objects`, `class-members` and the frame benchmarks must not move: no existing program has a table.

## Risks / Trade-offs

- **[A wrong position is a call into the wrong function]** → positions are one function of entries (`TableShape`, in `prism-typed-tree`), used by the checker, the tables and the calls; `prism dump-layout` prints every table with the symbol at each position, snapshotted per scenario; a generator (`hierarchy_programs`) compares every program's output with its own translation into `when` over a tag.
- **[Old tables after a reload]** → D20's fingerprint covers positions, conventions and fillers; edit-sequence tests change each ingredient alone.
- **[Ids collide]** → claimed at link; a Rust test links two types forged to collide.
- **[An interface call on a word that is no object with tables]** → the two tests; a fixture reaches one through an unchecked conversion (an `Any` cast to a type parameter's interface argument).
- **[Errors in overrides reached through entries are fatal]** → stated in D15; `exceptions-surface` owns it.
- **[A restart on an added override]** → D20 names the follow-up.
- **[Generic interfaces before `generic-classes`]** → their group is last but one and can be applied after that packet instead.
- **[The packet is large]** → ten groups that each leave the suite green; groups 2 to 5 already run the study programs' hierarchy lines.

## What a reviewer should attack

1. **D10**: two units that compute different positions for one member: an inherited member overridden in a sub-interface, two overloads, a property and a function of one name, a member with an unwritten type, a class that becomes `open`. A base whose members are reordered or gain a private member under a dependent that is not recompiled.
2. **D11**: a call that passes a raw value where the callee reads a word, or the reverse: a class member reached through two interfaces, a covariant result, a thunk inherited by a subclass that overrides, a composable member.
3. **D14**: an early read that returns a value the type denies: an override run by the superclass's initializer that reads a subclass property through a lambda, through `this` passed to another object, through an inherited default method; an object expression's capture read before it is written.
4. **D20**: an edit that changes what a position means without changing the fingerprint (a parameter's struct type whose fields changed, a member moved between two supertypes, an interface's default body gained or lost); a subtype test whose answer differs between old and new code on an old object.
5. **D2's invariant**: a way to hold a value of class type `C` whose object is not a `C`: a cast that is treated as a conversion, a join, a smart cast kept past an assignment, an upcast of a nullable.
6. **D9**: rule 4 after an edit that adds a subclass in the same file; a direct call compiled into a closure that outlives the reload.
7. **D13**: a size, an own offset or a drop that depends on a superclass's private property without going through a cell, a sized descriptor or a slot; `Linker::prepare` when a base cell names a class that no loaded unit declares.
8. **D15**: `a == b` and `(a as Any) == (b as Any)` disagreeing; `hashCode` unequal for equal objects through one of the two paths; an adapter run on an object being destroyed.
9. **D7**: an id held by code or a table that no artifact claims.

## The decisions I am least sure of

1. **Ids as constants derived from names (D7).** They make tests and probes immediate and keep the linker out of the tables, but a program can, in principle, fail to link because two names hash alike.
2. **Tables around the descriptor (D8)**, with the reserved pointer word turned into the directory word. It is worth 0.5 ns only on unpredicted calls and 0.15 ns per class test; it costs a variable-size record and a descriptor address in the middle of its data object.
3. **A restart for every table change (D20)**, an added override included.
4. **Overrides of `Any`'s members reached through glue (D15)**: correct and cheap, but an exception in a user's `equals` under `Any`-typed code is fatal until the entries can raise.
5. **Generic interfaces here (D12)**, which makes this packet build the body form that `generic-classes` was to bring.
6. **The interface call's two tests (D9)**: 0.25 ns per call to pay for unchecked conversions that almost no program performs. Checking at each unchecked conversion instead would need every such conversion to know its target, which erasure removes.
7. **Zeroing every object of a class with a superclass (D13)**, where one pass over a same-file superclass could prove more.

## Migration Plan

Ten task groups, each one commit with the suite green; nothing existing changes meaning, so a group reverts alone in reverse order. Group 1 reconciles; 2 to 5 make a hierarchy of one file run (grammar, checking, tables and calls, construction); 6 adds `Any`'s members, tests and facts; 7 other files, the generator and reloads; 8 object expressions and SAM; 9 generic interfaces, conventions and thunks; 10 measurements and final checks. The guide (`docs/guide/prism-for-kotlin-developers.md`) gains inheritance and what is not there yet.

## Open Questions

None that changes what is built. For the orchestrator: whether D7, D8 and D20 get decision-log entries, and the order of group 9 and `generic-classes`.
