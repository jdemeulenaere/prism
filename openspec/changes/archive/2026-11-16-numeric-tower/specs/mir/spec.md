## ADDED Requirements

### Requirement: Number Constants Carry Their Type
A number constant MUST have one of the six number types. The dump MUST print an `Int` and a `Double` constant as before (`const 1`, `const 1.5`), a `Long` as `const 1L`, a `Float` as `const 1.5f`, and a `Byte` or a `Short` with its type (`const 1 as Byte`).

#### Scenario: Constants of every number type
- **WHEN** `prism dump-mir` runs on `fun f(): Long { val a: Long = 1; val b: Byte = 2; val c = 1.5f; val d = 3; return a }`
- **THEN** the body assigns `const 1L`, `const 2 as Byte`, `const 1.5f` and `const 3`

### Requirement: Number Conversions Are Rvalues
A number conversion, written (`n.toLong()`) or added for an operand of a mixed operation, MUST lower to a conversion rvalue assigned to a place of the target type, printed `convert <operand> as <type>`, and MUST NOT end a block. The two operands of a binary operator MUST have one type.

#### Scenario: A mixed addition converts its narrower operand
- **WHEN** `prism dump-mir` runs on `fun f(n: Int, l: Long): Long = n + l`
- **THEN** the body's one block assigns `convert copy _1 as Long` to a temporary of type `Long`, adds that temporary and `_2`, and returns

### Requirement: Bit Functions Lower to Bit Operators
A call of a built-in bit function MUST lower to the bit operator rvalue of its operation, printed with `&`, `|`, `^`, `<<`, `>>` for `shr` and `>>>` for `ushr`; `inv()` MUST lower to `^` with the constant `-1` of the operand's type.

#### Scenario: Bit operators in the dump
- **WHEN** `prism dump-mir` runs on `fun f(a: Int, b: Int): Int = (a shl 2 xor b).inv() ushr 1`
- **THEN** the body computes `copy _1 << const 2`, then `^` with `copy _2`, then `^` with `const -1`, then `>>> const 1`

## MODIFIED Requirements

### Requirement: Composed MIR
After borrow checking, the MIR of every file MUST be composed. A composable body MUST take the composer and its change words as `Long` arguments after its declared ones, start its body group first and end it before every return, and every composable call MUST pass the caller's composer and change words for the callee. Composed MIR MUST hold no region marker and MUST be well formed.

#### Scenario: Composer passed to composable calls
- **WHEN** `compose fun Label(n: Int) {}` and `compose fun Screen() { Label(1) }` are compiled
- **THEN** `prism dump-mir --composed` shows the call of `Label` passing `Screen`'s composer and a change word marking its argument static

#### Scenario: A composable lambda takes the composer
- **WHEN** `compose fun Column(content: compose () -> Unit) { content() }` and `compose fun Screen() { Column { } }` are composed
- **THEN** the body `main::Screen#closure0` takes a composer and a change word, and `Column`'s call of `content` passes them
