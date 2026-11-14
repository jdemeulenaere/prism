# loops: Design Rationale

Decisions from `statements-and-loops` (agreed with the user in the borrow-checker roadmap exploration):

- **Kotlin's loop forms, as statements.** `while`, `do`/`while` and `for`/`in` are statements of type `Unit`, and `break` carries no value. Rust's `loop` expression with a break value was not adopted, since Kotlin users don't expect it.
- **`for` iterates only the built-in `Range` for now.** The iterable is evaluated once and read through references like a condition, and the loop variable is a fresh immutable `Int` in a scope level above the body, as parameters sit above a function body, so the body may shadow it. General iteration needs generics and traits.
- **The `do`/`while` condition sees the body's locals,** as in Kotlin. The `do` body must be braced.
- **Loops are not diverging.** `while (true)` with no `break` is still `Unit`, so a non-`Unit` function needs a value or `return` after it. Treating a literal-`true` loop as `Nothing` would only relax this, so it can be added later without breaking code.
- **`break` and `continue` are `Nothing`-typed expressions,** so `xs ?: break` works as in Kotlin. The type checker tracks loop depth per body, and a closure body starts at zero, so a jump can't leave a closure (`E4015`). Doing this in the checker keeps the parser free of context stacks and puts the rule next to the closure-boundary logic for compose contexts.
- **Labels (`break@outer`) are deferred.** They're additive, and Kotlin's syntax for them is fixed.

Decisions from `codegen-core` (planned autonomously on 2026-10-17, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **Loop evaluation follows the MIR shapes** (from `docs/architecture.md` §4). A `for` loop evaluates its range once into a hidden `Range` local and tests its latch against the last element before incrementing, so a range ending at the largest `Int` never overflows; `continue` in a `do`/`while` goes to its condition. These are runtime semantics shared by every tier.

Decisions from `collections` (planned autonomously on 2026-10-18, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **`for` iterates lists too, without a protocol** (D9, D10; supersedes "`for` iterates only the built-in `Range` for now" above). The iterable is a `Range` or a `List`, read through `&`, `&mut` and `Heap<T>` layers; over a list the variable is a `&T` (or `&mut T`) per element, and the list is borrowed for the whole loop. A user-visible iteration protocol waits for traits (`collections`, "Design Rationale").

Decisions from `operator-conventions` (planned autonomously on 2026-10-20 for part L1 of the review's agreed item A4, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`; the conventions themselves are in `operators`):

- **Other types iterate through a cursor protocol** (D11; supersedes "without a protocol" above). A `for` over any type other than `Range` and `List` calls its `iterator`, `hasNext` and `next` operators, the collection itself serving the protocol with a cursor holding no reference, since an iterator object borrowing its collection would be a struct holding a borrow. The loop variable is `next`'s result.
