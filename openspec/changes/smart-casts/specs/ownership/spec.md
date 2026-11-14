# Spec Delta: ownership

## ADDED Requirements

### Requirement: A Narrowed Path Is the Value It Narrows
Consuming a narrowed path MUST move the value it is a view of: a narrowed whole local or by-value parameter moves that binding, so a later use of it is `E5001`, and a narrowed field path, top-level value or path through a borrow is `E4017` as its unnarrowed read is, with the same help. A narrowed `Copy` value is copied. Narrowing MUST NOT make any value movable that was not, nor leave a binding usable after its payload moved.

#### Scenario: Moving a narrowed parameter moves the parameter
- **WHEN** `fun take(s: String) {}`, `fun show(s: &String?) {}` and `fun f(s: String?) { if (s == null) return; take(s); show(s) }` are checked
- **THEN** the borrow checker emits `E5001` at `s` in `show(s)`, labelling `take(s)` as where the value moved

#### Scenario: A narrowed field cannot be moved
- **WHEN** `struct User { val nick: String? }` and `fun f(u: User): String { if (u.nick == null) return ""; return u.nick }` are checked
- **THEN** the type checker emits `E4017` for `u.nick`, with help suggesting `&u.nick` or `u.nick.clone()`, while `return u.nick.clone()` typechecks

#### Scenario: A narrowed Copy value is copied
- **WHEN** `fun f(n: Int?): Int { if (n == null) return 0; val a = n; val b = n; return a + b }` is checked
- **THEN** the file passes the type checker and the borrow checker
