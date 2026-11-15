# prism-typechecker

Semantic analysis of one `.prism` file: Pass 1 registers its declarations, Pass 2 checks their bodies and builds the file's typed tree. What it must do is in `openspec/specs/` (`type-system`, `ownership`, `references`, `generics`, `typed-tree` and the specs of each construct).

## Layout

- `src/checker.rs` holds `TypeChecker`, its state and its constructors. Its methods are split by concern over the modules of `src/checker/`, each adding an `impl TypeChecker`; the list is in the doc comment of `checker.rs`.
- A method or item of one module that another uses is `pub(super)`; types and free functions are imported by name (`use super::ownership::{Adjustment, Site}`), so a module's imports show what it depends on.
- `src/checker/ownership.rs` is the single-owner model (moves, borrows, references, markers, `Heap`, `Rc`, `clone`, receiver modes). The migration of `docs/design/memory-model.md` deletes it last. Functions elsewhere that hold a share of it carry a `// Also ownership:` comment.
- `src/checker/overloads.rs` chooses among the functions, extensions and constructors of one name (the `overloads` change): a name declared once never reaches it. It checks each argument once and leaves the nodes in `preinferred_arguments` and `finished_arguments`, where the call of the chosen candidate, built by `calls`, `method_calls` or `structs` as any call, finds them. In a debug build `counted` panics when an argument of an overloaded call is checked twice.
- `captures.rs` and `durability.rs` run after a body is checked; `scope.rs`, `types.rs`, `inference.rs`, `exhaustiveness.rs`, `recursion.rs`, `members.rs` and `intrinsics.rs` are what the checker is built on.
- `src/flow.rs` holds the facts of smart casts (`FlowFacts`, in the body builder): what is known not to be `null` on each path, kept in scopes; `src/checker/smart_casts.rs` is the checker's side of it. In a debug build a second implementation over copied maps runs beside the scopes and panics on a difference, so every test that checks a body compares the two.

## Mode fields of `TypeChecker`

Much of the checker's context is not passed to a function but left in a field by its caller: set, a nested check run, then restored or taken. These are the fields, who sets and reads them, and what a later refactor should do with each. Nothing here is done yet.

### Should become explicit parameters

| Field | Set by | Read by | Instead |
|---|---|---|---|
| `origin` | `expressions::with_origin` (through `check_expr_at`, operands); reset by `statements::infer_when_expr` and `bodies::infer_declaration` | `diagnostics::report_mismatch_with_help`, to pick `E4002`, `E4004` or `E4005` | Pass an expectation (type and origin) to `check_expr` and `fit`. |
| `generic_callee`, `intrinsic_call` | `calls::infer_call`, just before it infers the callee | Taken by the first name typed: `names::symbol_node`, `structs::type_name_member` | A parameter of the name lookup saying the name is a callee. Today any name typed first takes the flag. |
| `increment_operator` | `assignments::check_increment`, `check_increment_from` | `assignments::report_increment_mismatch`, for the message of the compound assignment an increment is checked as | A parameter of `check_compound_assignment` (how the assignment was spelled). |
| `preinferred_arguments` | `operators::infer_operator_binary` and `compound_function`, through `preinfer`, and `overloads::resolve_overload` for an argument typed alone, keyed by the address of an `Expr` | `operators::take_preinferred` and `is_preinferred`, from `arguments::check_argument`, `generic_argument` and `method_calls::give_up_call` | An argument form that carries an already typed node, instead of a side table keyed by address. |
| `finished_arguments` | `overloads::resolve_overload`, for an argument of an overloaded call checked against the type every candidate left gives it, keyed by the address of an `Expr`; emptied by `overloads::finish_overloaded_call` | `arguments::take_finished` and `is_finished`, from `check_argument`, `generic_argument`, `abandoned_argument` and `structs::construct_struct` | The same argument form as for `preinferred_arguments`: the chosen candidate's call given the nodes already built. |
| `preinferred_places` | `operators::check_indexed_set` and `properties::check_property_write`, when the target has no `set` operator or setter, keyed by the address of an `Expr`; cleared by `statements::check_statement` and the increment checks | Taken by `operators::infer_index_target` and `assignments::assignment_target` | Have the first attempt return the typed target, and pass it on. |
| `bound_spreads` | `arguments::plan_vararg`, `check_call_arguments_with`, `reject_spreads`, keyed by the address of the argument list | `calls::infer_call_expr`, which reports the spreads no binding saw | Have the binding return whether it handled the spreads. |

### Body context: one value, swapped as a whole

These describe the body being checked. `bodies::infer_declaration` saves them by hand in `BodyContext` when a declaration is inferred on demand in the middle of another body, and it does not save all of them (see below). They should be one struct, replaced as a whole.

| Field | Set by | Read by |
|---|---|---|
| `in_function` | `bodies::check_function_body_in_scope`, `check_struct_defaults_in_scope`, `closures::enter_closure` | `expressions::infer_expr_kind` (`return` outside a function) |
| `current_expected_return` | `bodies::check_function_body_in_scope`, `closures::enter_closure` | `expressions::infer_expr_kind` (`return`), `names::resolve_ident` (help for `it`) |
| `unit_without_return_type` | `bodies::check_function_body_in_scope` | `expressions::infer_expr_kind` (help of `E4005`) |
| `missing_implicit_parameter` | `closures::enter_closure` | `names::resolve_ident` (help for an unbound `it`) |
| `in_compose_stack` | `compose::push_compose_context` and `pop_compose_context`, from `bodies` and `closures` | `compose::is_in_compose` |
| `in_default` | `bodies::check_function_body_in_scope`, `check_struct_defaults_in_scope` | `compose::report_compose_context` (note of `E4008`) |
| `context_candidates` | `bodies::check_function_body_in_scope`, `check_struct_defaults_in_scope`, `closures::check_closure` | `extensions::context_argument`, `choose_by_context`, `describe_context` |
| `type_parameter_scope` | `names::with_type_parameters` | `names::scoped_type_parameter` (through `lower_type`), `bodies::check_function_body_in_scope` |
| `guard_bindings` | `statements::infer_when_expr`, around a guard | `patterns::guard_binding`, `reject_guard_mutation` |
| `builder` (open loops and closures) | `bodies::start_body`, `finish_body` | everywhere |

Not saved by `infer_declaration` today: `in_default`, `in_field_defaults`, `default_inputs` and `guard_bindings`. The last two hold local ids of the body that was being checked, while the inferred body numbers its locals from zero again, so an unannotated private function first used inside a guard or a default value is checked against ids that are not its own. Both give a wrong error today (found while writing this note, not fixed by the split):

- first used in a `when` guard, `private fun bump(start: Int) = if (start > 0) { var k = start; k = k + 1; k } else { 0 }` is refused with `E4003`, "cannot mutate binding 'k' in a guard";
- first used in a default value, `private fun make(seed: Name) = seed` is refused with `E4017`, "cannot move out of parameter 'seed', which a default value borrows".

Each is accepted once the function declares its return type, since it is then not inferred on demand.

### Go away with the ownership module

| Field | Set by | Read by |
|---|---|---|
| `consuming` | `ownership::with_consuming`, `expressions::check_expr_at` | Taken by `expressions::check_expr`, `infer_expr_expecting` and `statements::check_block` |
| `parent_consuming` | `expressions::check_expr`, `infer_expr_expecting`, `statements::check_block` | The pass-through forms: `expressions::check_expr_kind`, `infer_expr_kind`, `infer_binary_op`, `statements::infer_when_expr` |
| `default_inputs`, `in_field_defaults` | `bodies::check_function_body_in_scope`, `check_struct_defaults_in_scope` | `ownership::is_default_input`, `move_source` |
| `shared_loop_variables` | `statements::check_statement` (`for` over a list) | `ownership::write_through_layer` (help) |

Until then `consuming` is the one to be careful with: it is a one-shot flag that the next `check_expr`, `infer_expr` or `check_block` takes, whichever expression that is.
