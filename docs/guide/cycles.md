# Reference Cycles in Prism

Prism manages memory with compiler-inserted reference counting and has **no garbage collector and no cycle collector**. Every object is freed deterministically when its last strong reference leaves scope — with no stop-the-world pauses, no background tracing thread, and no hidden write barriers on releases.

Because references are counted, two or more objects that only keep each other alive through a closed ring of strong references are never freed on their own. Instead of collecting cycles silently, Prism detects and reports them during development (`prism run --watch` and `prism run --check-allocations`) with the exact property path and a suggestion for breaking the ring.

## Cycles that are already broken automatically

A closure written inside a class that captures `this` and is stored **directly in a property of that same object** is compiled as a **part closure**. Its owner holds it as part of itself without incrementing the owner's reference count, so it does not form a cycle:

```kotlin
import /prism/core

class Counter {
    var count = 0
    val increment: () -> Unit = { count += 1 }
}

fun main() {
    val counter = Counter()
    counter.increment()
    println(counter.count)
}
```

Running this program with `prism run --check-allocations` prints `1` and exits with status `0` — `counter` and its `increment` closure are freed as soon as `main` returns.

The boundary is ownership: if you store that same closure inside *another* object held by `this` (such as a `MutableState`, a `MutableList`, or a child controller), that outside holder retains both the closure and `this`, closing a cycle (Shape 2 below).

## The three cycle shapes that leak

In practice, almost every accidental cycle in Kotlin/Compose code falls into one of three shapes.

### 1. A parent link

A tree node holds its children in a `MutableList`, and each child holds a strong reference back to its `parent`:

```kotlin
import /prism/collections/mutable_list_of

class Comment(val text: String, var parent: Comment?) {
    val replies: MutableList<Comment> = mutableListOf()
}

fun buildThread() {
    val root = Comment("hello", null)
    val reply = Comment("hi", root)
    root.replies.add(reply)
}

fun main() {
    buildThread()
}
```

When `buildThread()` returns, nothing outside the thread points to `root` or `reply`, yet `root.replies` retains `reply` and `reply.parent` retains `root`. Under `prism run --watch` (saved as `main.prism`), Prism prints to stderr:

```text
cycle: 4 objects that only each other keep alive (248 bytes with what it holds)
  main::Comment (main.prism:8:16) .replies -> prism/collections/array_list::ArrayList (prism/collections/mutable_list_of.prism:21:12) -> WordArray (the runtime) -> main::Comment (main.prism:9:17) .parent -> main::Comment (main.prism:8:16)
  = help: mark one reference of the cycle '@Weak', for example 'parent' of 'main::Comment', or clear it when the owner is done
```

### 2. A callback stored in a `MutableState` or `MutableList` held by its owner

A model owns a `MutableState` (or a `MutableList` of listeners) and puts a lambda capturing `this` inside it:

```kotlin
import /prism/compose/runtime/state

class EditorModel {
    var edits = 0
    val action: MutableState<(() -> Unit)?> = mutableStateOf(null)

    fun bind() {
        action.value = { edits += 1 }
    }

    fun close() {
        action.value = null
    }
}

fun openAndDrop() {
    val editor = EditorModel()
    editor.bind()
}

fun main() {
    openAndDrop()
}
```

Here `{ edits += 1 }` captures `this`, and `action` is a separate `SnapshotMutableStateImpl` object. Storing the lambda in `action.value` takes an outside share that keeps `editor` alive. Under `prism run --watch`, stderr reports:

```text
cycle: 3 objects that only each other keep alive (104 bytes with what it holds)
  main::EditorModel (main.prism:17:18) .action -> prism/compose/runtime/state::SnapshotMutableStateImpl (main.prism:5:47) -> () -> Unit (main.prism:8:24) .this -> main::EditorModel (main.prism:17:18)
  = help: mark one reference of the cycle '@Weak', for example '@Weak { ... }', or clear it when the owner is done
```

### 3. Two models that name each other

Two sibling models or controllers hold strong references to each other:

```kotlin
class ModelA {
    var peer: ModelB? = null
}

class ModelB {
    var peer: ModelA? = null
}

fun connectAndDrop() {
    val a = ModelA()
    val b = ModelB()
    a.peer = b
    b.peer = a
}

fun main() {
    connectAndDrop()
}
```

Under `prism run --watch`, stderr reports:

```text
cycle: 2 objects that only each other keep alive (48 bytes with what it holds)
  main::ModelA (main.prism:10:13) .peer -> main::ModelB (main.prism:11:13) .peer -> main::ModelA (main.prism:10:13)
  = help: mark one reference of the cycle '@Weak', for example 'peer' of 'main::ModelB', or clear it when the owner is done
```

## How cycles are reported

Cycle reporting is built into both development modes and adds **zero instructions** when neither flag is passed (`prism run` without `--watch` or `--check-allocations` skips live-object tracking and emits no property-name metadata).

### In `prism run --watch`

Live-object tracking is **on by default** in `--watch` sessions:

- **Idle trigger (UI apps):** after any activity — an allocation, destruction, UI event, composition pass, side effect, or reload — once the app sits idle for **500 ms**, Prism runs a single side-table analysis pass on the program thread and flushes any newly unreachable cycles to stderr. Once that pass finishes, an idle app runs **zero passes** and wakes zero timers until new activity occurs.
- **Doubling trigger (non-UI programs):** in a program without `runApp` frames, Prism also runs a pass when the live-object count doubles (starting at 1,024 live objects) at the next function-entry safe point, and runs a final pass when `main` exits.
- **On-demand `cycles` line:** type `cycles` on stdin during a `prism run --watch` session (or write `cycles` in a `--events` script, or `after line N: cycles` / `after exit: cycles` in a `--edits` script) to run a pass immediately.
- **Reported once:** each object reported in a cycle is remembered for the life of the session, so the same cycle is never printed twice — including across body reloads. A reload that changes a class layout or method table restarts `main` with a clean table.

### In `prism run --check-allocations`

Checked runs execute the same 500 ms idle trigger while an app runs (printing `cycle:` blocks live on stderr), and at exit print the full allocation report — live counts, types, creation sites, and every reference cycle with property names — exiting with status `102` if anything remained allocated.

```bash
prism run --watch app/main.prism
prism run --check-allocations app/main.prism
prism run --headless --check-allocations --events app/session.events app/main.prism
```

### Reading a report

- **Header:** `cycle: N objects that only each other keep alive (B bytes with what they hold)` — `N` is the number of objects in the cycle (its strongly connected component, including collections, state holders, and bypassed part closures); `B` sums the unreachable traced objects reachable from that cycle (leaf buffers such as `String` or `IntArray` are not traced).
- **Path:** walks the shortest cycle with `Type (file:line:col) .property -> ...`. Precompiled library classes such as `ArrayList` or `SnapshotMutableStateImpl` appear without internal field names; closures print as `() -> Unit (file:line:col) .this ->`. Cycles longer than 8 objects truncate with `...`.
- **Help line:** suggests a nullable reference property on the path (preferring the last one visible, usually the back link) or `'@Weak { ... }'` when the cycle goes through a closure capturing `this`.
- **Nothing is freed:** reporting is strictly diagnostic and never modifies reference counts or frees objects. Leaked objects remain allocated until you break the cycle.

## Breaking a cycle

**Today:** clear the back link or stored callback when the owning screen, model, or scope is done (for example in a close handler, `onDispose`, or `onCleared`), and verify with `prism run --check-allocations`:

```kotlin
import /prism/collections/mutable_list_of
import /prism/compose/runtime/state

class Comment(val text: String, var parent: Comment?) {
    val replies: MutableList<Comment> = mutableListOf()
}

class EditorModel {
    var edits = 0
    val action: MutableState<(() -> Unit)?> = mutableStateOf(null)

    fun bind() {
        action.value = { edits += 1 }
    }

    fun close() {
        action.value = null
    }
}

fun main() {
    val root = Comment("hello", null)
    val reply = Comment("hi", root)
    root.replies.add(reply)
    reply.parent = null

    val editor = EditorModel()
    editor.bind()
    editor.close()
}
```

Running this with `prism run --check-allocations` produces no stderr output and exits with status `0`.

**With `@Weak`:** the `= help:` line already recommends marking a back-link property `@Weak` (for example `@Weak var parent: Comment?`) or capturing weakly with `@Weak { ... }`; `@Weak` itself is planned as the next memory-model step (`weak-references`), after which clearing manually on close is no longer required for those links.

**Non-cycle leaks:** an object still referenced by a live root — such as a listener added to a long-lived registry and never removed — is reachable, not a cycle. Live cycle reports stay silent on it, and `prism run --check-allocations` lists it under `objects still live at exit` so you can find its creation site.
