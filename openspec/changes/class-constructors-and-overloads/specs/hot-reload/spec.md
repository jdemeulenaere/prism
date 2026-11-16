## ADDED Requirements

### Requirement: A Member or Constructor That Becomes Overloaded
A reload that makes a member function or a constructor overloaded, or leaves one declaration of a name that was, changes its symbol, and MUST say so as it says it of a function, naming the old and the new symbol. When the member is not private its table key changes, so the reload changes the class's tables and MUST run `main` again ("A Reload That Changes a Class's Tables Runs main Again"); a constructor or a private member that becomes overloaded MUST be applied without running `main` again.

#### Scenario: A private member that becomes overloaded
- **WHEN** `class Counter { var count: Int = 0; fun inc() { step(1) }; private fun step(n: Int) { count += n } }` and a `main` that increments a `Counter` and prints its count in a loop run under an edit that gives `Counter` a second `private fun step(s: String) { count += s.length }` and makes `inc` call `step(10)`
- **THEN** stderr holds `reload: applied main.prism` and then `reload: main::main.Counter.step is now main::main.Counter.step(prism/core/primitives::Int); code already running keeps calling its previous version`, and the counts printed after the reload grow by 10 from the count before it: the object kept its state

#### Scenario: A public member that becomes overloaded
- **WHEN** `class Counter { var count: Int = 0; fun step(n: Int) { count += n } }` and a `main` that steps a `Counter` held in a top-level `val` and prints its count in a loop run under an edit that adds `fun step(s: String) { count += s.length }`
- **THEN** stderr holds `reload: the supertypes or overridable members of main::Counter changed; running main again`, and the lines printed after it come from a fresh program
