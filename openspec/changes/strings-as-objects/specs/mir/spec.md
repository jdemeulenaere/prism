# Spec Delta: mir

## ADDED Requirements

### Requirement: Sharing a String Is One Statement
A consuming use of a place of type `String` or `String?` MUST lower to one share rvalue of that place, printed `share <place>`, which ends no block and leaves the place initialized; a temporary of string type MUST be moved. A binding of string type MUST be dropped where its scope ends on every path, with no drop flag: no path moves out of it.

#### Scenario: A string used twice
- **WHEN** `fun take(s: String): Int = s.length` and `fun f(s: String): Int { val t = s; return take(s) + take(t) }` are declared and `prism dump-mir --elaborated main.prism` runs
- **THEN** the body of `f` assigns `t` from `share s`, passes `share s` and `share t` to the two calls, and drops `t` and `s` once each before it returns, with no drop flag

### Requirement: A Borrow of a Var String Field Borrows a Temporary Share
A shared borrow of a place whose last field is a `var` field of string type MUST lower to a share of that place into a temporary and a borrow of the temporary, with no access statement; the temporary MUST be dropped where the access of a guarded field would end. A write of such a field MUST be a plain assignment followed by the drop of the old value, with no access statement.

#### Scenario: A var string field lent and written
- **WHEN** `struct Holder { var name: String }` and `fun show(text: &String) {}` are declared and `fun f(h: &Holder) { show(h.name); h.name = "new" }` is dumped with `prism dump-mir main.prism`
- **THEN** the body shares `(*h).name` into a temporary, passes a borrow of the temporary to `show`, drops the temporary after the call, and assigns `(*h).name` with no `access begin` or `access end` statement

### Requirement: A For Loop Over a String Walks Its Units by Index
A `for` loop over a string MUST lower to a share of the string into a temporary, a read of its length, and a loop over the indices from 0 to the length that reads each unit with the built-in string-character call on the temporary, which is dropped after the loop on every exit.

#### Scenario: A loop over a string
- **WHEN** `fun f(s: &String): Int { var n = 0; for (c in s) { if (c == 'a') { n += 1 } }; return n }` is dumped with `prism dump-mir main.prism`
- **THEN** the body shares `*s` into a temporary before the loop, reads the temporary's length once, calls the string-character function with the temporary and the index in the loop, and drops the temporary after it
