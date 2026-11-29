## MODIFIED Requirements

### Requirement: Overriding Is Marked
A member with the name and parameter types of a member its class inherits MUST be marked `override`, and a member marked `override` MUST override the inherited member of its name and parameter types; either mistake is `E4046`, the first with the inherited declaration as a related location. A member of an inherited name and other parameter types is an overload, not marked `override`. A member with the signature of `equals`, `hashCode` or `toString` of `Any` MUST be marked like any other.

#### Scenario: A missing and a stray override
- **WHEN** `open class A { open fun f(): Int = 1 }`, `class B : A() { fun f(): Int = 2 }`, `class C : A() { override fun g(): Int = 2 }` and `class D { fun toString(): String = "d" }` are checked
- **THEN** the type checker emits `E4046` at `f` in `B`, with help suggesting `override fun f`, at `g` in `C`, saying that it overrides nothing, and at `toString` in `D`, saying that it hides a member of `Any`

#### Scenario: An override of a member of a file not imported
- **WHEN** `lib/i.prism` declares `public interface I { fun f(x: Int): Int }`, `lib/mid.prism`, importing it, declares `public abstract class Mid : I { public open fun g(): Int = 7 }`, and `app/main.prism`, importing `lib/mid` alone, declares `public class Leaf : Mid() { override fun f(x: Int): Int = 2; override fun g(): Int = 8 }`
- **THEN** the type checker accepts `Leaf`: `f` is a member `Mid` inherits, which comes with the import of `lib/mid` (`type-system`, "Inherited Members Come With the Subtype's Import"), and a `main` printing `Leaf().f(1)`, `Leaf().g()` and both through a `Mid` prints `2 8 2 8`
