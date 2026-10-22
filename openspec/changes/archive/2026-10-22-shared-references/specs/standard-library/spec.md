## MODIFIED Requirements

### Requirement: Built-In Types and Their Members Need No Import
The built-in types `Int`, `Double`, `Bool`, `Char`, `String`, `Unit`, `Nothing`, `List`, `Heap`, `Rc` and `Range`, and their members, MUST be in scope in every workspace file without an import. A built-in type's members MUST be the compiler's built-in members (`clone()`, `unbox()`) and the extensions that the member module `/prism/core` declares on it, intrinsic or written in Prism.

#### Scenario: Members need no import
- **WHEN** a file without imports declares `fun f(xs: &mut List<Int>, s: &String): Int { xs.add(1); if (xs.isEmpty()) return 0; return xs.size + s.length + 42.toString().length + xs.indexOf(1) + xs.indices.end }`
- **THEN** the file typechecks

#### Scenario: An extension of a built-in type from another module is imported
- **WHEN** a file without imports declares `fun f(): Int { val d = 16.dp; return 0 }`
- **THEN** the type checker emits `E4006` for `dp`, with help naming `import /prism/compose/ui`

#### Scenario: A share needs no import
- **WHEN** a file without imports declares `fun f(r: &Rc<String>): Rc<String> = r.clone()` and `fun g(): Int = Rc(1)`
- **THEN** the file typechecks
