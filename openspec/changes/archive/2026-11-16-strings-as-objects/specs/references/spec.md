# Spec Delta: references

## ADDED Requirements

### Requirement: A Var String Field Is Not Guarded
A `var` field or property whose declared type is `String` or `String?` MUST NOT be guarded: reading, borrowing or writing it MUST take no access and MUST never raise `field accessed while borrowed`. A write MUST compute the new value first and run no program code between releasing the old reference and storing it. A field of another type that is not `Copy` MUST stay guarded, one whose declared type is a type parameter included, whatever it is instantiated with.

#### Scenario: A callee assigns the field it was lent
- **WHEN** `struct Holder { var name: String }` and `fun show(text: &String, h: &Holder) { h.name = "new"; println(text) }` are declared and `fun main() { val h = Holder("old"); show(h.name, h); println(h.name) }` runs with `--check-allocations`
- **THEN** stdout is `old` and `new`, one per line, and the exit status is 0

#### Scenario: A class's var string property
- **WHEN** `class Profile(var name: String)`, `fun rename(p: Profile): Int { p.name = p.name + "!"; return p.name.length }` and `fun show(text: &String, n: Int) { println(text); println(n) }` are declared and `fun main() { val p = Profile("Ada"); show(p.name, rename(p)); val t = p.name; println(t) }` runs with `--check-allocations`
- **THEN** stdout is `Ada`, `4` and `Ada!`, one per line, and the exit status is 0

#### Scenario: A state's string stays guarded
- **WHEN** `fun clear(s: &MutableState<String>) { s.value = "" }` and `fun show(text: &String, s: &MutableState<String>) { clear(s); println(text) }` are declared and `fun main() { val s = mutableStateOf("old"); show(s.value, s) }` runs
- **THEN** stderr holds `panic: field accessed while borrowed`, and the exit status is 101: the state's field has the type of a type parameter

### Requirement: A Shared Borrow of a Var String Field Lends a Share
A shared borrow of a place whose last field is a `var` field of type `String` or `String?`, written with `&` or implicit (an argument, a receiver, an operand, a template part, a printed argument), MUST borrow a temporary holding a reference to the string read at that point, living until the statement ends, or the block of the `val` or `var` it initializes. A later write of the field MUST NOT change what the borrow reads. A `&mut` borrow MUST be the field's own address.

#### Scenario: An earlier operand keeps its value
- **WHEN** `struct Holder { var name: String }` and `fun rename(h: &Holder): String { h.name = "new"; return "!" }` are declared and `fun main() { val h = Holder("old"); println("${h.name}${rename(h)}"); h.name = "old"; println(h.name + rename(h)); h.name = "old"; println(h.name == rename(h)); println(h.name) }` runs with `--check-allocations`
- **THEN** stdout is `old!`, `old!`, `false` and `new`, one per line, and the exit status is 0

#### Scenario: A written borrow keeps the string it read
- **WHEN** `struct Holder { var name: String }` and `fun grow(s: &mut String) { *s = s + "!" }` are declared and `fun main() { val h = Holder("old"); val r = &h.name; h.name = "later"; println(r); grow(&mut h.name); println(h.name) }` runs with `--check-allocations`
- **THEN** stdout is `old` and `later!`, one per line, and the exit status is 0

### Requirement: Strings Given to Composables Are Never Rejected
A string given to a reference parameter of a composable MUST be passed as its address when its place is durable. Any other string MUST be kept by the group open at the call: a reference to it, or the temporary itself, kept while it equals the one kept there by `==` and replaced otherwise, the old one released at the end of the pass. Such an argument MUST NOT be rejected with `E4037`, and a local given this way MUST NOT be moved: it stays usable.

#### Scenario: A var field, a local and a getter's result shown in a label
- **WHEN** `struct Box { var title: String, val name: String }`, `fun Box.label(): &String = &name` and `compose fun Label(s: &String) { println(s) }` are declared, and `compose fun Screen(b: &Box, local: String) { Label(b.title); Label(local); Label(b.label()); println(local.length) }` is composed by `fun main() { val b = Box("t", "n"); val c = composition { Screen(b, "loc") } }` under `--check-allocations`
- **THEN** stdout is `t`, `loc`, `n` and `3`, one per line, and the exit status is 0: nothing is `E4037` or `E5001`, and the composition releases what it kept when it is dropped

#### Scenario: An equal string keeps its slot
- **WHEN** `compose fun Label(s: &String) { println("label") }` and `compose fun Screen(n: &MutableState<Int>) { Label("n is ${n.value / 10}") }` are declared and `fun main() { val n = mutableStateOf(1); val c = composition { Screen(n) }; n.value = 2; c.recompose(); n.value = 10; c.recompose() }` runs with `--check-allocations`
- **THEN** stdout is `label` and `label`: the second pass makes an equal string, which leaves `Label` skipped, and the third makes another one

### Requirement: Closures the Composition Keeps Capture Strings by Pointer or by Share
A closure the composition keeps (`references`, "Kept Closures") MUST capture a string by pointer when its place is durable and by a reference to the string otherwise, never `E4037` or `E4028` for being a string. Two such closures with the same code MUST be equal when each string capture equals the other's by `==`.

#### Scenario: A handler that captures a local string
- **WHEN** `compose fun Row(onClick: &() -> Unit) { println("row") }` and `compose fun Screen(n: &MutableState<Int>) { val label = "item ${n.value / 10}"; Row(onClick = { println(label) }) }` are declared and `fun main() { val n = mutableStateOf(1); val c = composition { Screen(n) }; n.value = 2; c.recompose() }` runs with `--check-allocations`
- **THEN** stdout is `row`, once: the second pass builds a handler whose captured string equals the kept one's, so `Row` is skipped

## MODIFIED Requirements

### Requirement: Arguments That Do Not Outlive a Composable Are Rejected
A reference argument of a composable call that is not a string ("Strings Given to Composables Are Never Rejected"), is not durable, not reached through an `Rc` after its last step that is not durable, and not moved MUST be rejected with `E4037`, naming the parameter and the composable, labelling the step that is not durable, with help naming the fixes that apply (for a `var` field, first a `val` field holding a `MutableState`; then an `Rc`, the containing object, a copy or a clone, or `remember`), in one snippet when that step starts at the argument.

#### Scenario: An element of a state's list rejected
- **WHEN** `struct Todo { val id: Int, val title: String }` and `compose fun Row(t: &Todo) { }` are declared and `compose fun Rows(items: &SnapshotStateList<Todo>) { for (t in items) { Row(t) } }` is checked
- **THEN** the type checker emits `E4037` at `t` in `Row(t)`, saying that the argument for `t` may not outlive `Row`, labelling the borrow returned by `next`, with help suggesting `List<Rc<T>>` or passing the object that holds it, and no clone, since `Todo` is not `Clone`: a state list changes in place

#### Scenario: A var field and a field of a local rejected
- **WHEN** `struct Box { var title: String, val name: String }` and `compose fun Label(s: &String) { println(s) }` are declared, `compose fun A(b: &Box) { Label(b.title) }` and `compose fun B() { val b = Box("a", "b"); Label(b.name) }` are composed by `fun main() { val box = Box("a", "b"); val c = composition { A(box); B() } }` under `--check-allocations`
- **THEN** stdout is `a` and `b`, one per line, and the exit status is 0: a string is never rejected; with `List<Int>` in place of `String` (`Label(s: &List<Int>)`, `Box(listOf(1), listOf(2))`), the type checker emits `E4037` in `A`, labelling the `var` field `title`, and in `B`, labelling the owned local `b`, each with help suggesting a clone (`b.title.clone()`) or remembering the value

#### Scenario: A model's var field shown in a Text
- **WHEN** `struct Profile { var name: String = "Ada" }` is declared and `compose fun Screen() { val profile = remember { Profile() }; Text(profile.name) }` is shown by `runApp(width = 200, height = 100) { Screen() }` in a headless run whose script dumps
- **THEN** the dump shows the text `"Ada"`, and the exit status is 0: the composition keeps a reference to the string the `var` field holds

### Requirement: Captures of a Composition's Content Are Durable
In the content of a composition (a closure given to `composition`, `setContent` or `runApp`) and in composable lambdas it encloses, a capture of the content MUST be a durable root, there only (outside the content the captured local keeps its own durability): what it owns belongs to the composition, and what it borrows stays borrowed while the composition is used (references, "Compositions Hold the Borrows of Their Content").

#### Scenario: Root content passes what it captures
- **WHEN** `struct Item { val id: Int, val title: String }` and `compose fun Show(i: &Item, t: &MutableState<Int>) { println("${i.title} ${t.value}") }` are declared and `fun main() { val item = Item(1, "a" + "b"); val t = mutableStateOf(0); val c = composition { Show(item, t) }; t.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `ab 0`, `ab 1` and `true`, one per line, and the exit status is 0

#### Scenario: A composable's own local captured by a composition's content is still moved
- **WHEN** `compose fun Show(s: &String) { println(s) }` and `compose fun Hook(onCall: &() -> Unit) { }` are declared and `compose fun A(n: Int) { val s = "number $n"; Show(s); Hook(onCall = { val c = composition { println(s) } }) }` is composed by `fun main() { val c = composition { A(3) } }` under `--check-allocations`
- **THEN** stdout is `number 3` and the exit status is 0: `Show` is given a reference to the string, which stays usable; with `val s = listOf(n)`, `Show(s: &List<Int>)` and the content printing `s.size`, the borrow checker emits `E5001` at `s` in the content: `s` is durable inside the content only, so `Show(s)` moves it into the composition

### Requirement: Observable Reads Are Durable
The result of a call of a function or getter annotated `@ObservableRead` (standard-library, "Observable Reads") MUST be a durable root for composable arguments and the captures of kept closures, whatever its receiver, with the steps below it classified as for any durable place. A borrow returned by any other call MUST stay not durable (`E4037`).

#### Scenario: A getter without the annotation rejected
- **WHEN** `struct Box { var title: String }`, `fun Box.name(): &String = &title` and `compose fun Label(s: &String) { println(s) }` are declared and `compose fun A(b: &Box, s: &MutableState<String>) { Label(s.value); Label(b.name()) }` is composed by `fun main() { val b = Box("t"); val s = mutableStateOf("v"); val c = composition { A(b, s) } }` under `--check-allocations`
- **THEN** stdout is `v` and `t`, one per line, and the exit status is 0: a string returned by a getter is kept by the composition; with `List<Int>` in place of `String`, the type checker accepts `Label(s.value)` and emits `E4037` at `b.name()`, labelling a borrow returned by `name`

#### Scenario: An element of a state's value given to a composable
- **WHEN** `struct Todo { val id: Int, var done: Bool }`, `compose fun Row(t: &Todo) { }` and `compose fun Button(onClick: &() -> Unit) { }` are declared and `compose fun Rows(items: &MutableState<List<Todo>>) { for (t in items.value) { Row(t); Button(onClick = { t.done = true }) } }` is checked
- **THEN** the file typechecks: the state's value is an observable read, its elements durable, so `Row` is given a pointer and the closure captures one

### Requirement: Temporaries and Owned Locals Are Moved Into the Composition
A reference argument of a composable call that is not a place, or that is a whole owned local or by-value parameter of the caller, MUST be moved into the composition at the call (copied when `Copy`, and given another reference when a string, which leaves the local usable) and kept by the group open at the call until the call runs again, the replaced value released at the end of that pass. A later use of a moved local, which is never a string, MUST be `E5001`, with a note that a composable keeps what it is given and help suggesting `remember` or `.clone()`.

#### Scenario: A template and a local given to a composable
- **WHEN** `compose fun Label(s: &String) { println(s) }` is declared and `fun main() { val c = composition { val n = 2; Label("count $n"); val label = "x" + "y"; Label(label) } }` runs with `--check-allocations`
- **THEN** stdout is `count 2` and `xy`, one per line, and the exit status is 0

#### Scenario: A local used after a composable kept it
- **WHEN** `compose fun Label(s: &String) { println(s) }` is declared and `compose fun Two() { val label = "x" + "y"; Label(label); Label(label) }` is composed by `fun main() { val c = composition { Two() } }` under `--check-allocations`
- **THEN** stdout is `xy` and `xy`, one per line, and the exit status is 0; with `val label = listOf(1, 2)` and `Label(s: &List<Int>)`, the borrow checker emits `E5001` at the second `label`, with a note that a composable keeps what it is given and help suggesting `remember { ... }`

### Requirement: Borrows of Guarded Fields Hold an Access
A `var` field whose type is neither `Copy` (a type parameter unless bounded by `Copy`) nor a string MUST be guarded. A borrow of a guarded field, or of a place reached through one, MUST hold an access to the guarded fields its path crosses (the innermost of each run with no dereference or element between), exclusive for a mutable borrow or `mut fun` receiver ending at that field and shared otherwise, until its statement ends, or the block of the `val` or `var` it initializes.

#### Scenario: Iterating a field while replacing it through an alias
- **WHEN** `struct Bag { var items: List<String> }` is declared and `fun clear(a: &Bag, b: &Bag) { for (s in a.items) { b.items = listOf() } }` and `fun main() { val bag = Bag(listOf("x")); clear(bag, bag) }` run
- **THEN** stderr is `panic: field accessed while borrowed` and the location of `b.items` in the assignment, and the exit status is 101

#### Scenario: A borrow bound to a val holds its access to the block's end
- **WHEN** the `Bag` above is declared and `fun f(a: &Bag, b: &Bag) { val first = &a.items[0]; b.items.add("y"); println(first) }` and `fun main() { val bag = Bag(listOf("x")); f(bag, bag) }` run
- **THEN** stderr is `panic: field accessed while borrowed` and the location of the call of `add`, and the exit status is 101

#### Scenario: Accesses end with their statement
- **WHEN** the `Bag` above is declared and `fun f(a: &Bag, b: &Bag) { println(a.items.size); b.items = listOf("y", "z"); println(a.items.size) }` and `fun main() { val bag = Bag(listOf("x")); f(bag, bag) }` run with `--check-allocations`
- **THEN** stdout is `1` and `2`, one per line, and the exit status is 0

### Requirement: Template Parts Are Borrowed Until the Template Is Built
A template MUST read each `String` part in place, through a shared borrow that lasts until the template's result is built, and MUST NOT move it; a `var` string field lends a share instead, and a computed part is a temporary living until the end of the enclosing statement. A part whose evaluation needs a mutable borrow of a string that an earlier part of the same template borrows MUST be rejected as a borrow conflict (`E5003`), as for the operands of `+`.

#### Scenario: Borrowed parts stay usable
- **WHEN** `fun f(s: String, r: &mut String): String { val t = "$s and $r"; *r = t; return s }` is checked
- **THEN** the file typechecks and borrow-checks successfully

#### Scenario: A later part mutating a borrowed part rejected
- **WHEN** `fun grow(s: &mut String): Int { *s = s + "!"; return s.length }` and `fun f() { var s = "a"; val t = "$s ${grow(&mut s)}" }` are checked
- **THEN** the borrow checker emits `E5003` at `&mut s`, labelling the first part's borrow of `s` and its later use, where the template is built

### Requirement: Borrowed Values Cannot Be Assigned or Moved
While a borrow of a place is live, the borrow checker MUST reject an assignment to an overlapping place with `AssignToBorrowed` (`E5004`), and a move of an overlapping place with `MoveOutWhileBorrowed` (`E5005`). Re-pointing a reference variable MUST NOT count as an assignment to what it refers to.

#### Scenario: Assigning a borrowed value
- **WHEN** `struct User { var name: String }`, `fun print(n: &Int) {}` and `fun greet(s: &String): Int = 1` are declared, and a body runs `var x = 1; val r = &x; x = 2; print(r)`, or `var u = User("a"); val n = &u.name; u.name = "b"; greet(n)`, or `var w = User("a"); val v = &w; w.name = "b"; greet(v.name)`
- **THEN** the borrow checker emits `E5004` at `x` in `x = 2` and at `w.name` in the assignment, and accepts `u.name = "b"`: a borrow of a `var` string field lends a share of the string, which `n` still reads (D11 of `strings-as-objects`)

#### Scenario: Moving a borrowed value
- **WHEN** `fun take(s: String) {}` and `fun greet(s: &String): Int = 1` are declared and `fun f(s: String) { val r = &s; take(s); greet(r) }` is checked
- **THEN** the borrow checker emits `E5005` at `s` in `take(s)`, with help suggesting `s.clone()`

### Requirement: References Carry Their Borrows
A reference copied into another local, wrapped as a `(&T)?`, borrowed itself, reborrowed, or borrowed through for one of its referent's fields MUST keep the borrows it holds live for as long as the new reference is live. A value written through a reference MUST become held by what the reference points at. Re-pointing a `var` reference MUST end the borrows it held, from that point on.

#### Scenario: A copied reference keeps the borrow
- **WHEN** `fun print(n: &Int) {}` is declared and `fun f() { var x = 1; val r = &x; val r2 = r; x = 2; print(r2) }` is checked
- **THEN** the borrow checker emits `E5004` at `x` in `x = 2`

#### Scenario: Re-pointing a reference variable ends its old borrow
- **WHEN** `fun print(n: &Int) {}` is declared, and `fun f() { var a = 1; var b = 2; var r: &Int = &a; r = &b; a = 3; print(r) }` and `fun g() { var a = 1; var b = 2; var r: &Int = &a; r = &b; b = 3; print(r) }` are checked
- **THEN** the borrow checker accepts `f` and emits `E5004` at `b` in `b = 3` of `g`

#### Scenario: Re-pointing a mutable reference at the value it borrowed
- **WHEN** `fun bump(r: &mut Int) {}` is declared, and `fun f() { var x = 1; var r: &mut Int = &mut x; bump(r); r = &mut x; bump(r) }` and `fun g(c: Bool) { var x = 1; var r: &mut Int = &mut x; while (c) { bump(r); r = &mut x } }` are checked
- **THEN** the file passes `prism check`, because the new borrow of `x` replaces the old one, which `r` no longer holds once it is assigned

#### Scenario: A reborrow keeps its source borrowed
- **WHEN** `struct User { var name: String }` is declared and a body runs `var u = User("a"); val m = &mut u; val n = &mut m.name; u.name = "b"; *n = "c"`
- **THEN** the borrow checker emits `E5004` at `u.name`, because `n` borrows through `m`, which borrows `u`

#### Scenario: References of references
- **WHEN** `fun print(n: &Int) {}` is declared and `fun f() { var x = 1; var r = &x; val rr = &r; x = 2; print(rr) }` is checked
- **THEN** the borrow checker emits `E5004` at `x` in `x = 2`

#### Scenario: Writing a borrow through a reference
- **WHEN** `fun print(n: &Int) {}` is declared and `fun f() { var a = 1; var b = 2; var r: &Int = &b; val rr = &mut r; *rr = &a; a = 3; print(r) }` is checked
- **THEN** the borrow checker emits `E5004` at `a` in `a = 3`, because `r` now refers to `a`

#### Scenario: An optional borrow keeps the borrow
- **WHEN** `struct Profile { var tags: List<Int>? }` and `fun show(n: (&List<Int>)?) {}` are declared and a body runs `var p = Profile(null); val a: (&List<Int>)? = &p.tags; p.tags = null; show(a)`
- **THEN** the borrow checker emits `E5004` at `p.tags` in `p.tags = null`

### Requirement: Writes Inside a Lent Value Do Not Conflict With Its Loan
A shared access to a value MUST NOT conflict with an exclusive access lying within a guarded field the value holds without an indirection between (a hole of the shared access), in either order, since every borrow, write and glue walk into that field takes an access of its own. So anyone with a shared reference to a value reached through a guarded `var` field may write its `var` fields, as in Kotlin, while replacing the value, or a part outside its guarded fields, still conflicts.

#### Scenario: Writing inside a value lent from a guarded field
- **WHEN** `struct Sub { var name: String, var count: Int, var tags: List<String> }`, `struct Model { var sub: Sub, var items: List<String> }`, `fun Sub.rename(n: String) { name = n }`, `fun Sub.tag(t: String) { tags.add(t) }`, `fun Model.addItem(x: String) { items.add(x) }` and `fun rename(s: &Sub, n: String) { s.name = n }` are declared, and `main` renames `m.sub` through both, then calls `edit(m)`, where `fun edit(m: &Model)` calls `m.sub.rename("b")`, `m.sub.tag("t")`, `m.addItem("i")` and `rename(m.sub, m.sub.name + "c")`, sets `m.sub.count = 3` and prints the fields, with `--check-allocations`
- **THEN** stdout is `y` and `bc 3 1 1`, one per line, and the exit status is 0; so are a setter assigned through a guarded field (`h.box.value = "b"` with `var box: Box<String>`) and a method writing fields of a value reached through a share's guarded field

#### Scenario: Replacing a value while it is lent
- **WHEN** `struct Sub { val id: Int, var name: String }`, `struct Model { var sub: Sub }` and `fun swap(s: &Sub, m: &Model) { m.sub = Sub(2, "n"); println(s.name) }` are declared and `fun main() { val m = Model(Sub(1, "a")); swap(m.sub, m) }` runs
- **THEN** stderr is `panic: field accessed while borrowed` located at `m.sub` in `swap`, and the exit status is 101: `id` lies outside every guarded field of `Sub`; a write of `s.name` while the caller lends `m.sub.name` too, and `s.tags.add("q")` while the caller lends `m.sub.tags[0]`, fail the same way

#### Scenario: A mutable receiver past a guarded field holds it exclusively
- **WHEN** `struct Sub { var items: List<Int> }`, `struct Model { var sub: Sub }`, `mut fun Sub.shout() { items = listOf(items.size + 1) }` and `fun f(m: &Model) { m.sub.shout() }` are declared and `fun main() { val m = Model(Sub(listOf())); m.sub.shout(); println(m.sub.items[0]); f(m) }` runs
- **THEN** stdout is `1`, then stderr is `panic: field accessed while borrowed` located at the read of `items` in `shout`, and the exit status is 101: the receiver, a mutable borrow through a shared reference, holds `sub` exclusively, and the `mut fun`'s own reads of its fields are not told apart from another reference's; a method with a shared receiver writes the same fields
