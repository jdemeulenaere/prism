## ADDED Requirements

### Requirement: Type Parameters With Variance and Bounds Are Printed
The formatter MUST print a type parameter list of a class, an interface or a function as `<`, each parameter as its variance (`out ` or `in `) when written, its name and ` : ` with its bound when written, separated by `, `, then `>`, and a star projection as `*`, keeping a trailing comma that keeps the list broken.

#### Scenario: A generic class, interface and function formatted
- **WHEN** formatting `class  Box< out T:Any >(val value:T)`, `fun interface Comparator<in   T>{fun compare(a:T,b:T):Int}`, `fun <T:Comparable<T>>larger(a:T,b:T):T=a` and `fun show(b:Box< * >)=b`
- **THEN** the output is `class Box<out T : Any>(val value: T)`, `fun interface Comparator<in T> {` with `fun compare(a: T, b: T): Int` and `}` on lines of their own, `fun <T : Comparable<T>> larger(a: T, b: T): T = a` and `fun show(b: Box<*>) = b`, and formatting it again changes nothing
