//! Main TypeChecker implementation: Pass 1 declaration registration and Pass 2 body checking.
//!
//! Pass 2 builds the file's typed tree while it checks (D1 of `typed-tree`): every `infer_*` and
//! `check_*` function builds the node of the expression it checks and returns its id, and the
//! point that decides something (a coercion, a move, a borrow, a receiver pass) records it.

use crate::builder::{BodyBuilder, FileBuilder};
use crate::captures::{decide_captures, BodyKind};
use crate::error::{MissingImplicitParameter, TypeError};
use crate::scope::{DetachedLocals, Mutability, ScopeStack, SymbolKind};
use crate::types::{NominalId, Type, TypeParameter, TypeRelations};
use prism_ast::decl::{Declaration, FunctionBody, FunctionDecl, ReceiverMode, TopLevelVarDecl};
use prism_ast::expr::{BinaryOp, Expr, ExprKind, Literal};
use prism_ast::module::SourceFile;
use prism_ast::{Span, Visibility};
use prism_typed_tree::{
    BuiltinFunction, DeclarationPath, EnumItem, ExpressionId, ExpressionKind, FunctionItem, Item,
    LocalKind, StructItem, TypeTable, TypedFile, ValueItem,
};
use std::collections::{HashMap, HashSet};

mod arguments;
mod assignments;
mod calls;
mod closures;
mod coercions;
mod compose;
mod declarations;
mod embedded;
mod expressions;
mod extensions;
mod imports;
mod method_calls;
mod names;
mod operators;
mod ownership;
mod patterns;
mod properties;
mod statements;
mod structs;
mod templates;

use declarations::{declared_default_inputs, type_parameters_of};
use extensions::{ContextCandidate, ContextSource, ExtensionsOfName};
pub(crate) use extensions::{Extension, ReceiverKey};
pub use ownership::peel_indirection;
use structs::FieldVisibilities;

/// The name of the built-in list type (D2 of `collections`), reserved like [`ownership::HEAP`].
const LIST: &str = "List";

/// The name the receiver of an extension function is bound to in its body. It is a keyword, so no
/// user declaration can use it.
const THIS: &str = "this";

/// The name of a closure's implicit parameter (D1 of `implicit-it`).
const IMPLICIT_PARAMETER: &str = "it";

/// Names parameter `index` of a callee in a diagnostic: `'content'` for a declared function, or
/// `parameter 2` (counting from 1) for a function-typed value or variant, whose parameters have
/// no names.
fn describe_parameter(param_names: &[String], index: usize) -> String {
    match param_names.get(index) {
        Some(name) => format!("'{}'", name),
        None => format!("parameter {}", index + 1),
    }
}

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

/// Identifies an unannotated private declaration whose type is inferred on demand.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum InferenceKey {
    /// A top-level function or `val`, by name.
    Declaration(String),
    /// An extension function, by receiver type constructor, name and context type.
    Extension {
        receiver: ReceiverKey,
        name: String,
        context: Option<Type>,
    },
}

/// Inference state of an unannotated private top-level declaration, whose type comes from its
/// body or initializer. Such a declaration is inferred on demand, the first time it is used, so
/// its type does not depend on declaration order (D5 of `typechecker-soundness`).
#[derive(Debug, Clone)]
enum Inference {
    /// Not inferred yet.
    Pending(Box<PendingDecl>),
    /// Being inferred: reaching it again means its type depends on itself.
    InProgress,
    /// Inferred; its symbol holds the type.
    Done,
}

/// A declaration waiting for on-demand inference.
#[derive(Debug, Clone)]
enum PendingDecl {
    Function(FunctionDecl),
    Var(TopLevelVarDecl),
}

/// The state of the body being checked, swapped out while another declaration is inferred on
/// demand.
struct BodyContext {
    locals: DetachedLocals,
    in_compose_stack: Vec<bool>,
    current_expected_return: Option<Type>,
    missing_implicit_parameter: Option<MissingImplicitParameter>,
    in_function: bool,
    origin: Origin,
    consuming: bool,
    /// The tree of the body being checked, with its open closures and loops.
    builder: BodyBuilder,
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
    /// Index targets already inferred while looking for a `set` operator, by the address of
    /// their expression, with whether each is a place and may be written (D10 of
    /// `operator-conventions`).
    preinferred_places: HashMap<usize, (ExpressionId, bool, bool)>,
    /// How many names the checker made up for locals it synthesized (`index#1`).
    synthesized_names: usize,
    /// The names of the writable extension properties the file declares or imports, so that
    /// an assignment target looks a setter up only when one of its name exists (D4 of
    /// `writable-extension-properties`).
    setter_names: HashSet<String>,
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
    /// The functions annotated `@DrivesComposition` the file declares or imports, whose direct
    /// calls in a composable context are `E4030` (D6 of `compose-library-in-prism`).
    drives_composition: HashSet<DeclarationPath>,
    /// The functions, externals and property accessors annotated `@TrackCaller` the file
    /// declares or imports, whose calls pass their location (D6 of `library-state`).
    track_caller: HashSet<DeclarationPath>,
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
    /// Every struct and enum named by an ingested ABI, by bare name. Some are defined in modules
    /// the file does not import, which can be named in an `E4014` hint.
    seen_nominals: HashMap<String, Vec<NominalId>>,
    /// Every struct and enum an ingested ABI exports as a symbol. A definition an ABI records
    /// only because its exports reach the type (a private type of the import, or a type of a
    /// module it imports) is in the type table for layout only, and its members stay hidden
    /// (D4 of `codegen-aggregates`).
    exported_nominals: HashSet<NominalId>,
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
    /// Whether a parameter's default value is being checked, for `E4008`'s note (D17 of
    /// `compose-transform`).
    in_default: bool,
    /// Whether the callee being inferred is a signature-typed intrinsic function in a call,
    /// which `symbol_node` then names instead of rejecting it as a value.
    intrinsic_call: bool,
    /// Expected return type of the currently enclosing function.
    pub current_expected_return: Option<Type>,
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
            preinferred_places: HashMap::new(),
            synthesized_names: 0,
            setter_names: HashSet::new(),
            inference: HashMap::new(),
            recursive_inference: HashSet::new(),
            own_extensions: HashMap::new(),
            context_candidates: Vec::new(),
            imported_extensions: HashMap::new(),
            members: HashMap::new(),
            intrinsic_functions: HashMap::new(),
            externals: Vec::new(),
            drives_composition: HashSet::new(),
            track_caller: HashSet::new(),
            observable_read: HashSet::new(),
            constants: HashSet::new(),
            increment_operator: None,
            member_scope: None,
            direct_imports: HashSet::new(),
            seen_nominals: HashMap::new(),
            exported_nominals: HashSet::new(),
            field_visibilities: HashMap::new(),
            field_defaults: HashMap::new(),
            in_field_defaults: false,
            struct_defaults: HashMap::new(),
            default_inputs: None,
            bound_spreads: HashSet::new(),
            type_parameter_scope: Vec::new(),
            generic_callee: false,
            errors: Vec::new(),
            unknown_type_names: Vec::new(),
            in_compose_stack: vec![false],
            in_default: false,
            intrinsic_call: false,
            current_expected_return: None,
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
        }
    }

    /// The checker, with the members of the built-in types in `members` in scope after the
    /// file's own and imported members (D2 of `explicit-library`). Installing it copies a
    /// pointer: no name, extension or type comes with it.
    pub fn with_members(mut self, members: std::sync::Arc<crate::members::MemberScope>) -> Self {
        self.member_scope = Some(members);
        self
    }

    /// The checker, with the ABIs of `/prism/core`, `/prism/collections` and
    /// `/prism/compose/runtime` ingested as direct imports and the member scope installed, as a
    /// workspace file importing those modules sees them: for tests that build a checker
    /// directly (D11 of `explicit-library`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_library_imports(mut self) -> Self {
        for abi in crate::members::test_library_imports() {
            self.ingest_file_abi(abi);
        }
        self.with_members(crate::members::test_members())
    }

    /// The intrinsic extensions and properties this checker has ingested, which
    /// [`crate::members::MemberScope`] keeps.
    pub(crate) fn into_members(self) -> HashMap<(ReceiverKey, String), Extension> {
        self.members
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

    /// An error node keeping `children`, the nodes checked before checking gave up (D12).
    fn error_node(&mut self, children: Vec<ExpressionId>, span: Span) -> ExpressionId {
        self.add(ExpressionKind::Error { children }, Type::Error, span)
    }

    /// An error node around `id`, for a value that does not fit where it is used.
    fn wrap_error(&mut self, id: ExpressionId) -> ExpressionId {
        let span = self.builder.span_of(id);
        self.error_node(vec![id], span)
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

    /// Pass 2: Typechecks the bodies of all top-level declarations in the module, returning the
    /// file's typed tree. The tree is produced even when the file has type errors, which are
    /// left in [`Self::errors`].
    pub fn check_module(&mut self, source_file: &SourceFile) -> TypedFile {
        self.register_module_declarations(source_file);
        self.check_marker_declarations(source_file);
        self.check_finite_sizes(source_file);

        // Unannotated private declarations get their type from their body, inferred on demand.
        let mut inferred = HashMap::new();
        for decl in &source_file.declarations {
            let (key, pending) = match decl {
                Declaration::Function(f)
                    if f.visibility == Visibility::Private
                        && f.return_type.is_none()
                        && matches!(f.body, Some(FunctionBody::Expr(_))) =>
                {
                    let key = match &f.receiver {
                        Some(receiver) => InferenceKey::Extension {
                            receiver: ReceiverKey::of(&self.with_type_parameters(
                                type_parameters_of(&f.type_parameters),
                                |c| c.lower_type(&receiver.ty),
                            )),
                            name: operators::extension_name(&f.name, receiver.mode, f.is_operator),
                            context: f.context.as_ref().map(|c| self.lower_type(&c.ty)),
                        },
                        None => InferenceKey::Declaration(f.name.clone()),
                    };
                    (key, Box::new(PendingDecl::Function(f.clone())))
                }
                Declaration::Var(v) if v.visibility == Visibility::Private && v.ty.is_none() => (
                    InferenceKey::Declaration(v.name.clone()),
                    Box::new(PendingDecl::Var(v.clone())),
                ),
                _ => continue,
            };
            // A duplicate declaration (`E4010`) keeps the first one's inference.
            if !self.inference.contains_key(&key) {
                self.inference
                    .insert(key.clone(), Inference::Pending(pending));
                inferred.insert(decl.span(), key);
            }
        }

        for decl in &source_file.declarations {
            if let Some(key) = inferred.get(&decl.span()) {
                // Inferred on first use, or here if never used before.
                self.infer_declaration(key);
                continue;
            }
            match decl {
                Declaration::Function(f) => {
                    self.check_function_body(f);
                }
                Declaration::Struct(s) if s.fields.iter().any(|f| f.default.is_some()) => {
                    self.check_struct_defaults(s)
                }
                Declaration::Var(v) => self.check_top_level_var(v),
                // A getter is checked as the extension function it is (D6 of
                // `core-library-in-prism`).
                Declaration::ExtensionProperty(p) => {
                    if let Some(getter) = p.getter_function() {
                        self.check_function_body(&getter);
                    }
                    // A setter is checked as the extension function it is (D3 of
                    // `writable-extension-properties`).
                    if let Some(setter) = p.setter_function() {
                        self.check_setter_parameter(p);
                        self.check_function_body(&setter);
                    }
                }
                _ => {}
            }
        }
        let file = self.finish_file(source_file);
        let recursion =
            crate::recursion::check_polymorphic_recursion(source_file, &file, &self.errors);
        self.errors.extend(recursion);
        file
    }

    /// The typed tree of the file: its items in source order, structs and enums from the type
    /// table, and the functions and values whose bodies were checked.
    fn finish_file(&mut self, source_file: &SourceFile) -> TypedFile {
        let mut file = std::mem::take(&mut self.file);
        let mut items = Vec::new();
        for decl in &source_file.declarations {
            match decl {
                Declaration::Struct(s) => {
                    let id = NominalId::new(self.module_path.clone(), s.name.clone());
                    let fields = self.struct_fields(&id).unwrap_or_default();
                    items.push(Item::Struct(StructItem {
                        type_parameters: self.types.parameters(&id).to_vec(),
                        marker_parameters: self.types.marker_parameters(&id).to_vec(),
                        id,
                        visibility: s.visibility,
                        marker: s.marker,
                        fields,
                        defaults: self.struct_defaults.remove(&s.name),
                        span: s.span,
                    }));
                }
                Declaration::Enum(e) => {
                    let id = NominalId::new(self.module_path.clone(), e.name.clone());
                    let variants = self.enum_variants(&id).unwrap_or_default();
                    items.push(Item::Enum(EnumItem {
                        type_parameters: self.types.parameters(&id).to_vec(),
                        marker_parameters: self.types.marker_parameters(&id).to_vec(),
                        id,
                        visibility: e.visibility,
                        marker: e.marker,
                        variants,
                        span: e.span,
                    }));
                }
                Declaration::Function(_) | Declaration::Var(_) => {
                    if let Some(item) = file.items.remove(&decl.span()) {
                        items.push(item);
                    }
                }
                // A getter is a function item; an intrinsic property has no code: its reads
                // are lowered where they are.
                Declaration::ExtensionProperty(p) => {
                    if let Some(item) = file.items.remove(&decl.span()) {
                        items.push(item);
                    }
                    if let Some(setter) = &p.setter {
                        if let Some(item) = file.items.remove(&setter.span) {
                            items.push(item);
                        }
                    }
                }
            }
        }
        let externals = self.externals.clone();
        let tracked = self.track_caller.clone();
        TypedFile {
            module: self.module_path.clone(),
            package: self.current_package.clone(),
            items,
            bodies: file.bodies,
            types: self.types.clone(),
            externals,
            tracked,
        }
    }

    /// Starts building the body of the declaration `owner`, returning the builder of the body
    /// being built when it started, which [`Self::finish_body`] restores.
    fn start_body(&mut self, owner: DeclarationPath) -> BodyBuilder {
        std::mem::replace(&mut self.builder, BodyBuilder::new(owner))
    }

    /// Finishes the body being built, restoring `previous`, and records it with `item`, which
    /// gets the body's id.
    /// Before that, it decides which captures each of its closures owns (D2 of
    /// `escaping-closures`).
    fn finish_body(
        &mut self,
        previous: BodyBuilder,
        kind: BodyKind,
        composable: bool,
        span: Span,
        item: impl FnOnce(prism_typed_tree::BodyId) -> Item,
    ) {
        let built = std::mem::replace(&mut self.builder, previous);
        let has_closures = built.has_closures();
        let mut built = built.finish();
        // How the arguments of composables outlive them, which the captures of the closures
        // the composition keeps follow (D6 of `composable-arguments-outlive`).
        let durability = (composable || has_closures).then(|| {
            let (durability, errors) = crate::durability::decide_durability(
                &mut built,
                &self.types,
                composable,
                &self.drives_composition,
                &self.observable_read,
            );
            self.errors.extend(errors);
            durability
        });
        if has_closures {
            let errors = decide_captures(&mut built, &self.types, kind, durability.as_ref());
            self.errors.extend(errors);
        }
        let body = self.file.bodies.alloc(built);
        self.file.items.entry(span).or_insert_with(|| item(body));
    }

    /// Checks the default values of the fields of struct `s` as the parameter defaults of its
    /// constructor, whose parameters are the fields (D2 of `struct-field-defaults`): each
    /// against its field's type, with the struct's type parameters and the earlier fields in
    /// scope, the fields borrowed, never moved, outside any composable context.
    fn check_struct_defaults(&mut self, s: &prism_ast::StructDecl) {
        let id = NominalId::new(self.module_path.clone(), s.name.clone());
        // A duplicate struct (`E4010`) keeps the first one's defaults.
        if self.struct_defaults.contains_key(&s.name) {
            return;
        }
        let Some(fields) = self.struct_fields(&id) else {
            return;
        };
        if fields.len() != s.fields.len() {
            return;
        }
        let parameters = type_parameters_of(&s.type_parameters);
        let defaults = self.with_type_parameters(parameters, |c| {
            c.check_struct_defaults_in_scope(s, &id, &fields)
        });
        self.struct_defaults.insert(s.name.clone(), defaults);
    }

    fn check_struct_defaults_in_scope(
        &mut self,
        s: &prism_ast::StructDecl,
        id: &NominalId,
        fields: &[(String, bool, Type)],
    ) -> prism_typed_tree::FieldDefaults {
        let path = DeclarationPath::constructor(id);
        let previous = self.start_body(path.clone());
        let prev_in_func = std::mem::replace(&mut self.in_function, true);
        self.in_field_defaults = true;
        let outer_candidates = std::mem::take(&mut self.context_candidates);
        self.env.enter_scope();
        // A default's generator runs at the construction, outside any group, so it is never a
        // composable context (D17 of `compose-transform`).
        self.push_compose_context(false);
        for (field, (name, _, ty)) in s.fields.iter().zip(fields) {
            // A default borrows the earlier fields as a parameter default borrows the earlier
            // parameters (D11 of `borrowck-moves`).
            let inputs = (
                self.builder.body_mut().parameters.clone(),
                self.builder.closure_depth(),
            );
            let saved_inputs = self.default_inputs.replace(inputs);
            let saved_in_default = std::mem::replace(&mut self.in_default, true);
            let default = field.default.as_ref().map(|default| {
                self.with_consuming(true, |c| c.check_argument(default, ty, Origin::Value))
            });
            self.in_default = saved_in_default;
            self.default_inputs = saved_inputs;
            self.builder.body_mut().defaults.push(default);
            let sym = self.bind_local(
                name,
                ty.clone(),
                Mutability::Val,
                LocalKind::Parameter,
                field.span,
            );
            let local = Self::local_of(&sym).expect("a bound local");
            self.builder.body_mut().parameters.push(local);
            self.define_local(sym);
        }
        self.pop_compose_context();
        self.env.exit_scope();
        self.context_candidates = outer_candidates;
        self.in_function = prev_in_func;
        self.in_field_defaults = false;
        let built = std::mem::replace(&mut self.builder, previous);
        let has_closures = built.has_closures();
        let mut built = built.finish();
        if has_closures {
            let errors = decide_captures(&mut built, &self.types, BodyKind::Function, None);
            self.errors.extend(errors);
        }
        let body = self.file.bodies.alloc(built);
        prism_typed_tree::FieldDefaults {
            path,
            body,
            inputs: prism_ast::field_default_inputs(&s.fields)
                .into_iter()
                .map(|inputs| inputs.unwrap_or(prism_ast::DefaultInputs::ALL))
                .collect(),
        }
    }

    /// Checks a top-level variable's initializer: against its annotation, which is the
    /// initializer's expected type (so a closure's parameters take their types from it), as for
    /// a local `val`. An unannotated private variable takes the initializer's type.
    fn check_top_level_var(&mut self, v: &TopLevelVarDecl) {
        let previous = self.start_body(DeclarationPath::new(self.module_path.clone(), &v.name));
        let (ty, value) = if let Some(annot) = &v.ty {
            let expected = self.lower_type(annot);
            let value = self.with_consuming(true, |c| c.check_expr(&v.initializer, &expected));
            (expected, value)
        } else {
            let initializer = self.with_consuming(true, |c| c.infer_expr(&v.initializer));
            let inferred = self.ty(initializer);
            if v.visibility == Visibility::Private {
                self.env.update_type(&v.name, inferred.clone());
            }
            (inferred, initializer)
        };
        if v.is_const {
            self.check_constant(v, &ty);
        }
        self.builder.body_mut().value = Some(value);
        let path = DeclarationPath::new(self.module_path.clone(), &v.name);
        self.finish_body(previous, BodyKind::TopLevelValue, false, v.span, |body| {
            Item::Value(ValueItem {
                path,
                visibility: v.visibility,
                ty,
                body,
                span: v.span,
            })
        });
    }

    /// Checks the `const val` `v`, of type `ty` (D9 of `kotlin-spellings`): its type is one a
    /// constant may have, and its initializer is a constant expression. One walk of the
    /// initializer; nothing is evaluated, and in every other respect the constant is the
    /// top-level `val` it is.
    fn check_constant(&mut self, v: &TopLevelVarDecl, ty: &Type) {
        if !matches!(
            ty,
            Type::Int | Type::Float | Type::Bool | Type::Char | Type::String | Type::Error
        ) {
            self.errors.push(TypeError::NotAConstant {
                message: format!(
                    "the 'const val' '{}' cannot have the type '{}': a constant is an 'Int', a 'Double', a 'Boolean', a 'Char' or a 'String'",
                    v.name, ty
                ),
                span: v.ty.as_ref().map_or(v.span, |written| written.span),
            });
            return;
        }
        if let Err((message, span)) = self.constant_expression(&v.initializer) {
            self.errors.push(TypeError::NotAConstant {
                message: format!(
                    "the initializer of the 'const val' '{}' is not a constant expression: {}",
                    v.name, message
                ),
                span,
            });
        }
    }

    /// Whether `expr` is a constant expression: a literal other than `null`, a template of
    /// constant parts, the name of a `const val` of the file or of an import, or `-`, `!`, an
    /// arithmetic, comparison, equality or logical operator on constant expressions. Otherwise
    /// the first part that is not, with what it is.
    fn constant_expression(&self, expr: &Expr) -> Result<(), (String, Span)> {
        let not = |what: &str| Err((what.to_string(), expr.span));
        match &expr.kind {
            ExprKind::Literal(Literal::Null) => not("'null' is no constant"),
            ExprKind::Literal(_) => Ok(()),
            ExprKind::Template(parts) => parts.iter().try_for_each(|part| match part {
                prism_ast::TemplatePart::Text(_) => Ok(()),
                prism_ast::TemplatePart::Expression(part) => self.constant_expression(part),
            }),
            ExprKind::Ident(name) => {
                let constant = match self.env.lookup(name).map(|symbol| &symbol.kind) {
                    Some(SymbolKind::Variable {
                        module: Some(module),
                        local: None,
                        ..
                    }) => self
                        .constants
                        .contains(&DeclarationPath::new(module.clone(), name)),
                    _ => false,
                };
                if constant {
                    Ok(())
                } else {
                    Err((format!("'{}' is not a 'const val'", name), expr.span))
                }
            }
            ExprKind::Unary {
                op: prism_ast::UnaryOp::Neg | prism_ast::UnaryOp::Not,
                expr: operand,
            } => self.constant_expression(operand),
            ExprKind::Binary {
                op:
                    BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod
                    | BinaryOp::Eq
                    | BinaryOp::NotEq
                    | BinaryOp::Lt
                    | BinaryOp::LtEq
                    | BinaryOp::Gt
                    | BinaryOp::GtEq
                    | BinaryOp::And
                    | BinaryOp::Or,
                left,
                right,
            } => {
                self.constant_expression(left)?;
                self.constant_expression(right)
            }
            ExprKind::Call { .. } => not("a call is evaluated when the program runs"),
            ExprKind::MemberAccess { .. } => not("a member is read when the program runs"),
            _ => not("it is evaluated when the program runs"),
        }
    }

    /// Infers the unannotated private declaration `name` if it is still pending. Its body is
    /// checked in a fresh body context (module scope only, and a body of its own in the typed
    /// tree), so the body being checked when the declaration is first used does not leak into
    /// it.
    fn infer_declaration(&mut self, key: &InferenceKey) {
        let pending = match self.inference.get(key) {
            Some(Inference::Pending(pending)) => pending.clone(),
            _ => return,
        };
        self.inference.insert(key.clone(), Inference::InProgress);

        let saved = BodyContext {
            locals: self.env.take_locals(),
            in_compose_stack: std::mem::replace(&mut self.in_compose_stack, vec![false]),
            current_expected_return: self.current_expected_return.take(),
            missing_implicit_parameter: self
                .missing_implicit_parameter
                .replace(MissingImplicitParameter::OutsideClosures),
            in_function: std::mem::replace(&mut self.in_function, false),
            origin: std::mem::replace(&mut self.origin, Origin::Value),
            consuming: std::mem::replace(&mut self.parent_consuming, false),
            builder: std::mem::replace(
                &mut self.builder,
                BodyBuilder::new(DeclarationPath::new("", "<none>")),
            ),
        };
        match pending.as_ref() {
            PendingDecl::Function(f) => self.check_function_body(f),
            PendingDecl::Var(v) => self.check_top_level_var(v),
        }
        self.env.restore_locals(saved.locals);
        self.in_compose_stack = saved.in_compose_stack;
        self.current_expected_return = saved.current_expected_return;
        self.missing_implicit_parameter = saved.missing_implicit_parameter;
        self.in_function = saved.in_function;
        self.origin = saved.origin;
        self.parent_consuming = saved.consuming;
        self.builder = saved.builder;

        self.inference.insert(key.clone(), Inference::Done);
    }

    /// Before `name` is read at `span`, infers it if it is a pending unannotated declaration.
    /// Reaching a declaration whose inference is in progress means its type depends on itself,
    /// which reports `E4013` once per declaration. The use then sees the declaration's provisional
    /// type, whose inferred part (a function's return type, a variable's type) is the error type.
    fn ensure_inferred(&mut self, name: &str, span: Span) {
        if !self.env.resolves_at_module_level(name) {
            return;
        }
        self.ensure_key_inferred(&InferenceKey::Declaration(name.to_string()), span);
    }

    /// Like [`Self::ensure_inferred`], for the declaration or own extension `key`.
    fn ensure_key_inferred(&mut self, key: &InferenceKey, span: Span) {
        match self.inference.get(key) {
            Some(Inference::Pending(_)) => self.infer_declaration(key),
            Some(Inference::InProgress) if self.recursive_inference.insert(key.clone()) => {
                let name = match key {
                    InferenceKey::Declaration(name) => name.clone(),
                    InferenceKey::Extension { receiver, name, .. } => match receiver {
                        ReceiverKey::Nominal(id) => format!("{}.{}", id.name, name),
                        ReceiverKey::List => format!("{}.{}", LIST, name),
                        ReceiverKey::Other(ty) => format!("{}.{}", ty, name),
                    },
                };
                self.errors.push(TypeError::CannotInferType {
                    help: None,
                    message: format!(
                        "cannot infer the type of '{}' because it depends on itself; add an explicit type",
                        name
                    ),
                    span,
                });
            }
            _ => {}
        }
    }

    /// Typechecks an individual function declaration body, with its type parameters in scope:
    /// a generic body is checked once, against its type parameters and their bounds alone (D5
    /// of `generics`).
    pub fn check_function_body(&mut self, f: &FunctionDecl) {
        self.with_type_parameters(type_parameters_of(&f.type_parameters), |c| {
            c.check_function_body_in_scope(f)
        });
    }

    fn check_function_body_in_scope(&mut self, f: &FunctionDecl) {
        let receiver_ty = f.receiver.as_ref().map(|r| self.lower_type(&r.ty));
        let context_ty = f
            .context
            .as_ref()
            .map(|c| self.lower_type(&c.ty))
            .filter(|ty| ty != &Type::Error);
        let path = match (&receiver_ty, &f.receiver) {
            (Some(receiver_ty), Some(receiver)) => DeclarationPath::extension(
                self.module_path.clone(),
                receiver_ty.clone(),
                operators::extension_name(&f.name, receiver.mode, f.is_operator),
            )
            .with_context(context_ty.clone()),
            _ => DeclarationPath::new(self.module_path.clone(), &f.name),
        };
        let previous = self.start_body(path.clone());
        let prev_in_func = self.in_function;
        self.in_function = true;
        self.env.enter_scope();
        self.push_compose_context(f.is_compose);
        // The function's own context: its receiver, then its context parameter (D7 of
        // `receiver-lambdas`), bound below.
        let outer_candidates = std::mem::take(&mut self.context_candidates);

        // A context parameter is the first parameter, a shared borrow of its type, before the
        // receiver (D6 of `receiver-lambdas`). It is no implicit receiver.
        let mut context_candidate = None;
        if let (Some(context), Some(context_ty)) = (&f.context, &context_ty) {
            let sym = self.bind_local(
                &context.name,
                Type::Reference {
                    mutable: false,
                    inner: Box::new(context_ty.clone()),
                },
                Mutability::Val,
                LocalKind::Parameter,
                context.span,
            );
            let local = Self::local_of(&sym).expect("a bound local");
            self.builder.body_mut().parameters.push(local);
            context_candidate = Self::context_candidate(
                &sym,
                ContextSource::ContextParameter(context.name.clone()),
            );
            self.define_local(sym);
        }

        // An extension binds its receiver as the `val` named `this`, before the parameters, so
        // defaults may read it (D4 of `extension-methods`). No user name can collide with it,
        // because `this` is a keyword.
        if let (Some(receiver), Some(receiver_ty)) = (&f.receiver, &receiver_ty) {
            let this_ty = match receiver.mode {
                ReceiverMode::Shared => Type::Reference {
                    mutable: false,
                    inner: Box::new(receiver_ty.clone()),
                },
                ReceiverMode::Mutable => Type::Reference {
                    mutable: true,
                    inner: Box::new(receiver_ty.clone()),
                },
                ReceiverMode::Consuming => receiver_ty.clone(),
            };
            let sym = self.bind_local(
                THIS,
                this_ty,
                Mutability::Val,
                LocalKind::Receiver,
                receiver.span,
            );
            let local = Self::local_of(&sym).expect("a bound local");
            self.builder.body_mut().parameters.push(local);
            self.context_candidates.extend(Self::context_candidate(
                &sym,
                ContextSource::ExtensionReceiver,
            ));
            self.define_local(sym);
        }
        self.context_candidates.extend(context_candidate);

        // Bind parameters in local scope. A default value is checked against its parameter type
        // before the parameter is bound, so it may refer to earlier parameters only.
        let mut parameters = Vec::new();
        for p in &f.params {
            let p_ty = self.parameter_type(p);
            // A vararg's elements are stored in a list, so they hold no borrow (D2 of
            // `vararg`).
            if let (true, Type::List(element)) = (p.is_vararg, &p_ty) {
                if element.reference_outside_functions().is_some() {
                    self.errors.push(TypeError::BorrowInTypeArgument {
                        argument: (**element).clone(),
                        owner: format!("vararg parameter '{}'", p.name),
                        span: p.ty.span,
                    });
                }
            }
            // A default value is evaluated as the call's argument, so it is borrowed like one.
            // Its generator only borrows `this` and the earlier parameters (D11 of
            // `borrowck-moves`).
            let inputs = (
                self.builder.body_mut().parameters.clone(),
                self.builder.closure_depth(),
            );
            let saved_inputs = self.default_inputs.replace(inputs);
            // A default's generator runs in the caller before the call, outside the callee's
            // groups, so it is never a composable context (D17 of `compose-transform`).
            self.push_compose_context(false);
            let saved_in_default = std::mem::replace(&mut self.in_default, true);
            let default_ty = p_ty.clone();
            let default = p.default_value.as_ref().map(|default| {
                self.with_consuming(true, |c| {
                    c.check_argument(default, &default_ty, Origin::Value)
                })
            });
            self.in_default = saved_in_default;
            self.pop_compose_context();
            self.default_inputs = saved_inputs;
            self.builder.body_mut().defaults.push(default);
            let sym = self.bind_local(
                &p.name,
                p_ty.clone(),
                Mutability::Val,
                LocalKind::Parameter,
                p.span,
            );
            let local = Self::local_of(&sym).expect("a bound local");
            self.builder.body_mut().locals[local].parameter_kind = p.kind;
            self.builder.body_mut().parameters.push(local);
            self.define_local(sym);
            parameters.push((p.name.clone(), p_ty));
        }

        let declared_ret = f.return_type.as_ref().map(|t| self.lower_type(t)).or({
            if matches!(f.body, Some(FunctionBody::Block(_)) | None) {
                Some(Type::Unit)
            } else {
                None
            }
        });
        let prev_ret = self.current_expected_return.take();
        self.current_expected_return = declared_ret.clone();
        let prev_unit_without_return_type = std::mem::replace(
            &mut self.unit_without_return_type,
            f.return_type.is_none() && matches!(f.body, Some(FunctionBody::Block(_))),
        );

        let mut return_type = declared_ret.clone().unwrap_or(Type::Error);
        if let Some(body) = &f.body {
            let value = match body {
                FunctionBody::Block(block) => {
                    // The final expression of a non-`Unit` body is the returned value.
                    let origin = match &declared_ret {
                        Some(Type::Unit) | None => Origin::Value,
                        Some(_) => Origin::Return,
                    };
                    let block_id = self.with_origin(origin, |c| {
                        c.with_consuming(true, |c| c.check_block(block, declared_ret.as_ref()))
                    });
                    let block_ty = self.ty(block_id);
                    if let Some(expected) = &declared_ret {
                        // A `Unit` block body discards its final value (see `check_block`).
                        if expected != &Type::Unit && !block_ty.is_assignable_to(expected) {
                            self.errors.push(TypeError::ReturnTypeMismatch {
                                expected: expected.clone(),
                                found: block_ty,
                                span: block.span,
                                help: None,
                            });
                        }
                    }
                    block_id
                }
                FunctionBody::Expr(expr) => {
                    let value = if let Some(expected) = &declared_ret {
                        self.check_expr_at(expr, expected, Origin::Return)
                    } else {
                        self.with_consuming(true, |c| c.infer_expr(expr))
                    };

                    if declared_ret.is_none() {
                        let expr_ty = self.ty(value);
                        return_type = expr_ty.clone();
                        let inferred = Type::Fn {
                            is_compose: f.is_compose,
                            receiver: false,
                            params: f.params.iter().map(|p| self.parameter_type(p)).collect(),
                            kinds: f.params.iter().map(|p| p.kind).collect(),
                            ret: Box::new(expr_ty),
                        };
                        if f.is_operator {
                            self.check_operator_result(f, &return_type);
                        }
                        match &receiver_ty {
                            Some(receiver_ty) => {
                                let mode =
                                    f.receiver.as_ref().map_or(ReceiverMode::Shared, |r| r.mode);
                                let name = operators::extension_name(&f.name, mode, f.is_operator);
                                let key = (ReceiverKey::of(receiver_ty), name);
                                let context = f.context.as_ref().map(|c| self.lower_type(&c.ty));
                                if let Some(extension) = self
                                    .own_extensions
                                    .get_mut(&key)
                                    .and_then(|all| all.of_context_mut(&context))
                                {
                                    if let SymbolKind::Function { fn_type, .. } =
                                        &mut extension.symbol.kind
                                    {
                                        *fn_type = inferred;
                                    }
                                }
                            }
                            None => {
                                self.env.update_type(&f.name, inferred);
                            }
                        }
                    }
                    value
                }
            };
            self.builder.body_mut().value = Some(value);
        }

        self.current_expected_return = prev_ret;
        self.unit_without_return_type = prev_unit_without_return_type;
        self.pop_compose_context();
        self.env.exit_scope();
        self.in_function = prev_in_func;
        self.context_candidates = outer_candidates;
        let explicit_groups = f.is_compose && f.has_explicit_groups();
        if explicit_groups {
            self.check_explicit_groups_body();
        }
        let receiver = f
            .receiver
            .as_ref()
            .zip(receiver_ty)
            .map(|(receiver, ty)| (receiver.mode, ty));
        let type_parameters = self.type_parameter_scope.clone();
        self.finish_body(previous, BodyKind::Function, f.is_compose, f.span, |body| {
            Item::Function(FunctionItem {
                path,
                visibility: f.visibility,
                is_compose: f.is_compose,
                explicit_groups,
                type_parameters,
                receiver,
                context: f
                    .context
                    .as_ref()
                    .zip(context_ty)
                    .map(|(c, ty)| Box::new((c.name.clone(), ty))),
                parameters,
                default_inputs: declared_default_inputs(f)
                    .into_iter()
                    .map(|inputs| inputs.unwrap_or(prism_ast::DefaultInputs::ALL))
                    .collect(),
                return_type,
                body,
                span: f.span,
            })
        });
    }

    /// Reports that `found` is not assignable to `expected`, with the code of the current
    /// expectation origin.
    fn report_mismatch(&mut self, expected: &Type, found: Type, span: Span) {
        self.report_mismatch_with_help(expected, found, span, None);
    }

    /// Like [`Self::report_mismatch`], with a fix to suggest.
    fn report_mismatch_with_help(
        &mut self,
        expected: &Type,
        found: Type,
        span: Span,
        help: Option<String>,
    ) {
        let expected = expected.clone();
        self.errors.push(match self.origin {
            Origin::Value => TypeError::TypeMismatch {
                expected,
                found,
                span,
                help: help.clone(),
            },
            Origin::Return => TypeError::ReturnTypeMismatch {
                expected,
                found,
                span,
                help: help.clone(),
            },
            Origin::Argument => TypeError::ArgumentTypeMismatch {
                expected,
                found,
                span,
                help: help.clone(),
            },
        });
    }
}

#[cfg(test)]
mod tests;
