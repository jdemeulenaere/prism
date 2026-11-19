## ADDED Requirements

### Requirement: A Weak Property Does Not Keep Its Object
A property or local annotated `@Weak` MUST hold its object without counting it, MUST have a nullable class or interface type, and MUST read `null` once the object is gone. A read that yields the object MUST keep it alive for as long as the value read is held.

#### Scenario: A parent link
- **WHEN** `class Comment(@Weak val parent: Comment?) { val replies = mutableListOf<Comment>() }` is declared and a function builds a comment with one reply and returns, under the allocation check
- **THEN** nothing is live at exit

#### Scenario: Read after the object is gone
- **WHEN** a reply outlives its parent and reads `parent`
- **THEN** it reads `null`

#### Scenario: A type that cannot be weak
- **WHEN** `@Weak val name: String?` is checked
- **THEN** it is `E4029`, and its help says a weak reference names an object with an identity

### Requirement: A Weak Property Is Not a Stable Value
After a test of a `@Weak` property or local for `null`, its type MUST still be nullable, and the error MUST name the two forms that hold it (`val p = parent ?: return`, `parent?.`).

#### Scenario: A test does not narrow
- **WHEN** `if (parent != null) parent.replies.size` is checked with `parent` a `@Weak` property
- **THEN** it is an error whose help writes `parent?.replies`

### Requirement: A Weak Lambda Does Not Keep Its Object
A lambda annotated `@Weak` MUST NOT keep `this` alive, MUST have the result type `Unit`, MUST run its body with the object held when the object is alive, and MUST do nothing otherwise.

#### Scenario: A callback in a state the object holds
- **WHEN** a model stores `Error(message, onRetry = @Weak { refresh() })` in a state it holds, and the last other reference to the model goes away, under the allocation check
- **THEN** nothing is live at exit

#### Scenario: Called after the object is gone
- **WHEN** the lambda is called by something that outlived the model
- **THEN** the call returns and `refresh` did not run

### Requirement: WeakReference Is the JVM's
The library MUST provide `WeakReference<T>` with `get(): T?` and `clear()`, whose `get` reads `null` once the referent is gone or after `clear`.

#### Scenario: Get and clear
- **WHEN** `val w = WeakReference(model)` is made, printed with `w.get() != null`, cleared, and printed again
- **THEN** it prints `true` and `false`
