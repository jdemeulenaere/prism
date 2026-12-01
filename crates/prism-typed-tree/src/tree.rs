//! The typed tree of one file: its declarations, and one body per function and top-level `val`.
//!
//! The tree's invariants, checked by [`TypedFile::validate`]:
//!
//! - **Places** (D5 of `typed-tree`). [`ExpressionKind::Local`], [`ExpressionKind::TopLevelValue`],
//!   [`ExpressionKind::Field`], [`ExpressionKind::Deref`], [`ExpressionKind::NonNullPayload`],
//!   [`ExpressionKind::SmartCast`] and [`ExpressionKind::Temporary`] are places. A place
//!   whose value is consumed is wrapped in [`ExpressionKind::Move`] or [`ExpressionKind::Copy`];
//!   a place anywhere else is read in place. The operand of a move, copy, borrow, field or index,
//!   and an assignment's target, is always a place.
//! - **Slot types** (D6). In a tree without type errors, every child's type equals the type its
//!   position expects (an argument its parameter, a value its place, a branch its `if`, a tail
//!   its block); where a value fits only by subtyping, a [`ExpressionKind::Coerce`] node of the
//!   expected type wraps it.
//! - **Chains** (D7). [`ExpressionKind::NonNullPayload`] appears only inside the chain of a
//!   [`ExpressionKind::SafeNavigation`], which it leaves with `null` when its operand is `null`.
//! - **Error nodes** (D12). A tree without type errors has no [`ExpressionKind::Error`] node and
//!   no node or binding of the error type.

use crate::arena::{Arena, BodyId, ExpressionId, LocalId, StatementId};
use crate::types::{NominalId, ParameterKind, Type, TypeParameter, TypeTable};
use prism_ast::{Literal, ReceiverMode, Span, TypeMarker, Visibility};
use std::fmt;

/// The typed tree of one file.
#[derive(Debug, Clone, PartialEq)]
pub struct TypedFile {
    /// The file's module path (`app/main`).
    pub module: String,
    /// The file's package (`app`), `None` at the workspace root.
    pub package: Option<String>,
    /// The file's declarations, in source order.
    pub items: Vec<Item>,
    /// The bodies the items point at, in checking order.
    pub bodies: Arena<BodyId, Body>,
    /// Every struct and enum the file knows, with its marker and, when known, its fields or
    /// variants (D4 of `mir-lowering`), so later stages need neither the checker nor the ABIs.
    pub types: TypeTable,
    /// The `external` functions the file declares or imports (D5 of `standard-library`): a
    /// function reference to one of them is lowered to an adapter calling it by symbol.
    pub externals: Vec<DeclarationPath>,
    /// The functions, externals and property accessors annotated `@TrackCaller` the file
    /// declares or imports (D6 of `library-state`): a call of one passes its location, and the
    /// body of one receives it.
    pub tracked: std::collections::HashSet<DeclarationPath>,
}

/// A declaration of the file.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Function(FunctionItem),
    Struct(StructItem),
    Enum(EnumItem),
    Value(ValueItem),
    Class(ClassItem),
}

/// A class declaration (D2 of `classes`): its identity and its stored properties in storage
/// order. Its constructors, member functions and written accessors are function items of
/// their own.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassItem {
    pub id: NominalId,
    pub visibility: Visibility,
    /// The type parameters of a generic class or interface, with their variance and bounds
    /// (D2 of `generic-classes`).
    pub type_parameters: Vec<crate::types::TypeParameter>,
    pub properties: Vec<ClassProperty>,
    /// Whether it is an interface, which has no contents (D2 of `interfaces-and-inheritance`).
    pub is_interface: bool,
    /// The supertypes, the superclass first, then the interfaces as written.
    pub supertypes: Vec<NominalId>,
    /// An interface's members, each as its signature (`id(): Int`, `val name: Int`), sorted.
    pub members: Vec<String>,
    pub span: Span,
}

/// A stored property of a class: a field of its object's contents.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassProperty {
    pub name: String,
    pub is_var: bool,
    /// The declared type. The contents' field is its nullable when the property is `checked`.
    pub ty: Type,
    /// Whether the property is stored in checked form (D13 of `classes`).
    pub checked: bool,
    /// What it holds when it is a capture of an object expression (D18 of
    /// `interfaces-and-inheritance`).
    pub capture: Option<PropertyCapture>,
}

/// A property of an object expression's class that holds one of its captures.
#[derive(Debug, Clone, PartialEq)]
pub struct PropertyCapture {
    /// Its position among the captures.
    pub index: usize,
    /// The local or receiver captured.
    pub source: String,
    /// How the object holds it: shared, copied or moved.
    pub mode: CaptureMode,
}

/// A function or extension function.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionItem {
    pub path: DeclarationPath,
    pub visibility: Visibility,
    pub is_compose: bool,
    /// Whether it is a composable annotated `@ExplicitGroupsComposable`, which starts no group
    /// of its own (D5 of `compose-library-in-prism`).
    pub explicit_groups: bool,
    /// The type parameters of a generic function, in order, with their bounds; the types of
    /// its signature and body mention them.
    pub type_parameters: Vec<TypeParameter>,
    /// The receiver of an extension: its mode and its type (`User` for `fun User.greet()`).
    pub receiver: Option<(ReceiverMode, Type)>,
    /// The context parameter: its name and type (`scope` and `RowScope` for
    /// `context(scope: RowScope)`), passed as a shared borrow before the receiver (D9 of
    /// `receiver-lambdas`).
    pub context: Option<Box<(String, Type)>>,
    /// The declared parameters, without the context and the receiver.
    pub parameters: Vec<(String, Type)>,
    /// For each declared parameter, what its default value reads of its generator's inputs
    /// (D26 of `ui-toolkit`); [`prism_ast::DefaultInputs::ALL`] for one without a default.
    pub default_inputs: Vec<prism_ast::DefaultInputs>,
    /// The declared or inferred return type.
    pub return_type: Type,
    pub body: BodyId,
    pub span: Span,
}

impl FunctionItem {
    /// How many parameters precede the declared ones: the context and the receiver.
    pub fn leading_parameters(&self) -> usize {
        usize::from(self.context.is_some()) + usize::from(self.receiver.is_some())
    }
}

/// A struct declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct StructItem {
    pub id: NominalId,
    pub visibility: Visibility,
    /// The type parameters of a generic struct, which its field types mention.
    pub type_parameters: Vec<TypeParameter>,
    pub marker: Option<TypeMarker>,
    /// The indices of the type parameters that condition the marker (D6 of `generics`).
    pub marker_parameters: Vec<u32>,
    /// The fields as `(name, is_var, type)`, in declaration order: a field is named by its index.
    pub fields: Vec<(String, bool, Type)>,
    /// The fields' default values, when any field has one (D2 of `struct-field-defaults`).
    pub defaults: Option<FieldDefaults>,
    pub span: Span,
}

/// The default values of a struct's fields, checked and lowered as the parameter defaults of
/// its constructor, whose parameters are the fields (D2 of `struct-field-defaults`).
#[derive(Debug, Clone, PartialEq)]
pub struct FieldDefaults {
    /// The constructor's path, `<module>::<Struct>`, which names the generators: the default of
    /// field `i` is the generator of declared parameter `i` of this path.
    pub path: DeclarationPath,
    /// The body holding the defaults: one parameter local per field, in field order, and one
    /// default slot per field; it has no value.
    pub body: BodyId,
    /// For each field, what its default reads of the earlier fields;
    /// [`prism_ast::DefaultInputs::ALL`] for one without a default.
    pub inputs: Vec<prism_ast::DefaultInputs>,
}

impl StructItem {
    /// The function item whose parameter defaults are the struct's field defaults: the
    /// constructor named by [`FieldDefaults::path`], taking the fields, without a value.
    pub fn defaults_function(&self) -> Option<FunctionItem> {
        let defaults = self.defaults.as_ref()?;
        Some(FunctionItem {
            path: defaults.path.clone(),
            visibility: self.visibility,
            is_compose: false,
            explicit_groups: false,
            type_parameters: self.type_parameters.clone(),
            receiver: None,
            context: None,
            parameters: self
                .fields
                .iter()
                .map(|(name, _, ty)| (name.clone(), ty.clone()))
                .collect(),
            default_inputs: defaults.inputs.clone(),
            return_type: Type::Struct {
                id: self.id.clone(),
                arguments: self
                    .type_parameters
                    .iter()
                    .map(|parameter| Type::Parameter(parameter.clone()))
                    .collect(),
            },
            body: defaults.body,
            span: self.span,
        })
    }
}

/// An enum declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct EnumItem {
    pub id: NominalId,
    pub visibility: Visibility,
    /// The type parameters of a generic enum, which its payload types mention.
    pub type_parameters: Vec<TypeParameter>,
    pub marker: Option<TypeMarker>,
    /// The indices of the type parameters that condition the marker (D6 of `generics`).
    pub marker_parameters: Vec<u32>,
    /// The variants as `(name, payload types)`, in declaration order: a variant is named by its
    /// index.
    pub variants: Vec<(String, Vec<Type>)>,
    pub span: Span,
}

/// A top-level `val`.
#[derive(Debug, Clone, PartialEq)]
pub struct ValueItem {
    pub path: DeclarationPath,
    pub visibility: Visibility,
    /// The declared or inferred type.
    pub ty: Type,
    pub body: BodyId,
    pub span: Span,
}

/// The parameter types of a function, which tell the overloads of one name apart (D1 of
/// `overloads`): each as the function's type holds it, a `vararg` parameter as the `List<E>`
/// of its element type, with the index of that parameter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Signature {
    pub parameters: Vec<Type>,
    pub vararg: Option<usize>,
}

impl Signature {
    /// The signature as a path writes it, `(Double, &Shape, vararg Int)`, `render` writing each
    /// type; a `vararg` parameter is written by its element type.
    pub fn text(&self, render: impl Fn(&Type) -> String) -> String {
        let parameters: Vec<String> = self
            .parameters
            .iter()
            .enumerate()
            .map(|(index, ty)| match ty.list_element() {
                Some(element) if self.vararg == Some(index) => {
                    format!("vararg {}", render(element))
                }
                _ => render(ty),
            })
            .collect();
        format!("({})", parameters.join(", "))
    }
}

/// The identity of a top-level function, extension or `val`: its defining module, the receiver
/// type for an extension, its name (D4), the context type of an extension with a context
/// parameter (D9 of `receiver-lambdas`), and the parameter types of a function whose name is
/// overloaded (D13 of `overloads`). It is the ABI's identity for an exported symbol.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeclarationPath {
    pub module: String,
    pub receiver: Option<Type>,
    pub name: String,
    /// The context type of an extension with a context parameter; `None` for every other
    /// declaration, a plain function with a context included, which is not overloaded by it.
    pub context: Option<Box<Type>>,
    /// The parameter types of a function that shares its name (and, for an extension, its
    /// receiver type constructor and context) with another function of its file; `None` for a
    /// name declared once, whose path, symbol and group keys therefore never change when its
    /// parameter list is edited (D13 of `overloads`).
    pub signature: Option<Box<Signature>>,
}

impl DeclarationPath {
    /// The path of a plain declaration `name` of `module`.
    pub fn new(module: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            module: module.into(),
            receiver: None,
            name: name.into(),
            context: None,
            signature: None,
        }
    }

    /// The path of the constructor of struct `id`, `<module>::<Struct>`, which names the
    /// generators of its field defaults (D2 of `struct-field-defaults`). No function shares
    /// it, since a file declares one top-level declaration per name.
    pub fn constructor(id: &crate::types::NominalId) -> Self {
        Self::new(id.module.clone(), id.name.clone())
    }

    /// The path of the extension `name` on `receiver`, declared in `module`.
    pub fn extension(module: impl Into<String>, receiver: Type, name: impl Into<String>) -> Self {
        // A class's or an interface's arguments are erased (D2 of `generic-classes`): a member
        // of `Box<T>` is named by `Box`, whatever the arguments of the receiver it is reached
        // on.
        let receiver = match receiver {
            Type::Class { id, .. } => Type::plain_class(id),
            Type::Interface { id, .. } => Type::plain_interface(id),
            other => other,
        };
        Self {
            module: module.into(),
            receiver: Some(receiver),
            name: name.into(),
            context: None,
            signature: None,
        }
    }

    /// The path of a function whose name is overloaded, with its parameter types `signature`;
    /// `None` leaves the path of a name declared once.
    pub fn with_signature(mut self, signature: Option<Signature>) -> Self {
        self.signature = signature.map(Box::new);
        self
    }

    /// `(P1, P2)` after the name of a function whose name is overloaded, `render` writing each
    /// type; empty for any other path.
    pub fn signature_suffix(&self, render: impl Fn(&Type) -> String) -> String {
        match &self.signature {
            Some(signature) => signature.text(render),
            None => String::new(),
        }
    }

    /// The path with the context type `context`, which only an extension's path records.
    pub fn with_context(mut self, context: Option<Type>) -> Self {
        if self.receiver.is_some() {
            self.context = context.map(Box::new);
        }
        self
    }

    /// `#context(<type>)` after the path of an extension with a context, `render` writing the
    /// type; empty for any other path.
    pub fn context_suffix(&self, render: impl Fn(&Type) -> String) -> String {
        match &self.context {
            Some(context) => format!("#context({})", render(context)),
            None => String::new(),
        }
    }
}

impl fmt::Display for DeclarationPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.receiver {
            Some(receiver) => write!(
                f,
                "{}::{}.{}{}{}",
                self.module,
                receiver,
                self.name,
                self.signature_suffix(Type::to_string),
                self.context_suffix(Type::to_string)
            ),
            None => write!(
                f,
                "{}::{}{}",
                self.module,
                self.name,
                self.signature_suffix(Type::to_string)
            ),
        }
    }
}

/// The body of a function or of a top-level `val`: its bindings, expressions and statements.
/// A closure's parameters and locals live in the body of its enclosing declaration (D11).
#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    /// The declaration the body belongs to.
    pub owner: DeclarationPath,
    pub locals: Arena<LocalId, Local>,
    pub expressions: Arena<ExpressionId, Expression>,
    pub statements: Arena<StatementId, Statement>,
    /// The function's parameters, `this` first for an extension. Empty for a `val`.
    pub parameters: Vec<LocalId>,
    /// One default value per declared parameter (without `this`), evaluated at the call. It may
    /// read `this` and the earlier parameters.
    pub defaults: Vec<Option<ExpressionId>>,
    /// The function's body or the `val`'s initializer; `None` for a function without a body.
    pub value: Option<ExpressionId>,
    /// The types of the function's arguments (its context, receiver and declared parameters)
    /// and then its result, or the `val`'s type alone, as the program wrote them, kept by
    /// [`TypedFile::lower_classes`] when one of them names a class or an interface: the
    /// lowered types forget an interface's identity and every class's type arguments, which a
    /// reload's slot contracts compare (`hot-reload`, "Slots Record the Contract of Their Code").
    pub written_signature: Option<Box<[Type]>>,
    /// The types as written of the body's closures (their function types) and of the locals
    /// they capture, where they name a class or an interface, kept by
    /// [`TypedFile::lower_classes`]: a closure's slot contract covers them, as a function's
    /// covers [`Self::written_signature`].
    pub written_closures: Vec<(WrittenOf, Type)>,
}

/// What a type of [`Body::written_closures`] is the type of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrittenOf {
    Closure(ExpressionId),
    Local(LocalId),
}

impl Body {
    /// The type of `of` as written, when [`Self::written_closures`] keeps it.
    pub fn written(&self, of: WrittenOf) -> Option<&Type> {
        self.written_closures
            .iter()
            .find(|(key, _)| *key == of)
            .map(|(_, ty)| ty)
    }
}

impl Body {
    /// An empty body owned by `owner`.
    pub fn new(owner: DeclarationPath) -> Self {
        Self {
            owner,
            locals: Arena::new(),
            expressions: Arena::new(),
            statements: Arena::new(),
            parameters: Vec::new(),
            defaults: Vec::new(),
            value: None,
            written_signature: None,
            written_closures: Vec::new(),
        }
    }

    /// The type of expression `id`.
    pub fn type_of(&self, id: ExpressionId) -> &Type {
        &self.expressions[id].ty
    }
}

/// A binding of a body. Two declarations with the same name are distinct bindings.
#[derive(Debug, Clone, PartialEq)]
pub struct Local {
    pub name: String,
    pub ty: Type,
    /// Whether the binding is a `var`.
    pub mutable: bool,
    /// Whether the binding is lowered as a heap-allocated 24-byte cell (D6 of
    /// `shared-function-values`): a `var` captured by an owning lambda and assigned after its
    /// declaration.
    pub is_cell: bool,
    pub kind: LocalKind,
    /// How a parameter or closure parameter is declared: `escaping`, when its function value
    /// holds no borrow and may be kept (D4 of `escaping-closures`), else plain. Always plain for
    /// other bindings.
    pub parameter_kind: ParameterKind,
    /// Whether this binding is an inline parameter of an `inline fun`: a function-typed
    /// parameter that is neither `noinline` nor `crossinline` (`shared-function-values` D4).
    /// Always `false` for other bindings.
    pub is_inline_parameter: bool,
    pub span: Span,
}

/// What declares a binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalKind {
    /// The `this` of an extension.
    Receiver,
    /// A function parameter.
    Parameter,
    /// A local `val` or `var`.
    Let,
    /// The variable of a `for` loop.
    ForVariable,
    /// A closure parameter.
    ClosureParameter,
    /// The implicit parameter `it` of a closure without a header, declared at its `{` (D5 of
    /// `implicit-it`).
    ImplicitClosureParameter,
    /// The `this` of a lambda with a receiver, its first parameter, declared at its `{` (D3 of
    /// `receiver-lambdas`).
    ClosureReceiver,
    /// A binding of a pattern (`val r` in `Shape.Circle(val r)`) or a destructuring
    /// declaration, whose type its [`BindingMode`] gives (D14 of `payload-patterns`).
    PatternBinding,
}

/// An expression node: its kind, its type and the span of the source it stands for.
#[derive(Debug, Clone, PartialEq)]
pub struct Expression {
    pub kind: ExpressionKind,
    pub ty: Type,
    pub span: Span,
}

/// What an expression node is.
#[derive(Debug, Clone, PartialEq)]
pub enum ExpressionKind {
    /// A literal value.
    Literal(Literal),
    /// A static `KProperty<*>` object emitted for a delegated declaration (D4 of
    /// `property-delegation`), identified uniquely by `(module, id)` with property name `name`.
    PropertyDescriptor {
        module: String,
        id: u32,
        name: String,
    },

    // Places (D5).
    /// A binding of the body.
    Local(LocalId),
    /// A top-level `val` of the file or of a direct import.
    TopLevelValue(DeclarationPath),
    /// Field `index` (named `name`) of the struct value `base`, a place.
    Field {
        base: ExpressionId,
        index: usize,
        name: String,
    },
    /// The referent of `pointer`, a `&T`, `&mut T` or `Heap<T>`.
    Deref { pointer: ExpressionId },
    /// The payload of `nullable`, which leaves the innermost enclosing chain with `null` when
    /// `nullable` is `null` (D7). A place when `nullable` is one.
    NonNullPayload { nullable: ExpressionId },
    /// The place `place` read at the type the checker's facts prove for it (D3 of
    /// `smart-casts`): for a null fact, a place of type `T?` read as `T`, with no test. A place,
    /// since its operand is one: a move, a copy or a borrow of it is one of the value it
    /// narrows.
    SmartCast { place: ExpressionId },
    /// The value of a checked property of an object (D13 of `classes`): the payload of
    /// `storage`, the field that holds the nullable of the property's type. With `checked`,
    /// reading it tests the storage and ends the program with the uninitialized-property
    /// error when it is `null`; the initialization pass clears the flag of the reads it
    /// proves. A place when `storage` is one.
    PropertyPayload {
        storage: ExpressionId,
        checked: bool,
    },
    /// `value` evaluated into storage that lives until the end of the enclosing statement.
    Temporary { value: ExpressionId },

    // Uses of places.
    /// The value of the place, moved out of it.
    Move { place: ExpressionId },
    /// The value of the place, copied (its type is `Copy`).
    Copy { place: ExpressionId },
    /// Another reference to the object the place refers to (D3 of `classes`): the place, of a
    /// class type or its nullable, is read and stays as it was, and the object's count grows
    /// by one, unless the place holds `null`.
    Share { place: ExpressionId },
    /// A borrow of the place.
    Borrow {
        mutable: bool,
        origin: BorrowOrigin,
        place: ExpressionId,
    },
    /// Evaluates `chain`, whose [`ExpressionKind::NonNullPayload`] nodes may leave it with
    /// `null`. Its type is the chain's type made nullable (D7).
    SafeNavigation {
        chain: ExpressionId,
        origin: SafeNavigationOrigin,
    },
    /// `value` converted to this node's type by assignability (D6), or, for the unbox kinds,
    /// by a cast (D7 of `uniform-words`).
    Coerce {
        value: ExpressionId,
        kind: CoercionKind,
    },
    /// `value is target`, or `value !is target` when `negated`: whether the word `value`, an
    /// `Any` or an `Any?` read in place, holds a value of the type `target`, which is recorded
    /// resolved (D8 of `uniform-words`). Of type `Boolean`.
    TypeTest {
        value: ExpressionId,
        target: Type,
        negated: bool,
    },

    // Values.
    /// A top-level function read as a value.
    FunctionReference(DeclarationPath),
    /// A variant with a payload, read as its constructor function.
    VariantConstructor {
        enum_id: NominalId,
        index: usize,
        name: String,
    },
    /// A call (D8).
    Call(Call),
    /// A struct or variant construction, its fields in declaration order (D8).
    Construct {
        kind: ConstructKind,
        fields: Vec<ConstructField>,
        /// The field indices of the written values, in source order.
        evaluation_order: Vec<usize>,
    },
    /// `start..end` or `start..<end`, of the built-in `Range` type.
    Range {
        start: ExpressionId,
        end: ExpressionId,
        end_inclusive: bool,
    },
    /// An arithmetic or comparison operator over operands read in place.
    Binary {
        operator: BinaryOperator,
        left: ExpressionId,
        right: ExpressionId,
    },
    /// `-` or `!` over an operand read in place.
    Unary {
        operator: UnaryOperator,
        operand: ExpressionId,
    },
    /// `&&` or `||`, which evaluates `right` only when needed.
    Logical {
        operator: LogicalOperator,
        left: ExpressionId,
        right: ExpressionId,
    },
    /// `nullable ?: fallback`, which evaluates `fallback` only when `nullable` is `null`.
    Elvis {
        nullable: ExpressionId,
        fallback: ExpressionId,
    },
    /// A string template, of type `String`: its text runs and the values of its parts, in source
    /// order (D9 of `string-templates`). A value part is a `String`, `Int`, `Double`, `Bool` or
    /// `Char` read in place, as an operator's operand is: a place is not wrapped in a move or a
    /// copy, and a computed value (a `toString()` call among them) is a temporary.
    Template { parts: Vec<TemplatePart> },

    // Control flow (D9).
    /// A block: its statements, and its tail, which is the block's value. A block whose value is
    /// discarded has no tail. `close_brace` is the span of its closing `}` (the whole block's
    /// for an unbraced or synthesized block), where the MIR of a block that falls through drops
    /// its locals (D15 of `borrowck-exclusivity`).
    Block {
        statements: Vec<StatementId>,
        tail: Option<ExpressionId>,
        close_brace: Span,
    },
    If {
        condition: ExpressionId,
        then_branch: ExpressionId,
        else_branch: Option<ExpressionId>,
    },
    /// A `when`, its subject read in place.
    When {
        subject: Option<ExpressionId>,
        branches: Vec<WhenBranch>,
        /// Whether the branches cover every value of the subject.
        exhaustive: bool,
    },
    /// `return`, of type `Nothing`.
    Return { value: Option<ExpressionId> },
    /// `throw value`, of type `Nothing`: raises a `Throwable` object (`exceptions-surface`, D2).
    Throw { value: ExpressionId },
    /// `try { ... } catch (e: T) { ... }* [finally { ... }]` or `try { ... } finally { ... }`
    /// (`exceptions-surface`, D3).
    Try {
        body: ExpressionId,
        catches: Vec<CatchClause>,
        finally: Option<ExpressionId>,
    },
    /// `break`, naming the loop it leaves; `None` only in a tree with type errors.
    Break { target: Option<StatementId> },
    /// `continue`, naming the loop it continues; `None` only in a tree with type errors.
    Continue { target: Option<StatementId> },
    /// A closure (D11). Its parameters and locals are bindings of the enclosing body.
    Closure {
        parameters: Vec<LocalId>,
        body: ExpressionId,
        is_compose: bool,
        /// Whether this lambda borrows its captures (`true` iff written directly as the argument
        /// of an inline parameter, `shared-function-values` D5). Every other lambda owns its
        /// captures (`false`).
        is_borrowing: bool,
        /// Whether this lambda is a part closure (D11 of `shared-function-values`, D-024):
        /// written directly to a function-typed property of `this` and capturing `this` at
        /// capture index 0 as an uncounted owner reference.
        is_part: bool,
        /// The bindings of enclosing scopes its body uses, each once, in first-use order, with
        /// how the closure takes each (D2 of `escaping-closures`).
        captures: Vec<Capture>,
        /// Why the closure owns some of its captures, when it does: the first position, in
        /// source order, that makes its value escape, or the store that keeps it outside the
        /// block of a captured binding.
        ownership_reason: Option<OwnershipReason>,
    },

    /// Where checking failed: of the error type, keeping the nodes that were checked (D12).
    Error { children: Vec<ExpressionId> },
}

impl ExpressionKind {
    /// Whether the node is a place (D5). An error node counts as one, so a tree with type errors
    /// reports no follow-on violation.
    pub fn is_place(&self) -> bool {
        matches!(
            self,
            ExpressionKind::Local(_)
                | ExpressionKind::TopLevelValue(_)
                | ExpressionKind::Field { .. }
                | ExpressionKind::Deref { .. }
                | ExpressionKind::NonNullPayload { .. }
                | ExpressionKind::SmartCast { .. }
                | ExpressionKind::PropertyPayload { .. }
                | ExpressionKind::Temporary { .. }
                | ExpressionKind::Error { .. }
        )
    }

    /// The expression children of the node, with its statements (a block's) pushed onto
    /// `statements`. A closure's child is its body.
    pub fn children(&self, statements: &mut Vec<StatementId>) -> Vec<ExpressionId> {
        match self {
            ExpressionKind::Literal(_)
            | ExpressionKind::PropertyDescriptor { .. }
            | ExpressionKind::Local(_)
            | ExpressionKind::TopLevelValue(_)
            | ExpressionKind::FunctionReference(_)
            | ExpressionKind::VariantConstructor { .. }
            | ExpressionKind::Break { .. }
            | ExpressionKind::Continue { .. } => Vec::new(),
            ExpressionKind::Field { base, .. } => vec![*base],
            ExpressionKind::Deref { pointer } => vec![*pointer],
            ExpressionKind::NonNullPayload { nullable } => vec![*nullable],
            ExpressionKind::SmartCast { place } => vec![*place],
            ExpressionKind::PropertyPayload { storage, .. } => vec![*storage],
            ExpressionKind::Share { place } => vec![*place],
            ExpressionKind::Temporary { value }
            | ExpressionKind::Coerce { value, .. }
            | ExpressionKind::TypeTest { value, .. }
            | ExpressionKind::Move { place: value }
            | ExpressionKind::Copy { place: value }
            | ExpressionKind::Borrow { place: value, .. }
            | ExpressionKind::SafeNavigation { chain: value, .. }
            | ExpressionKind::Unary { operand: value, .. } => vec![*value],
            ExpressionKind::Call(call) => {
                let callee = match call.callee {
                    Callee::Value(callee) => Some(callee),
                    _ => None,
                };
                callee
                    .into_iter()
                    .chain(call.arguments.iter().filter_map(|a| match a {
                        Argument::Written(value) => Some(*value),
                        Argument::Default(_) => None,
                    }))
                    .collect()
            }
            ExpressionKind::Construct { fields, .. } => fields
                .iter()
                .filter_map(|f| match f.value {
                    Argument::Written(value) => Some(value),
                    Argument::Default(_) => None,
                })
                .collect(),
            ExpressionKind::Range { start, end, .. } => vec![*start, *end],
            ExpressionKind::Binary { left, right, .. }
            | ExpressionKind::Logical { left, right, .. } => {
                vec![*left, *right]
            }
            ExpressionKind::Elvis { nullable, fallback } => vec![*nullable, *fallback],
            ExpressionKind::Template { parts } => parts
                .iter()
                .filter_map(|part| match part {
                    TemplatePart::Value(value) => Some(*value),
                    TemplatePart::Text(_) => None,
                })
                .collect(),
            ExpressionKind::Block {
                statements: s,
                tail,
                ..
            } => {
                statements.extend(s.iter().copied());
                tail.iter().copied().collect()
            }
            ExpressionKind::If {
                condition,
                then_branch,
                else_branch,
            } => [Some(*condition), Some(*then_branch), *else_branch]
                .into_iter()
                .flatten()
                .collect(),
            ExpressionKind::When {
                subject, branches, ..
            } => {
                let mut children: Vec<ExpressionId> = subject.iter().copied().collect();
                for branch in branches {
                    for pattern in &branch.patterns {
                        pattern.expressions(&mut children);
                    }
                    children.extend(branch.guard);
                    children.push(branch.body);
                }
                children
            }
            ExpressionKind::Return { value } => value.iter().copied().collect(),
            ExpressionKind::Throw { value } => vec![*value],
            ExpressionKind::Try {
                body,
                catches,
                finally,
            } => {
                let mut children =
                    Vec::with_capacity(1 + catches.len() + usize::from(finally.is_some()));
                children.push(*body);
                for clause in catches {
                    children.push(clause.body);
                }
                if let Some(finally) = finally {
                    children.push(*finally);
                }
                children
            }
            ExpressionKind::Closure { body, .. } => vec![*body],
            ExpressionKind::Error { children } => children.clone(),
        }
    }
}

/// A single `catch (local: ty) { body }` clause of an [`ExpressionKind::Try`] node.
#[derive(Debug, Clone, PartialEq)]
pub struct CatchClause {
    /// The immutable local bound to the caught exception (of type `ty`).
    pub local: LocalId,
    /// The caught class type (`Type::Class` before class lowering, `Type::Rc(Struct)` after).
    pub ty: Type,
    /// The nominal id of the caught class, preserved across class lowering for MIR and codegen.
    pub class: NominalId,
    /// Whether `local` is referenced anywhere inside `body`: when `false`, a caught
    /// `prism::RuntimeError` is released directly without materializing an exception object (D9).
    pub binding_used: bool,
    pub body: ExpressionId,
    pub span: Span,
}

/// A part of a [`ExpressionKind::Template`].
#[derive(Debug, Clone, PartialEq)]
pub enum TemplatePart {
    /// A run of text, its escapes decoded.
    Text(String),
    /// A value inserted as its text.
    Value(ExpressionId),
}

/// Parameter positions of a call that are inline parameters (`shared-function-values` D4):
/// parameter indices `0..64` live inline in `bits` with zero allocation; higher indices spill
/// into `extra`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InlineParameters {
    bits: u64,
    // Keep the cold spillover behind an 8-byte pointer so `InlineParameters` stays 16 bytes
    // instead of 32 bytes inside every `Call` and MIR terminator.
    #[allow(clippy::box_collection)]
    extra: Option<Box<Vec<u32>>>,
}

impl InlineParameters {
    /// No parameter of the call is an inline parameter.
    pub const NONE: Self = Self {
        bits: 0,
        extra: None,
    };

    /// Whether no parameter of the call is an inline parameter.
    pub fn is_empty(&self) -> bool {
        self.bits == 0 && self.extra.as_ref().is_none_or(|extra| extra.is_empty())
    }

    /// Whether argument `index` fills an inline parameter of the callee.
    pub fn is_inline(&self, index: usize) -> bool {
        if index < 64 {
            (self.bits & (1u64 << index)) != 0
        } else {
            self.extra
                .as_ref()
                .is_some_and(|extra| extra.contains(&(index as u32)))
        }
    }

    /// Marks argument `index` as filling an inline parameter.
    pub fn set(&mut self, index: usize) {
        if index < 64 {
            self.bits |= 1u64 << index;
        } else {
            let extra = self.extra.get_or_insert_with(|| Box::new(Vec::new()));
            let value = index as u32;
            if !extra.contains(&value) {
                extra.push(value);
            }
        }
    }

    /// Returns the raw low bitmask (`0..64`) and any spilled indices (`>= 64`), for serialization.
    pub fn parts(&self) -> (u64, &[u32]) {
        (self.bits, self.extra.as_deref().map_or(&[], Vec::as_slice))
    }

    /// Reconstructs from the serialized `bits` and spilled `extra` indices.
    pub fn from_parts(bits: u64, extra: Vec<u32>) -> Self {
        Self {
            bits,
            extra: (!extra.is_empty()).then(|| Box::new(extra)),
        }
    }

    /// Shifts every inline parameter index forward by `offset` (for prepended context and/or
    /// receiver arguments).
    pub fn shifted(&self, offset: usize) -> Self {
        if self.is_empty() || offset == 0 {
            return self.clone();
        }
        let mut out = Self::NONE;
        let mut remaining = self.bits;
        while remaining != 0 {
            let bit = remaining.trailing_zeros() as usize;
            out.set(bit + offset);
            remaining &= remaining - 1;
        }
        if let Some(extra) = &self.extra {
            for &index in extra.iter() {
                out.set(index as usize + offset);
            }
        }
        out
    }
}

/// A normalized call (D8).
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub callee: Callee,
    /// One argument per parameter, in parameter order: the context first when `has_context`,
    /// then the receiver when `has_receiver`.
    pub arguments: Vec<Argument>,
    /// The parameters as the callee declares them, in the same order: the name (`None` for a
    /// function-typed value) and the declared type, which mentions a generic callee's type
    /// parameters. An extension's receiver is `this`, of the type it is passed as (`&T`, `&mut T`
    /// or `T`). The type of argument `i` is [`Call::parameter_type`].
    pub parameters: Vec<(Option<String>, Type)>,
    /// The kind of each parameter, in the same order: whether the callee may keep what is passed
    /// for it (`escaping`, D3 of `escaping-closures`). The receiver of an extension is always
    /// plain.
    pub parameter_kinds: Vec<ParameterKind>,
    /// Which parameter positions are inline parameters (`shared-function-values` D4): empty for
    /// every call whose callee is not an `inline fun`.
    pub inline_parameters: InlineParameters,
    /// The type arguments of a generic callee, written or inferred, in the order of its type
    /// parameters; empty for any other callee. Inside a generic body they may mention the
    /// body's own type parameters (D9 of `generics`).
    pub type_arguments: Vec<Type>,
    /// The parameter indices of the written arguments, in source order, the receiver first.
    /// Defaults are evaluated after them.
    pub evaluation_order: Vec<usize>,
    /// Whether the first argument is an extension's receiver, the second one after a context.
    pub has_receiver: bool,
    /// Whether the first argument is the context argument of a callee with a context parameter
    /// (D9 of `receiver-lambdas`).
    pub has_context: bool,
    /// Whether the callee is a `compose fun` or composable function value.
    pub is_compose: bool,
    /// The operator the call spells, when operator syntax calls an operator function (D14 of
    /// `operator-conventions`): `a + b` is a call of `plus` marked `+`.
    pub operator: Option<SpelledOperator>,
    /// How each argument outlives the call, in argument order, for a call that keeps some (D1
    /// to D6 and D12 of `composable-arguments-outlive`): every reference argument of a call of
    /// a composable, and the closures written in a composable body for function-reference
    /// parameters of any callee. Empty for a call that keeps nothing.
    pub keeps: Vec<Option<ArgumentKeep>>,
}

/// How an argument outlives the composable it is given to (D1 to D4 of
/// `composable-arguments-outlive`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgumentKeep {
    /// A durable place, passed as a plain pointer.
    Durable,
    /// A place reached through the share at `at`, a place of type `Rc<T>` inside the argument,
    /// of which the group open at the call keeps a share.
    Share { at: ExpressionId },
    /// A temporary or a whole owned local, moved into the composition and kept by the group
    /// open at the call.
    Moved,
}

impl ArgumentKeep {
    /// Its name in dumps.
    pub fn as_str(self) -> &'static str {
        match self {
            ArgumentKeep::Durable => "durable",
            ArgumentKeep::Share { .. } => "share",
            ArgumentKeep::Moved => "moved",
        }
    }
}

impl Call {
    /// How argument `index` outlives the call, when the call keeps it.
    pub fn keep(&self, index: usize) -> Option<ArgumentKeep> {
        self.keeps.get(index).copied().flatten()
    }

    /// Whether argument `index` fills an inline parameter of an `inline fun`.
    pub fn is_inline_parameter(&self, index: usize) -> bool {
        self.inline_parameters.is_inline(index)
    }
}

/// The operator function a compound assignment `target op= value` calls when its operator is
/// not built in (D13 of `operator-conventions`): `target = target.op(value)`, with the target
/// evaluated once and passed as the receiver by `mode`, borrowed shared or moved.
#[derive(Debug, Clone, PartialEq)]
pub struct CompoundFunction {
    pub path: DeclarationPath,
    pub mode: ReceiverMode,
    /// The parameters as a call records them: `this` (`&T` or `T`), then the value's.
    pub parameters: Vec<(Option<String>, Type)>,
    /// Which parameter positions are inline parameters of an `inline operator fun`
    /// (`shared-function-values` D4/D5): bit 0 is `this`, bit 1 is the right-hand operand.
    pub inline_parameters: InlineParameters,
    /// The type arguments of a generic function, empty otherwise.
    pub type_arguments: Vec<Type>,
}

impl CompoundFunction {
    /// The type of parameter `index`, with the type arguments substituted.
    pub fn parameter_type(&self, index: usize) -> Option<Type> {
        self.parameters
            .get(index)
            .map(|(_, ty)| ty.substitute(&self.type_arguments))
    }

    /// Whether argument `index` fills an inline parameter of an `inline operator fun`.
    pub fn is_inline_parameter(&self, index: usize) -> bool {
        self.inline_parameters.is_inline(index)
    }
}

/// The operator syntax a call of an operator function was written as (D14 of
/// `operator-conventions`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpelledOperator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    /// Prefix `-`.
    Negate,
    /// Prefix `!`.
    Not,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    In,
    NotIn,
    /// `a[i]`, a read, borrow or write through `get`.
    Index,
    /// `a[i] = v` through `set`.
    IndexAssign,
    /// `a(...)` through `invoke`.
    Invoke,
    /// `r.name = v` through a writable property's setter (D8 of
    /// `writable-extension-properties`), which evaluates its value before the call as an
    /// assignment does.
    Assign,
    /// `iterator()`, `hasNext()` and `next()` of a `for` loop (D6 of `kotlin-collections`).
    For,
}

impl SpelledOperator {
    /// The operator as written.
    pub fn as_str(self) -> &'static str {
        match self {
            SpelledOperator::Add => "+",
            SpelledOperator::Subtract => "-",
            SpelledOperator::Multiply => "*",
            SpelledOperator::Divide => "/",
            SpelledOperator::Remainder => "%",
            SpelledOperator::Negate => "prefix -",
            SpelledOperator::Not => "prefix !",
            SpelledOperator::Less => "<",
            SpelledOperator::LessOrEqual => "<=",
            SpelledOperator::Greater => ">",
            SpelledOperator::GreaterOrEqual => ">=",
            SpelledOperator::In => "in",
            SpelledOperator::NotIn => "!in",
            SpelledOperator::Index => "[]",
            SpelledOperator::IndexAssign => "[]=",
            SpelledOperator::Invoke => "()",
            SpelledOperator::Assign => "=",
            SpelledOperator::For => "for",
        }
    }
}

impl Call {
    /// The type of argument `index`: its declared parameter type with the call's type
    /// arguments substituted.
    pub fn parameter_type(&self, index: usize) -> Option<Type> {
        self.parameters
            .get(index)
            .map(|(_, ty)| ty.substitute(&self.type_arguments))
    }
}

/// What a call calls.
#[derive(Debug, Clone, PartialEq)]
pub enum Callee {
    /// A top-level function or extension, of the file or of a direct import.
    Function(DeclarationPath),
    /// An `external fun` of the bundled library: a runtime entry point called directly by the
    /// C symbol equal to its name, with no function-table slot (D5 of `standard-library`).
    External(DeclarationPath),
    /// A function the compiler provides.
    Builtin(BuiltinFunction),
    /// A function-typed value, read in place.
    Value(ExpressionId),
    /// A member found in the receiver's tables (D9 of `interfaces-and-inheritance`): a virtual
    /// call through a class's table, or an interface call through the directory.
    Dispatched(Box<Dispatch>),
}

/// How a dispatched call finds its function (D9 of `interfaces-and-inheritance`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Dispatch {
    /// The declaration the checker resolved, whose signature the call has: for dumps,
    /// contracts and the compose transform.
    pub member: DeclarationPath,
    /// The table the call reads and its position there.
    pub kind: DispatchKind,
    pub position: u32,
}

/// The table a dispatched call reads.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DispatchKind {
    /// The class table of the receiver's object, a value of the class.
    Virtual { class: NominalId },
    /// The receiver's table for the interface, a word.
    Interface { interface: NominalId },
}

/// A function the compiler provides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinFunction {
    /// `clone()` of a `Clone` type, called with a shared receiver borrow.
    Clone,
    /// `print(x)`: writes the text of its argument, an `Int`, `Double`, `Bool` or `Char` passed
    /// by value or a borrowed `String` (D15 of `codegen-core`).
    Print,
    /// `println(x)` or `println()`: writes the text of its argument, if any, then a newline.
    PrintLine,
    /// `a in r` on a `Range`, called with the range by value and the `Int`: whether `a` is in
    /// it (D8 of `operator-conventions`). MIR lowering expands it into comparisons.
    RangeContains,
    /// A number conversion (`n.toLong()`, `d.toInt()`), `Int.toChar()` or `Char.code` (D4 and
    /// D8 of `numeric-tower`), called with a shared receiver borrow: its source and target are
    /// the types of its argument's referent and of its node. MIR lowers it to one conversion.
    ConvertNumber,
    /// The bit functions of `/prism/core/bits` (D7 of `numeric-tower`), each called with a
    /// shared receiver borrow and, but for `inv()`, one argument: `shl`, `shr` and `ushr` of
    /// an `Int` or a `Long` by an `Int` count, `and`, `or` and `xor` of two `Int`s, two
    /// `Long`s or two `Boolean`s, and `inv()`. MIR lowers each to one bit operator.
    ShiftLeft,
    ShiftRight,
    UnsignedShiftRight,
    BitAnd,
    BitOr,
    BitXor,
    BitInvert,
    /// `s.length` of a `String`, called with a shared receiver borrow: its number of characters
    /// (D6 of `runtime-strings-and-drops`).
    StringLength,
    /// `s[i]` of a `String`, called with a shared receiver borrow and the `Int` index: the
    /// character at character index `i` (D5).
    StringCharacter,
    /// `Heap(value)`: allocates a box and moves the value into it (D2 of `heap-boxes`). Declared
    /// like `fun <T> Heap(value: T): Heap<T>`: its parameter is the type parameter `T` and its
    /// type argument the contents' type.
    HeapAllocate,
    /// `Rc(value)`: allocates a share's counted allocation, moves the value into it and gives the
    /// first share (D1 of `shared-references`). Declared like `fun <T> Rc(value: T): Rc<T>`,
    /// as [`BuiltinFunction::HeapAllocate`] is.
    RcAllocate,
    /// Allocates a shared 24-byte cell for a captured reassigned `var` and initializes its slot
    /// with `value` (D6 of `shared-function-values`). Declared like `fun <T> cell(value: T): Rc<T>`.
    CellAllocate,
    /// `h.unbox()` of a `Heap<T>`, called with the box moved as its receiver: moves the contents
    /// out and frees the box (D6 of `heap-boxes`).
    Unbox,
    /// The list of a vararg's elements, `e1, ..., en`, in order (D12 of `kotlin-collections`):
    /// the argument a call passes its vararg parameter. Declared like `fun <T>
    /// varargList(e1: Any?, ..., en: Any?): List<T>`, each element given as its word, with as
    /// many parameters as the vararg has elements; its type argument is the element type. The
    /// library builds it (`/prism/collections/vararg_list`): an `ArrayList` of exactly the
    /// elements, or the shared empty list.
    VarargList,
    /// The copy a spread argument `*elements` passes a vararg parameter (D12 of
    /// `kotlin-collections`): declared like `fun <T> varargSpread(elements: Collection<T>):
    /// List<T>`, a new list of the collection's elements, which the library builds.
    VarargSpread,
    /// `remember(keys..., calculation)`, a composable: the kept value of its slot, or the
    /// calculation's result when the slot is new or a key changed (D12). Typed by a rule: up to
    /// three keys, each of a type parameter of its own bounded by `Copy`, before the
    /// calculation; its type arguments are the value's type, then the keys' types, and, once
    /// the class types are lowered ([`TypedFile::lower_classes`]) where the value's type names
    /// a class or an interface, that type as written: the slot's type fingerprint covers it
    /// (`compose`, "State Whose Type Changed Is Reset").
    Remember,
    /// `key(value) { content }`, a composable: composes `content` in a movable group whose
    /// data key is `value` (D13).
    Key,
    /// `structurallyEqual(a, b)` of `/prism/core`: whether the two values its borrows reach are
    /// equal by their type's equality, through shares' contents, function values by closure code
    /// and captures (D5 of `library-state`). Its type argument is the values' type, so each
    /// instance compares with the equality glue of its own type.
    StructurallyEqual,
    /// `keepForReaders(value, record)` of `/prism/compose/runtime`: hands `value` to the compose
    /// runtime, which keeps it until every composition that read the observation record
    /// `record` has ended its next pass, or drops it at once without readers (D13 of
    /// `library-state`). Its type argument is the value's type.
    KeepForReaders,
    /// `currentComposer()` of `/prism/compose/runtime`, a composable: the composer word of the body
    /// running it, which the compose transform reads from the body's `$composer` argument (D3
    /// of `compose-library-in-prism`). It adds no group.
    CurrentComposer,
    /// Makes an object of a class (D12 of `classes`): called without arguments by a
    /// constructor's body, which no source writes, it gives the first reference to an object
    /// whose contents are not initialized. With `zeroed` every byte of the contents is zero,
    /// which the initialization pass asks for unless it proves that nothing reads a property
    /// or uses `this` before every property is written (D13). The call's type is the class.
    ObjectAllocate {
        zeroed: bool,
    },
    /// The members of the runtime's arrays, `WordArray` and `IntArray` (D3 of
    /// `kotlin-collections`), declared in the library file `/prism/collections/array`, each
    /// called with a shared borrow of the array as its receiver; which kind of array is the
    /// receiver's type. `size` gives the length; `get(index)` the element, a word shared or an
    /// `Int`; `set(index, element)` stores the element it consumes, then releases the old word.
    /// Both check the index against the length and raise `IndexOutOfBoundsException`. The code
    /// generator lowers the three inline.
    ArraySize,
    ArrayGet,
    ArraySet,
    /// `WordArray(size)` and `IntArray(size)`: a new array of `size` zero elements; which kind
    /// is the call's type. The runtime's `prism_rt_array_new`.
    ArrayNew,
    /// `copyOf(newSize)`, `copyInto(destination, destinationOffset, startIndex, endIndex)` and
    /// `fill(element, fromIndex, toIndex)`, as Kotlin's arrays have them: calls of the runtime's
    /// entries, which check their ranges and raise before changing anything.
    ArrayCopyOf,
    ArrayCopyInto,
    ArrayFill,
    /// The index forms of a `for` loop over a collection (D6 of `kotlin-collections`, D11 of
    /// `state-objects`), which the MIR builds for a loop whose iterable's type is `ArrayList`,
    /// an interface it implements, or a class with an `@IterationList` member. Each takes a
    /// shared borrow of an object and reads it through the contract `prism-object` gives
    /// `ArrayList`'s class (`ArrayListContents`, its class id and display depth) and the type
    /// descriptor's iteration entry: `IterationForm` gives `0` when the object is an
    /// `ArrayList`, `1` when its descriptor names the member that gives the `ArrayList` its
    /// loops walk, `2` otherwise; `IterationList` calls that member, which registers the reads
    /// of the class and gives the list, shared (it runs the class's code, so it raises like a
    /// call);
    /// `ArrayListModifications` the list's count of structural changes and
    /// `ArrayListLength` its length, read only once the form is known;
    /// `ArrayListNext(cursor, expected)` raises `ConcurrentModificationException` when the
    /// count is not `expected` or `cursor` is not below the length, as Java's
    /// `ArrayList.Itr.next` does, and gives the element at `cursor`, shared.
    IterationForm,
    IterationList,
    ArrayListModifications,
    ArrayListLength,
    ArrayListNext,
    /// The members of an enum class the compiler provides (D9 of `data-enum-sealed`), each
    /// called with a shared borrow of an entry as its receiver, but for `valueOf`; the enum
    /// class is the referent of the receiver's type, or the call's type for `valueOf`. Each
    /// reads the static table of the enum class, which no entry's properties are needed for:
    /// `name` (and `toString()`, unless overridden), the entry's name, a `String`;
    EnumName,
    /// `ordinal`, the entry's position, an `Int`;
    EnumOrdinal,
    /// `hashCode()`, the hash of the entry's qualified name, an `Int`;
    EnumHash,
    /// `compareTo(other)`, with the other entry by value: the difference of the ordinals;
    EnumCompare,
    /// `E.valueOf(name)`, called with a shared borrow of the `String` as its receiver: the
    /// entry of that name, or the run-time error `IllegalArgumentException`.
    EnumValueOf,
    /// `f.toString()` on a function value (D8 of `shared-function-values`): its function type's
    /// text, called with a shared borrow of the function value as its receiver so a frame or
    /// borrowing closure is not promoted.
    FunctionText,
    /// `f.hashCode()` on a function value (D8 of `shared-function-values`): a hash of its
    /// descriptor's address, called with a shared borrow of the function value.
    FunctionHash,
    /// `f.equals(other: Any?)` on a function value (D8 of `shared-function-values`): called with
    /// a shared borrow of `f` and a lent `Any?` word.
    FunctionEquals,
    /// `throw e` (`exceptions-surface`, D2): takes an owned `Throwable` object and unwinds to
    /// the nearest protected call without returning.
    Throw,
    /// Materializes an owned error word (`Any`, either a thrown `Throwable` or a compact
    /// `prism::RuntimeError`) into an owned `Throwable` subclass object for a `catch` binding
    /// (`exceptions-surface`, D4). Consumes the error word.
    MaterializeError,
    /// Re-raises an owned error word (`Any`) unchanged (`prism_rt_unwind`) without returning:
    /// used when no `catch` clause matches or when `finally` completes normally after an error
    /// (`exceptions-surface`, D3).
    ReRaise,
}

impl BuiltinFunction {
    /// The name the built-in is called by.
    pub fn name(self) -> &'static str {
        match self {
            BuiltinFunction::Clone => "clone",
            BuiltinFunction::Print => "print",
            BuiltinFunction::PrintLine => "println",
            BuiltinFunction::StringLength => "length",
            BuiltinFunction::ConvertNumber => "convertNumber",
            BuiltinFunction::ShiftLeft => "shl",
            BuiltinFunction::ShiftRight => "shr",
            BuiltinFunction::UnsignedShiftRight => "ushr",
            BuiltinFunction::BitAnd => "and",
            BuiltinFunction::BitOr => "or",
            BuiltinFunction::BitXor => "xor",
            BuiltinFunction::BitInvert => "inv",
            BuiltinFunction::RangeContains => "contains",
            // The name Kotlin gives the `[]` operator.
            BuiltinFunction::StringCharacter => "get",
            BuiltinFunction::HeapAllocate => "Heap",
            BuiltinFunction::RcAllocate => "Rc",
            BuiltinFunction::CellAllocate => "cell",
            BuiltinFunction::Unbox => "unbox",
            BuiltinFunction::VarargList => "varargList",
            BuiltinFunction::VarargSpread => "varargSpread",
            BuiltinFunction::Remember => "remember",
            BuiltinFunction::Key => "key",
            BuiltinFunction::StructurallyEqual => "structurallyEqual",
            BuiltinFunction::KeepForReaders => "keepForReaders",
            BuiltinFunction::CurrentComposer => "currentComposer",
            BuiltinFunction::ObjectAllocate { .. } => "object",
            BuiltinFunction::ArraySize => "size",
            BuiltinFunction::ArrayGet => "get",
            BuiltinFunction::ArraySet => "set",
            BuiltinFunction::ArrayNew => "array",
            BuiltinFunction::ArrayCopyOf => "copyOf",
            BuiltinFunction::ArrayCopyInto => "copyInto",
            BuiltinFunction::ArrayFill => "fill",
            BuiltinFunction::IterationForm => "iterationForm",
            BuiltinFunction::IterationList => "iterationList",
            BuiltinFunction::ArrayListModifications => "arrayListModifications",
            BuiltinFunction::ArrayListLength => "arrayListLength",
            BuiltinFunction::ArrayListNext => "arrayListNext",
            BuiltinFunction::EnumName => "name",
            BuiltinFunction::EnumOrdinal => "ordinal",
            BuiltinFunction::EnumHash => "hashCode",
            BuiltinFunction::EnumCompare => "compareTo",
            BuiltinFunction::EnumValueOf => "valueOf",
            BuiltinFunction::FunctionText => "toString",
            BuiltinFunction::FunctionHash => "hashCode",
            BuiltinFunction::FunctionEquals => "equals",
            BuiltinFunction::Throw => "throw",
            BuiltinFunction::MaterializeError => "materializeError",
            BuiltinFunction::ReRaise => "reraise",
        }
    }

    /// The type parameter `T` of the vararg list built-ins' declarations, the element type of
    /// `List<T>` in `varargList` and `varargSpread`.
    pub fn list_element_parameter() -> crate::types::TypeParameter {
        crate::types::TypeParameter {
            index: 0,
            name: "T".to_string(),
            bound: None,
            ..Default::default()
        }
    }

    /// Whether the built-in's first argument is a receiver: that of every built-in member
    /// (`clone`, `length`, `get`, `toString`, `unbox`, array and enum members), not the
    /// arguments of `print`, `println`, `Heap`, `Rc`, `varargList`, `varargSpread`, `remember`,
    /// `key`, `structurallyEqual`, `keepForReaders`, `currentComposer` and `object`.
    pub fn has_receiver(self) -> bool {
        !matches!(
            self,
            BuiltinFunction::Print
                | BuiltinFunction::PrintLine
                | BuiltinFunction::HeapAllocate
                | BuiltinFunction::RcAllocate
                | BuiltinFunction::CellAllocate
                | BuiltinFunction::VarargList
                | BuiltinFunction::VarargSpread
                | BuiltinFunction::Remember
                | BuiltinFunction::Key
                | BuiltinFunction::StructurallyEqual
                | BuiltinFunction::KeepForReaders
                | BuiltinFunction::CurrentComposer
                | BuiltinFunction::ObjectAllocate { .. }
                | BuiltinFunction::Throw
                | BuiltinFunction::MaterializeError
                | BuiltinFunction::ReRaise
        )
    }

    /// Whether the built-in is one of `/prism/compose/runtime`'s, which the compose transform
    /// lowers to composer operations (D15 of `compose-transform`).
    pub fn is_compose_runtime(self) -> bool {
        matches!(
            self,
            BuiltinFunction::Remember | BuiltinFunction::Key | BuiltinFunction::CurrentComposer
        )
    }

    /// The type parameter of [`BuiltinFunction::HeapAllocate`]'s declaration, `T` in
    /// `fun <T> Heap(value: T): Heap<T>`.
    pub fn heap_contents_parameter() -> crate::types::TypeParameter {
        crate::types::TypeParameter {
            index: 0,
            name: "T".to_string(),
            bound: None,
            ..Default::default()
        }
    }
}

/// One argument of a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Argument {
    /// A written argument (or the receiver).
    Written(ExpressionId),
    /// An omitted parameter, which takes its default value: a call of its generator with
    /// borrows of the inputs the default reads (D26 of `ui-toolkit`).
    Default(prism_ast::DefaultInputs),
}

/// Why a borrow exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorrowOrigin {
    /// Written `&e` or `&mut e`.
    Written,
    /// Implied by a reference parameter.
    Argument,
    /// Implied by an extension's receiver mode. Taken after the other arguments are evaluated.
    Receiver,
    /// Made by a nullable conversion (`&(T?)` read as `(&T)?`).
    Conversion,
    /// The borrow of the iterable a cursor `for` loop iterates, held for the whole loop.
    Iteration,
}

/// How a `for` loop iterates its iterable.
#[derive(Debug, Clone, PartialEq)]
pub enum ForIteration {
    /// Over a `Range` held by value: the variable is each `Int` in turn.
    Range,
    /// Over a type with the cursor protocol (D11 of `operator-conventions`), held as a borrow
    /// of origin [`BorrowOrigin::Iteration`]: the variable is what `next` returns each time.
    Cursor(Box<CursorProtocol>),
    /// Over a `String`, held by the loop as a share of it (D16 of `strings-as-objects`): the
    /// variable is each UTF-16 unit, a `Char`, in turn.
    String,
    /// Over a type with Kotlin's iteration protocol (D6 of `kotlin-collections`): the iterable
    /// is evaluated once into the protocol's `collection` local, `iterator()` once into its
    /// `iterator` local, then `hasNext()` before each iteration and `next()` for each element,
    /// whose result is the variable, fresh per iteration.
    Protocol(Box<IterationProtocol>),
}

/// The calls of Kotlin's iteration protocol a `for` loop makes (D6 of `kotlin-collections`),
/// as expressions over two hidden locals the loop declares: `collection`, holding the
/// iterable, and `iterator`, holding `iterator()`'s result.
#[derive(Debug, Clone, PartialEq)]
pub struct IterationProtocol {
    /// The local holding the iterable for the whole loop.
    pub collection: LocalId,
    /// The local holding the iterator for the whole loop.
    pub iterator: LocalId,
    /// `collection.iterator()`, evaluated once into `iterator`.
    pub iterator_call: ExpressionId,
    /// `iterator.hasNext()`, a `Boolean`, evaluated before each iteration.
    pub has_next: ExpressionId,
    /// `iterator.next()`, evaluated into the variable at the start of each iteration.
    pub next: ExpressionId,
    /// The variable's type, `next()`'s result.
    pub element: Type,
    /// The loop's index form, when the iterable's type is `ArrayList` or an interface it
    /// implements (D6 of `kotlin-collections`): the MIR tests the object's class and walks an
    /// `ArrayList` by index, with Java's `ArrayList.Itr` checks, taking the protocol for any
    /// other class.
    pub array_list: Option<ArrayListIteration>,
}

/// What the index form of a loop over an `ArrayList` needs of the checker (D6 of
/// `kotlin-collections`): the element, read as a word by the MIR's built-ins, becomes the
/// variable as `next()`'s result does.
#[derive(Debug, Clone, PartialEq)]
pub struct ArrayListIteration {
    /// A hidden `val` of each iteration, an `Any?`, holding the element's word.
    pub word: LocalId,
    /// `word` read as the variable's type, evaluated into the variable.
    pub element: ExpressionId,
    /// The call of `next()` giving the element's word, inside the protocol's `next` (its
    /// unbox's operand, or `next` itself for an `Any?` element): the protocol's form writes it
    /// into `word`, so that both forms bind the variable through `element`.
    pub next_word: ExpressionId,
}

impl IterationProtocol {
    /// The protocol's expressions, in the order the loop first evaluates them, the index
    /// form's element last.
    pub fn expressions(&self) -> Vec<ExpressionId> {
        let mut expressions = vec![self.iterator_call, self.has_next, self.next];
        if let Some(array_list) = &self.array_list {
            expressions.push(array_list.element);
        }
        expressions
    }

    /// The hidden locals the loop declares: the collection, the iterator, and the index form's
    /// word.
    pub fn locals(&self) -> Vec<LocalId> {
        let mut locals = vec![self.collection, self.iterator];
        if let Some(array_list) = &self.array_list {
            locals.push(array_list.word);
        }
        locals
    }
}

/// The functions of the cursor protocol a `for` loop calls (D11 of `operator-conventions`):
/// `iterator()` once for the cursor, `hasNext(&cursor)` before each iteration and
/// `next(&mut cursor)` for each element, on the iterable's borrow, reborrowed shared for the
/// first two and in the loop's mode for `next`.
#[derive(Debug, Clone, PartialEq)]
pub struct CursorProtocol {
    pub iterator: ProtocolCall,
    pub has_next: ProtocolCall,
    pub next: ProtocolCall,
    /// The cursor's type, `iterator`'s result.
    pub cursor: Type,
    /// The loop variable's type, `next`'s result.
    pub element: Type,
    /// Whether the iterable is borrowed mutably (`for (x in &mut y)`), calling the `mut` `next`.
    pub mutable: bool,
}

/// A function of the cursor protocol: its path, parameters as a call records them (`this`
/// first) and type arguments.
#[derive(Debug, Clone, PartialEq)]
pub struct ProtocolCall {
    pub path: DeclarationPath,
    pub parameters: Vec<(Option<String>, Type)>,
    pub type_arguments: Vec<Type>,
}

impl ProtocolCall {
    /// The type of parameter `index`, with the type arguments substituted.
    pub fn parameter_type(&self, index: usize) -> Option<Type> {
        self.parameters
            .get(index)
            .map(|(_, ty)| ty.substitute(&self.type_arguments))
    }
}

/// How a [`ExpressionKind::Coerce`] converts its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoercionKind {
    /// `T` to `T?`: a representation change.
    WrapNullable,
    /// `Nothing` to any type: the value never exists.
    Diverge,
    /// Any other assignability step: `&mut T` to `&T`, `Nothing?` to `T?`, `T?` to `U?` and
    /// function-type variance. Boxes are invariant (D8 of `heap-boxes`), so no step converts
    /// one `Heap` type to another.
    Subtype,
    /// A value with a word form to `Any`, or a nullable of one to `Any?` (D6 of
    /// `uniform-words`): the value is consumed, and becomes the word that holds it. Also a
    /// class value to one of its interfaces, the reference being its own word (D2 of
    /// `interfaces-and-inheritance`).
    Box,
    /// A class value to one of its superclasses, or an interface value to a super-interface
    /// or `Any`, or the nullables (D2 of `interfaces-and-inheritance`): the same reference or
    /// word, of another type.
    Upcast,
    /// `value as T`, where `value` is an `Any` or an `Any?` that is not assignable to `T`
    /// (D7 of `uniform-words`): the value of type `T` the word holds, checked when the
    /// program runs. The word is read in place when `T` is `Copy`, and consumed otherwise.
    Unbox,
    /// `value as? T`: as [`CoercionKind::Unbox`], with `null` for a word that holds no `T`.
    /// The node's type is `T?`.
    UnboxOrNull,
    /// A number converted to another number type, the node's (D5 of `numeric-tower`): the
    /// operand of the lower rank of a mixed operation, which the checker adds. A written
    /// conversion (`n.toLong()`) is a call of [`BuiltinFunction::ConvertNumber`]; both lower to
    /// one conversion.
    Number,
}

impl CoercionKind {
    /// Whether the coercion reads a word by a cast: its value is then an `Any` or an `Any?`,
    /// which no walk may take for the value the cast gives.
    pub fn is_unbox(self) -> bool {
        matches!(self, CoercionKind::Unbox | CoercionKind::UnboxOrNull)
    }
}

/// What a [`ExpressionKind::SafeNavigation`] was written as or converts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafeNavigationOrigin {
    /// A written `?.`.
    Written,
    /// A borrowed nullable `&(T?)` read as an optional borrow `(&T)?`.
    NullableView,
    /// A `T?` place lent as an optional borrow `(&T)?`.
    BorrowContents,
    /// A `Copy` value read out of an optional borrow (`(&T)?` as `T?`).
    CopyOut,
}

/// What a construction constructs.
#[derive(Debug, Clone, PartialEq)]
pub enum ConstructKind {
    Struct(NominalId),
    Variant {
        enum_id: NominalId,
        index: usize,
        name: String,
    },
}

/// One field of a construction, in declaration order.
#[derive(Debug, Clone, PartialEq)]
pub struct ConstructField {
    /// The field's name, `None` for a variant payload.
    pub name: Option<String>,
    /// The field's declared type, which mentions a generic struct's or enum's type parameters;
    /// the value has it with the construction's type arguments substituted.
    pub ty: Type,
    /// The written value, or, for a struct field left out, its default: a call of its
    /// generator (D2 of `struct-field-defaults`).
    pub value: Argument,
}

/// One branch of a `when`.
#[derive(Debug, Clone, PartialEq)]
pub struct WhenBranch {
    pub patterns: Vec<Pattern>,
    /// The guard `if condition` after the patterns, which sees the branch's bindings (D9 of
    /// `payload-patterns`).
    pub guard: Option<ExpressionId>,
    pub body: ExpressionId,
    pub span: Span,
}

/// A resolved pattern (D14 of `payload-patterns`). The patterns of one branch share one binding
/// per name.
#[derive(Debug, Clone, PartialEq)]
pub enum Pattern {
    /// A variant of the matched enum, with one sub-pattern per payload: none for a payload-free
    /// variant, all wildcards for a payload variant named alone. `arguments` are the enum's type
    /// arguments, from the matched value's type.
    Variant {
        enum_id: NominalId,
        index: usize,
        name: String,
        arguments: Vec<Type>,
        fields: Vec<Pattern>,
    },
    /// The matched struct, with one sub-pattern per field, in declaration order.
    Struct {
        id: NominalId,
        arguments: Vec<Type>,
        fields: Vec<Pattern>,
    },
    /// A nullable that is not `null`, whose payload matches the inner pattern: a constructor
    /// pattern of `T` matching a `T?`.
    NonNull(Box<Pattern>),
    /// A box whose contents match the inner pattern: a constructor, value or range pattern of
    /// `T` matching a `Heap<T>` (D9 of `heap-boxes`). Taking the contents apart unboxes the box.
    /// Also the referent of the borrow a `(&T)?` holds, matched by a constructor or value
    /// pattern of `T`, which binds by the borrow's mode and never takes anything apart.
    Deref(Box<Pattern>),
    /// `_`, or a part no pattern names.
    Wildcard,
    /// A binding of the matched part, by `mode`.
    Binding { local: LocalId, mode: BindingMode },
    /// A value compared with the matched part.
    Value(ExpressionId),
    /// `in start..end` or `in start..<end`.
    Range {
        start: ExpressionId,
        end: ExpressionId,
        end_inclusive: bool,
    },
    /// A condition of a `when` without subject.
    Condition(ExpressionId),
    /// `else`.
    Else,
}

impl Pattern {
    /// Pushes the expressions the pattern holds onto `out`, in source order.
    pub fn expressions(&self, out: &mut Vec<ExpressionId>) {
        match self {
            Pattern::Variant { fields, .. } | Pattern::Struct { fields, .. } => {
                for field in fields {
                    field.expressions(out);
                }
            }
            Pattern::NonNull(inner) | Pattern::Deref(inner) => inner.expressions(out),
            Pattern::Value(value) | Pattern::Condition(value) => out.push(*value),
            Pattern::Range { start, end, .. } => out.extend([*start, *end]),
            Pattern::Wildcard | Pattern::Binding { .. } | Pattern::Else => {}
        }
    }

    /// The bindings of the pattern, in source order, with their modes.
    pub fn bindings(&self) -> Vec<(LocalId, BindingMode)> {
        let mut out = Vec::new();
        self.collect_bindings(&mut out);
        out
    }

    fn collect_bindings(&self, out: &mut Vec<(LocalId, BindingMode)>) {
        match self {
            Pattern::Variant { fields, .. } | Pattern::Struct { fields, .. } => {
                for field in fields {
                    field.collect_bindings(out);
                }
            }
            Pattern::NonNull(inner) | Pattern::Deref(inner) => inner.collect_bindings(out),
            Pattern::Binding { local, mode } => out.push((*local, *mode)),
            _ => {}
        }
    }

    /// Whether a binding of the pattern moves its part, which takes the matched value apart
    /// (D6 of `payload-patterns`).
    pub fn moves(&self) -> bool {
        self.bindings()
            .iter()
            .any(|(_, mode)| *mode == BindingMode::Move)
    }
}

/// How a pattern binding holds its part (D5 of `payload-patterns`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BindingMode {
    /// A copy of a `Copy` part; the binding has the part's type.
    Copy,
    /// The part, moved out of an owned value taken apart; the binding has the part's type.
    Move,
    /// A shared borrow `&T` of the part.
    SharedBorrow,
    /// A mutable borrow `&mut T` of the part.
    MutableBorrow,
}

impl BindingMode {
    pub fn as_str(self) -> &'static str {
        match self {
            BindingMode::Copy => "copy",
            BindingMode::Move => "move",
            BindingMode::SharedBorrow => "shared borrow",
            BindingMode::MutableBorrow => "mutable borrow",
        }
    }

    /// The type of a binding of a part of type `part` in this mode.
    pub fn binding_type(self, part: &Type) -> Type {
        match self {
            BindingMode::Copy | BindingMode::Move => part.clone(),
            BindingMode::SharedBorrow | BindingMode::MutableBorrow => Type::Reference {
                mutable: self == BindingMode::MutableBorrow,
                inner: Box::new(part.clone()),
            },
        }
    }
}

/// A path of a binding of an enclosing scope that a closure uses (`path-captures`): the binding,
/// then the fields and dereferences in `projections` (empty for the whole binding).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capture {
    pub local: LocalId,
    /// The fields and dereferences of the captured path, from the binding outwards: the
    /// binding's own first dereference when it is a `val` reference, then fields and box
    /// dereferences (D1 of `path-captures`).
    pub projections: Vec<CaptureProjection>,
    /// The first use of any path the capture covers.
    pub span: Span,
    /// How the closure takes the path when it is built.
    pub mode: CaptureMode,
    /// For an owned capture of a whole binding that the closure uses only through paths it
    /// cannot copy, the first such path and why (D3, D6 of `path-captures`).
    pub widened: Option<Widening>,
}

/// One step of a captured path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CaptureProjection {
    /// Field `index` of a struct.
    Field(usize),
    /// The referent of a reference or the contents of a box.
    Deref,
}

/// Why an owning closure took a whole binding for a path it reads (D3 of `path-captures`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Widening {
    /// The first path the closure could not copy.
    pub projections: Vec<CaptureProjection>,
    pub reason: WideningReason,
}

/// Why an owning closure cannot copy a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WideningReason {
    /// The path's type is not `Copy`.
    NotCopy,
    /// The path's binding is a `var`.
    VariableBinding,
    /// The path dereferences a `&mut` reference, whose referent may be replaced.
    MutableReference,
    /// The path reads a `var` field, which any reference may write (D7 of
    /// `mutable-fields-through-references`).
    VariableField,
}

impl WideningReason {
    pub fn as_str(self) -> &'static str {
        match self {
            WideningReason::NotCopy => "not Copy",
            WideningReason::VariableBinding => "a var binding",
            WideningReason::MutableReference => "through a mutable reference",
            WideningReason::VariableField => "a var field",
        }
    }
}

impl Capture {
    /// The capture of the whole binding `local`.
    pub fn whole(local: LocalId, span: Span, mode: CaptureMode) -> Self {
        Self {
            local,
            projections: Vec::new(),
            span,
            mode,
            widened: None,
        }
    }

    /// The type of the captured path, for a binding of type `binding`: `None` when a step does
    /// not apply to the type it is taken of.
    pub fn path_type(&self, binding: &Type, types: &TypeTable) -> Option<Type> {
        path_type(binding, &self.projections, types)
    }

    /// The captured path as source writes it, for a binding named `name` of type `binding`.
    pub fn path_text(&self, name: &str, binding: &Type, types: &TypeTable) -> String {
        path_text(name, binding, &self.projections, types)
    }
}

/// The type of the path `projections` of a binding of type `binding`.
pub fn path_type(
    binding: &Type,
    projections: &[CaptureProjection],
    types: &TypeTable,
) -> Option<Type> {
    let mut ty = binding.clone();
    for projection in projections {
        ty = match (projection, ty) {
            (CaptureProjection::Field(index), Type::Struct { id, arguments }) => {
                types.instantiated_field(&id, &arguments, *index)?
            }
            (
                CaptureProjection::Deref,
                Type::Reference { inner, .. } | Type::Heap(inner) | Type::Rc(inner),
            ) => *inner,
            // An object's contents (D2 of `classes`).
            (CaptureProjection::Deref, ty @ Type::Class { .. }) => ty.shared_contents()?,
            _ => return None,
        };
    }
    Some(ty)
}

/// The path `projections` of a binding named `name` of type `binding` as source writes it: the
/// binding and its fields joined by `.`, the dereferences between them implied by the types, and
/// a `*` for each dereference after the last field (`p.x`, `todo.done`, `*r`).
pub fn path_text(
    name: &str,
    binding: &Type,
    projections: &[CaptureProjection],
    types: &TypeTable,
) -> String {
    let mut text = name.to_string();
    let mut trailing = 0;
    let mut ty = Some(binding.clone());
    for projection in projections {
        match projection {
            CaptureProjection::Deref => trailing += 1,
            CaptureProjection::Field(index) => {
                trailing = 0;
                let field = match &ty {
                    Some(Type::Struct { id, .. }) => types
                        .struct_fields(id)
                        .and_then(|fields| fields.get(*index))
                        .map(|(name, _, _)| name.clone()),
                    _ => None,
                };
                text.push('.');
                text.push_str(&field.unwrap_or_else(|| index.to_string()));
            }
        }
        ty = ty.and_then(|ty| path_type(&ty, std::slice::from_ref(projection), types));
    }
    format!("{}{}", "*".repeat(trailing), text)
}

/// How a closure takes a captured binding (D2 of `escaping-closures`). Whether a borrow is
/// shared or mutable is not decided here: the borrow checker infers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    /// The closure borrows the binding for as long as it is live.
    Borrowed,
    /// The closure owns the binding, moved into it where the closure is built.
    Moved,
    /// The closure owns a copy of the binding, whose type is `Copy`.
    Copied,
    /// The closure holds the address of the durable place at the path, taken where the closure
    /// is built: one `Copy` word that owns nothing, through which the closure reaches the place
    /// each time it runs (D7 of `composable-arguments-outlive`). Only a closure the composition
    /// keeps takes one.
    Pointer,
    /// The closure owns a share of the `Rc` at the path, taken where the closure is built: a
    /// clone of the share, one increment of its count (D4 of `shared-references`). Only a
    /// closure that owns its captures takes one, of the first `Rc` on a path it reads; the
    /// rest of the path is read through the share when the closure runs.
    Share,
    /// The closure owns a share of the shared cell holding a captured reassigned `var` (D6 of
    /// `shared-function-values`). Compared by cell identity in function-value equality (D8).
    Cell,
}

impl CaptureMode {
    /// Whether the closure owns what it captures: a value moved or copied in, a share, or a
    /// pointer, a copied word.
    pub fn is_owned(self) -> bool {
        !matches!(self, CaptureMode::Borrowed)
    }
}

/// Why a closure owns some of its captures (D1 of `escaping-closures`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnershipReason {
    /// Where the closure's value escapes, or is stored outside a captured binding's block.
    pub span: Span,
    pub kind: OwnershipReasonKind,
}

/// The position that makes a closure own its captures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnershipReasonKind {
    /// The result of a function, closure or default value, or the operand of a `return`.
    Returned,
    /// The initializer of a top-level `val`.
    TopLevelValue,
    /// A field argument of a struct construction, or the value assigned to a field.
    StoredInField,
    /// A payload argument of an enum variant.
    StoredInPayload,
    /// The argument of `Heap(...)`.
    StoredInBox,
    /// The argument of `Rc(...)` (D1 of `shared-references`).
    StoredInShare,
    /// The value written through a reference or a box.
    WrittenThroughReference,
    /// The value assigned to a variable that the enclosing closure captures.
    AssignedToCapturedVariable,
    /// An argument for a parameter whose type has a type parameter outside a function type.
    PassedToGenericParameter,
    /// An argument for an `escaping` parameter.
    PassedToEscapingParameter,
    /// An argument the composition keeps (D4 and D12 of `composable-arguments-outlive`): a
    /// function value given to a function-reference parameter of a composable, or a closure
    /// written in a composable body for one of any callee. Its captures outlive it (D7).
    KeptByComposition,
    /// A closure given by value to a function annotated `@DrivesComposition` (D13 of
    /// `composable-arguments-outlive`): the composition owns it as its content, and its
    /// captures are taken as a kept closure's.
    ContentOfComposition,
    /// A capture of a closure that owns its captures.
    CapturedByOwningClosure,
    /// A store into a binding declared outside the block of the captured binding `name`; the
    /// closure owns only the captures it outlives this way.
    StoredOutsideBlock { name: String },
    /// The value assigned to a state's `value` (D18 of `state-handles`), which the cell keeps.
    StoredInState,
    /// A capture of an object expression, which owns what it captures (D18 of
    /// `interfaces-and-inheritance`).
    ObjectExpression,
    /// Any lambda not written directly as the argument of an inline parameter
    /// (`shared-function-values` D5): every other lambda owns its captures.
    NotInlineArgument,
}

impl OwnershipReason {
    /// The label of the reason in a diagnostic: "the closure owns its captures because it is
    /// returned here", or "the closure is stored here, in a variable that outlives 's'".
    pub fn label(&self) -> String {
        let position = match &self.kind {
            OwnershipReasonKind::StoredOutsideBlock { name } => {
                return format!(
                    "the closure is stored here, in a variable that outlives '{}'",
                    name
                )
            }
            OwnershipReasonKind::ObjectExpression => {
                return "an object expression owns what it captures: it is made here".to_string()
            }
            OwnershipReasonKind::NotInlineArgument => {
                return "this lambda owns its captures (it is not the argument of an inline parameter)".to_string()
            }
            OwnershipReasonKind::Returned => "returned here",
            OwnershipReasonKind::TopLevelValue => "stored in a top-level value here",
            OwnershipReasonKind::StoredInField => "stored in a field here",
            OwnershipReasonKind::StoredInPayload => "stored in an enum payload here",
            OwnershipReasonKind::StoredInBox => "stored in a box here",
            OwnershipReasonKind::StoredInShare => "stored in a share here",
            OwnershipReasonKind::StoredInState => "stored in a state here",
            OwnershipReasonKind::WrittenThroughReference => "written through a reference here",
            OwnershipReasonKind::AssignedToCapturedVariable => {
                "assigned to a captured variable here"
            }
            OwnershipReasonKind::PassedToGenericParameter => "passed to a generic parameter here",
            OwnershipReasonKind::PassedToEscapingParameter => {
                "passed to an escaping parameter here"
            }
            OwnershipReasonKind::KeptByComposition => "kept by the composition here",
            OwnershipReasonKind::ContentOfComposition => "the content of a composition here",
            OwnershipReasonKind::CapturedByOwningClosure => {
                "captured here by a closure that owns its captures"
            }
        };
        format!("the closure owns its captures because it is {}", position)
    }

    /// The short form the typed-tree dump prints: "returned here", "stored outside 's'".
    pub fn short(&self) -> String {
        match &self.kind {
            OwnershipReasonKind::StoredOutsideBlock { name } => {
                format!("stored outside the block of '{}'", name)
            }
            _ => self
                .label()
                .trim_start_matches("the closure owns its captures because it is ")
                .to_string(),
        }
    }
}

/// An arithmetic or comparison operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOperator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    /// `===` and `!==`: one object, whatever `equals` says (D15 of
    /// `interfaces-and-inheritance`).
    Identical,
    NotIdentical,
}

impl BinaryOperator {
    /// Whether it is `==`, `!=`, `===` or `!==`.
    pub fn is_equality(self) -> bool {
        matches!(
            self,
            BinaryOperator::Equal
                | BinaryOperator::NotEqual
                | BinaryOperator::Identical
                | BinaryOperator::NotIdentical
        )
    }

    /// Whether it holds when its operands are equal: `==` or `===`.
    pub fn is_positive_equality(self) -> bool {
        matches!(self, BinaryOperator::Equal | BinaryOperator::Identical)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            BinaryOperator::Add => "+",
            BinaryOperator::Subtract => "-",
            BinaryOperator::Multiply => "*",
            BinaryOperator::Divide => "/",
            BinaryOperator::Remainder => "%",
            BinaryOperator::Equal => "==",
            BinaryOperator::NotEqual => "!=",
            BinaryOperator::Less => "<",
            BinaryOperator::LessOrEqual => "<=",
            BinaryOperator::Greater => ">",
            BinaryOperator::GreaterOrEqual => ">=",
            BinaryOperator::Identical => "===",
            BinaryOperator::NotIdentical => "!==",
        }
    }

    /// Whether the operator is arithmetic (`+`, `-`, `*`, `/`, `%`), whose result has its
    /// operands' type, rather than a comparison.
    pub fn is_arithmetic(self) -> bool {
        matches!(
            self,
            BinaryOperator::Add
                | BinaryOperator::Subtract
                | BinaryOperator::Multiply
                | BinaryOperator::Divide
                | BinaryOperator::Remainder
        )
    }
}

/// A unary operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOperator {
    Negate,
    Not,
}

impl UnaryOperator {
    pub fn as_str(self) -> &'static str {
        match self {
            UnaryOperator::Negate => "-",
            UnaryOperator::Not => "!",
        }
    }
}

/// A short-circuiting operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogicalOperator {
    And,
    Or,
}

impl LogicalOperator {
    pub fn as_str(self) -> &'static str {
        match self {
            LogicalOperator::And => "&&",
            LogicalOperator::Or => "||",
        }
    }
}

/// A statement node.
#[derive(Debug, Clone, PartialEq)]
pub struct Statement {
    pub kind: StatementKind,
    pub span: Span,
}

/// What a statement is.
#[derive(Debug, Clone, PartialEq)]
pub enum StatementKind {
    /// A local `val` or `var`, initialized with a consumed value.
    Let {
        local: LocalId,
        initializer: ExpressionId,
    },
    /// An assignment to a place (D10): a binding, a field path, or a dereference for a write
    /// through a reference. The value is consumed. With `initializing`, the write is the
    /// first of a property of an object under construction, which the initialization pass
    /// proved (D13 of `classes`): the place holds no value to drop.
    Assign {
        target: ExpressionId,
        value: ExpressionId,
        initializing: bool,
    },
    /// A compound assignment `target op= value` (D4 of `compound-assignment`): the target is a
    /// place, read in place and then written with `target op value`; the value is an operand of
    /// the target's type, read in place when it is a place and never consumed. `operator` is
    /// arithmetic (`Add` to `Remainder`). With `function`, the operator is not built in and
    /// calls that operator function instead (D13 of `operator-conventions`): the value is then
    /// the function's argument, of its parameter's type.
    CompoundAssign {
        operator: BinaryOperator,
        target: ExpressionId,
        value: ExpressionId,
        function: Option<Box<CompoundFunction>>,
    },
    /// An expression whose value is discarded.
    Expression { value: ExpressionId },
    While {
        condition: ExpressionId,
        body: ExpressionId,
    },
    /// The condition is evaluated in the body block's scope, so the body's locals live through
    /// it.
    DoWhile {
        body: ExpressionId,
        condition: ExpressionId,
    },
    /// `for (variable in iterable) body`, iterating as `iteration` says: a `Range` value, or a
    /// borrow of a list (D10 of `collections`).
    For {
        variable: LocalId,
        iterable: ExpressionId,
        iteration: ForIteration,
        body: ExpressionId,
    },
    /// A destructuring declaration `val (a, b) = value` (D14 of `payload-patterns`): `value` read
    /// in place, and a [`Pattern::Struct`] of its struct binding the named fields, its other
    /// fields wildcards.
    Destructure {
        pattern: Pattern,
        value: ExpressionId,
    },
}

impl StatementKind {
    /// The expression children of the statement, in evaluation order of the source.
    pub fn children(&self) -> Vec<ExpressionId> {
        match self {
            StatementKind::Let { initializer, .. } => vec![*initializer],
            StatementKind::Assign { target, value, .. }
            | StatementKind::CompoundAssign { target, value, .. } => vec![*target, *value],
            StatementKind::Expression { value } => vec![*value],
            StatementKind::While { condition, body } => vec![*condition, *body],
            StatementKind::DoWhile { body, condition } => vec![*body, *condition],
            StatementKind::For {
                iterable,
                iteration: ForIteration::Protocol(protocol),
                body,
                ..
            } => {
                let mut children = vec![*iterable];
                children.extend(protocol.expressions());
                children.push(*body);
                children
            }
            StatementKind::For { iterable, body, .. } => vec![*iterable, *body],
            StatementKind::Destructure { value, .. } => vec![*value],
        }
    }

    /// Whether the statement is a loop, which a `break` or `continue` can name.
    pub fn is_loop(&self) -> bool {
        matches!(
            self,
            StatementKind::While { .. } | StatementKind::DoWhile { .. } | StatementKind::For { .. }
        )
    }
}
