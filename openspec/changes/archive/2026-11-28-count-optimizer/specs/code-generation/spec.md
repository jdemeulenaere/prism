## MODIFIED Requirements

### Requirement: Frames Record What They Hold
A body that holds a value needing a drop across a point that can raise MUST keep a shadow frame in its stack frame: a link to the previous one, the address of a static table naming each record's drop glue and kind, and one word per record, set when its value is written whole and cleared when it is moved or dropped. The table MUST list the records in the order a `return` drops them. A lent value MUST have no record. A body that holds no such value MUST keep none.

#### Scenario: A frame and its records in the IR dump
- **WHEN** `fun g() {}` and `fun f(s: String) { val t = s + "!"; g(); println(t) }` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` links a shadow frame whose table has a record for `t` and none for the lent `s`, sets the record of `t` after the concatenation, clears it before `t`'s drop, and unlinks the frame before it returns

#### Scenario: No frame without a value to release
- **WHEN** `fun half(n: Int): Int = n / 2` and `fun first(xs: &List<Int>): Int = xs[0]` are declared and `prism dump-clif main.prism` runs
- **THEN** neither function links a shadow frame nor defines a table

#### Scenario: A temporary moved before anything can raise
- **WHEN** `fun take(s: String): Int = s.length` and `fun f(): Int = take("a" + "b")` are declared and `prism dump-clif main.prism` runs
- **THEN** `take` neither records nor releases `s`, which it is lent; `f` records the concatenation's temporary across the call and releases it after the call, the one case where the lent convention moves a record from the callee to the caller

#### Scenario: A member of a class links no frame
- **WHEN** `class Counter { var count: Int = 0; fun bump(by: Int): Int { count += by; return count } }` is declared and `prism dump-clif main.prism` runs
- **THEN** `Counter.bump` links no shadow frame and releases nothing: its receiver is lent

### Requirement: Owned Arguments Are Recorded Before the Entry Check
A body MUST link its shadow frame and set the records of the arguments it owns (single-owner values, and the value parameters of constructors and initializers) before its stack check, so that an error raised at its entry releases them. A body whose only records are its arguments and that has no point past its entry that can raise MUST link its frame only on the failing path of that check. A lent argument MUST NOT be recorded.

#### Scenario: An argument released by an error at the entry
- **WHEN** `struct Label { val text: String }` and `fun size(l: Label): Int = 1` are declared and `prism dump-clif main.prism` runs
- **THEN** `size` links a shadow frame recording `l` only in the cold block where its stack check fails, before raising, and its other path stores nothing for it

#### Scenario: A lent argument is not recorded
- **WHEN** `fun name(s: String): String = s` is declared and `prism dump-clif main.prism` runs
- **THEN** `name` links no shadow frame, defines no table, and retains `s` once for its result

### Requirement: A Share Is a Pointer to the Contents of a Counted Allocation
An `Rc<T>` value MUST be a non-null pointer to the contents of one object, made by the runtime where the share is constructed. Reads through a share MUST be those of a box. `Rc<T>?` MUST stay one pointer, `null` being 0. A clone MUST add one reference to the count word in place, with no glue. Dropping a share MUST call `prism_rt_object_release` with it, or `prism_rt_object_release_at`, the one drop glue of every `Rc` type, with its place's address.

#### Scenario: Share glue in the IR dump
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `struct Todo { val title: String }` and `fun f(t: Rc<Todo>): Int { val u = t.clone(); return 1 }`
- **THEN** `main::f` adds 65536 to the count word, 16 bytes before the contents, in place, and drops the clone `u` by subtracting it in place, with a call of `prism_rt_object_release` only where the count was one; its parameter is lent and never released; the dump prints no `main#clone(Rc<main::Todo>)`, no `main#drop(Rc<main::Todo>)` and no `main#drop(main::Todo)`

### Requirement: Words Are Retained in Place and Released by the Runtime
Cloning an `Any` held in a local MUST, when the word is a reference, add one reference to its object's count word in place, and copy the word. Dropping one MUST test the word in place and call `prism_rt_object_release` only when it is a reference: `null` and an immediate MUST cost no call. The drop, clone and equality glue of the type `Any` MUST be the runtime's `prism_rt_word_release_at`, `prism_rt_word_clone_at` and `prism_rt_word_equals_at`: no unit generates glue for `Any` itself.

#### Scenario: Counting a word in the IR dump
- **WHEN** `fun f(x: &Any): Any { val y = x.clone(); return y }`, `fun g(x: &Any) { val y = x.clone() }` and `fun h(x: Any) {}` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` adds 65536 to the 8 bytes found 16 before the address in the word, on a path taken only when the word is a reference (not 0, bit 0 clear); `g` calls `prism_rt_object_release` once with its clone, on such a path too; `h`, which is lent its parameter, calls no release; and the dump prints no `main#drop(Any)` and no `main#clone(Any)`

#### Scenario: Glue of a list of words
- **WHEN** `fun f(xs: List<Any?>): List<Any?> = xs.clone()` is declared and `prism dump-clif main.prism` runs
- **THEN** `main#clone(List<Any?>)` and `main#drop(List<Any?>)` call `prism_rt_word_clone_at` and `prism_rt_word_release_at` for each element, and no other glue

### Requirement: Sharing and Releasing a String
A share of a string place MUST load the reference and add one reference to its object's count word in place, with no call, after a test for `null` when the place is a `String?`. A drop of a string MUST call `prism_rt_object_release`, or `prism_rt_object_release_at` as drop glue. No unit MUST generate drop, clone or equality glue for `String` itself.

#### Scenario: A share is counted in place
- **WHEN** `fun twice(s: String): String { var t = s; t = t + s; return t }` is declared and `prism dump-clif main.prism` runs
- **THEN** the body of `twice` adds to a count word in place where `t` is initialized, calls the runtime's concatenation once and its object release where the string `t` holds is replaced and where `t` is dropped, and calls no clone function; `s` is lent and never released (a `val t = s` would be a lent copy of it, with no count at all)
