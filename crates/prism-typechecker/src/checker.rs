//! Main TypeChecker implementation: Pass 1 declaration registration and Pass 2 body checking.
//!
//! Pass 2 builds the file's typed tree while it checks (D1 of `typed-tree`): every `infer_*` and
//! `check_*` function builds the node of the expression it checks and returns its id, and the
//! point that decides something (a coercion, a move, a borrow, a receiver pass) records it.
//!
//! This file holds [`TypeChecker`] itself: its state, its constructors and the few helpers
//! every part uses. Its methods are split by concern over the modules below, each adding an
//! `impl TypeChecker`; what one module uses of another is `pub(super)`.
//!
//! - `imports`: ABI ingestion, what the file's direct imports bring into it;
//! - `declarations`: Pass 1, the registration of the file's own declarations;
//! - `bodies`: Pass 2's driver, and the on-demand inference of unannotated declarations;
//! - `names`: identifiers, written types, the members of the built-in types, import help;
//! - `coercions`: fitting a value to its expected type, function values, safe navigation;
//! - `calls` and `arguments`: calls, and the binding of their arguments (defaults, `vararg`,
//!   trailing lambdas, the inference of type arguments);
//! - `extensions` and `method_calls`: extension tables and lookup, and calls on a receiver;
//! - `overloads`: the choice among the functions, extensions and constructors of one name;
//! - `expressions`, `closures` and `templates`: the dispatch on expressions, lambdas, string
//!   templates;
//! - `statements` and `assignments`: blocks, loops, `when`, and writes;
//! - `operator_declarations` and `operators`: the conventions and the checks of `operator`
//!   declarations, and the uses of operators that call them;
//! - `patterns`, `properties` and `embedded`: `when` patterns, extension properties,
//!   `@Embedded` fields;
//! - `numbers`: integer literals typed from what is expected, and mixed number operands;
//! - `words`: type tests and casts of values of type `Any`;
//! - `smart_casts`: what the checker tells the flow pass (`crate::flow`) and asks of it;
//! - `structs`: constructions, fields, variants and field visibility;
//! - `compose`: composable contexts;
//! - `ownership`: moves, borrows, references, markers, boxes and shares, which the migration
//!   to automatic sharing deletes last;
//! - `diagnostics`: helpers shared by the modules' reports.
//!
//! The mode fields of [`TypeChecker`], state set around a nested check instead of passed to
//! it, are listed in the crate's `README.md`, with what should become of each.

use crate::builder::{BodyBuilder, FileBuilder};
use crate::error::{MissingImplicitParameter, TypeError};
use crate::scope::ScopeStack;
use crate::types::{NominalId, Type, TypeParameter};
use prism_ast::Span;
use prism_typed_tree::layered::{LayeredHashMap, LayeredHashSet};
use prism_typed_tree::{
    BuiltinFunction, DeclarationPath, ExpressionId, ExpressionKind, StatementId, TypeTable,
};
use std::collections::{HashMap, HashSet};

mod arguments;
mod assignments;
mod bodies;
mod calls;
mod classes;
mod closures;
mod coercions;
mod compose;
mod data_classes;
mod declarations;
pub(crate) mod delegation;
mod destructuring;
mod diagnostics;
mod embedded;
mod enum_classes;
mod expressions;
mod extensions;
mod generated_calls;
mod generic_members;
mod imports;
mod inheritance;
mod iteration;
mod method_calls;
mod names;
mod numbers;
mod object_expressions;
mod objects;
mod operator_declarations;
mod operators;
mod overloads;
mod overridable_properties;
mod ownership;
mod patterns;
mod properties;
pub(crate) mod shared_tables;
mod smart_casts;
mod statements;
mod structs;
mod templates;
mod type_arguments;
mod weak;
mod words;

use bodies::{Inference, InferenceKey};
use extensions::{ContextCandidate, ExtensionsOfName};
pub(crate) use extensions::{Extension, ReceiverKey};
pub use ownership::peel_indirection;
use structs::FieldVisibilities;

/// The member functions of a name on a type, each with the type that declares it and its key.
pub(crate) type MemberSet = std::rc::Rc<Vec<(NominalId, String)>>;

/// The name the receiver of an extension function is bound to in its body. It is a keyword, so no
/// user declaration can use it.
const THIS: &str = "this";

/// The name of a closure's implicit parameter (D1 of `implicit-it`).
const IMPLICIT_PARAMETER: &str = "it";

/// Where the expected type of the value being checked comes from. It picks the code of an
/// assignability mismatch: a returned value reports `E4005`, an argument `E4004`, and any other
/// expectation (annotation, assignment, operand, default value) `E4002`.
///
/// The origin is inherited by `if`/`when` branches and a block's final expression, which produce
/// the checked value, and reset to `Value` by every other nested expectation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    Value,
    Return,
    Argument,
}

/// Static type checker and semantic analyzer for Prism source modules.
pub struct TypeChecker {
    /// Lexical scope environment.
    pub env: ScopeStack,
    /// Canonical package path of the current file (e.g. `Some("app.ui")`).
    pub current_package: Option<String>,
    /// Module path of the current file: its root-relative path without extension (`app/main`).
    /// Nominal types declared in this file are identified by it.
    pub module_path: String,
    /// Every nominal type known to this file, keyed by identity: the definitions of its own
    /// declarations and of the structs and enums its imports export, and the marker (`Copy`,
    /// `Clone` or none) of those and of every type an imported signature references, even from a
    /// module the file does not import. Handed to the typed tree (D4 of `mir-lowering`).
    types: TypeTable,
    /// Origin of the expected type currently being checked against.
    origin: Origin,
    /// Set just before checking an expression whose value is consumed (moved into a binding, an
    /// argument or a return), and taken by the next `infer_expr`/`check_expr` or `check_block`.
    /// See the `ownership` spec, "Consuming Positions".
    consuming: bool,
    /// Whether the expression currently being typed is consumed. Its pass-through children
    /// (`if`/`when` branches, a block tail, `?:` operands) are consumed too.
    parent_consuming: bool,
    /// Operands already inferred before an operator function was looked up, by the address of
    /// the argument expression standing for them in the operator's call, with whether each is a
    /// place read in place (D4 of `operator-conventions`). An argument check takes its entry
    /// instead of inferring the expression again.
    preinferred_arguments: HashMap<usize, (ExpressionId, bool)>,
    /// Arguments of an overloaded call already checked against the parameter type every
    /// candidate gave them, by the address of their expression (D4 of `overloads`). The call
    /// of the chosen candidate takes each node as it is.
    finished_arguments: HashMap<usize, ExpressionId>,
    /// The receiver type constructors and names the file's own and imported extensions are
    /// declared for, and those of them with several extensions over every layer and context:
    /// only a call of one of these looks beyond the first layer that declares one (D2 and D8
    /// of `overloads`).
    extension_keys: HashSet<(ReceiverKey, String)>,
    /// The names some extension, member or member function of a class is declared under,
    /// whatever its receiver: a bare name that is none of them is looked for on no enclosing
    /// receiver, so resolving it costs one probe however many receivers enclose it (D10 of
    /// `classes`).
    receiver_names: LayeredHashSet<String>,
    overloaded_extensions: HashSet<(ReceiverKey, String)>,
    /// Whether some receiver and name has extensions in several layers (the file's own and
    /// an import's, say), so that a layer holding one extension does not settle a lookup.
    extensions_over_layers: bool,
    /// The arguments of the overloaded calls being resolved, by the address of their
    /// expression, with how many times each was checked and how deep in its own check the
    /// checker is (`overloads::counted`).
    #[cfg(debug_assertions)]
    watched_arguments: HashMap<usize, (u32, u32)>,
    /// How many arguments of overloaded calls were watched, and how many checks of them were
    /// counted: equal when each was checked once.
    #[cfg(debug_assertions)]
    overload_argument_checks: (u64, u64),
    /// Index targets already inferred while looking for a `set` operator, by the address of
    /// their expression, with whether each is a place and may be written (D10 of
    /// `operator-conventions`).
    preinferred_places: HashMap<usize, (ExpressionId, bool, bool)>,
    /// How many names the checker made up for locals it synthesized (`index#1`).
    synthesized_names: usize,
    /// Per-file monotonically increasing counter for static `KProperty` objects emitted for
    /// delegated declarations (D4 of `property-delegation`).
    next_property_id: u32,
    /// Resolved delegation metadata for delegated class properties (`val`/`var x by e`), keyed
    /// by `(class id, property name)` so `getValue`/`setValue` are resolved once at `by` (D2).
    delegated_properties: HashMap<(NominalId, String), delegation::DelegatedPropertyInfo>,
    /// Statements a statement's check made that its block puts before it: the locals of a
    /// destructuring through `componentN` but the last (D7 of `data-enum-sealed`).
    statements_before: Vec<StatementId>,
    /// The names of the writable extension properties the file declares or imports, so that
    /// an assignment target looks a setter up only when one of its name exists (D4 of
    /// `writable-extension-properties`).
    setter_names: LayeredHashSet<String>,
    /// Unannotated private top-level declarations and extensions, and how far their inference is.
    inference: HashMap<InferenceKey, Inference>,
    /// Declarations already reported as depending on themselves (`E4013`).
    recursive_inference: HashSet<InferenceKey>,
    /// The file's own extension functions, by receiver type and name.
    own_extensions: HashMap<(ReceiverKey, String), ExtensionsOfName>,
    /// The candidates of the current position's context, the first matching one passed to a
    /// function with a context parameter (D7 of `receiver-lambdas`): the innermost receiver
    /// lambda's `this`, or the enclosing function's receiver and context parameter.
    context_candidates: Vec<ContextCandidate>,
    /// Extension functions exported by direct imports, by receiver type and name, with one
    /// candidate per exporting module.
    imported_extensions: HashMap<(ReceiverKey, String), ExtensionsOfName>,
    /// The intrinsic extensions of the bundled library the file declares or imports, members of
    /// their receiver types (D7 of `standard-library`), by receiver type and name. The members
    /// of the built-in types every workspace file sees are in [`Self::member_scope`].
    members: HashMap<(ReceiverKey, String), Extension>,
    /// The plain intrinsic functions the file declares or imports, by defining module and name,
    /// with the built-in their calls lower to (D6 of `standard-library`).
    intrinsic_functions: HashMap<(String, String), BuiltinFunction>,
    /// The external functions the file declares or imports (D5 of `standard-library`).
    externals: Vec<DeclarationPath>,
    /// The functions annotated `@Asserts` or `@TrueForNull` the file declares or imports, whose
    /// calls give facts about their first argument (D11 of `smart-casts`).
    fact_functions: HashMap<DeclarationPath, smart_casts::FactAnnotations>,
    /// The functions annotated `@DrivesComposition` the file declares or imports, whose direct
    /// calls in a composable context are `E4030` (D6 of `compose-library-in-prism`).
    drives_composition: HashSet<DeclarationPath>,
    /// The functions, externals and property accessors annotated `@TrackCaller` the file
    /// declares or imports, whose calls pass their location (D6 of `library-state`).
    track_caller: LayeredHashSet<DeclarationPath>,
    /// The spans of the file's own extensions annotated `@TrackCaller`, whose paths gain their
    /// parameter types when their name turns out to be overloaded (`assign_signatures`).
    tracked_extension_spans: HashSet<prism_ast::Span>,
    /// The property getters annotated `@ObservableRead` the file declares or imports, whose
    /// results are durable for composables (D13 of `library-state`).
    observable_read: HashSet<DeclarationPath>,
    /// The `const val`s the file declares or imports, which a constant expression may name
    /// (D9 of `kotlin-spellings`).
    constants: HashSet<DeclarationPath>,
    /// `++` or `--` while the compound assignment an increment or a decrement is checked as
    /// is being checked, for its messages (D10 of `kotlin-spellings`).
    increment_operator: Option<&'static str>,
    /// The members of the built-in types the member modules declare, which every workspace
    /// file sees without an import, consulted after the file's own and imported members (D2 of
    /// `explicit-library`); `None` for a library file.
    member_scope: Option<std::sync::Arc<crate::members::MemberScope>>,
    /// Module paths of the file's direct imports, whose ABIs this checker has ingested.
    direct_imports: HashSet<String>,
    /// Whether the file is one of the bundled library, the origin `internal` declarations are
    /// compared by (D14 of `packages-and-imports`).
    in_library: bool,
    /// The ingested modules that are files of the bundled library.
    library_modules: HashSet<String>,
    /// Every struct and enum named by an ingested ABI, by bare name. Some are defined in modules
    /// the file does not import, which can be named in an `E4014` hint.
    seen_nominals: LayeredHashMap<String, Vec<NominalId>>,
    /// The receivers upcast to the supertype that declares a member they inherit
    /// ([`TypeChecker::receiver_for_inherited`]): a member of a type known for its contents
    /// alone is used on them without `E4014`, since the file imports the subtype (owner's
    /// decision 6 of `kotlin-collections`).
    inherited_receivers: HashSet<ExpressionId>,
    /// Every struct and enum an ingested ABI exports as a symbol. A definition an ABI records
    /// only because its exports reach the type (a private type of the import, or a type of a
    /// module it imports) is in the type table for layout only, and its members stay hidden
    /// (D4 of `codegen-aggregates`).
    exported_nominals: LayeredHashSet<NominalId>,
    /// The structs, the file's own and imported, with a field marked `private` or `package`:
    /// each field's effective visibility, the narrower of its own and its struct's, and the
    /// struct's package (D1 and D3 of `field-visibility`). A struct without such a field has
    /// no entry, so its fields cost one failed lookup here.
    field_visibilities: HashMap<NominalId, FieldVisibilities>,
    /// The structs, the file's own and imported, with a field that has a default value: for
    /// each field, what its default reads of the earlier fields, `None` for a field without one
    /// (D1 of `struct-field-defaults`). A struct without defaults has no entry.
    field_defaults: HashMap<NominalId, Vec<Option<prism_ast::DefaultInputs>>>,
    /// Whether the defaults being checked are a struct's field defaults, whose inputs are
    /// fields rather than parameters.
    in_field_defaults: bool,
    /// The checked field defaults of the file's own structs, by struct name, which the typed
    /// tree's struct items take (D2 of `struct-field-defaults`).
    struct_defaults: HashMap<String, prism_typed_tree::FieldDefaults>,
    /// While a parameter's default value is checked: the bindings it borrows (`this` and the
    /// earlier parameters), and the number of closures open around the default. Moving one of
    /// them outside a closure of the default is a move out of a borrow (D11 of `borrowck-moves`).
    default_inputs: Option<(Vec<prism_typed_tree::LocalId>, usize)>,
    /// The argument lists (by address) whose spreads a call's binding accepted or reported
    /// (D5 of `vararg`); `infer_call_expr` reports the spreads of any other list.
    bound_spreads: HashSet<usize>,
    /// The label of each lambda written as an argument of a call of a named function, by where
    /// the lambda starts: the function's name, which a `return@label` in the lambda names.
    lambda_labels: HashMap<usize, String>,
    /// Accumulated semantic errors.
    pub errors: Vec<TypeError>,
    /// The annotations naming a type that is neither built in, a type parameter in scope, nor
    /// declared, imported or seen in an import's signature, each with its name: opaque types,
    /// which the driver reports as `E4001` when a library module declares a public type of that
    /// name (D15 of `explicit-library`).
    pub unknown_type_names: Vec<(String, Span)>,
    /// The type parameters in scope: those of the generic declaration whose signature, fields or
    /// body is being registered or checked (D12 of `generics`).
    type_parameter_scope: Vec<TypeParameter>,
    /// Set while the callee of a call is inferred, where a generic function or variant
    /// constructor may be named; anywhere else it is a value whose type arguments nothing
    /// infers (`E4013`). Taken by the first name typed.
    generic_callee: bool,
    /// Ambient composable calling context stack (tracks `is_compose` across functions and closures).
    pub in_compose_stack: Vec<bool>,
    /// Tracks whether the checker is inside an outlined `try` or `catch`-under-`finally`
    /// region of a composable context (D8 of `exceptions-surface`), kept in lockstep with
    /// `in_compose_stack`.
    pub in_try_stack: Vec<crate::error::TryComposeContext>,
    /// Whether a parameter's default value is being checked, for `E4008`'s note (D17 of
    /// `compose-transform`).
    in_default: bool,
    /// Whether the callee being inferred is a signature-typed intrinsic function in a call,
    /// which `symbol_node` then names instead of rejecting it as a value.
    intrinsic_call: bool,
    /// Expected return type of the currently enclosing function.
    pub current_expected_return: Option<Type>,
    /// `ExpressionKind::Return` nodes targeting the innermost closure while its return type is
    /// being inferred (`current_expected_return` is `None`), with an optional referent type
    /// override when `copy_value_out_of_borrow` rejected a non-`Copy` borrow (`E4017`) so the
    /// enclosing generic call still solves `R` without cascading `E4013`.
    inferred_closure_returns: Vec<(ExpressionId, Span, Option<Type>)>,
    /// Whether the innermost closure with an inferred return type solves a by-value type
    /// parameter (`ClosureReturn::InferredReferent`), so `return@label` values of reference type
    /// must copy out of their borrow.
    inferred_closure_referent: bool,
    /// Whether the function whose body is being checked returns `Unit` because it has a block
    /// body without a return type, for the help of a value returned from it outside closures
    /// (D3 of `unit-return-inference`).
    unit_without_return_type: bool,
    /// Why the innermost enclosing closure has no implicit `it`, for the help of an unbound
    /// `it`; `None` when it has one (D6 of `implicit-it`).
    missing_implicit_parameter: Option<MissingImplicitParameter>,
    /// Private functions with omitted return types needing inference in Pass 2.
    pub unannotated_private_fns: Vec<String>,
    /// Whether the checker is currently evaluating within a function body.
    pub in_function: bool,
    /// The typed tree of the body being checked. Its open loops are the loops enclosing the
    /// current point of the current function or closure body; a `break` or `continue` with none
    /// reports `E4015`.
    builder: BodyBuilder,
    /// The bodies and items checked so far.
    file: FileBuilder,
    /// The enum that owns each module-level bare variant name (`Red` for `Color.Red`).
    variant_owners: HashMap<String, String>,
    /// Bare variant names declared by more than one enum. They are not bound at module level and
    /// must be qualified (`B.None`), except as a `when` pattern over one of those enums.
    ambiguous_variants: HashSet<String>,
    /// While a guard is checked: the bindings of its branch and their modes, which the guard may
    /// neither move nor mutate (D9 of `payload-patterns`).
    guard_bindings: Vec<(prism_typed_tree::LocalId, prism_typed_tree::BindingMode)>,
    /// The variables of `for` loops over lists borrowed shared, by the span of their
    /// declaration, with the iterable's source, so that a write through one suggests iterating
    /// `&mut` (D9 of `collections`).
    shared_loop_variables: HashMap<Span, String>,
    /// The classes the file declares or was given, with their members and constructors (D9 of
    /// `classes`). A member is found by one hash probe of its class's table.
    classes: LayeredHashMap<NominalId, classes::ClassInfo>,
    /// The classes whose bodies enclose the body being checked, outermost first: where their
    /// private members are visible and their nested classes are named by their own names (D14
    /// and D15 of `classes`).
    class_scope: Vec<NominalId>,
    /// Whether the signature being registered is a class member's, which may leave its type to
    /// its body at any visibility (D14 of `classes`).
    member_registration: bool,
    /// The class whose construction is being checked, with the number of closures open where
    /// its body started: there `this.name = value` initializes a `val` property (D13 of
    /// `classes`).
    constructing: Option<(NominalId, usize)>,
    /// The property whose accessor the next function body checked is (D11 of `classes`).
    accessor_of: Option<String>,
    /// The property whose accessor is being checked: in its body `field` names the backing
    /// field.
    accessor: Option<String>,
    /// The supertype that declares the member a type inherits under a name, by type and name
    /// (D6 of `interfaces-and-inheritance`): one walk of the hierarchy per pair.
    member_owners: std::cell::RefCell<HashMap<(NominalId, String), Option<NominalId>>>,
    /// The member functions of a name on a type, by type and name: what it declares and what
    /// it inherits, each key once (D1 of `class-constructors-and-overloads`), each with the
    /// type that declares it.
    member_sets: std::cell::RefCell<HashMap<(NominalId, String), MemberSet>>,
    /// Whether the records of the types the imports give were given their keys (D2 of
    /// `class-constructors-and-overloads`).
    pub(crate) imported_keys_given: bool,
    /// The constructor each `this(...)` of a class chose, by class and constructor index, for
    /// the check of delegation cycles (D6 of `class-constructors-and-overloads`).
    pub(crate) delegation_targets: HashMap<(NominalId, usize), usize>,
    /// The names of the member functions that some known type overloads: only a call of
    /// such a name, or of a member that an extension's name meets, looks at a member set.
    pub(crate) overloaded_member_names: LayeredHashSet<String>,
    /// The position of each member key in the table of a class or an interface, by type: each
    /// table is ordered once per type, not once per call (D10 of `interfaces-and-inheritance`).
    table_positions: std::cell::RefCell<HashMap<NominalId, std::rc::Rc<HashMap<String, usize>>>>,
    /// The pairs of a class and a member key that a class of the file overrides below that
    /// class: what D9's rule 4 asks of a class private to the file.
    overridden_below: HashSet<(NominalId, String)>,
    /// The classes object expressions and SAM conversions declared, in order (D18 of
    /// `interfaces-and-inheritance`), and how many of them have had their bodies checked.
    object_classes: Vec<object_expressions::ObjectClass>,
    objects_checked: usize,
    /// The ids of those classes.
    object_ids: HashSet<NominalId>,
    /// The index among them of the class each object expression declared, by its span.
    object_spans: HashMap<Span, usize>,
    /// For a read a type fact narrowed while other types were known of it (its declared type,
    /// another fact) that the narrowed type is no subtype of: the path's text and those types,
    /// for the help of a member of one of them (`(x as Shape).area()`, D17 of
    /// `interfaces-and-inheritance`). Written on narrowing, read on an error path.
    narrowed_alternatives: HashMap<Span, (String, Vec<Type>)>,
    /// The file's interfaces with type parameters, rejected until `generic-classes`
    /// (`E4044`): their overrides report nothing more.
    rejected_generic_interfaces: HashSet<NominalId>,
    /// The written signature of each override whose function takes the form of the member it
    /// overrides (D9 of `generic-classes`), by its path: its callers and its body check the
    /// written types, and its parameters and result are words where that member's are.
    pub(crate) written_views: LayeredHashMap<DeclarationPath, Type>,
    /// The member functions of the classes and interfaces this file knows for their contents
    /// alone, by function key: each one's type, its form once the overrides' forms are given
    /// (task 10.1 of `generic-classes`), and whether it is an override.
    pub(crate) hidden_member_signatures: HashMap<NominalId, HashMap<String, (Type, bool)>>,
    /// The member functions declared `operator` among those of
    /// [`TypeChecker::hidden_member_signatures`], by class and function key: an override of
    /// one is an operator too (D13 of `generic-classes`).
    pub(crate) hidden_operator_members: HashSet<(NominalId, String)>,
    /// The classes and interfaces whose overrides have been given their forms (D9 of
    /// `generic-classes`): each is given them once, after its supertypes.
    pub(crate) override_forms_given: LayeredHashSet<NominalId>,
    /// The private members of this file's classes whose declared types use an `out` or `in`
    /// parameter against its variance, by class and key (a property's name, a function's
    /// `name()`): Kotlin's "private to this", used on `this` only (D8 of `generic-classes`).
    pub(crate) private_to_this: HashSet<(NominalId, String)>,
    /// Whether the file knows a generic class or interface, its own or an import's, decided
    /// the first time the members of a file's classes are registered.
    pub(crate) knows_generic_classes: Option<bool>,
    /// Whether the overrides of other files' classes were given their forms (task 10.1).
    pub(crate) imported_conventions_applied: bool,
    /// The ABI return form of the body being checked when it differs from the written result type:
    /// `Any?` for an override returning a type parameter (D9 of `generic-classes`) or an erased
    /// function type for an override returning a generic function type (D13 of
    /// `shared-function-values`).
    pub(crate) erased_return: Option<Type>,
    /// The ABI return form of the innermost closure being checked when compiled directly in
    /// generic word form (D13 of `shared-function-values`), so `return@label` converts to it.
    pub(crate) closure_erased_return: Option<Type>,
    /// The thunks each class of the file defines, checked with its members (D9 of
    /// `generic-classes`).
    pub(crate) pending_thunks: HashMap<NominalId, Vec<generic_members::PendingThunk>>,
    /// While checking a synthesized thunk that forwards to an inherited implementation
    /// `(class, owner, member_name)`, directs `this.<member_name>(...)` straight to `owner`
    /// so supertype declaration order cannot cycle back into the thunk's own interface table.
    pub(crate) thunk_target: Option<(NominalId, NominalId, String)>,
    /// How many object expressions each enclosing declaration has declared, by its name.
    object_names: HashMap<String, usize>,
    /// The enclosing receivers each object class captured, innermost first: its properties
    /// holding them, with their types.
    object_outer: HashMap<NominalId, Vec<(String, Type)>>,
    /// What each object class captured, for the dump.
    object_captures: HashMap<NominalId, Vec<object_expressions::CaptureRecord>>,
    /// Synthetic delegated properties on object classes standing for captured delegated locals
    /// (`(alias_property, span)`), whose getter/setter bodies are checked with the object class.
    pub(crate) object_delegated_captures: HashMap<NominalId, Vec<(String, Span)>>,
    /// Synthesized getter/setter `Item`s for `object_delegated_captures`, collected into the file
    /// beside the object class's other items without span collisions.
    pub(crate) object_delegated_items: HashMap<NominalId, Vec<prism_typed_tree::Item>>,
    /// The types the names a class the checker writes declares its parameters with stand for
    /// (`@type0`), which no source can spell.
    synthesized_types: HashMap<String, Type>,
    /// The classes an object expression of the file extends, and their superclasses, whose
    /// members D9's rule 4 does not call directly; all of the file's classes when one such
    /// superclass is not found.
    extended_by_objects: HashSet<NominalId>,
    objects_extend_unknown: bool,
}

impl TypeChecker {
    /// Creates a new `TypeChecker` for the file with module path `module_path` (its root-relative
    /// path without extension, such as `app/main`) in the given package.
    pub fn new(current_package: Option<String>, module_path: impl Into<String>) -> Self {
        Self {
            env: ScopeStack::new(),
            current_package,
            module_path: module_path.into(),
            types: TypeTable::with_builtins(),
            origin: Origin::Value,
            consuming: false,
            parent_consuming: false,
            preinferred_arguments: HashMap::new(),
            finished_arguments: HashMap::new(),
            extension_keys: HashSet::new(),
            // The fields of the built-in `Range`, which no declaration brings.
            receiver_names: ["start", "end"].map(String::from).into_iter().collect(),
            overloaded_extensions: HashSet::new(),
            extensions_over_layers: false,
            #[cfg(debug_assertions)]
            watched_arguments: HashMap::new(),
            #[cfg(debug_assertions)]
            overload_argument_checks: (0, 0),
            preinferred_places: HashMap::new(),
            synthesized_names: 0,
            next_property_id: 0,
            delegated_properties: HashMap::new(),
            statements_before: Vec::new(),
            setter_names: LayeredHashSet::new(),
            inference: HashMap::new(),
            recursive_inference: HashSet::new(),
            own_extensions: HashMap::new(),
            context_candidates: Vec::new(),
            imported_extensions: HashMap::new(),
            members: HashMap::new(),
            intrinsic_functions: HashMap::new(),
            externals: Vec::new(),
            fact_functions: HashMap::new(),
            drives_composition: HashSet::new(),
            track_caller: LayeredHashSet::new(),
            tracked_extension_spans: HashSet::new(),
            observable_read: HashSet::new(),
            constants: HashSet::new(),
            increment_operator: None,
            member_scope: None,
            direct_imports: HashSet::new(),
            in_library: false,
            library_modules: HashSet::new(),
            seen_nominals: LayeredHashMap::new(),
            inherited_receivers: HashSet::new(),
            exported_nominals: LayeredHashSet::new(),
            field_visibilities: HashMap::new(),
            field_defaults: HashMap::new(),
            in_field_defaults: false,
            struct_defaults: HashMap::new(),
            default_inputs: None,
            bound_spreads: HashSet::new(),
            lambda_labels: HashMap::new(),
            type_parameter_scope: Vec::new(),
            generic_callee: false,
            errors: Vec::new(),
            unknown_type_names: Vec::new(),
            in_compose_stack: vec![false],
            in_try_stack: vec![crate::error::TryComposeContext::None],
            in_default: false,
            intrinsic_call: false,
            current_expected_return: None,
            inferred_closure_returns: Vec::new(),
            inferred_closure_referent: false,
            unit_without_return_type: false,
            missing_implicit_parameter: Some(MissingImplicitParameter::OutsideClosures),
            unannotated_private_fns: Vec::new(),
            in_function: false,
            builder: BodyBuilder::new(DeclarationPath::new("", "<none>")),
            file: FileBuilder::default(),
            variant_owners: HashMap::new(),
            ambiguous_variants: HashSet::new(),
            guard_bindings: Vec::new(),
            shared_loop_variables: HashMap::new(),
            classes: LayeredHashMap::new(),
            class_scope: Vec::new(),
            member_registration: false,
            constructing: None,
            accessor_of: None,
            accessor: None,
            member_owners: Default::default(),
            member_sets: Default::default(),
            imported_keys_given: false,
            delegation_targets: HashMap::new(),
            overloaded_member_names: Default::default(),
            table_positions: Default::default(),
            overridden_below: HashSet::new(),
            object_classes: Vec::new(),
            objects_checked: 0,
            object_ids: HashSet::new(),
            object_spans: HashMap::new(),
            narrowed_alternatives: HashMap::new(),
            rejected_generic_interfaces: HashSet::new(),
            written_views: LayeredHashMap::new(),
            hidden_member_signatures: HashMap::new(),
            hidden_operator_members: HashSet::new(),
            override_forms_given: LayeredHashSet::new(),
            private_to_this: HashSet::new(),
            knows_generic_classes: None,
            imported_conventions_applied: false,
            erased_return: None,
            closure_erased_return: None,
            pending_thunks: HashMap::new(),
            thunk_target: None,
            object_names: HashMap::new(),
            object_outer: HashMap::new(),
            object_captures: HashMap::new(),
            object_delegated_captures: HashMap::new(),
            object_delegated_items: HashMap::new(),
            synthesized_types: HashMap::new(),
            extended_by_objects: HashSet::new(),
            objects_extend_unknown: false,
        }
    }

    /// The checker of a file of the bundled library when `in_library`, of a workspace file
    /// otherwise: what `internal` declarations are visible to (D14 of
    /// `packages-and-imports`).
    pub fn with_library_origin(mut self, in_library: bool) -> Self {
        self.in_library = in_library;
        self
    }

    /// The checker, with the members of the built-in types in `members` in scope after the
    /// file's own and imported members (D2 of `explicit-library`), and the names of the
    /// collection interfaces below its imports (D-021): the six declaration files' ABIs are
    /// ingested, the rest of the scope is a pointer.
    pub fn with_members(self, members: std::sync::Arc<crate::members::MemberScope>) -> Self {
        self.with_members_for(members, true)
    }

    /// [`Self::with_members`] for a file that reads the declaration files of the collection
    /// interfaces when `names` (the driver's `prism_library::names_a_collection` of its
    /// source, which also decides whether the file's inputs hold those files): their names are
    /// ingested only then, so a file that names none, such as a program that only prints,
    /// ingests nothing. Either way the six files count as imported, so the members of an
    /// interface that an import's signature reaches are the file's to use (`m.keys.size`):
    /// that import's ABI gives the interface's definition.
    pub fn with_members_for(
        mut self,
        members: std::sync::Arc<crate::members::MemberScope>,
        names: bool,
    ) -> Self {
        // The collection interfaces' names, below the file's imports (D-021): the tables their
        // ingestion wrote once for every file, when the member files allow it (D26 of
        // `kotlin-collections`), and the file's own ingestion otherwise.
        if names {
            // The shared tables go below a new checker's entries only: one that ingested an
            // import already ingests the member files' ABIs above it, as before.
            let new = self.direct_imports.is_empty() && self.classes.is_empty();
            match members.shared_tables().filter(|_| new) {
                Some(shared) => {
                    self.install_shared_tables(shared);
                    for module in crate::intrinsics::NAME_MODULES {
                        self.direct_imports.insert(module.to_string());
                        self.library_modules.insert(module.to_string());
                    }
                }
                None => {
                    for abi in members.name_abis() {
                        self.ingest_built_in_abi(abi);
                    }
                }
            }
        } else {
            for module in crate::intrinsics::NAME_MODULES {
                self.direct_imports.insert(module.to_string());
                self.library_modules.insert(module.to_string());
            }
        }
        self.member_scope = Some(members);
        self
    }

    /// Ingests the ABI of a member file whose exported names are built-in names (D-021): as an
    /// import's, except that its names sit below every import of the file, so a name the file
    /// declares or imports hides it rather than making it ambiguous.
    pub fn ingest_built_in_abi(&mut self, abi: &prism_abi::FileAbi) {
        self.env.set_defining_built_ins(true);
        self.ingest_file_abi(abi);
        self.env.set_defining_built_ins(false);
    }

    /// The checker, with the ABIs of `/prism/core`, `/prism/collections` and
    /// `/prism/compose/runtime` ingested as direct imports and the member scope installed, as a
    /// workspace file importing those modules sees them: for tests that build a checker
    /// directly (D11 of `explicit-library`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_library_imports(self) -> Self {
        let mut checker = self.with_members(crate::members::test_members());
        for abi in crate::members::test_library_imports() {
            checker.ingest_file_abi(abi);
        }
        checker
    }

    /// The intrinsic extensions and properties this checker has ingested, which
    /// [`crate::members::MemberScope`] keeps.
    pub(crate) fn into_members(self) -> HashMap<(ReceiverKey, String), Extension> {
        self.members
    }

    /// How many arguments of overloaded calls this checker watched, and how many checks of
    /// them it counted (debug builds): equal when each argument was checked once, whatever
    /// the number of candidates (the `type-system` spec, "Each Argument Is Checked Once").
    #[cfg(debug_assertions)]
    pub fn overload_argument_checks(&self) -> (u64, u64) {
        self.overload_argument_checks
    }

    /// The type of node `id` of the body being built.
    pub fn type_of(&self, id: ExpressionId) -> &Type {
        self.builder.type_of(id)
    }

    fn ty(&self, id: ExpressionId) -> Type {
        self.builder.type_of(id).clone()
    }

    fn add(&mut self, kind: ExpressionKind, ty: Type, span: Span) -> ExpressionId {
        self.builder.add(kind, ty, span)
    }

    /// `id` as a place: itself when it is one, or a temporary holding its value (D5). The payload
    /// of a nullable value is a place once the nullable is held in a temporary.
    fn as_place(&mut self, id: ExpressionId) -> ExpressionId {
        match self.builder.kind(id).clone() {
            ExpressionKind::NonNullPayload { nullable } => {
                let place = self.as_place(nullable);
                if place != nullable {
                    self.builder.expression_mut(id).kind =
                        ExpressionKind::NonNullPayload { nullable: place };
                }
                id
            }
            kind if kind.is_place() => id,
            _ => {
                let (ty, span) = (self.ty(id), self.builder.span_of(id));
                self.add(ExpressionKind::Temporary { value: id }, ty, span)
            }
        }
    }
}

#[cfg(test)]
mod tests;
