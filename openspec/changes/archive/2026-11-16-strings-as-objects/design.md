# Design: strings-as-objects

## Context

See `proposal.md` for the motivation. What exists, as read on `main` at `5c7681de` (2026-11-15); `explicit-file-imports` merged at `2e430ab2` while this was written, and where that matters (the library's paths, the fixture counts) the text says which commit it read:

- **The value.** A `String` is `PrismString` (`crates/prism-runtime/src/string.rs`): a pointer to UTF-8 text, a byte length, a count of Unicode scalar values and a capacity, 32 bytes, held in memory and passed by address. A capacity of 0 means static text. One binding owns the buffer; `clone()` copies it (`prism_rt_string_clone`).
- **The checker.** `Type::String` is `Clone` and not `Copy` (`TypeTable::is_copy`, `is_clone`). A consuming use of a string place is a move (`TypeChecker::consume`, `checker/ownership.rs`), so a second use is `E5001`, a string taken from a field, an element or a borrow is `E4017`, and a string moved while borrowed is `E5005`.
- **Classes** (merged in `4c92952e`, not archived) set the pattern this change extends: a consuming use of a place of class type is `ExpressionKind::Share { place }` and `Rvalue::Share(Place)`, a count taken in place; the 15 sites that ask `Type::is_class_value()` decide it. A class's `String` property keeps today's rules (`classes` D7): lent in place, `E4017` when taken, and guarded when it is a `var`.
- **The guard.** A `var` field whose type is not `Copy` is guarded (`TypeTable::is_guarded_field`): a borrow of it holds a run-time access and a write takes an exclusive one (`place_accesses`, `crates/prism-mir/src/build/access.rs`). Probed on the release binary: `show(h.name, h)`, where `show` assigns `h.name`, ends with `field accessed while borrowed`.
- **Text semantics.** `length` is the stored count of scalar values, `s[i]` is `prism_rt_string_character`, constant time on ASCII text and a scan from the start otherwise, and a `Char` is a 32-bit scalar value. `for (c in s)` is `E4002`. There is no `substring`, no `indexOf`, no ordering of strings.
- **Objects.** `prism-object` has the 16-byte header, the count word (one reference is 65536, bit 0 marks a static object that is never destroyed) and `TypeDescriptor`, whose hash and text entries have signatures since `uniform-words`; `OBJECT_LAYOUT_VERSION` is 2. A release is `prism_rt_object_release`; an object without a drop entry is freed at once with the size its descriptor gives. A `String` has no word form: it is not assignable to `Any`.
- **The toolkit.** `prism_ui_set_text` and `prism_ui_run_app` take the address of a `PrismString`; a node copies its text (`OwnedText`, `crates/prism-ui/src/node.rs`); a text handler is called with an owned `PrismString`; `prism_compose_dump` writes one. A composable's `String` parameter cannot be kept (`is_keepable`), and a string temporary given to a `&String` parameter is moved into the composition and always replaces the kept one: the compose transform marks a kept value that is not `Copy` as different (`Source::Different`), so the callee runs on every pass. Probed: `Label("n is ${n.value / 10}")` prints from `Label` on each recomposition, its text unchanged.

Constraints: [D-004](../../../docs/decision-log.md) (strings are immutable shared objects), [D-007](../../../docs/decision-log.md) (UTF-8 storage, Kotlin's UTF-16 semantics, an ASCII flag and an index for other text), [D-009](../../../docs/decision-log.md) (a string is an object and has a word form), [interop](../../../docs/design/interop.md) §2 and §9 (Rust borrows a string as `&str` when its bytes are valid UTF-8; entries from UTF-8, to UTF-8 and from UTF-16), [D-013](../../../docs/decision-log.md) (library functions live in small files that are imported), and gate 3's frame records.

The measurements are scratch models in Rust, kept in [`measurements/`](measurements): `index_model.rs`, `object_model.rs` and `create_model.rs`, each a standalone `rustc --edition 2021 -O` file, with their output in `results.txt`. Machine: the reference Mac mini (M4 Pro, macOS 27.0.1, rustc 1.99.0), on 2026-11-15. The machine was shared with other agents: load averages between 2.1 and 6.6 for the figures quoted, each the best of 7 or 9 runs; the second run of the index model met a build (load 18.8) in its last third and agrees with the first within 10% on every breadcrumb figure. Nothing was measured on Prism itself: no code of this change exists.

**Baseline update (numeric-tower, archived 2026-11-16).** `Int` is 32 bits and `Long` exists: the MODIFIED blocks of this packet that keep main's older text must be re-based on it at reconciliation. In `code-generation`, "Scalar Values Are Represented Natively" lists the six number types (`Int` 32 bits, `Char` still a 32-bit scalar value) and "Aggregates Are Passed by Address" passes `n: Int` as a 32-bit value; in `standard-library`, "Values Crossing an External Call" passes an `Int` as 32 bits and a `Long` as 64; in `type-system`, "Compound Assignment Typing" accepts `t op= v` whenever `t op v` has `t`'s type across the number types. A string's lengths are `Int`s capped at 2,147,483,647 bytes (`MAXIMUM_LENGTH` in `prism-runtime`'s `list.rs`), which D2's two 32-bit lengths match.

**Baseline update (interfaces-and-inheritance, archived 2026-11-16).** Its archive modified `type-system`'s "Type Tests Have Type Boolean", adding the scenario "Tests between classes and interfaces" (a test between classes and interfaces typechecks, and one between two unrelated classes is accepted as constant `false`); this packet's MODIFIED block of that requirement must keep it. A `String` property that is `open` or an `override` is `E4044` until strings are objects (`inheritance`, "An open property of a lent type", which uses a list): once a string is one word, such a property needs nothing, and the E4044 is no longer reported for it.
## Reconciliation (2026-11-16, `main` at `f1983cf7`)

Applied on `main` at `f1983cf7`, where `numeric-tower`, `classes` and `explicit-file-imports` are archived and `error-returns` is merged behind `PRISM_ERROR_RETURNS=1` (off by default) and not archived. `interfaces-and-inheritance` is being implemented beside this change (see "Interaction with interfaces-and-inheritance" below).

**Delta blocks re-based.** Each MODIFIED block was recopied from today's main text and the edits re-applied:

- `code-generation`, "Scalar Values Are Represented Natively": main's six number types (`Int` 32 bits) with only the `Char` changed to a UTF-16 unit; its second scenario, "Signatures over every number type", is kept. "Aggregates Are Passed by Address": `n` is the 32-bit `n` in both scenarios.
- `standard-library`, "Values Crossing an External Call": main's text ("each at its width"), with `String` and `String?` passed as their reference; the two scenarios' `Int`s are 32-bit.
- `type-system`, "Compound Assignment Typing": main's rule ("two numbers whose operator's result has the target's type") and its scenario "Compound assignment across number types" are kept; `+=` on a `String` takes any text form.
- `compose`, "The Group of a Call Keeps What the Call Is Given": main's "a kept value MUST NOT move while kept" restored.
- `loops`, "For Loops Over Ranges": main's "in a scope enclosing the body, which may shadow it" restored.
- **Added as MODIFIED** (requirements that landed since the packet was written and state the old string): `execution`, "Character Codes" (`c.code` is the UTF-16 unit, numeric-tower having already made `toChar()` keep 16 bits); `ownership`, "Consuming a Class Value Takes a Share" (its scenario "The same uses of a string are still moves", restated with its name kept as D23 says, now accepted); `classes`, "Properties of Single-Owner Types Are Lent" (a `String` property is shared out; its scenario "Taking a string out of an object" restated, accepted). This is task 1.3: `classes` is archived, so both are MODIFIED blocks rather than notes.
- `openspec validate strings-as-objects --strict` is clean with no INFO line.

**D22 settled: `numeric-tower` landed first.** Every entry is written with 32-bit `Int`s from the start (`i32` in Rust; there is no `crate::Int` alias, and none is added: numeric-tower's `entry_point_tests.rs` in `prism-codegen` checks every `extern "C"` width against the table, and the new entries join it by being in the runtime's sources). `length` is a 32-bit load. `Char.code` exists and `Char.isWhitespace()` uses it. `prism_rt_long_to_string` and `prism_rt_float_to_string` return references like the others; a template's `Long` parts already use the `Int` kind with a 64-bit word, and `Float` has its kind. `toLongOrNull` and `toFloatOrNull` are not added here: they are one line each over `to_int`'s parser at another width and wait for a use (ROADMAP line). The member file is `library/prism/core/primitives.prism`, and `explicit-file-imports`' line limit and `E6005` check apply to the twelve text files. `error-returns`: the three new run-time errors are raised as today's are with the switch off; the raising form is added where it is a line beside an existing pattern (`prism_rt_string_character_raising` exists), and what the switch-on mode does not cover is listed at the end of this change's work.

**The size limit.** A string holds at most 2,147,483,647 bytes (main's "Lists and Strings Hold at Most the Largest Int"); its UTF-16 length is then at most as large, since every unit takes at least one byte (a pair: two units in four bytes; a lone surrogate: one unit in three bytes). So the limit is stated in bytes and `length` is always an exact `Int`. Kotlin's limit is in units; a text of more than 2^31 - 1 bytes but fewer units (over 700 million CJK characters) is refused here and accepted by the JVM's 2-byte representation only up to its own array limit. Stated in the `strings` spec's requirement on the limit.

**Counted again (1.4).** `prism check` of today's `prism` on every case that expects `E5001`, `E4017`, `E5005`, `E5007`, `E4028` or `E4037` (199 cases) and every case whose `stderr.snap` holds `field accessed while borrowed` (44): a diagnostic is about a string when the type it names (`its type 'String'`, `has type 'String'`) is `String`, `String?` or a reference to one, or, when it names none, when the binding it names is declared with such a type. **97 cases**, listed in [`measurements/string-cases.txt`](measurements/string-cases.txt): 36 expecting `E5001`, 44 `E4017`, 5 `E5005`, 7 `E5007`, 3 `E4028`, 2 `E4037`; 58 in `ownership`, 20 in `references`, 4 in `type-system`, 3 in `collections`, 2 each in `vararg-parameters`, `generics`, `compose` and `compilation-and-abi`, 1 each in `patterns`, `execution`, `diagnostics` and `classes`. One of them, `ownership/moving-a-captured-variable-inside-a-closure--moved`, also has an `E4017` for a struct and keeps it. Against D23's 97: `E5001` and `E4017` give 80 against 78 (the two `classes` scenarios restated above, which D23 counted apart), `E5007` 7 against 8 and `E4037` 2 against 3, where the binding the message names is a parameter or a composable argument whose type the rule above cannot read (`references/a-model-s-var-field-shown-in-a-text` names `text`, a `var` string field shown in a `Text`: it is one of D13's and is settled in group 8). Of the 44 guard cases, 6 declare a `var` string field (`references/`: `the-same-shape-with-a-share-written-by-hand-still-conflicts`, `replacing-a-value-while-it-is-lent`, its `--field-borrowed-by-the-caller`, `a-mutable-receiver-past-a-guarded-field-holds-it-exclusively`, `a-share-replaced-while-its-contents-are-borrowed`, `iterating-a-field-while-replacing-it-through-an-alias--template-part`), as D23 said; group 5 reads which of them guard that field. The authoritative list is the set of cases that flip when groups 4, 5 and 8 run the suite: a case that flips and is not listed, or is listed and does not flip, is explained in the group's commit.

**Interaction with `interfaces-and-inheritance`** (its D15 and D16, read on 2026-11-16, not landed when group 1 was written). Its overrides of `toString`, `equals` and `hashCode` reach words through the descriptor's entries, by an adapter per unit "with the entry's C signature". This change fixes that signature for the text entry: `fn(value) -> reference`, a string the caller owns, so the adapter calls the override and returns the reference the override returned, with no conversion; a class's `toString()` result is one word in either change. `"$x"` of a class value calls the typed member (its D15) or the text entry, both giving a string object. Its `is`/`as` on words keep `prism_rt_word_is` and the descriptor comparison for `Rc<T>` and boxes; `String` joins those as a test of the runtime's one string descriptor, an arm beside theirs in `lower_is_type`, which a class target does not reach. Both changes take the next `OBJECT_LAYOUT_VERSION`: the second to land takes the number after the first's. Whichever lands second re-bases the other's text-entry adapter or string test; this change's report says which it did.

**What the apply changed (group 2).**

- **Flags.** `interfaces-and-inheritance` took bit 2 of the descriptor's flags (`EQUALS_TAKES_WORD_FLAG`) and bit 3 is `CLASS_FLAG`, so `VARIABLE_SIZE_FLAG` is bit 4 and `VALUE_FLAG` bit 5. The descriptor's `reserved` word is renamed `variable_kind` (`VARIABLE_KIND_STRING` is 1).
- **The runtime's static strings are writable statics.** A count taken on a static string writes its count word, so the empty string, `true`, `false`, `null` and the 128 ASCII strings hold their count word in a cell (a read-only static faulted on the first count); a literal's data object is declared writable for the same reason (group 3).
- **Four panic kinds** answer the open question: `StringRangeOutOfRange` (24), `IllegalArgument` (25, `repeat`), `NumberFormat` (26) and `NoSuchElement` (27, `first()` and `last()` of an empty string), each Kotlin's exception class when `error-returns` makes errors exceptions.
- **`toLongOrNull` and the like** wait (Reconciliation); `toDoubleOrNull` follows the JVM's `Double.valueOf` grammar (characters up to U+0020 around the text, `NaN`, `Infinity`, hexadecimal notation with a binary exponent, a `f`/`d` suffix), checked before Rust parses a decimal text, since Rust also accepts `inf` and `nan`.
- **`ignoreCase`** compares units by their one-unit case mappings, taken from Rust's full mappings when they give one unit of the Basic Multilingual Plane: this agrees with Java's `Character.toUpperCase(char)` except for the few characters whose simple mapping differs from a one-unit full mapping (some Greek letters with a iota subscript, whose full uppercase is two units); `ROADMAP.md` gets the line with the Unicode tables of `Char`.
- **The index walk** reads whole words while eight bytes remain and the last bytes one at a time, so it never reads past the text; the lead byte of the unit is then found by a byte loop of at most eight steps rather than a prefix sum.
- **Tests.** The runtime's string tests take the process's allocation lock (`test_lock`), since a string made in the pool by one test and freed while another runs the allocation check is an invalid free to the check. Under Miri the generated lengths are cut to the boundaries (0 to 3, 8, 63 to 66, 70, 129): `MIRIFLAGS=-Zmiri-disable-isolation cargo +nightly miri test -p prism-runtime --lib string::`.

**What the apply changed (group 3).**

- **The library passes a `&String` to the toolkit**: `prism_ui_set_text` and `prism_ui_run_app` take the address of a place that holds the reference, as their declarations in `/prism/compose/ui` say, not the reference; every external taking a `&String` reads it the same way (D17's one rule).
- **`entries.rs`** joins D17's table: the entry points generated code calls, apart from the files that implement them.
- **A template formats its scalars on the stack** (up to 16 parts; more use the heap) and an `Int`'s text is formatted on the stack too, so a template or a `toString()` makes one allocation of the runtime's, the string, and none of Rust's; a number of one digit gives one of the 128 static ASCII strings. The frame-statistics test of a handler that makes a thousand strings went from 2,999 allocations to 1,999 (the number's text formatted into a Rust string, then copied, was two).
- **A text node caches its text's address**: measurement and drawing read the node's text many times a frame, and reading it through the string's words each time cost 30,000 instructions of the 1,000-item toggle frame; the cache brought it back to +0.9 % of its record.
- **Strings made by the runtime are named in leak reports** (`String, made by the runtime: 1`), where they would have read `created by foreign code`.
- **Under `error-returns`, a class object that owns storage is allocated zeroed.** An error raised between a constructor's allocation and its last initialization releases the object, whose drop glue reads every property; a string property is a nullable pointer now, whose fresh bytes are not `null`. The tag byte of the old 40-byte `String?` hid this by testing for 1, which fresh bytes never are (the injected error at entry 4 of `code-generation/a-property-with-a-written-getter-is-a-call--properties-of-another-unit-s-class` read freed memory). Cost: a clear of the object's contents in that mode only.
- **"An owning closure allocates once"** (code-generation) is restated with two captures, a string and an `Int`: a string alone is one word, which an environment holds inline, with no allocation.
- **The `String` descriptor's fingerprint** is a constant (`prism::String`): there is one descriptor per process, matched by address.

**What the apply changed (group 4).**

- **The sites of `is_class_value()`** (4.1): `Type::is_shared_value()` (a class value, `String` or `String?`) answers in `consume`, `copy`, `pass_receiver`, `copy_out` and `check_move_source` (`checker/ownership.rs`), in `decide_owned` (`captures.rs`, a whole `val` binding of a string shared whoever owns it: an enclosing closure or a default value's caller) and at the two shares `validate.rs` checks; a capture path of `val` steps ending at a string is shared where the closure is built (`decide_unshared`, and `PathEntry::refusal` no longer calls a string path `NotCopy`), and MIR builds it with one `share` statement (`take_share`). `prepare_kept` (kept closures) excludes string paths from the copy it makes of `Copy` paths until group 8; `durability.rs` and `infer_binary_op`'s and `infer_cast`'s word sites keep `is_class_value()` until groups 7 and 8.
- **A reference used as a reference is still captured as one.** `fun f(r: &String): () -> Int = { greet(r) }` stays `E5007`: the closure needs `&String`, and capturing `*r` by share would need the closure to lend its own share where `r` is used, which no capture mode does for classes either. A string read through `r` (`r.length`) is shared, as D10 says. So 5 of the 7 `E5007` cases of the count stay rejected (`references/an-escaping-closure-capturing-a-reference--*`, `escaping-closure-labels`, `escaping-through-an-escaping-parameter--reference`, `collections/storing-a-borrowing-closure-rejected`, `vararg-parameters/closures-as-elements--borrowed-capture-rejected`), and the `E4037` cases wait for group 8.
- **The flips** (4.4): 88 cases flipped, 86 of the 97 counted plus `ownership/a-non-copy-field-takes-the-whole-binding` (restated in the delta with a `List<Int>` field, and still `E5001`) and `references/an-escaping-closure-copying-through-a-reference--not-copy`; each got `// expect: ok`, `// run: 0`, a `main` and its output, and its `stderr.snap` went. The counted cases that did not flip are the five `E5007` above, the two `E4037` and three `references` cases about composables (group 8), and `ownership/moving-a-captured-variable-inside-a-closure--moved`, which keeps its error for its struct.
- **Coverage of the move analysis is kept.** Most flipped cases used `String` as the convenient value that moves, to test a rule of the borrow checker (conditional moves, loops, use after move in every position, labels). Each such case got a sibling `<case>--a-list`, the same program over `List<Int>`, which still expects the error: 78 siblings. The two cases whose scenario is a rejection (`execution`, "A program that does not compile"; `ownership`, "A non-Copy field takes the whole binding") are restated in the delta over a list. The Rust tests of the borrow checker, the MIR lowering, the type checker and the diagnostics renderer that used `String` as the moved type use a struct `Buffer` of the same name length, declared at the end of the source's first line, so their expected columns and messages stand.
- **Dumps restated** (4.5): the 19 scenarios of `mir` and `typed-tree` whose THEN names a move or a drop flag of a string are restated over `List<Int>` as MODIFIED blocks, their fixtures with them; the other blessed dumps read `share` where a string place moved, a drop where it had none, and no drop flag, D23's two kinds of change.
- **"A closure's owned capture runs its hook with the closure"** (`execution`) is restated so that the closure lends `n` whole (`show(n)`): reading only `n.name` now shares the string, and `n` is dropped when `keep` returns.
- **The frame budget of `error-returns` holds in both modes.** A string is a scalar now, so the `moves-and-drops` shape (thousands of string locals, each dropped at its end after thousands of branches) put thousands of long-lived values in Cranelift variables and grew x17.9 per x4 in the lowering's instructions; with the budget the lowering keeps them in frame slots past 2^18 blocks times values, as under the error word, and the shape is x4.1. Bodies under the budget compile as before.
- **Borrow checker unit tests** of 4.2 are the fixtures `mir/a-string-used-twice` (no move, no drop flag, each binding dropped once, elaborated) and the `--a-list` siblings, which run real source.

**What the apply changed (group 5).**

- **Where the share is made.** `lend_string_field` (`crates/prism-mir/src/build/access.rs`) rewrites a shared borrow whose place ends at a `var` string field, or at its payload (a class's checked `String` property), as `temporary = share field` and a borrow of the temporary; the temporary belongs to the scope `access_scope` gives, the one the access of a guarded field would have lived in (a statement, the block of the `val` it initializes, a loop iteration), and is dropped where that scope ends. Every shared borrow goes through `BodyBuilder::assign`, so the implicit borrows of arguments, receivers, operands, template parts and printed values all take it, and so does a written `&h.name`.
- **A body that returns a borrow lends the field's address.** A share in a temporary would not outlive the call, so `fun Team.captain(o: &String): &String = &lead` (and every borrow of such a body) borrows the field in place, as D11 says is memory-safe, and sees a later write. Without this, five cases of `references` became `E5008`.
- **Accesses past a string are those of a `Copy` value.** A write of a string through a guarded field (`b.items[0].title = "y"` while `a.items` is iterated) or a mutable borrow of one takes the access a `Copy` value takes there, not an exclusive access to the last guarded field: replacing a string frees nothing a borrow reaches (the case `references/writing-an-element-s-field-while-the-list-is-read` ended with `field accessed while borrowed` without this).
- **The order of a write.** MIR drops the old value of a place and then stores the new one, which it computed first; with no program code between them and no drop hook on a string, no program observes the order, so the `references` requirement says that rather than "store first".
- **Guard cases** (5.3): of the six counted, `iterating-a-field-while-replacing-it-through-an-alias--template-part` and `replacing-a-value-while-it-is-lent--field-borrowed-by-the-caller` now print Kotlin's answer; `a-mutable-receiver-past-a-guarded-field-holds-it-exclusively` is restated over a `List<Int>` property, since its point is the guard of `sub`; the others still panic for the list they guard. Two `E5004` cases about a borrow of a `var` string field are restated (`An optional borrow keeps the borrow` over a `List<Int>?` field) or accept the assignment (`Assigning a borrowed value`, its `u.name` part).
- **Class properties** (5.4): `class_programs` gains `keep_i(a, c, k)`, which takes `a.name` out, renames `c` (which may be `a`) and reads both; with `lend_i`, which already lent `name` while a callee renamed it, the two forms agreed on 6,584 programs in a 150-second run at load 25.
- **`string-fields`** (5.5): `n` `var` string fields read, lent and written in one body, x4.0 to x5.0 per x4 by stage at a load of 25, under every bound.

**What the apply changed (group 6).**

- **The lexer's errors carry their help in their message.** An error token has a message and no help, so `E2001` for `'🚀'` says "a character literal holds one UTF-16 unit, and '🚀' takes two: write the string \"🚀\" instead", and for a lone surrogate escape "the escape '\uD83D' is a lone surrogate, which a string literal cannot hold: write '\uD83D'.toString() for a string of that one unit". A pair of escapes is joined only when the low one follows the high one directly, in one literal or one text run of a template.
- **`compareTo` takes `other: &String`**, Kotlin's `compareTo(other: String)` without a count pair per comparison; a `String` argument is lent to it. `hashCode()` and `toString()` are members beside it in `/prism/core/primitives`, over `prism_rt_string_compare` and `prism_rt_string_hash`, which read the places their `&String` parameters name.
- **`a + b` with a `String` on the left and anything else on the right** is built by the type checker as the two-part template `"$a$b"` (each operand's text form, by the rule of template parts), so a `toString()` of a struct, a nullable's `E4026` and the runtime's formatting of scalars are the template's; `String + String` stays the concatenation. `s += x` for `x` not a `String` keeps its `CompoundAssign` statement with the value's text form, which MIR lowers as the template of the target's borrow and the value; the typed tree's validator accepts that value.
- **A string loop** holds a share of a place (or the temporary) in a hidden local of the `for` statement's scope, and reads `builtin length` once and `builtin get` per unit, so a body that assigns the variable goes on over the string it started with.
- **Scenarios restated**: `operators`, "Operand types the built-in operator rejects", declares `Bool.compareTo` where it declared `String.compareTo`, which is `E4010` now (the case `strings/an-extension-named-as-a-member`); `type-system`, "Ordering comparison needs Int, Double or Char", no longer lists two `String`s among the rejected operands, and its `--string` case is accepted.

**What the apply changed (group 7).**

- **A string's word is its reference, tested by the runtime's one descriptor.** `WordForm::String` in the backend; `is String` compares the header's descriptor with `prism_rt_string_descriptor`, which every literal names too. The descriptor's text entry returns another reference to the string, so `a.toString()` of a word holding one allocates nothing.
- **`===` on two strings is lowered as `==`** in the backend, the typed tree and MIR keeping the `Identical` operator; on words the runtime's identity test already treated an object without `CLASS_FLAG` by its equality entry, so a word holding a string needed no change there.
- **`.clone()` removed** from `examples/run/main.prism` (`ok.label`), `examples/apps/todo/screen.prism` (`draft.value`) and `examples/demo/models/models.prism` (`name = newName`, a `&String` assigned to a field shares it); the two in `/prism/compose/runtime/state` clone a `T` and stay.

**What the apply changed (group 8).**

- **A skippable body gives the composer a share of its string parameter** (`Rvalue::Share` into a temporary moved into `keep`), a restart reads the kept string as another reference (`KeptParameter` retains it) and moves it into the call, and **a skipped body drops its parameters** before it jumps to its end: the body's own drops are past the skip, and a string is the first parameter a skippable body owns.
- **Kept closures share a whole `val` string binding**, and a closure environment owning strings is comparable (`is_comparable_environment`): its equality entry compares them with `prism_rt_string_equals`. Such an environment needs a drop, so it has no duplicate entry and is not built in the frame; the composer drops the new closure when the kept one is equal. `entries_of_closures` now expects `closure1#equals-environment`.
- **What the suite showed** (8.4): no count rose. Ten cases recompose less, each because a string argument or capture now compares equal, which is Kotlin's strong skipping: `compose/a-handler-owning-a-string-*`, `string-parameters-are-always-changed`, `a-changed-key-recomputes`, `remembered-value-survives-recomposition`, `execution/compose-s-overload-shapes--composables`; the dumps of `calls-of-one-composable-match-in-order` and `a-changed-key-recomputes` show a restart group with a `slot String`. Main-spec scenarios that stated the old counts or dumps are restated in this delta (`compose`: four requirements; `mir`, "Composable Calls Keep What They Pass"; `code-generation`, "Keepable Closures Compare and Duplicate Their Environments"); two that relied on a `String` parameter making a composable non-skippable now take a struct (`Title`, `Name`), and `remembered-value-survives-recomposition` gives each content another label so the body runs again.
- **The five composable cases of 1.4 flipped**: the two `E4037` cases, `a-model-s-var-field-shown-in-a-text` (now a headless run showing `Ada`), `a-local-used-after-a-composable-kept-it` and `a-composable-s-own-local-captured-by-a-composition-s-content-is-still-moved`. Each got a `main` and its output; the four whose rule still holds for other types got a `--a-list` sibling that keeps the error with a `List<Int>`, and their scenarios are restated in the `references` delta with both.

**What the apply changed (group 9).**

- **The externals are `crates/prism-runtime/src/string/library.rs`**, sixteen entries over `&String` places. The four that fail (`substring`, `repeat`, the number format of `toInt()`/`toDouble()`, `first()`/`last()` on an empty string, and the counts less than zero of `take`, `drop` and the paddings) take their caller's location (`@TrackCaller`) and have D9's shape of `error-unwinding`: an inner function gives a `Result` and holds nothing when it gives the error, which the entry raises as its last action, or the program ends with errors fatal.
- **Three error details the error object did not carry**: a range (`start..end` and the length, packed into its two words), a count less than zero (the count, and which of three texts), and the text of a number format, for which the error object holds another reference to the string, released by a drop entry that `ERROR_DESCRIPTOR` gained. The texts are Kotlin's where the spec did not fix one: `Requested character count -1 is less than zero.`, `Desired length -2 is less than zero.`, `Char sequence is empty.`.
- **`substring` is one function with a default `endIndex = length`**, not Kotlin's two overloads: a library extension annotated `@TrackCaller` that is overloaded is recorded without its signature (`declarations.rs`, "The library's annotated extensions are not overloaded"), so its calls would not pass their location. Every call form of Kotlin's two works.
- **`toIntOrNull` reads a `Long`**, 2^32 for a text that is no `Int`, so one call parses once; `toDoubleOrNull` asks `prism_rt_string_is_double` and then parses again, since no `Double` is free to mean "none".
- **`equals(other, ignoreCase = false)` of `starts_with`** gives `ignoreCase` a default, as Kotlin does: a file that imports it resolves `s.equals(t)` to it rather than to `Any.equals`, with the same result for two strings.
- **Library files import the member files they use** (`/prism/core/primitives` for `length` and `Char.toString()`, `/prism/core/conversions` for `Char.code` and `Long.toInt()`): the member files are inputs of workspace files only.
- **The import help needed nothing**: the library's index of names already names `/prism/text/trim` for `trim` (`strings/a-function-used-without-its-import`).
- **`string-members`** (9.4), release build, load average 17: 256, 1,024 and 4,096 calls take 9.0, 30.0 and 134.7 ms through all stages, borrow checking the largest (3.3, 11.4, 54.7 ms; x3.4 then x4.8 for x4.0 in instructions, within the harness's bound). The harness gives a program importing `/prism/text/` the ABIs of those files, as it does the toolkit's.

**What the apply measured (group 10).** `string_timing.rs` (release build, load average 10.6 falling to 5.8, other worktrees busy; each figure the median of 5 runs of a program doing the operation 20 million times, less the same program without it): sequential `s[i]` 1.3 ns on ASCII text (target 3), 10.2 to 13.3 ns on Latin, CJK and emoji text (target 20), for 2,000 and 200,000 units alike; random `s[i]` 0.1 ns on ASCII (the walk's own arithmetic dominates) and 12.7 to 25.2 ns on the others (target 45); a share of a string 0.76 ns against 0.78 ns for an object (target within 0.2 ns). Every target met. Reported without a target: a `for` loop over 64 units 103 ns, `substring` 13 ns, a two-part template 36 ns, `==` on one object 0.75 ns and on two equal 64-byte strings 2.5 ns, `Int.toString()` 12.8 ns. The programs are generated into a temporary directory rather than kept under `tests/benchmarks/`: sixteen indexing programs and their baselines differ only in a unit and a length.

## Goals / Non-Goals

**Goals:**
- A string that app code copies, stores and passes with no rule to learn, with Kotlin's meaning for every index.
- A layout that Rust can borrow, that the second half of stage 3 (collections) and the binding generator can build on without reopening it.
- No frame of the reference apps heavier than today's, by their records.
- Every rejected program about a string kept as an accepted one.

**Non-Goals:**
- Collections, maps, sets, primitive arrays, `StringBuilder`: the second half of stage 3.
- Removing counts (stage 5): every share of a string is counted, as every share of a class value is.
- Removing `&String`, `.clone()` or the judge (stage 7).
- The toolkit's signatures, and strings as keys of `remember` and `key` (stage 4).
- Grapheme clusters, normalization, locales: Kotlin's `String` has none of them.

## Decisions

### D1. A string is a reference to an immutable object, and stays `Type::String` in every layer

`Type::String` keeps its name in the type checker, the typed tree, the MIR and the backend. What changes is what it stands for: one word, the address of a string object's contents, never null; `String?` is the same word with 0 for `null`.

- **Type checker.** `Type::is_class_value()` becomes `Type::is_shared_value()`: a class type, `String`, or the nullable of either. `consume` builds `ExpressionKind::Share` for such a place (D10).
- **MIR.** `Rvalue::Share(Place)` accepts a place of type `String` or `String?` (`validate.rs` reports "which is no share" for anything else today). Nothing else is new: a string constant, a template and a concatenation are the rvalues they are today.
- **Backend.** `representation(Type::String)` is `Scalar(pointer)` and `is_pointer` answers true, so a string is passed and returned in a register, a `String?` is a nullable pointer (`Shape::NullPointer`), and `Shape::String` with `StringField` is deleted. Drop glue of a `String` is `prism_rt_object_release_at`, as for an `Rc`; a share is `retain_share`, three instructions.

**Compile-time cost.** Less than today: a string parameter or result no longer needs a stack slot and an address, and a struct holding strings is a quarter of the bytes to copy.

Rejected:
- **Lowering a string to `Rc` of an opaque runtime type from the MIR on**, as a class is lowered to the share of its contents. No new arm in the borrow checker, but every dump would print `Rc<String>` for a type the user wrote as `String`, a written `Rc<String>` would become a share of a share, and the operations that are about text (length, indexing, templates, literals) would have to recognise the wrapped form.
- **Two words (pointer and length) held inline**, Rust's and Go's shape. `length` without a load, but a string could not be a uniform word (D-009), a `String?` would need a tag again, and a copy would move twice the bytes.

### D2. The object: two 32-bit lengths, the bytes, then the index, in one allocation

```text
allocation, aligned to 16
  +0   count word            prism-object's; a literal's is the static word
  +8   descriptor            the runtime's `String` descriptor, one for every string
reference, +16
  +0   u32   bytes           byte length of the text; bit 31 set when the text holds a lone surrogate
  +4   u32   length          length in UTF-16 units
  +8   text                  `bytes` bytes of generalized UTF-8 (D8)
       padding               zero bytes up to a multiple of 4 from the reference
       crumbs                when the text is not ASCII and length > 64: (length - 1) / 64 entries of 32 bits (D4)
```

- **The text is ASCII exactly when `bytes == length`**, the two words compared whole: every scalar that is not ASCII takes more bytes than units, and the surrogate bit makes the words differ. So the ASCII flag of D-007 costs no bit and cannot disagree with the lengths.
- **Bit 31 of `bytes` is the "not valid UTF-8" flag** that `interop.md` asks for, inverted so that the common value is zero. It is exact: set if and only if the text holds a lone surrogate. `length` has no flag, so generated code reads it with one load.
- **A string holds at most 2,147,483,647 bytes.** A longer one is the run-time error `out of memory`, raised where it would be made. This is `numeric-tower`'s D9, taken here so that either order of landing gives it.
- **The allocation** is `24 + round_up(bytes, 4) + 4 * crumbs` bytes, which the pool rounds to its class: 32 bytes for a text of 1 to 8 bytes, 48 up to 24, 64 up to 40. Its size is a function of the two lengths, which is how it is freed (D19).
- **Nothing in the object changes after it is made**, the count word aside.

**Bytes.** Today a string costs 32 bytes in each holder plus a buffer of the text's length rounded to 16 for each owner, and a `clone()` is another buffer. After, 8 bytes in each holder and one object:

| Text | Today: owner, then each clone | After: object, then each holder |
|---|---|---|
| empty | 32, 32 | 0 (the runtime's static object), 8 |
| a literal of `n` bytes | 32 and `n` static, 32 | `round16(24 + n)` static, 8 |
| made at run time, 1 to 8 bytes (`"Item 123"`) | 48, 48 | 32, 8 |
| 9 to 16 bytes | 48, 48 | 48, 8 |
| 17 to 24 bytes | 64, 64 | 48, 8 |
| 100 bytes | 144, 144 | 128, 8 |

A row of the todo app holds its title twice, in the item and in the text node: 96 bytes today for a title of up to 8 bytes, 48 after, since the node shares the item's object (D18).

Rejected:
- **64-bit lengths.** 8 more bytes in every string for texts over 2 GiB that `Int` cannot index.
- **The surrogate flag in `length`, or a flags word.** A mask on the most frequent read, or 4 to 8 bytes more per string: a text of 5 to 8 bytes would move from the 32-byte class to the 48-byte one.
- **A terminating zero byte.** Rust's `&str` does not want it; C callers get a copy from the binding.
- **Bytes in a second allocation**, so that a substring could share its parent's bytes (Java before 7u6): a short substring keeps a long text alive, a leak nobody can see in a report.

**Compile-time cost.** None.

### D3. The UTF-16 length is counted when the string is made

Every creation path knows `length` before it allocates. A template, a concatenation and a `repeat` add the lengths of their parts. A `substring(start, end)` has `end - start`. Only a creation from foreign text (`from_utf8`, `from_utf16`, a literal at compile time) counts, in one pass that also answers "is it ASCII" and "does it hold a lone surrogate".

Measured (`create_model.rs`, into a ready block): the pass costs 0.08 ns per byte over the copy, 12 GB/s, in portable code that reads eight bytes at a time. A 16-byte text is made in 7.8 ns against 2.1 ns for the copy alone, a 100-byte one in 12.4 ns against 2.5, a 2,000-byte one in 183 ns against 21.

So `length` is constant time for every string, as in Kotlin, and reading it is one load with no test.

Rejected: **counting on demand**, as `surface.md` first sketched (the first operation that needs a position scans the string and keeps the length). Creation from foreign text is 5 to 10 ns cheaper for short strings. But the length would be a field written after creation, in an object whose header reserves a bit for sharing immutable objects between threads; and every read of `length` in generated code would be a load, a test and a cold call, where today it is a load.

**Compile-time cost.** A literal's lengths are counted once per distinct literal of a unit, linear in its text.

### D4. Text that is not ASCII carries breadcrumbs, written when the string is made

A position in ASCII text is its byte offset. In other text, unit `i` is found from the nearest breadcrumb before it: entry `k` (from 1) is the byte offset of the scalar that holds unit `64 * k`, with bit 31 set when that unit is the scalar's low surrogate (a pair straddles the boundary, so the scalar starts one unit earlier). From there the runtime walks forward at most 63 units, eight bytes at a time: a word's units are its lead bytes plus its four-byte leads, counted with two population counts, and the lead that holds the unit is found in its word by a prefix sum, with no loop. A block whose byte span equals its unit span is ASCII, and its position is an addition. Text of at most 64 units has no breadcrumb and is walked from its start.

The breadcrumbs are stored after the bytes and written by the creation path, so the string is immutable and the index cannot be stale, be lost by a reload, or be raced for. They cost 4 bytes per 64 units: 5.8% of Latin text, 2.2% of CJK text, 3.5% of emoji-heavy text, nothing for ASCII text and for text up to 64 units.

Measured (`index_model.rs`; nanoseconds per operation; text of 2,000 units unless said; the designs are checked against `encode_utf16` on every index, forward, random and backward):

| Text | Design | Sequential `s[i]` | Random `s[i]` | Sequential 8-unit `substring` | Random 16-unit `substring` |
|---|---|---|---|---|---|
| ASCII | any | 1.0 | 1.1 to 1.3 | 2.5 to 3.5 | 2.8 to 4.1 |
| Latin, 8% two-byte | scan from the start (today) | 318 | 315 | 679 | 657 |
| | **breadcrumbs every 64** | **7.7** | **21** | **15** | **39** |
| | breadcrumbs every 32 | 5.5 | 17 | 11 | 33 |
| | one-entry cursor | 3.2 to 6.5 | 98 to 175 | 8 to 18 | 139 to 150 |
| CJK | scan from the start | 1,878 | 1,918 | 3,721 | 3,777 |
| | **breadcrumbs every 64** | **13** | **27 to 28** | **26** | **51 to 53** |
| | breadcrumbs every 32 | 8.9 | 23 | 18 | 43 to 44 |
| | one-entry cursor | 4.2 to 6.3 | 203 to 293 | 15 to 19 | 251 to 276 |
| Emoji, two in three scalars | scan from the start | 863 | 850 | 1,667 | 1,720 |
| | **breadcrumbs every 64** | **11** | **35** | **21** | **54** |
| | breadcrumbs every 32 | 8.8 | 31 | 16 | 49 to 50 |
| | one-entry cursor | 4.9 to 5.2 | 157 to 324 | 13 to 15 | 182 to 470 |

A range is the spread between runs; the cursor's lower sequential figures come from an earlier walk that favoured single steps (`results.txt`, third block). At 200,000 units the breadcrumb rows do not move (Latin 7.8 and 24 ns, CJK 14 and 34, emoji 12 and 41), the cursor's random index takes 11,500 to 44,000 ns, and today's scan 45,000 to 215,000 ns. At 100 units, where there is one breadcrumb, sequential is 4.6 to 9.7 ns and random 16 to 25 ns. The `substring` columns are the two positions and the copy, without the allocation.

Writing them costs a second pass over text that is not ASCII and longer than 64 units: 0.11 to 0.18 ns per byte more than D3's count in the model (435 ns for 2,145 bytes of Latin text against 193 with the count alone), which a single pass doing both would bring near the count's cost. A template, a concatenation and a `substring` of such text pay it too.

Why breadcrumbs: they bound every index. A lexer that reads `source[pos]` forward and a binary search over a long text both stay within a small constant of ASCII, whatever the length. The cursor is two to three times faster going forward and unbounded otherwise: a random index costs the distance from the last one, and it is hidden state that one string evicts for another.

Rejected:
- **A one-entry cursor cache** (the last string, unit and byte offset). The table above; it also needs an answer for a string freed and another made at the same address, and for a reload, which breadcrumbs do not.
- **Breadcrumbs with a cursor in front.** Measured (`both64`): the cursor's sequential figures and the breadcrumbs' random ones, within 15%. It adds the cursor's state for 1 to 7 ns on sequential indexing of text that is not ASCII. It can be added later without touching the layout; a port whose hot loop needs it is what would bring it.
- **Breadcrumbs every 32 units.** 25 to 35% faster, for twice the index. Most long strings that are not ASCII are never indexed (a label, a document shown as it is), and all of them pay the bytes.
- **Breadcrumbs built on first use and kept beside the string** (Swift): no cost for strings never indexed. It needs a word in every such string or a side table keyed by address that destruction must clear, and it writes to an immutable object.
- **Storing UTF-16 when the text is not ASCII** (the JVM's compact strings): constant-time indexing with no index. Rejected by D-007: every such string would be transcoded at each Rust call, file and text layout.

**Compile-time cost.** Literals that are not ASCII and longer than 64 units get their breadcrumbs from the same function, at compile time.

### D5. No cached hash

`hashCode()` is computed on each call. Measured (`object_model.rs`, Kotlin's `31 * h + unit` over ASCII bytes, four bytes per step): 1.5 ns for 8 bytes, 2.2 ns for 16, 5.1 ns for 32, 13 ns for 64. A hash map lookup with a 16-byte key spends about as long comparing the key it finds (1.5 ns, D2's `==`).

A cache would be 4 bytes in every string, moving a quarter of the short ones to the next size class, and a field written after creation. Kotlin/Native does not cache it either, and vectorizes it. Would reverse it: a profile of the collections packet's maps with hashing above 10% of a lookup-heavy frame; the field then goes in `prism-object`'s next layout version, invisible to programs.

### D6. No short string lives in the word

Measured (`object_model.rs`): the text of an `Int` below 10,000 made, its length read and dropped costs 4.3 ns as an object and 3.5 ns packed into the word, of which 2.8 ns are the digits; so the inline form saves 0.8 ns per short string made at run time. It costs every other string a test before each length read and each count update: 1.12 ns against 0.76 ns for a length read and a count pair of a long string, a diamond in generated code where there is a load, and a spill to memory whenever a short string is lent to Rust as `&str`.

Short strings that matter in UI code are literals, which are static objects and allocate nothing. Would reverse it: an app whose frames allocate thousands of strings of seven bytes or fewer; bit 1 of the word (`WIDE_BIT`) stays reserved for it.

### D7. Literals are static objects of their unit; the runtime has a few of its own

A unit emits one data object per distinct literal text: the static count word (`STATIC_COUNT_WORD`), the address of the runtime's `String` descriptor (a relocation against `prism_rt_string_descriptor`, resolved like the runtime's function addresses in slot type records), the two lengths, the bytes and, for long text that is not ASCII, the breadcrumbs. Evaluating a literal is the object's address and a count taken in place, as for any owned reference; its holder releases it like any string. The static bit keeps it from being destroyed whatever its count: a count bug on a literal cannot free it. Text runs of a template stay raw bytes, as today.

The runtime holds static objects for the empty string, `true`, `false`, `null` and the 128 one-character ASCII strings (`Char.toString()` of an ASCII character allocates nothing). Every operation whose result is empty gives the runtime's empty string.

Under hot reload a literal of a retired module stays valid because retired modules stay mapped (`hot-reload`, "Old Code Stays Mapped"): a state that holds a literal's reference across a reload reads the old object.

**Compile-time cost.** One data object of `24 + n` bytes and one relocation per distinct literal of a unit, where today each evaluation writes four words to a stack slot. The `string-literals` shape measures a unit with `n` distinct literals.

Rejected:
- **Interning literals across units** in a runtime table: a lookup at link per literal, to make `"a" === "a"` an address test, which D14 does not need.
- **No count taken for a literal.** The holder's release would then be unbalanced; harmless while the static bit holds, but the count word would drift into its reserved sign bit after 2^46 evaluations, some twenty hours of a tight loop. Removing the pair is stage 5's.

### D8. Kotlin's semantics, over generalized UTF-8 kept canonical

A string is, to a program, a sequence of UTF-16 units. `length` counts them, `s[i]` is the unit at `i` as a `Char`, and every position a function takes or returns (`substring`, `indexOf`, `regionMatches`) is a unit offset. A scalar outside the Basic Multilingual Plane is two units, a high and a low surrogate.

**Storage.** The bytes are UTF-8 for every scalar, and three bytes (`ED A0..BF 80..BF`) for a surrogate that is not half of a pair: what `substring(0, 1)` of `"🚀"` holds. One invariant keeps the encoding canonical: **a high surrogate followed by a low surrogate is never stored as two three-byte sequences**; every operation that joins texts (a concatenation, a template, `repeat`, `replace`, a creation from UTF-16) writes the four-byte scalar where two halves meet. So two strings hold the same units exactly when they hold the same bytes, and `==` is a comparison of the two length words and of the bytes.

**`Char`** is one UTF-16 unit, 0 to 65,535. It stays a 32-bit machine value, zero-extended, as today and as its word form already is; narrowing its storage to 16 bits is invisible and left to the packet that adds `CharArray`. A `Char` may be a surrogate. Its text form is its UTF-8 encoding; a surrogate printed on its own is U+FFFD, since the output is UTF-8, and so is each lone surrogate of a printed string.

**Comparison.** `compareTo` orders by unit, as Kotlin's: the bytes are compared up to their first difference, and there the units are. Byte order is scalar order, which differs from unit order only between a scalar above U+FFFF and one from U+E000 to U+FFFF, and around lone surrogates; so at the first difference the runtime steps back to the start of each scalar and compares unit by unit from there. The result is the JVM's: the difference of the two units, or of the two lengths when one text is a prefix of the other. `<`, `<=`, `>` and `>=` on two strings call it through the operator convention.

**`hashCode()`** is Kotlin's: `h = 31 * h + unit` over the units, wrapping at 32 bits. It is an `Int`, 32 bits since `numeric-tower`.

**Case.** `lowercase()` and `uppercase()` apply Unicode's full case mappings without a locale, as Kotlin's do, from the tables of the Rust toolchain the compiler is built with; `ignoreCase` compares unit by unit, two units matching when they are equal, or equal after the one-unit uppercase mapping, or after the lowercase one, which is Kotlin's rule.

**Every observable change**, against today's scalar-counting strings:

| What | Before | After |
|---|---|---|
| `"🚀".length` | 1 | 2 |
| `"a🚀b"[2]`, `"a🚀b"[3]` | `b`, out of range | the low surrogate U+DE80, `b` |
| `'🚀'`, `'\u{1F680}'` | a `Char` | `E2001`: a character literal holds one unit (D9) |
| `'\uD83D'` | `E2001`, invalid escape | a `Char` |
| `"\uD83D\uDE80"` | `E2001`, invalid escape | `"🚀"` |
| the message of an index out of range | the length in scalars | the length in units |
| `for (c in s)` | `E4002` | the units of `s` (D16) |
| `a < b` on strings | `E4002` | by `compareTo` |
| `"n = " + 3` | `E4002` | `"n = 3"` (D15) |
| `s.clone()` of a string made at run time | an allocation | a count |
| a second use of a string | `E5001`, `E4017` or `E5005` | accepted (D10) |
| a callee assigning a `var` string field lent to it | `field accessed while borrowed` | the caller's value is the one read at the call (D11) |
| `val a: Any = "x"`, `a is String` | `E4002`, `E4039` | accepted (D14) |
| `a === b` on two strings | `E4002` | `a == b` (D14) |
| a string temporary or a handler's captured string that equals the kept one | the callee runs again | the callee is skipped (D13) |
| `dump-layout` of `String`, `String?` | 32 and 40 bytes | 8 and 8 |

Nothing changes for text within the Basic Multilingual Plane, which is every string of every fixture: no `stdout.snap` moves for the unit of `length`. `"héllo".length` is 5 before and after.

Rejected: **scalar positions with a UTF-16 view on request** (Swift's and Rust's model). Correct text handling, but `source[pos]` and `substring(start, pos)` of a port would compile and mean something else on the first emoji.

**Compile-time cost.** None.

### D9. A character literal holds one unit; a string literal may write a pair as two escapes

- `'x'` whose character is above U+FFFF is `E2001` in the lexer, with help saying that a `Char` is one UTF-16 unit and that the character is two, to be written as a string.
- `\uXXXX` accepts a surrogate. In a character literal it is that unit. In a string literal or a text run, a high surrogate escape followed directly by a low surrogate escape is the scalar they encode.
- **A lone surrogate escape in a string literal is `E2001` in this change**, with help naming `'\uD83D'.toString()`. Kotlin accepts it. Carrying such a text through the compiler means replacing `String` with a type of generalized UTF-8 in the tokens, the AST, the typed tree, the MIR and its codec (some sixty sites in eight crates) for a literal that no sample ports contain; a string with a lone surrogate is still reachable at run time, by `substring`, `Char.toString()` and concatenation. `ROADMAP.md` gets the line.
- The token, AST, typed-tree and MIR kinds of a character (`TokenKind::Char`, `ExprKind::Char`, `Constant::Char`) carry a `u16` where they carry a Rust `char`, which cannot hold a surrogate.
- `\u{...}` stays, a Prism spelling: any scalar in a string, a scalar up to U+FFFF in a character literal.

**Compile-time cost.** None.

### D10. What each ownership rule does with a string

A string is shared wherever a class value is (`classes` D3 and D4), by the same node and the same statement. `Type::is_shared_value()` answers at the sites that ask `is_class_value()` today.

| Rule (spec) | A value of type `String` or `String?` |
|---|---|
| Markers (`ownership`) | `Clone`, never `Copy`, as today: a struct or enum holding a string cannot be declared `Copy` (`E4016`), and a string satisfies a `Clone` bound and not a `Copy` bound. |
| Consuming positions, moves | Shared from a place, which stays initialized and usable; moved from a temporary (a literal, a call's result, a concatenation, a template). `E5001` cannot name a string. |
| Moves take whole values (`E4017`) | Never applies: a string in a field, a property, a list element, a top-level value, a safe navigation or a capture is shared out. |
| Moving out of a borrow (`E4017`) | A `&String` or `&mut String` given where a `String` is expected is shared out, as a `Copy` value is copied out. |
| Explicit `.clone()` | Accepted and redundant: the share D10 inserts. No allocation. |
| Borrowed values cannot be moved (`E5005`) | A string place is never moved, so never moved while borrowed. Assigning a string variable, or borrowing it mutably, while a written borrow of it lives is still `E5004` or `E5003`. |
| Parameters | A `String` parameter is owned: the caller shares in, the callee releases. A `&String` parameter is given a borrow, as today (D11). |
| Receivers | An extension on `String` gets `this` as a `&String`, as today; `this` used as a value is shared out (`fun String.same(): String = this` was `E4017`). |
| `val` and `var` fields and properties | Read by sharing; a `var` is written by storing the new reference and then releasing the old one. Never guarded (D11). |
| Patterns and destructuring (`patterns`) | Binding modes are unchanged: over an owned subject a `val` binding of a string part takes the subject apart, over a borrowed one it is a `&String`. A consuming use of the binding shares (`Msg.Text(val s) if take(s)` was `E4017`). |
| Closures that borrow | Capture their paths by borrow, as today. |
| Closures that own their captures | Take a string as they copy a `Copy` value: a string at the end of a path of `val` steps from a binding that no later write can change is shared where the closure is built, and the binding stays usable. A string read through a reference (`r: &String`), or one the builder does not own (a capture of an enclosing closure, an earlier parameter in a default value), is shared too, where it was `E5007` or `E4028`; `classes` already does this for an object read through a `&Model`. A path through a class value or an `Rc` is unchanged: the object is shared and the string read when the closure runs. |
| A captured `var` local (`E4028`) | Unchanged, whatever its type. |
| Closures the composition keeps | Capture a string by pointer when its place is durable and by share otherwise; two such closures are equal when their string captures are, by `==` (D13). |
| Arguments of composables, durability | D13: never `E4037`, never the `E5001` of a local moved into the composition. |
| Generic code (`generics`) | A type argument `String` is a `Clone` type that is not `Copy`, as today. An instance moves values of its type parameter, which for a string moves a reference, and clones them by sharing. |
| Top-level values | `val t = Greeting` shares (it was `E4017`). |
| `Heap<String>`, `Rc<String>` | Unchanged: containers of one word. |
| Drop | A binding holds its reference to the end of its scope, a parameter to the end of the callee, a temporary to the end of its statement. A string is freed by the release of its last reference, at once: it has no drop entry, so it never waits in the destruction queue and no code observes when it goes. |

**Run-time cost.** A share taken and given up is 0.57 ns in the runtime (`share_timing`, `object-headers`); the model gives 1.0 ns for the pair against 1.5 ns for a move of four words through memory, and 2.2 ns for today's clone of a 16-byte text (an allocation, a copy and a free in a pool like the runtime's). So a copy costs about what a move costs today, and less than a third of a clone.

**Compile-time cost.** A share node and statement where there is a move, and a drop where the moved-from place needed none: the shapes `classes` added. No rule is added to the borrow checker.

Rejected:
- **A string as `Copy` whose copies count.** As for classes (`classes` D3): every site that asks `is_copy` means "plain bits", and a missed one is a missing count, a use after free; with `Clone` and an inserted share, a missed site is a spurious error.
- **The last use of a local moves.** Stage 5's first removal, decided once for every shared type.
- **Borrowed `String` parameters** (the target convention). They need the rule for which arguments the caller retains, which is stage 5's; owned is what today's language can express and check.

### D11. Borrows of strings, and why a `var` string field needs no guard

`&String` and `&mut String` stay what they are: the address of a place that holds a string. Reading through one is a read of that place.

**The invariant.** A string place that is initialized (a local, a parameter, a field, a property, an element, a slot, a capture, a top-level value) holds a counted reference to a live string. A write stores the new reference and then releases the old one. A string is immutable, and destroying one runs no Prism code.

**Every use of a string place is one of three things:**

1. a share: the reference is loaded and counted with no Prism code in between, and what continues is an owned reference that no longer depends on the place;
2. an operation that reads the object and returns before any Prism code runs: `length`, `s[i]`, `==`, an ordering, a hash, and every string function of the runtime, none of which calls back into the program;
3. a borrow: the address of the place, through which every later read is 1 or 2 at that time.

So nothing holds the address of a string object across Prism code without a count on it, and replacing the reference in a place cannot leave anyone with a pointer to freed text. That is what the guard protects for a single-owner string, whose buffer a borrow points into; for a string object there is nothing left to protect. **A `var` field or property whose declared type is `String` or `String?` is not guarded**: it takes no access when it is read, borrowed or written, as a `var` field of a `Copy` type takes none today. `TypeTable::is_guarded_field` says so, and `place_accesses` needs no other change. Fields of other types keep their guards, a field whose type is a type parameter included, whatever it is instantiated with.

**The answer.** The guard also decided what a program observes: a borrow taken before a write never saw it, because the program ended. Kotlin's answer is that an expression has the value it had when it was evaluated. So **a shared borrow of a place whose last field is a `var` field of string type lends a share taken at that moment**: the MIR builder shares the string into a temporary where it would have begun the access, borrows the temporary, and releases it where the access would have ended (the statement, or the block of the `val` the borrow initializes). This covers the implicit borrow of an argument, a written `&h.name`, a receiver (`h.name.trim()`), an operand of `==` or `+`, a template part and a printed argument. Probed today: `show(h.name, h)` with `fun show(text: &String, h: &Holder) { h.name = "new"; println(text) }` ends with `field accessed while borrowed`; after, it prints the old name, as the Kotlin program with `text: String` does.

A `&mut` borrow of such a field is the field's address, with no access: `*r = v` must write it. A reader through another path then sees the new value after the write, as with a `var` field of a `Copy` type today. Borrows of `val` fields, of locals and of elements are taken in place as today: a `val` is never written, the judge sees every write of a local, and an element is protected by its list's own borrow or guard, which is unchanged.

**Run-time cost.** A count pair where there was a guard access: 0.6 ns against 3.9 ns (`mutable-fields-through-references`, measured). **Compile-time cost.** A temporary, a share and a drop where there were a record, a begin and an end.

Rejected:
- **Keeping the guard on string fields**, as `classes` keeps it on properties of class type. It ends programs that Kotlin runs, for a hazard that no longer exists.
- **Lending the field's address** for shared borrows too. Memory-safe by the invariant, and cheaper by a count pair, but `show(h.name, rename(h))` would print the new name where Kotlin prints the old one, silently.
- **A share for every borrow of a string**, locals and `val` fields included. One rule instead of two, for a count pair at every `Text(title)` that the in-place borrow does not need.

The same argument holds for a `var` property of class type, which `classes` still guards; that is a line for `ROADMAP.md`, not this change.

### D12. What changes for a class's `String` property

`classes` D7 lists what a property of a single-owner type gets. For `String` and `String?` properties its table becomes:

| The program writes | It got | It gets |
|---|---|---|
| `todo.title.length`, `println(todo.title)`, `"${todo.title}"`, `show(todo.title)` for a `&String` parameter | accepted, the property lent | accepted; a `var` property lends a share taken at the read (D11) |
| `val t = todo.title`, `take(todo.title)`, `other.title = todo.title`, `return title` in a member | `E4017` | accepted: shared out |
| a `var` property written while it was lent to a callee | the run-time error `field accessed while borrowed` | Kotlin's answer |
| `model.name = "new"` | accepted | accepted: stored, then the old string released |

The rows of `classes` D7 about lists, inline structs and function values are unchanged until their stages.

A property's storage follows from D1 with no code of its own: a `String` property is a checked property (`Type::is_checked_property`, `classes` D13), stored as a `String?`, which is now one word that is null until the property is initialized, where it was a tag and 32 bytes. An offset cell (`classes` D18) and a layout fingerprint see a field of 8 bytes. The scenario "The same uses of a string are still moves" of `classes`' ownership delta and the case `classes/taking-a-string-out-of-an-object` state the old behaviour; the first task restates them.

### D13. Composables keep strings by sharing

- **A `String` or `String?` parameter can be kept** (`is_keepable`, `prism-compose-transform/src/stability.rs`). The body gives the composer a share of its argument with the string's slot type record, whose equality entry is the string's `==`: an equal kept string stays and the share is released; another one is stored and the old one released at the end of the pass (`Composer::keep`, unchanged). A restart reads the kept argument as a share (`ComposerOperation::KeptParameter`). So a composable written `fun Label(text: String)`, as in Kotlin, is skippable.
- **A string given to a reference parameter** (the library's `text: &String`): a durable place is passed as its address, as today, at no cost. Any other string (a `var` field, an owned local, a by-value parameter, an element or a getter's result that is not durable, a temporary) is kept by the group open at the call: a share of a place, or the temporary itself, is given to `keep_value` with the string's record, and the callee gets the address of the kept slot, which does not change while the kept string is equal. This is today's path for a temporary, extended to every string that is not durable (`Walk::place` of `durability.rs`, as it does for a class value), with one difference: **an equal string keeps its slot**. Today the compose transform marks a kept value that is not `Copy` as always different (`Source::Different`, the `Rvalue::Keep` arm of `rewrite.rs`), so `Label("a" + "b")` runs `Label` on every pass; a string joins the values that compare, and the callee is skipped while the text is the same.
- So for a string **`E4037` is never reported**, and a local given to a composable is not moved: it stays usable, where a later use was `E5001` with the note about what a composable keeps.
- **Kept closures** capture a string by pointer when its place is durable and by share otherwise, and environment equality compares a string capture with `==`. A handler that prints a string built in the body (`val s = "a" + "b"; Plus(onClick = { println(s) })`) is equal to the kept one on the next pass, where today it never is, and its callee is skipped.
- **`==` is the same object first**: 0.4 ns in the model for the case that a recomposition meets, the same string passed again, against 1.2 to 5.3 ns to compare 8 to 256 bytes.

More skipping changes what some sessions print: the cases and app sessions that count recompositions are blessed and read in the toolkit's task group, and a count that rises is a finding.

Not here: string keys for `remember` and `key`, which need words as keys, and the toolkit's signatures; both are stage 4. `remember { "text" }` gives a `&String` as for any value that is not `Copy`; used as a value it is shared out.

**Compile-time cost.** One more arm in `is_keepable`; a share before the keep; nothing per call for durable strings.

Rejected: **keeping every string argument by a share**, durable ones too. One rule, but a call of the compose runtime and a slot per `Text(todo.title)` of every row, on the first pass and on each recomposition, for places that cannot change.

### D14. Strings in `Any`, in lists and in states; `===`

- **`Any`.** A `String` has a word form: the reference itself. `val a: Any = s` shares `s` (a temporary is moved). `a is String` is true when the word is a reference whose header holds the runtime's string descriptor; `a as String` and `a as? String` give the reference. `toString()` of a word holding a string is that string, `hashCode()` its hash, and `==` its equality entry, all through the descriptor (D19). `"x" == a` and a string in `listOf<Any>("a", 1)` follow.
- **`===`** on two strings, typed or in words, is `==`: a string is a value with no identity, as a boxed number is. A program cannot tell a literal from an equal string made at run time, so literals need no interning and a later change may pack short strings without being observable. The descriptor carries the flag that says so (`VALUE_FLAG`, which boxes get too). Kotlin on the JVM answers `false` for two equal strings that are distinct objects; nothing portable relies on it.
- **Lists.** A `List<String>` holds one word per element. `xs[i]` in a consuming position shares (it was `E4017`), `listOf(s, t)` shares its arguments, `contains`, `indexOf` and `==` use the string's equality, and a clone of the list takes a count per element and copies no text.
- **States.** `state.value` of a `MutableState<String>` is lent by its getter as today, and a consuming use shares: `list.add(draft.value)` needs no `.clone()`. A write of an equal string invalidates nothing, by `==`.

**Compile-time cost.** None beyond the word coercions that exist.

### D15. A template, a concatenation and `String + Any?` allocate once, or not at all

- **`a + b`** is `prism_rt_string_concatenate(a, b)`: `b` shared when `a` is empty, `a` shared when `b` is, otherwise one object.
- **A template** is one call with the table of its parts, as today: a text run (address, byte length, unit length, the last counted at compile time), a string (its reference), or a scalar by value, a `Char` being a unit. The result is the runtime's empty string when every part is empty; **the string part itself, shared, when it is the only part that is not empty** (`"$name"` allocates nothing); otherwise one object of exactly the result's size.
- **The size is exact before the allocation.** The byte length is the sum of the parts' minus 2 for each high surrogate at the end of the text so far that meets a low surrogate at the start of the next part that is not empty: two three-byte halves become one four-byte scalar (D8). The measuring pass tracks that one bit, and looks at bytes only for a string part whose surrogate bit is set and for a `Char` part that is a surrogate. The unit length is the plain sum. Exactness matters because the size is recomputed from the lengths when the object is freed (D19).
- **The surrogate bit of the result** is exact: when a part had it set or a `Char` part was a surrogate, the result is scanned once for a lone surrogate; otherwise it is clear.
- **`String + Any?`.** `a + b` with a `String` on the left accepts any right operand that a template part accepts, and is the two-part template `"$a$b"`; `s += b` follows. A nullable operand is `E4026`, as it is in a template; Kotlin appends `null` there, and both spellings change together when templates accept nullables.

**Run-time cost.** One allocation where there was one; `"Item $n"` is a 32-byte block where it was a 16-byte buffer for a 32-byte value. **Compile-time cost.** One more case in `arithmetic_result`; the table is as today.

### D16. `for (c in s)` reads the units by index

A `for` loop accepts a `String`, read through reference layers like the other iterables. The string is evaluated once and the loop holds a reference to it, so a body that assigns the variable it came from goes on iterating the string it started with, as Kotlin's iterator does. The variable is a `Char`, fresh for each iteration. It is lowered as the loop over `0 ..< length` that reads each unit as `s[i]` does.

**Run-time cost.** What indexing costs (D4): a call per unit, constant on ASCII text, 8 to 13 ns on other text over 64 units. A loop that carries its byte position would cost what the model's cursor costs going forward, 3 to 6 ns on any text; it is a later lowering that no program can observe.

**Compile-time cost.** One more iterable kind in `for`, built from statements that exist.

### D17. The runtime's string module

`crates/prism-runtime/src/string.rs` (770 lines) becomes the directory `string/`, one concern per file:

| File | Holds |
|---|---|
| `object.rs` | the view of a string object (`bytes()`, `length()`, `is_ascii()`, `is_utf8()`, `as_str()` for valid text), its size from its lengths, allocation and free, the descriptor, the runtime's static strings |
| `create.rs` | the counting pass, the breadcrumb writer, `from_utf8`, `from_utf16`, and the builder every joining operation uses, which keeps D8's invariant |
| `index.rs` | unit to byte and byte to unit, the walk, `s[i]`, `substring` |
| `compare.rs` | `==`, `compareTo`, `hashCode`, `regionMatches`, `indexOf` and `lastIndexOf` |
| `convert.rs` | the texts of the scalars, `toIntOrNull`, `toDoubleOrNull`, case mappings, `repeat`, `replace` |
| `template.rs` | templates and concatenation (D15) |

`prism-object` gets the layout as data: `StringContents` (`bytes`, `length`, `#[repr(C)]`), `STRING_SURROGATE_BIT`, `STRING_STRIDE` and the size function, so that the backend lays out literals and a binding reads a lent string from one definition.

**A walk never reads past the text.** The model pads its texts; the runtime's last partial word is read byte by byte, since a literal may end its data object and a block its page.

**Entry points** for generated code and the library's externals. A string is returned in the result register. Code the compiler generates for its own operations passes a string as its reference. An external that the library declares takes what its declaration says, by the one rule for externals: a `String` parameter is a reference the callee owns, and a `&String` parameter is the address of a place that holds the reference, as `&Any` is for `prism_rt_word_hash` today; the library declares its string externals with `&String`, so that a call costs no count. A location is the four words `file, file_length, line, column` that `prism_rt_string_character` takes today.

| Entry | Takes | Gives |
|---|---|---|
| `prism_rt_string_concatenate` | two strings | a string (D15) |
| `prism_rt_string_template` | the parts table and its count | a string |
| `prism_rt_string_equals`, `prism_rt_string_equals_at` | two strings; two places holding one | 0 or 1 |
| `prism_rt_string_compare`, `prism_rt_string_hash` | two strings; one | an `Int` |
| `prism_rt_string_character` | a string, an index, a location | a unit; the located error out of range |
| `prism_rt_string_substring` | a string, two indices, a location | a string; the located error `string range <start>..<end> out of range for length <n>` |
| `prism_rt_string_index_of`, `prism_rt_string_last_index_of` | a string, a string, a start index, `ignoreCase` | an index or -1 |
| `prism_rt_string_index_of_char`, `prism_rt_string_last_index_of_char` | a string, a unit, a start index, `ignoreCase` | an index or -1 |
| `prism_rt_string_region_matches` | two strings, two offsets, a length, `ignoreCase` | 0 or 1 |
| `prism_rt_string_lowercase`, `prism_rt_string_uppercase` | a string | a string, the same one when nothing changes |
| `prism_rt_string_repeat` | a string, a count, a location | a string; the located error for a negative count |
| `prism_rt_string_replace`, `prism_rt_string_replace_char` | a string, the old and new strings or units, `ignoreCase` | a string, the same one when nothing matches |
| `prism_rt_string_to_int`, `prism_rt_string_to_double` | the address of a nullable result, a string | nothing |
| `prism_rt_number_format` | a string, a location | never returns: the located error `number format: "<text>"` |
| `prism_rt_print_string` | a string | nothing |
| `prism_rt_int_to_string`, `prism_rt_double_to_string`, `prism_rt_bool_to_string`, `prism_rt_char_to_string`, `prism_rt_word_to_string` | the value | a string |

Removed: `prism_rt_string_clone` and `prism_rt_string_drop`; a clone is a count in place and a drop is `prism_rt_object_release`.

Every `Int` of these entries is an `i32` in Rust, `numeric-tower` having landed first (Reconciliation).

Three run-time errors are added, raised as today's are until `error-returns` makes them Kotlin's exceptions: a substring range out of range (`StringIndexOutOfBoundsException`), a negative `repeat` count (`IllegalArgumentException`), and a number format (`NumberFormatException`).

**Compile-time cost.** None: the table of runtime functions grows by fifteen rows.

### D18. The runtimes that hold text

- **`prism-ui`.** `prism_ui_set_text(node, text)` and `prism_ui_run_app(title, ...)` take a reference. A node holds a share of its text (`OwnedText` becomes `NodeText`: the reference, and an owned copy with U+FFFD only for a text with a lone surrogate, which cannot be lent). Setting a text that is the same object does nothing; an equal text keeps the node's own and changes nothing; another one is retained, the old one released, and layout marked. So a text node no longer copies what it shows. Measurement, line breaking, the display list, dumps and script targets read the node's text as a `&str`, as today, and still count and advance by scalar: text shaping is not Kotlin's `String`. The display list, which crosses to the window's thread, keeps copying the text of its runs into its own buffer (`DisplayList::text`): a string reference never leaves the program thread, whose counts are not atomic.
- **Text handlers.** `FunctionValue::call_with_string` passes a reference that the callee owns. A typed or deleted character builds the new value with `from_utf8`, one allocation per edit as today.
- **`prism-compose`.** `prism_compose_dump` returns a string. A slot type record of `String` is 8 bytes with the runtime's `prism_rt_object_release_at` and `prism_rt_string_equals_at`; `keep_value`, `keep`, `changed` and `keepForReaders` take it as they take any record. The crate still reads no object header.
- **`prism-desktop`** hands key text to `prism-ui` as Rust text: unchanged.

**Frames.** Not measured, since nothing runs yet; predicted from what a frame does. A toggle of the 1,000-item app recomposes one row and the count line: two string arguments that are durable or literals, and one template. Each costs what it costs today or less (a same-object test where 8 bytes were compared; a share where a node copied). Typing makes one string per key, as today, and the field's node shares it where it allocated a copy; it recomposes the screen, whose literal labels (`Text("Add")`, the filters') now equal the kept ones, so their composables are skipped where they ran on every pass. So the typing frame should run fewer instructions, by an amount this design does not predict. The records are the exit test of the toolkit's task group: `frame instructions` within 2% of 3,852,152 (toggle) and 6,681,282 (typing), and allocations of the median frame at most today's 4; a lower count is written in the file with its reason. Memory: 48 bytes per row instead of 96 for a title held by an item and a node.

**Measured after group 8** (ten runs, release build, load average 14 to 21 with other worktrees busy; instructions do not depend on load): toggle 3,842,744 frame instructions back to back (3,850,367 paced), typing 6,669,498 (6,711,406 paced), counter click 70,124, each within 2% of the records of `app_frame_timing.rs` (3,808,894, 6,604,623, 69,543, re-recorded at group 3, where the toolkit's string changes landed); allocations of the median frame 3 in every case, the group-3 record, against the prediction's 4. Typing did not run fewer instructions than toggling suggested: the screen's labels are `Text("...")` literals given to a `&String` parameter, durable before this change as after it, so they were already skipped; what typing saves is the node's copy of the field's text, counted at group 3. No record moved in group 8, so none is rewritten.

### D19. The descriptor, destruction and foreign code

- **`VARIABLE_SIZE_FLAG`** (bit 2 of a descriptor's flags): the object's allocation is not `object_size()`; the runtime computes it from the contents, by the kind in the descriptor's former `reserved` word (`variable_kind`, 1 for a string). Only the runtime defines such types: strings now, arrays and list buffers with collections. `free_object` tests the flag on the path that frees, so counting is untouched.
- **`VALUE_FLAG`** (bit 3): the type's objects have no identity (D14). Boxes set it with `BOX_FLAG`, which stays what box counts read.
- **The `String` descriptor** is one static of the runtime, exported as `prism_rt_string_descriptor`: no drop entry and no trace entry (`NO_CYCLE_FLAG`), so a string is freed at once by the release that gives up its last reference and the collector will never visit one; the equality entry is `prism_rt_string_equals`, the hash entry Kotlin's hash, the text entry the string itself.
- **The text entry returns a reference** that the caller owns (`fn(value) -> reference`), where it wrote a four-word string through an address; `uniform-words` D11 announced it. `OBJECT_LAYOUT_VERSION` becomes 3.
- **The runtime table** gets the entries `interop.md` §9 asks for, and `RUNTIME_TABLE_VERSION` becomes 2:
  - `string_from_utf8(bytes, length)`: a new string, counted once, from valid UTF-8;
  - `string_from_utf16(units, length)`: the same from UTF-16, pairs joined and lone surrogates kept;
  - `string_utf8(string, &mut length)`: the address of the text when its surrogate bit is clear, null otherwise;
  - `string_to_utf8(string, buffer, capacity)`: the text with U+FFFD for each lone surrogate, which has the same byte length, for a string that cannot be lent.
- **The lending rule.** The text `string_utf8` gives is valid, and never changes, for as long as the caller holds a reference to the string. A shim lends it for the call, during which the Prism caller holds one; a binding that keeps text past the call copies it or keeps the reference through `hold`.
- **The allocation check** records a string like any object, so a leak report names `String` and counts them. A string made by a runtime entry has no creation site in this change; one made from a literal cannot leak.

**Compile-time cost.** None.

### D20. The string library: Kotlin's members are members, the rest is imported by file

**Rule.** What Kotlin declares as a member of `String` is a member in Prism, in scope in every file: it goes in the member file of the primitives. What Kotlin declares as an extension in `kotlin.text`, which Kotlin imports by default, is a function of a library file that a Prism file imports ([D-013](../../../docs/decision-log.md): a file sees only what it imports). A function is written in Prism when it can be, over a few externals of the runtime where one allocation or a search over bytes matters.

**Members**, in the member file `library/prism/core/primitives.prism`: `length` (there today), `compareTo(other: String): Int` as an operator, `hashCode()` and `toString()`, the first two over private externals. `s[i]`, `+` and `==` are the compiler's, as today. One fixture declares its own `String.compareTo` and becomes `E4010`.

**Files** under `library/prism/text/`, in `package prism.text`, registered in `crates/prism-library/src/lib.rs`, one family each, none over 200 lines (the limit `library_tests.rs` enforces since `explicit-file-imports`):

| File | Declares | Over |
|---|---|---|
| `substring` | `substring(startIndex)`, `substring(startIndex, endIndex)`, `take`, `drop`, `takeLast`, `dropLast` | an external; the rest in Prism |
| `index_of` | `indexOf` and `lastIndexOf` of a `String` or a `Char`, with `startIndex` and `ignoreCase`; `contains` of either | two pairs of externals |
| `starts_with` | `regionMatches`, `startsWith`, `endsWith` of a `String` or a `Char`, `equals(other, ignoreCase)` | one external |
| `substring_before` | `substringBefore`, `substringAfter`, `substringBeforeLast`, `substringAfterLast`, of a `String` or `Char` delimiter | Prism, over `index_of` and `substring` |
| `trim` | `trim`, `trimStart`, `trimEnd` | Prism |
| `is_blank` | `isEmpty`, `isNotEmpty`, `isBlank`, `isNotBlank`, `ifEmpty`, `ifBlank` | Prism |
| `case` | `lowercase`, `uppercase` | two externals |
| `replace` | `replace` of a `String` or a `Char`, with `ignoreCase` | two externals |
| `pad` | `repeat`, `padStart`, `padEnd` | one external; the rest in Prism |
| `get_or_null` | `getOrNull`, `first`, `last`, `firstOrNull`, `lastOrNull`, `lastIndex`, `indices` | Prism |
| `to_number` | `toIntOrNull`, `toDoubleOrNull`, `toInt`, `toDouble` | two externals; the last two in Prism over them and `prism_rt_number_format` |
| `char` | `Char.isWhitespace()` | Prism: Kotlin's list of code points, as comparisons |

A use looks like this:

```kotlin
import /prism/core
import /prism/text/substring_before
import /prism/text/trim

fun main() {
    val line = "  name = Ada  "
    println(line.substringBefore("=").trim())
}
```

A function used without its import is the error of any unresolved library name, with the help that names the file.

**What waits, and for what:**

| Function | Waits for |
|---|---|
| `split`, `lines`, `chunked`, `windowed`, `toList`, `joinToString` on other receivers | Kotlin's `List` (collections, the second half of stage 3) |
| `map`, `filter`, `count { }`, `all`, `any`, `none`, `forEach` on a string | `inline` functions over `Iterable` and `CharSequence` |
| `CharSequence`, `Comparable<String>`, `subSequence` | interfaces |
| `StringBuilder`, `buildString`, `toCharArray`, `String(chars)` | primitive arrays |
| `Char.isDigit()`, `isLetter()`, `isLetterOrDigit()`, `uppercaseChar()`, `lowercaseChar()`, `digitToInt()` | Unicode category tables in the runtime: where they come from and which Unicode version is a decision of its own |
| `toLong`, `toFloat` and their `OrNull` forms | `numeric-tower` |
| `format`, `Regex` | tier 2 of `surface.md` §5 |
| `isNullOrEmpty()`, `isNullOrBlank()`, `orEmpty()` | extensions on a nullable receiver, which the parser rejects today (`E2001`), and the library annotation for the smart cast they give |

`toIntOrNull` accepts what Kotlin accepts: signs and the decimal digits of the Basic Multilingual Plane, a table of 37 runs (review R2; another Unicode digit gave `null` where Kotlin parses it).

**Compile-time cost.** A program parses and checks the text files it imports, each under 200 lines and cached like any library unit; the member file grows by four declarations. The `string-members` shape calls `n` of these functions.

Rejected:
- **Every string function a member**, in scope without an import. Easier for a port, and what Kotlin's default imports give. It is the default import that D-013 removed, for one type; a port's missing import is one error with the line to add.
- **One file per function.** Thirty-odd imports for a text-heavy file; a family is what one reads together.
- **One `strings` file.** Over 200 lines, and every importer would recheck when any function changes its signature.

### D21. Diagnostics

No new code. Catalog rows are edited in place:

- `E2001`: a character literal of more than one UTF-16 unit; a lone surrogate escape in a string literal.
- `E4002`: the iterables of `for` name `String`; `+` with a `String` on the left names the operands a template part accepts.
- `E4017`, `E5001`, `E5005`: their examples use a value that is still single-owner (a list, a struct that is not `Copy`); the help that names `.clone()` no longer mentions strings.
- `E4037`: its help no longer offers a clone of a string, which is never rejected.

### D22. Landing orders

This change is written against `main` at `883f311a`, where `classes` and `explicit-file-imports` are merged and not archived, and where `numeric-tower` and `error-returns` have not landed. It must not be applied while another change edits the runtime's entry points or every library file; with `numeric-tower` and `error-returns` it can land first or second.

**`numeric-tower`** (32-bit `Int`, `Long`, `Float`, `Char.code` and `toChar()`).

| | This change lands first | `numeric-tower` lands first |
|---|---|---|
| `length`, indices, `hashCode()`, `compareTo` | 64-bit `Int`s holding 32-bit values; `numeric-tower` changes `crate::Int` to `i32` and the load of `length` to a plain 32-bit read. Its D9 ("a string stays four words", "reading `length` truncates") is re-based: the limit of 2^31 - 1 bytes is already enforced here. | This change writes its entries with 32-bit `Int`s from the start. |
| `Char` | Its D8 says a `Char` is a 32-bit scalar until stage 3: re-based to a unit. Its scenario for `'🚀'.code` goes (the literal is `E2001`); `toChar()` of a surrogate value has the text form D8 here gives. | This change re-bases those two scenarios itself, and `Char.isWhitespace()` may use `code`. |
| New entries of the other | `prism_rt_long_to_string` and `prism_rt_float_to_string` return references; a template gets `Long` and `Float` part kinds. | The same, done here. |
| `toLongOrNull`, `toFloatOrNull` | Added by `numeric-tower`, in `to_number`. | Added here. |

**`explicit-file-imports`** (the library under `/prism/...` in small files, imports by file) merged first, at `2e430ab2`, and is not archived. This change's files are born in its layout (D20), its fixtures import by file, and its scenarios show no import, by the reading rule of `standard-library`. If its archive has not synced the main specs when this change is applied, the first task re-bases on its delta as on `classes`'. Had the order been the other way, the files would have gone to `library/kotlin/text/` and moved with the rest.

**`classes`** is merged. Its delta specs are not in the main specs until it is archived; D12 names the scenario and the case of its delta that this change restates.

**`error-returns`** changes every function's convention. Whichever lands second applies the other's rule to its entries: the three errors D17 adds become Kotlin's exceptions there, like `string index out of range`.

### D23. Fixtures: converted, never deleted

- **A rejected program about a string becomes an accepted one.** A case whose expected errors are all about a string that is moved, taken out of a place, captured or kept keeps its directory and its sources, gets `// expect: ok` and `// run: 0`, a `main` that runs what the case declares when it has none, and a `stdout.snap`; it runs under the allocation check like every executable case, and its `stderr.snap` is removed. Counted on `main` at `5c7681de` by running that commit's `prism check` on each case and reading the type in its diagnostics: **97 cases**. They are 78 for `E5001` and `E4017` (55 in `ownership`, 9 in `references`, 3 in `type-system`, 2 each in `collections`, `compilation-and-abi` and `generics`, 1 each in five other specs), 5 of the 11 `E5005` cases, 8 of the 27 `E5007` cases (a `&String` captured by a closure that escapes), 3 of the 8 `E4028` cases (a string the builder does not own) and 3 of the 7 `E4037` cases (a string argument that is not durable). Up to a dozen more are settled when reconciling: a string binding moved in a guard, a string field that takes its struct into a closure, and the 6 of the 43 `field accessed while borrowed` cases whose struct has a `var` string field. One case mixes a string with a struct and keeps its error for the struct. Every counted case still exists after `explicit-file-imports` merged (3,343 cases). The migration study counted 121 by a wider rule (an expected `E5001`, `E4017` or `E5005` in a case whose source mentions `String`), which gives 125 today.
- **The rules keep rejecting cases.** 76 cases expect `E5001`, `E4017` or `E5005` for a value that is not a string (a struct that is not `Copy`, a list, a box, a function value, an `Any`). The `ownership` delta adds one requirement with a scenario per rule on a struct and on a list, and restates the one scenario whose rule a string no longer shows ("A non-Copy field takes the whole binding").
- **Scenarios elsewhere are read, not rewritten.** One requirement of the `strings` spec says how a scenario written before this change reads when a string was its single-owner value, as `standard-library` does for scenarios written before the library moved. The delta rewrites the 25 requirements whose own text states something no longer true of a string, keeping each scenario's name: three keep a name that says `rejected`, `never` or `always` for an outcome that changed ("A string given for Any rejected", "A handler owning a String is never kept", "String parameters are always changed"), with the new outcome in their text, as `numeric-tower` does for the overflow scenarios. A scenario of `compose` or `ui` that counts the runs of a composable given an equal string, and that this delta did not find, fails as a case in the toolkit's task group and is restated there.
- **Snapshots are blessed per spec and read.** A `mir.snap` or `typed-tree.snap` changes where a string place was moved (`move s` becomes `share s`, and a drop appears at the end of the scope) and where a string was held in memory (a temporary and an address become a value). A blessed dump that changes anything else is a finding.
- **Guard cases.** A case that expects `field accessed while borrowed` for a string field is converted the same way, with Kotlin's output.

### D24. Measurements this change produces

- `crates/prism-cli/tests/string_timing.rs`, ignored like `share_timing`: a share of a string against a share of an object; `s[i]` and `for (c in s)` over ASCII, Latin, CJK and emoji text of 2,000 and 200,000 units; `substring`; a template; `==` on one object and on two equal ones; `Int.toString()`. Targets, from the models: sequential `s[i]` at most 3 ns on ASCII text and 20 ns on the others, random `s[i]` at most 45 ns on any text of any length, a share of a string within 0.2 ns of a share of an object.
- `crates/prism-runtime` unit tests time nothing; its differential tests (D8's invariant, every index, every boundary) are the correctness side.
- `compile_timing` shapes: `string-literals` (`n` distinct literals in one unit), `string-shares` (`n` consuming uses of string places), `string-members` (`n` calls of the text files' functions), `string-fields` (`n` `var` string fields read, lent and written). The existing `string_concatenation`, `template_parts`, `many_templates` and `moves_and_drops` must not grow.
- `app_frame_timing`'s records (D18).

## Costs in one place

| What | Today | After |
|---|---|---|
| A string in a holder | 32 bytes | 8 bytes |
| A string of 8 bytes made at run time | 32 + 16 bytes | 8 + 32 bytes; 8 for each further holder, where a clone was 48 |
| A copy | a move of four words; a second use is an error or a clone (an allocation, 2.2 ns in the model) | a count pair, 0.6 ns |
| `==` | lengths, then bytes | the same object in 0.4 ns; otherwise lengths, then bytes (1.5 to 5.5 ns for 8 to 256 equal bytes) |
| `length` | a load | a load |
| `s[i]`, ASCII | a call, constant | a call, constant (1.0 ns in the model) |
| `s[i]`, other text | a scan from the start (318 ns to 1.9 µs at 2,000 units, 45 to 215 µs at 200,000) | 8 to 13 ns sequential and 21 to 35 ns random at any length; text up to 64 units walked from its start |
| `for (c in s)` | rejected | `s[i]` per unit |
| A template, a concatenation | one allocation of the text's bytes | one allocation of the object; none when one part is the whole result |
| A string from foreign UTF-8 | a copy and a count of scalars | a copy and a count of units, 0.08 ns per byte; 0.11 to 0.18 ns per byte more when it is not ASCII and over 64 units |
| The index | none | 4 bytes per 64 units of text that is not ASCII and over 64 units (2 to 6%) |
| A `var` string field lent or written | a guard access, 3.9 ns | a count pair, or nothing |
| A literal evaluated | four stores into a 32-byte slot | an address and a count in place |
| A text node | its own copy | a share |
| Compile time | a 32-byte slot and an address per string value | a register; one static object and one relocation per distinct literal of a unit |

## Risks / Trade-offs

- [A position computed wrong at a surrogate boundary: a breadcrumb for a pair that straddles a stride, a `substring` that cuts a pair, a join that should merge two halves] → one builder for every join; one function from unit to byte; differential tests against `encode_utf16` and `String::from_utf16_lossy` over generated texts that place pairs and lone surrogates at every offset modulo 64 around every boundary, forward, backward and random.
- [An object freed with another size than it was allocated with, because a length was not exact] → the size is one function of the two length words, called by the allocation and by the free; D15 computes the byte length before allocating; the allocation check's quarantine and a debug assertion that the block's class matches catch a disagreement.
- [A word read past the end of the text] → the walk's last partial word is read byte by byte; the runtime's tests run under Miri and the address sanitizer, as `pool-allocator`'s do.
- [A literal released to zero] → the static bit stops destruction whatever the count; a test releases a literal's reference 100,000 times more than it takes and reads the text.
- [A site that still treats a string as memory, or asks `is_copy` and takes "no" for "moves"] → `Shape::String` and `StringField` are deleted, so the backend does not compile until every site is decided; in the checker the 15 sites of `is_class_value()` are listed in the tasks, each with its decision; `--check-allocations` on every executable case reports a missing or an extra count.
- [A blessed snapshot hides a regression] → blessed per spec, each diff read against D23's two expected kinds of change.
- [Frames get heavier] → the records, in the toolkit's task group.
- [Counting static objects from two threads once isolates exist] → out of scope; bit 0 is there to test, and the isolate design decides whether literals are per isolate or uncounted.
- [The lone surrogate escape in a string literal is rejected] → a stated difference from Kotlin, with a `ROADMAP.md` line.

## What a reviewer should attack

1. **Index arithmetic at surrogate boundaries.** `s[i]`, `substring`, `indexOf` and `regionMatches` on texts where a pair straddles units 63 and 64, 127 and 128; where the text is exactly 64, 65, 128 and 129 units; where a lone surrogate is first, last, or next to a pair; `substring` cutting a pair on either side, and the two halves concatenated back (it must be `==` to the original and have its byte length).
2. **The canonical form.** Every way to put a high surrogate before a low one: `+`, a template with `Char` parts, with an empty part between them, `repeat` of a two-unit string that starts low and ends high, `replace`, `from_utf16`. Then `==`, `hashCode()` and `compareTo` against the same text made in one piece.
3. **`compareTo` against Kotlin's order** for a scalar above U+FFFF against U+E000 to U+FFFF, for a lone surrogate against a pair with the same high half, for a prefix.
4. **A lent `&str` outliving its string.** A Rust test that takes `string_utf8`, releases the last reference and reads; it must be impossible through the binding's types, and the quarantine must catch it through the raw table. A string with a lone surrogate must never be lent.
5. **Static literals being released.** A literal shared and dropped in a loop, stored in a top-level value, kept by a composition across a reload of its module, and held by a state when its module is retired.
6. **The index under hot reload.** There is no cache; check instead that a literal over 64 units that is not ASCII, emitted by the compiler, has the breadcrumbs the runtime would write, in a fresh module and in one loaded from the build cache.
7. **The guard's absence.** Every program of `references`' guarded-field scenarios with a `String` field: a callee that assigns the field it was lent, a template whose later part assigns an earlier part's field, `a.name == rename(a)`, a `for` loop over `a.name` whose body assigns it, a `&mut` borrow of the field while another path reads it. Each must give Kotlin's answer and a clean allocation check.
8. **An unretained reference across Prism code.** Any place where the backend loads a string from a place and uses it after a call: operands of a call evaluated early, a receiver, the subject of a `when` over strings.
9. **Kept strings.** A composable with a `String` parameter restarted alone after its caller's string was released; a non-durable string argument that changes to an equal one (the slot's address must not move) and to another one; a closure capturing a string compared after a reload.
10. **`Any`.** A string in an `Any` across a reload; `a is String` for a string made by a retired module; `===` on two words holding equal strings.
11. **Sizes.** A text of 2^31 - 1 bytes refused where it would be made, by a template, a `repeat` and a concatenation, without an overflow in the size.

## The decisions I am least sure of

1. **Breadcrumbs written at creation (D4).** Every long string that is not ASCII pays 0.1 to 0.2 ns per byte and 2 to 6% when it is made, indexed or not. Building them on first use would spare the strings that are never indexed, for a word per string or a side table and a write to an immutable object. I chose the immutable object; a workload that makes megabytes of such text per frame would reverse it.
2. **The lone surrogate escape rejected in string literals (D9).** The one place where this change accepts less than Kotlin, to avoid a new text type through eight crates.
3. **Library functions by import (D20).** `title.trim()` needs an import line that Kotlin does not. It follows D-013 to the letter; if the blind porting test fails mostly there, the string files are the first candidates for members.
4. **A shared borrow of a `var` string field lends a share (D11).** It gives Kotlin's answer, at a count pair, and makes a string field behave better than a `var` field of a `Copy` type, which a `&Int` parameter still aliases. Lending the field's address would be consistent with that and wrong against Kotlin.
5. **`===` on strings is `==` (D14).** It differs from the JVM for two equal strings that are distinct objects.

## Review

A fresh adversarial review on 2026-11-16 (the agent workflow's review step), after the ten groups had merged: about forty `.prism` probes over the eleven points above and the orchestrator's list (counts across calls, assignments, callees that assign the field they were lent, templates, `when` subjects, `for` loops, closures, lists mutated while an element is held, early `return`, `break`, `continue`, `?:`, raises with `PRISM_ERROR_RETURNS=1` in `main` and in event handlers, kept parameters restarted alone, remembered strings, literals of retired modules held by objects, lists, states, words and compositions across a reload, literals loaded from the build cache, sizes past 2^31 - 1 bytes), each under `--check-allocations` both ways; Kotlin 2.1.10 run offline from the local Maven cache (JDK 21) as the oracle for fidelity. No probe read freed, uninitialized or wrong memory through a string. Each fix has its own commit ("Fix ... in strings-as-objects") and fixture.

- **R1. `ignoreCase` compared units where the JVM compares scalars.** `"𐐨".equals("𐐀", ignoreCase = true)` was `false`: the two DESERET letters share their high half and their low halves are no letters, so a comparison unit by unit fails; Kotlin on the JVM calls `String.regionMatches(true, ...)`, whose `compareToCIImpl` compares two units that differ again as the scalars they belong to, a surrogate joined with its other half inside the same region. Both compiled with different results, in `equals`, `regionMatches`, `indexOf`, `lastIndexOf`, `contains`, `startsWith`, `endsWith` and `replace` (found by the comparison of the generator with Kotlin, and 4,000 random cases of twelve operations against Kotlin). Fix: `regions_match_ignoring_case` in `compare.rs`, one unit of lookahead and one of lookbehind, no allocation; a requirement of its own, "Ignoring Case Compares Scalars Where Units Differ", and its fixture. *Cost:* none on a path without `ignoreCase`; with it, two branches per mismatching unit.
- **R2. `toIntOrNull` read ASCII digits only.** Kotlin's `digitOf` is `Character.digit(c, 10)`, so `"٣".toIntOrNull()` is 3 and `"９".toInt()` 9; Prism gave `null` and a number format error. The design had stated it as a difference to keep until category tables exist, but D-017 makes it a bug, and a table of the 37 runs of decimal digits of the Basic Multilingual Plane (taken from JDK 21) is all it needs. Fix in `convert.rs`; requirement "Digits of Other Scripts" and its fixture. *Cost:* a binary search over 37 entries per non-ASCII unit; ASCII digits take one comparison more than before.
- **R3. The generator's oracle was never compared with Kotlin; it is now.** 2,000 programs (23,789 lines) written by `PRISM_STRING_KOTLIN` ran under Kotlin 2.1.10: every line agreed except a lone surrogate printed (`?` on the JVM, U+FFFD here, as stated), `===` on two equal strings made apart (D14: 54 lines) and R1 (one line). After R1 the oracle compares ignoring case as the JVM does, and the generator gained what it was thin on: `String + Any?` and template parts of every built-in type (`Int`, `Long`, `Double` texts with exponents, `Boolean`, `Char`), strings as `when` subjects matched against their own text as a literal of `\u` escapes, `startsWith` and `regionMatches` ignoring case, an Arabic-Indic digit and `+` in its alphabet. Again 2,000 programs (23,838 lines) against Kotlin with `===` read as `==`: no difference. Runs against Prism: 38,276 programs before the extension and 42,940 after it (`PRISM_FUZZ_SECONDS` of 240 and 200), none failing, every one under the allocation check.
- **R4. Documents.** The guide's list of what is as in Kotlin said `===` is identity except for some data classes; it now says strings too (D14). An app session's edited screen (`editing-the-row-layout-keeps-the-list.screen.prism.v2`) kept a redundant `.clone()` of a string that the screen itself had dropped.

**Not bugs, checked.** The library's edge cases against Kotlin, one program of 166 lines: empty needles and haystacks, negative and too large indices of `indexOf` and `lastIndexOf`, `substring*` with empty delimiters and missing values, `padStart` with a high surrogate, `trim` over every Kotlin whitespace (U+0085, U+200B and U+FEFF are not), `lowercase` and `uppercase` of `ß`, `ﬁ`, `İ`, final sigma, `ǅ`, Cherokee and Deseret, `toIntOrNull` at both limits, with signs, spaces, underscores and `0x`, 22 forms of `toDoubleOrNull`, `replace` with an empty pattern, `repeat(0)`, `compareTo` of a pair against U+E000 and of a lone half against a pair, `hashCode` of pairs and lone halves: all agree but the two fixed above. The canonical form (a pair cut by `substring`, `repeat`, templates with an empty part, `Char` concatenation, `replace`, `for` over the units, text over 64 units with breadcrumbs) agrees with Kotlin and with the same text made in one piece. The ported string lines of the study programs (`calc.kt`'s parser, `chat.kt`'s `formatTime`, `feed.kt`'s `repeat(6).trim()`, `settings.kt`'s checks, `todo.kt`'s `add`) print what Kotlin prints; what still differs because of strings is only the import lines and the functions not yet written (`split`, `lines`, `StringBuilder`, `Regex`, `format`). No case of the corpus expects `E5001`, `E4017`, `E5005`, `E4028`, `E5007` or `E4037` about a string. The note "Scenarios Written Before Strings Were Shared" stays rather than a rewrite: about sixty main-spec scenarios of `ownership` name strings among other values, the rewrite would not be mechanical, and the note is bounded by its six codes.

**Sanitizers.** The nightly workflow runs neither; run here with the installed nightly toolchain: `MIRIFLAGS=-Zmiri-disable-isolation cargo +nightly miri test -p prism-runtime --lib string::` (eight of its 17 tests passed with no undefined behaviour, among them creation, comparison, conversion, the literal's layout and the joining of halves; the ninth, every position of every generated text, had not finished after an hour and was stopped; `compare` and `convert` ran again after R1 and R2: four tests, clean), and `RUSTFLAGS=-Zsanitizer=address cargo +nightly test -p prism-runtime --target aarch64-apple-darwin`: the 106 tests of the library and four of the five integration binaries (54 tests) clean; `pool_stress` stopped at its out-of-memory case, whose request of 2^63 bytes the sanitizer's allocator refuses by default (`allocator_may_return_null=0`), unrelated to strings.

**Costs.** `app_frame_timing` (release, one run, load average about 20; instructions do not depend on it): every frame within 2% of its record (toggle +0.86%, typing +0.99%), allocations of the median frame 3 against the record of 3, live allocations constant over clicks and toggles; across a script of 300 edits, 30 items added, toggled and removed, the todo app exits clean under the allocation check with 2,490 live allocations at the end, so the frame's allocation removed at group 3 is the node's copy of its text, not a leak. The breadcrumbs' cost (least sure decision 1) is confirmed from `create_model`'s figures: 0.11 to 0.17 ns per byte over the count alone, and an index of 1.4% to 5.9% of the text's bytes; not measured again. `string_timing` and `compile_timing` were not run again: the machine was busy, and the review changed neither the code a program compiles to nor the compiler.

**Found, not fixed: older than this change.** A composable with an owned function parameter (`compose fun Row(onPick: () -> Unit)`) whose argument writes a remembered state, called from a button's handler, ends in `composition misuse: stale observation record` at `78af6163` and in a segmentation fault after this change, with an `Int` state as with a `String` one; `onPick: &() -> Unit`, as the examples write it, works. Not caused by strings and outside the ownership machinery this change may touch; a `ROADMAP.md` line.

## Migration Plan

The task groups, each committing with the suite green:

1. Reconcile with `main` and the two neighbours (D22).
2. `prism-object` and the runtime's string module, beside the old one, with its differential tests.
3. A string is one word: the backend's representation, the old module deleted, every entry point of the three runtimes, the Rust tests. Positions become units here, which no fixture observes; the checker still moves strings, which is a valid use of a counted object, so no fixture changes but layouts.
4. Sharing in the checker and the MIR; the fixtures converted (D23); snapshots blessed.
5. Unguarded fields and borrows of them (D11); class properties (D12).
6. Kotlin's text semantics: character literals and escapes, `compareTo`, `hashCode()`, `for`, `String + Any?`.
7. `Any`, lists and states (D14).
8. Composables and the toolkit (D13, D18); the frame records.
9. The library (D20).
10. Measurements, timing shapes, documents.

Rollback is by revert, group by group, up to group 2; from group 3 the old layout is gone and a fix goes forward.

## Open Questions

- Whether the three new run-time errors get `PanicKind`s of their own or reuse `StringIndexOutOfRange` and a generic one; `error-returns` replaces the kinds with exception classes either way.
- Whether `prism_rt_string_character` gets an inline ASCII path in generated code. The call costs about 1 ns more than the load it wraps; inlining is more code per `s[i]`. `string_timing` and the `string-shares` shape decide after this change.
