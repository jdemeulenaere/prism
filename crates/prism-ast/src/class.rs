//! Class declarations (D1 of `classes`): Kotlin's `class`, with a primary constructor, member
//! properties and their accessors, `init` blocks, member functions, secondary constructors and
//! nested classes; interfaces, supertype lists, the inheritance modifiers and object
//! expressions (D1 of `interfaces-and-inheritance`).
//!
//! A member function, a written getter and a written setter are checked and compiled as
//! functions whose receiver is the class ([`ClassDecl::member_function`],
//! [`ClassDecl::getter_function`], [`ClassDecl::setter_function`]), as the accessors of an
//! extension property are.

use crate::decl::{
    Annotation, FunctionDecl, Getter, InlineModifier, Param, Receiver, ReceiverMode, Setter,
    Visibility, SETTER_SUFFIX,
};
use crate::expr::{CallArg, Expr};
use crate::span::Span;
use crate::statement::Block;
use crate::types::Type;

/// The inheritance modifiers written before a class, a member or a constructor property
/// (D1 of `interfaces-and-inheritance`), in any order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers {
    pub is_open: bool,
    pub is_abstract: bool,
    pub is_override: bool,
    pub is_final: bool,
    /// `data` before `class` (D3 of `data-enum-sealed`): a data class, or with `object` a
    /// data object (D10).
    pub is_data: bool,
    /// `sealed` before `class` or `interface` (D11 of `data-enum-sealed`).
    pub is_sealed: bool,
    /// The order the modifiers are written in, for the formatter.
    pub order: ModifierOrder,
    /// How many of the modifiers are written before the member's visibility, for the
    /// formatter: `override protected fun` has one.
    pub before_visibility: u8,
}

/// The written order of a declaration's modifiers: up to six words, packed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ModifierOrder {
    words: [u8; 6],
    length: u8,
}

/// The modifiers, as [`ModifierOrder`] packs them: the inheritance modifiers, then `data` and
/// `sealed`.
pub const MODIFIER_WORDS: [&str; 6] = ["open", "abstract", "override", "final", "data", "sealed"];

impl Modifiers {
    /// Whether no modifier is written.
    pub fn is_empty(&self) -> bool {
        !(self.is_open
            || self.is_abstract
            || self.is_override
            || self.is_final
            || self.is_data
            || self.is_sealed)
    }

    /// Records the modifier `word`, one of [`MODIFIER_WORDS`]; `false` when it is written
    /// already or is no modifier.
    pub fn add(&mut self, word: &str) -> bool {
        let flag = match word {
            "open" => &mut self.is_open,
            "abstract" => &mut self.is_abstract,
            "override" => &mut self.is_override,
            "final" => &mut self.is_final,
            "data" => &mut self.is_data,
            "sealed" => &mut self.is_sealed,
            _ => return false,
        };
        if *flag {
            return false;
        }
        *flag = true;
        let index = MODIFIER_WORDS
            .iter()
            .position(|known| *known == word)
            .expect("a modifier word") as u8;
        let order = &mut self.order;
        order.words[usize::from(order.length)] = index;
        order.length += 1;
        true
    }

    /// Records that the visibility is written now, after the modifiers seen so far.
    pub fn visibility_written_here(&mut self) {
        self.before_visibility = self.order.length;
    }

    /// The modifiers in the order they are written.
    pub fn written(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.order.words[..usize::from(self.order.length)]
            .iter()
            .map(|index| MODIFIER_WORDS[usize::from(*index)])
    }
}

/// A supertype of a class, an interface or an object expression: `ViewModel()`, `Listener`,
/// `Source<Int>`. The form with arguments names the superclass and calls its constructor.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Supertype {
    pub ty: Type,
    /// The constructor arguments, when a parenthesized list is written (it may be empty).
    pub arguments: Option<Vec<CallArg>>,
    /// From the type to the closing parenthesis, when written.
    pub span: Span,
}

/// What a class declaration declares (D1 of `interfaces-and-inheritance`): a class, or an
/// interface, written `interface` or `fun interface`. An interface is parsed into the shape of
/// a class without a constructor, whose members are functions and properties only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ClassKind {
    #[default]
    Class,
    Interface,
    /// A `fun interface`, which a lambda converts to.
    FunInterface,
}

impl ClassKind {
    /// Whether the declaration is an interface, `fun` or not.
    pub fn is_interface(self) -> bool {
        !matches!(self, ClassKind::Class)
    }
}

/// An object expression: `object : Listener, Base(1) { members }`, the declaration of a final
/// class without a name and the construction of one object of it (D18 of
/// `interfaces-and-inheritance`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ObjectExpr {
    pub supertypes: Vec<Supertype>,
    /// The members of a class body, without constructors.
    pub members: Vec<ClassMember>,
    /// The span of the word `object`.
    pub object_span: Span,
}

/// A class declaration: `class Todo(val id: Int, var title: String) { ... }`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClassDecl {
    /// The annotations written before the declaration, in order.
    pub annotations: Vec<Annotation>,
    /// A class or an interface.
    pub kind: ClassKind,
    /// `open` or `abstract` before `class`.
    pub modifiers: Modifiers,
    /// The visibility the class has: the one written, or the default of the place it is
    /// declared at (a top-level declaration's, or `public` for a nested class).
    pub visibility: Visibility,
    /// Whether a visibility modifier is written before `class`.
    pub visibility_written: bool,
    /// The name as written (`Inner`).
    pub name: String,
    /// The name with the enclosing classes' (`Outer.Inner`), which names the class outside
    /// the body of the class that declares it (D15 of `classes`).
    pub qualified_name: String,
    /// The span of the name, where diagnostics about the declaration as a whole point.
    pub name_span: Span,
    /// The type parameters, written only on an interface (D12 of
    /// `interfaces-and-inheritance`).
    pub type_parameters: Vec<crate::decl::TypeParameter>,
    /// The primary constructor, when a parameter list is written. A class without one and
    /// without a secondary constructor has a constructor without parameters.
    pub constructor: Option<PrimaryConstructor>,
    /// The supertypes listed after `:`, in written order.
    pub supertypes: Vec<Supertype>,
    /// Whether a body in braces is written, empty or not.
    pub has_body: bool,
    pub members: Vec<ClassMember>,
    /// The entries of an enum class, before its members (D9 of `data-enum-sealed`); `None` for
    /// any other class.
    pub entries: Option<Vec<crate::enum_class::EnumEntry>>,
    /// What an object declaration declares (D10 of `data-enum-sealed`): an object or a
    /// companion object; `None` for a class or an interface.
    pub object: Option<crate::object::ObjectKind>,
    pub span: Span,
}

/// The primary constructor of a class: `private constructor(val id: Int, title: String)`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PrimaryConstructor {
    /// The visibility written before `constructor`.
    pub visibility: Option<Visibility>,
    /// Whether the word `constructor` is written before the parameter list.
    pub has_keyword: bool,
    pub params: Vec<ConstructorParam>,
    /// From the visibility or `constructor`, when written, to the closing `)`.
    pub span: Span,
}

/// What `val` or `var` before a constructor parameter makes of it: a property.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PropertyModifier {
    pub is_var: bool,
    /// The visibility written before `val` or `var`.
    pub visibility: Option<Visibility>,
}

/// A parameter of a primary constructor: a function parameter, and a property when `val` or
/// `var` is written before it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConstructorParam {
    pub property: Option<PropertyModifier>,
    /// `override`, `open` or `final` before `val` or `var`.
    pub modifiers: Modifiers,
    pub param: Param,
    /// From the visibility or `val`/`var`, when written, to the end of the parameter.
    pub span: Span,
}

impl ConstructorParam {
    /// Whether this constructor parameter is annotated `@Weak` (`weak-references` D2).
    pub fn is_weak(&self) -> bool {
        crate::decl::has_annotation(&self.param.annotations, crate::decl::WEAK_ANNOTATION)
    }
}

/// A member of a class body.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[allow(clippy::large_enum_variant)]
pub enum ClassMember {
    Property(PropertyDecl),
    Init(InitBlock),
    Function(MemberFunction),
    Constructor(SecondaryConstructor),
    Class(ClassDecl),
}

impl ClassMember {
    pub fn span(&self) -> Span {
        match self {
            ClassMember::Property(property) => property.span,
            ClassMember::Init(init) => init.span,
            ClassMember::Function(function) => function.function.span,
            ClassMember::Constructor(constructor) => constructor.span,
            ClassMember::Class(class) => class.span,
        }
    }
}

/// An initializer block: `init { ... }`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InitBlock {
    pub block: Block,
    /// From `init` to the closing brace.
    pub span: Span,
}

/// A member function. Its declaration is a function without a receiver, whose visibility is
/// the one written or `public`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MemberFunction {
    /// Whether a visibility modifier is written.
    pub visibility_written: bool,
    /// `open`, `abstract`, `override` and `final`. A member function without a body is
    /// abstract, which an interface's member is without the word.
    pub modifiers: Modifiers,
    pub function: FunctionDecl,
    /// What generated the member, for a member of a data class that no source writes
    /// (D3 of `data-enum-sealed`); `None` for a written member.
    pub generated: Option<GeneratedMember>,
}

/// A member a data class has without writing it (D3 and D6 of `data-enum-sealed`), derived
/// from its primary constructor by [`ClassDecl::data_members`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GeneratedMember {
    /// `copy`, with one parameter per constructor property, each defaulting to its value.
    Copy,
    /// `componentK`, reading the `K`th constructor property (from 1).
    Component(usize),
    /// `equals`, `hashCode` and `toString`: declarations without a body, whose code is glue
    /// generated from the class's layout.
    Equals,
    HashCode,
    ToString,
}

impl GeneratedMember {
    /// Whether the member's code is glue of the class's layout rather than a body.
    pub fn is_glue(self) -> bool {
        matches!(
            self,
            GeneratedMember::Equals | GeneratedMember::HashCode | GeneratedMember::ToString
        )
    }

    /// The generated member a data class's entry lists as `name`: what an importer knows of it.
    pub fn named(name: &str) -> Option<GeneratedMember> {
        Some(match name {
            "copy" => GeneratedMember::Copy,
            "equals" => GeneratedMember::Equals,
            "hashCode" => GeneratedMember::HashCode,
            "toString" => GeneratedMember::ToString,
            _ => GeneratedMember::Component(
                name.strip_prefix("component")?
                    .parse()
                    .ok()
                    .filter(|index| *index > 0)?,
            ),
        })
    }
}

/// A member property: `private var filter: Int = 0`, with its accessors.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PropertyDecl {
    /// The annotations written before the property, in order.
    pub annotations: Vec<Annotation>,
    /// The visibility written; an unmarked property is visible wherever its class is.
    pub visibility: Option<Visibility>,
    /// `open`, `abstract`, `override` and `final`.
    pub modifiers: Modifiers,
    pub is_var: bool,
    /// Whether it is declared `const val`, in an object (D10 of `data-enum-sealed`).
    pub is_const: bool,
    pub name: String,
    pub name_span: Span,
    pub ty: Option<Type>,
    pub initializer: Option<Expr>,
    /// The delegate of `val`/`var name by expr` (`property-delegation` D1). Mutually exclusive
    /// with `initializer`, `getter` and a written `setter` body.
    pub delegate: Option<PropertyDelegate>,
    /// The written getter, `get() = expression` or `get() { ... }`.
    pub getter: Option<Getter>,
    /// The written setter, or the default one with a visibility (`private set`).
    pub setter: Option<PropertySetter>,
    /// Whether the getter is written before the setter, for the formatter.
    pub getter_first: bool,
    /// Whether a written accessor names `field`, the backing field (D11 of `classes`).
    pub uses_field: bool,
    /// From the visibility or `val`/`var` to the end of the last accessor.
    pub span: Span,
}

/// The `by expr` clause of a delegated class property (`property-delegation` D1).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PropertyDelegate {
    pub by_span: Span,
    pub expr: Expr,
}

/// The setter clause of a member property: `private set`, or `set(value) { ... }` with an
/// optional visibility.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PropertySetter {
    /// The visibility written before `set`.
    pub visibility: Option<Visibility>,
    /// The written setter; `None` for the default one, `private set`.
    pub setter: Option<Setter>,
    pub span: Span,
}

/// A secondary constructor: `constructor(n: Int) : this(n, n) { ... }`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecondaryConstructor {
    /// The annotations written before the constructor, in order.
    pub annotations: Vec<Annotation>,
    /// The visibility written before `constructor`.
    pub visibility: Option<Visibility>,
    pub params: Vec<Param>,
    /// The arguments of `: this(...)`, with the span from `this` to the closing `)`.
    pub delegation: Option<(Vec<CallArg>, Span)>,
    /// Whether the delegation is `super(...)`, the superclass's constructor, rather than
    /// `this(...)`.
    pub super_call: bool,
    pub body: Option<Block>,
    pub span: Span,
}

impl PropertyDecl {
    /// Whether it is annotated `@Weak` (`weak-references` D2).
    pub fn is_weak(&self) -> bool {
        crate::decl::has_annotation(&self.annotations, crate::decl::WEAK_ANNOTATION)
    }

    /// Whether it is annotated `@TrackCaller`: the accessors the declaration introduces track
    /// their caller (`state-objects` D10).
    pub fn tracks_caller(&self) -> bool {
        self.annotations
            .iter()
            .any(|annotation| annotation.name == crate::decl::TRACK_CALLER_ANNOTATION)
    }

    /// Whether the property takes room in its object (D11 of `classes`): one of its accessors
    /// is the default one, or a written accessor names `field`. A delegated property has no
    /// backing field of its own (its hidden delegate is stored instead, `property-delegation` D2).
    pub fn is_stored(&self) -> bool {
        if self.delegate.is_some() {
            return false;
        }
        let default_accessor =
            self.getter.is_none() || (self.is_var && self.written_setter().is_none());
        default_accessor || self.uses_field
    }

    /// Whether neither accessor is written and the property is not delegated (D11 of `classes`).
    pub fn has_default_accessors(&self) -> bool {
        self.delegate.is_none() && self.getter.is_none() && self.written_setter().is_none()
    }

    /// The written setter, if there is one.
    pub fn written_setter(&self) -> Option<&Setter> {
        self.setter.as_ref().and_then(|s| s.setter.as_ref())
    }

    /// The visibility of assignments: the setter's when written, else the property's.
    pub fn setter_visibility(&self) -> Option<Visibility> {
        self.setter
            .as_ref()
            .and_then(|setter| setter.visibility)
            .or(self.visibility)
    }
}

impl ClassDecl {
    /// The type of the class as written from anywhere in its file: its qualified name, with
    /// its own type parameters as arguments (`Box<T>`, D6 of `generic-classes`).
    pub fn receiver_type(&self, span: Span) -> Type {
        if self.type_parameters.is_empty() {
            return Type::named(self.qualified_name.clone(), span);
        }
        let arguments = self
            .type_parameters
            .iter()
            .map(|parameter| Type::named(parameter.name.clone(), span))
            .collect();
        Type::generic(self.qualified_name.clone(), arguments, span)
    }

    fn receiver(&self, span: Span) -> Option<Box<Receiver>> {
        Some(Box::new(Receiver {
            ty: self.receiver_type(span),
            // A class receiver is the object, passed by value (D5 of `classes`).
            mode: ReceiverMode::Consuming,
            span,
        }))
    }

    /// The member function `member` as the function it is checked and compiled as: the same
    /// declaration with the class as its receiver.
    pub fn member_function(&self, member: &MemberFunction) -> FunctionDecl {
        let mut function = member.function.clone();
        function.receiver = self.receiver(self.name_span);
        function
    }

    /// The written getter of `property` as a function named like the property, with the class
    /// as its receiver, no parameter and the property's type as its result, when written.
    pub fn getter_function(&self, property: &PropertyDecl) -> Option<FunctionDecl> {
        let getter = property.getter.as_ref()?;
        Some(FunctionDecl {
            annotations: getter.annotations.clone(),
            context: None,
            visibility: property.visibility.unwrap_or(Visibility::Public),
            is_compose: getter.is_compose,
            is_inline: false,
            is_operator: false,
            receiver: self.receiver(self.name_span),
            name: property.name.clone(),
            type_parameters: Vec::new(),
            params: Vec::new(),
            return_type: property.ty.clone(),
            body: Some(getter.body.clone()),
            library: None,
            span: property.span,
        })
    }

    /// The written setter of `property` as a function named like the property with
    /// [`SETTER_SUFFIX`], with the class as its receiver, one parameter of the property's type
    /// `ty` and a `Unit` result.
    pub fn setter_function(&self, property: &PropertyDecl, ty: &Type) -> Option<FunctionDecl> {
        let setter = property.written_setter()?;
        let mut parameter_type = ty.clone();
        parameter_type.span = setter.parameter_span;
        Some(FunctionDecl {
            annotations: setter.annotations.clone(),
            context: None,
            visibility: property.setter_visibility().unwrap_or(Visibility::Public),
            is_compose: false,
            is_inline: false,
            is_operator: false,
            receiver: self.receiver(self.name_span),
            name: format!("{}{}", property.name, SETTER_SUFFIX),
            type_parameters: Vec::new(),
            params: vec![Param {
                annotations: Vec::new(),
                name: setter.parameter.clone(),
                ty: parameter_type,
                inline_modifier: InlineModifier::None,
                default_value: None,
                is_vararg: false,
                span: setter.parameter_span,
            }],
            return_type: Some(Type::unit(setter.span)),
            body: Some(setter.body.clone()),
            library: None,
            span: setter.span,
        })
    }

    /// The getter of the abstract property `property` (D5 of `interfaces-and-inheritance`), or
    /// with `setter` its setter, of type `ty`: a function without a body, which the object's
    /// class implements.
    pub fn abstract_accessor(
        &self,
        property: &PropertyDecl,
        ty: &Type,
        setter: bool,
    ) -> FunctionDecl {
        let visibility = if setter {
            property.setter_visibility()
        } else {
            property.visibility
        };
        let mut parameter_type = ty.clone();
        parameter_type.span = property.name_span;
        FunctionDecl {
            annotations: Vec::new(),
            context: None,
            visibility: visibility.unwrap_or(Visibility::Public),
            is_compose: false,
            is_inline: false,
            is_operator: false,
            receiver: self.receiver(self.name_span),
            name: if setter {
                format!("{}{}", property.name, SETTER_SUFFIX)
            } else {
                property.name.clone()
            },
            type_parameters: Vec::new(),
            params: if setter {
                vec![Param {
                    annotations: Vec::new(),
                    name: "value".to_string(),
                    ty: parameter_type,
                    inline_modifier: InlineModifier::None,
                    default_value: None,
                    is_vararg: false,
                    span: property.name_span,
                }]
            } else {
                Vec::new()
            },
            return_type: Some(if setter {
                Type::unit(property.name_span)
            } else {
                ty.clone()
            }),
            body: None,
            library: None,
            span: property.span,
        }
    }

    /// The class and the classes nested in it, at any depth, outermost first.
    pub fn with_nested(&self) -> Vec<&ClassDecl> {
        let mut classes = vec![self];
        let mut next = 0;
        while next < classes.len() {
            let class = classes[next];
            next += 1;
            for member in &class.members {
                if let ClassMember::Class(nested) = member {
                    classes.push(nested);
                }
            }
        }
        classes
    }

    /// The member properties of the class body, in declaration order.
    pub fn properties(&self) -> impl Iterator<Item = &PropertyDecl> {
        self.members.iter().filter_map(|member| match member {
            ClassMember::Property(property) => Some(property),
            _ => None,
        })
    }

    /// The member functions of the class body, in declaration order.
    pub fn functions(&self) -> impl Iterator<Item = &MemberFunction> {
        self.members.iter().filter_map(|member| match member {
            ClassMember::Function(function) => Some(function),
            _ => None,
        })
    }

    /// The secondary constructors of the class body, in declaration order.
    pub fn secondary_constructors(&self) -> impl Iterator<Item = &SecondaryConstructor> {
        self.members.iter().filter_map(|member| match member {
            ClassMember::Constructor(constructor) => Some(constructor),
            _ => None,
        })
    }
}
