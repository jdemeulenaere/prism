//! String templates and text forms (`string-templates`): the parts of a template, and the
//! arguments of `print` and `println`, are read as text, through `toString()` when their type
//! is not built in (`E4026`).

use super::extensions::ExtensionLookup;
use super::method_calls::MethodCall;
use super::ownership::peel_indirection;
use super::{Origin, TypeChecker};
use crate::error::{NoTextFormReason, TypeError};
use crate::scope::SymbolKind;
use crate::types::Type;
use prism_ast::decl::ReceiverMode;
use prism_ast::expr::{Expr, ExprKind, Literal, TemplatePart};
use prism_ast::Span;
use prism_typed_tree::{
    ExpressionId, ExpressionKind, SafeNavigationOrigin, TemplatePart as TreeTemplatePart,
};

impl TypeChecker {
    /// Types a string template (D6 to D9 of `string-templates`): a `String` holding its text runs
    /// and the text form of each part, in source order.
    pub(super) fn infer_template(&mut self, parts: &[TemplatePart], span: Span) -> ExpressionId {
        let mut typed = Vec::with_capacity(parts.len());
        for (index, part) in parts.iter().enumerate() {
            match part {
                TemplatePart::Text(text) => typed.push(TreeTemplatePart::Text(text.clone())),
                TemplatePart::Expression(expr) => {
                    let following = match parts.get(index + 1) {
                        Some(TemplatePart::Text(text)) => text.as_str(),
                        _ => "",
                    };
                    let value = self.check_template_part(expr, following);
                    typed.push(TreeTemplatePart::Value(value));
                }
            }
        }
        self.add(
            ExpressionKind::Template { parts: typed },
            Type::String,
            span,
        )
    }

    /// Checks one part of a string template, with no expected type, and gives the node of its
    /// text form, read in place (D6 and D9 of `string-templates`). The part is read like an
    /// operator's operand, through its `&`, `&mut` and `Heap<T>` layers: a `String` is a place
    /// (a computed one a temporary), a scalar is used as it is, and any other type is the result
    /// of its `toString()`, resolved as the method call `part.toString()` is, in a temporary.
    /// `following` is the text after the part, for the help of `$u.name`.
    fn check_template_part(&mut self, part: &Expr, following: &str) -> ExpressionId {
        let is_place = self.is_place(part) || self.is_optional_place(part);
        let id = self.with_origin(Origin::Value, |c| c.infer_read(part));
        self.check_text_form(part, id, is_place, TextFormUse::Template { following })
    }

    // Also ownership: a part is read through its references, boxes and shares.
    /// The node of the text form of `part`, whose value read in place is the node `id`: the
    /// rule of template parts (D6 and D9 of `string-templates`), which the arguments of `print`
    /// and `println` follow too (D9 of `standard-library`). A `String` is a place, a scalar is
    /// used as it is, and any other type is the result of its `toString()`, resolved as the
    /// method call `part.toString()` is, in a temporary. A type without a text form is
    /// `E4026`, with the help of `context`.
    pub(super) fn check_text_form(
        &mut self,
        part: &Expr,
        id: ExpressionId,
        is_place: bool,
        context: TextFormUse,
    ) -> ExpressionId {
        let ty = self.ty(id);
        // A value of a word type parameter has the text of the word it holds, `null` for null
        // (D6 of `generic-classes`).
        if super::generic_members::is_word_parameter(peel_indirection(&ty)) {
            let word = self.any_value(id);
            return self.check_text_form(part, word, false, context);
        }
        let reason = match peel_indirection(&ty) {
            Type::Error => return id,
            Type::String => {
                let read = self.peel_indirection_nodes(id);
                return self.as_place(read);
            }
            // Every scalar has a text form of its own (D1 of `numeric-tower`).
            ty if ty.is_scalar() => {
                return self.peel_indirection_nodes(id);
            }
            Type::Nothing => {
                let value = self.coerce_to(id, &Type::String);
                return self.as_place(value);
            }
            // A nullable has `null` for null and its value's text otherwise, as Kotlin's
            // `String.valueOf` gives (owner's decision 7 of `kotlin-collections`): the part is
            // `part?.toString() ?: "null"`, when the type it holds has a text form.
            Type::Nullable(inner) => {
                let inner = peel_indirection(inner).clone();
                return self.nullable_text_form(part, id, is_place, &inner, context);
            }
            Type::Unit | Type::Parameter(_) | Type::Opaque(_) => Some(NoTextFormReason::NoToString),
            // A class value has the `toString()` of `Any` (D16 of `classes`), an interface
            // value (D15 of `interfaces-and-inheritance`), and a function value (D8 of
            // `shared-function-values`).
            Type::Class { .. } | Type::Interface { .. } | Type::Fn { .. } => None,
            // An enum class's value has the `toString()` of its entries (D9 of
            // `data-enum-sealed`).
            Type::EnumClass(_) => None,
            _ => self.template_to_string_problem(&ty, part.span),
        };
        if let Some(reason) = reason {
            let referent = peel_indirection(&ty).clone();
            let help = template_part_help(part, &referent, &reason, context);
            self.errors.push(TypeError::NoTextForm {
                ty: referent,
                reason,
                help,
                printed: matches!(context, TextFormUse::Printed),
                span: part.span,
            });
            return self.wrap_error(id);
        }
        // The conversion is exactly the explicit call `part.toString()`.
        let text = self.call_to_string(part, id, is_place, false, part.span);
        self.as_place(text)
    }

    /// Calls `part.toString()` (or `part?.toString()` when `is_safe_nav`) on `receiver`.
    fn call_to_string(
        &mut self,
        part: &Expr,
        receiver: ExpressionId,
        is_place: bool,
        is_safe_nav: bool,
        span: Span,
    ) -> ExpressionId {
        let callee = Expr::new(
            ExprKind::MemberAccess {
                target: Box::new(part.clone()),
                member: TO_STRING.to_string(),
                is_safe_nav,
            },
            span,
        );
        let call = MethodCall {
            callee: &callee,
            target: part,
            member: TO_STRING,
            is_safe_nav,
            type_arguments: &[],
            args: &[],
            expected: None,
        };
        self.method_call_on(call, receiver, is_place, false, span)
    }

    /// Why a nullable holding `inner` has no text form, or `None` when it does. Recurses through
    /// nested nullables (such as `(&Any?)?` or `(&Int?)?`) so an error names the innermost type
    /// that lacks a text form.
    fn nullable_text_form_problem(
        &mut self,
        inner: &Type,
        span: Span,
    ) -> Option<(Type, NoTextFormReason)> {
        match inner {
            Type::Error | Type::Nothing => None,
            Type::Nullable(nested) => {
                let nested = peel_indirection(nested).clone();
                self.nullable_text_form_problem(&nested, span)
            }
            Type::Parameter(parameter) if parameter.is_word => None,
            Type::Unit | Type::Parameter(_) | Type::Opaque(_) => {
                Some((inner.clone(), NoTextFormReason::NoToString))
            }
            ty if ty.is_scalar() || *ty == Type::String => None,
            Type::Class { .. }
            | Type::Interface { .. }
            | Type::Any
            | Type::EnumClass(_)
            | Type::Fn { .. } => None,
            _ => self
                .template_to_string_problem(inner, span)
                .map(|reason| (inner.clone(), reason)),
        }
    }

    /// The text form of `part`, the node `id` of a nullable type holding `inner`: `"null"`
    /// when it is null, else the text form of its value, as `part?.toString() ?: "null"` (owner's
    /// decision 7 of `kotlin-collections`). A type `inner` without a text form is `E4026`, as it
    /// is without the `?`.
    fn nullable_text_form(
        &mut self,
        part: &Expr,
        id: ExpressionId,
        is_place: bool,
        inner: &Type,
        context: TextFormUse,
    ) -> ExpressionId {
        let span = part.span;
        if *inner == Type::Error {
            return id;
        }
        if let Some((bad_ty, reason)) = self.nullable_text_form_problem(inner, span) {
            let help = template_part_help(part, &bad_ty, &reason, context);
            self.errors.push(TypeError::NoTextForm {
                ty: bad_ty,
                reason,
                help,
                printed: matches!(context, TextFormUse::Printed),
                span,
            });
            return self.wrap_error(id);
        }
        let text = self.nullable_text_value(part, id, is_place, inner, span);
        if self.ty(text) == Type::Error {
            return text;
        }
        self.as_place(text)
    }

    /// The `String` value (before wrapping in a place) of the nullable node `id` holding `inner`,
    /// once [`Self::nullable_text_form_problem`] has confirmed `inner` has a text form.
    fn nullable_text_value(
        &mut self,
        part: &Expr,
        id: ExpressionId,
        is_place: bool,
        inner: &Type,
        span: Span,
    ) -> ExpressionId {
        // `null` itself.
        if *inner == Type::Nothing {
            let text = self.null_text(span);
            return self.discard_then(id, text);
        }
        // A nested nullable such as `(&Any?)?` or `(&Int?)?`: unwrap the outer layer in a chain
        // and turn the inner nullable into a `String`, falling back to `"null"` when the outer
        // layer is null.
        if let Type::Nullable(nested) = inner {
            let receiver = self.peel_indirection_nodes(id);
            let (joined, unwrapped) = self.open_chain(receiver);
            let receivers = self.chain_receivers(joined, unwrapped);
            let nested = peel_indirection(nested).clone();
            let (inner_text, _) = self.in_operand(&receivers, |c| {
                let unwrapped_ty = c.ty(unwrapped);
                if super::generic_members::is_word_parameter(peel_indirection(&unwrapped_ty)) {
                    let word = c.any_value(unwrapped);
                    c.call_to_string(part, word, false, false, span)
                } else {
                    c.nullable_text_value(part, unwrapped, is_place, &nested, span)
                }
            });
            let chain = self.close_chain(joined, inner_text, SafeNavigationOrigin::Written, span);
            self.builder.flow.set_chain(chain, receivers);
            if self.ty(inner_text) == Type::Error {
                return chain;
            }
            let text = self.coerce_to(chain, &Type::String.nullable());
            let fallback = self.null_text(span);
            let kind = ExpressionKind::Elvis {
                nullable: text,
                fallback,
            };
            return self.add(kind, Type::String, span);
        }
        // An object, or a word, is read as the word it is: `Any`'s `toString()` gives `null` for
        // the null word and calls the object's own otherwise, as a word type parameter's does.
        // A nullable entry of an enum class is a word too, whose text is the entry's name (D9
        // of `data-enum-sealed`). Only when the nullable holds the word directly: an optional
        // borrow or box such as `(&List<Int>)?` is a nullable pointer to a word, not a nullable
        // word itself, and unwraps through the safe call `?.toString() ?: "null"` below.
        let payload_is_direct = matches!(
            peel_indirection(&self.ty(id)),
            Type::Nullable(raw)
                if matches!(
                    raw.as_ref(),
                    Type::Class { .. } | Type::Interface { .. } | Type::Any | Type::EnumClass(_)
                )
        );
        if payload_is_direct {
            let object = self.peel_indirection_nodes(id);
            let object = self.consume(object);
            let word = self.coerce_to(object, &Type::Any.nullable());
            let kind = ExpressionKind::Coerce {
                value: word,
                kind: prism_typed_tree::CoercionKind::Upcast,
            };
            let word = self.add(kind, Type::Any, span);
            return self.call_to_string(part, word, false, false, span);
        }
        // Peel outer `Heap`/`Rc`/reference indirection (such as `Heap<Int?>` or `Rc<String?>`)
        // before calling `?.toString()`; a no-op when the outer type is already nullable (such
        // as `(&List<Int>)?` or `(&T)?`).
        let receiver = self.peel_indirection_nodes(id);
        let text = self.call_to_string(part, receiver, is_place, true, span);
        if self.ty(text) == Type::Error {
            return text;
        }
        let text = self.coerce_to(text, &Type::String.nullable());
        let fallback = self.null_text(span);
        let kind = ExpressionKind::Elvis {
            nullable: text,
            fallback,
        };
        self.add(kind, Type::String, span)
    }

    /// The literal text `null`.
    fn null_text(&mut self, span: Span) -> ExpressionId {
        self.add(
            ExpressionKind::Literal(Literal::String("null".to_string())),
            Type::String,
            span,
        )
    }

    // Also ownership: the receiver mode of the `toString()` found.
    /// Why the `toString()` that `part.toString()` resolves to cannot give a part of type `ty`
    /// its text form, or `None` when it can: it must exist, be callable without arguments,
    /// return `String` and, for an extension, take a shared receiver (D6 of `string-templates`).
    /// An ambiguous import is left to the call, which reports it (`E4012`).
    fn template_to_string_problem(&mut self, ty: &Type, span: Span) -> Option<NoTextFormReason> {
        let signature = if self.has_field(ty, TO_STRING) {
            let field = match peel_indirection(ty) {
                Type::Struct { id, arguments } => self.struct_fields(id).and_then(|fields| {
                    fields
                        .into_iter()
                        .find(|(name, _, _)| name == TO_STRING)
                        .map(|(_, _, field)| field.substitute(arguments))
                }),
                _ => None,
            };
            match field {
                Some(Type::Fn { params, ret, .. }) => (params.len(), Vec::new(), *ret),
                // A field of another type cannot be called: the call reports it.
                _ => return None,
            }
        } else {
            let mut layers = Vec::new();
            let (lookup, reached) =
                self.find_extension_through_indirection(ty.clone(), TO_STRING, &mut layers);
            let extension = match lookup {
                ExtensionLookup::None => return Some(NoTextFormReason::NoToString),
                // The call of the text form reports these.
                ExtensionLookup::Ambiguous(_)
                | ExtensionLookup::MissingContext(_)
                | ExtensionLookup::Overloaded => return None,
                ExtensionLookup::Found {
                    extension,
                    own: true,
                } => self.inferred_own_extension(extension, &reached, TO_STRING, span),
                ExtensionLookup::Found { extension, .. } => extension,
            };
            match extension.mode {
                ReceiverMode::Shared => {}
                ReceiverMode::Mutable => {
                    return Some(NoTextFormReason::ToStringReceiver { mutable: true })
                }
                ReceiverMode::Consuming => {
                    return Some(NoTextFormReason::ToStringReceiver { mutable: false })
                }
            }
            match &extension.symbol.kind {
                SymbolKind::Function {
                    fn_type: Type::Fn { params, ret, .. },
                    defaults,
                    ..
                } => (params.len(), defaults.clone(), (**ret).clone()),
                _ => return None,
            }
        };
        let (parameters, defaults, returned) = signature;
        let required =
            (0..parameters).any(|index| !defaults.get(index).is_some_and(Option::is_some));
        if required {
            Some(NoTextFormReason::ToStringNeedsArguments)
        } else if returned != Type::String && returned != Type::Error {
            Some(NoTextFormReason::ToStringReturns(returned))
        } else {
            None
        }
    }
}

/// The name of `toString()`, which gives a value its text form in templates and `print` (D6
/// of `string-templates`).
const TO_STRING: &str = "toString";

/// The help of an `E4026` diagnostic for the template part `part` of type `ty` (D8 of
/// `string-templates`), with `following`, the text after the part.
fn template_part_help(
    part: &Expr,
    ty: &Type,
    reason: &NoTextFormReason,
    context: TextFormUse,
) -> Vec<String> {
    let operand = template_part_operand(part);
    let mut help = Vec::new();
    let following = match context {
        TextFormUse::Template { following } => following,
        TextFormUse::Printed => "",
    };
    // How the fix is written: inside the template, or as the printed argument.
    let written = |text: String| match context {
        TextFormUse::Template { .. } => format!("${{{}}}", text),
        TextFormUse::Printed => text,
    };
    match reason {
        NoTextFormReason::NoToString => {
            if matches!(ty, Type::Struct { .. } | Type::Enum { .. }) {
                help.push(format!(
                    "declare 'fun {}.toString(): String' to give it one",
                    ty
                ));
                let mut member = following.strip_prefix('.').unwrap_or_default().chars();
                if following.starts_with('.')
                    && member
                        .next()
                        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                {
                    let name: String = following[1..]
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    help.push(format!(
                        "to insert a member, write '${{{}.{}}}'",
                        operand, name
                    ));
                }
            }
        }
        NoTextFormReason::ToStringReceiver { .. } => {
            help.push(format!(
                "call it explicitly: '{}'",
                written(format!("{}.toString()", operand))
            ));
        }
        NoTextFormReason::ToStringReturns(_) | NoTextFormReason::ToStringNeedsArguments => {}
    }
    help
}

/// Where a value's text form is needed, for the help of `E4026`.
#[derive(Debug, Clone, Copy)]
pub(super) enum TextFormUse<'a> {
    /// A string template part, followed by the text `following`.
    Template { following: &'a str },
    /// An argument of `print` or `println`.
    Printed,
}

/// The template part `part` as the operand of `?:` or `.` in a help: as written when it binds
/// at least as tightly as both, and parenthesized otherwise, so that following the help keeps
/// the part whole (`${(if (c) a else b) ?: ...}`, not `${if (c) a else b ?: ...}`).
fn template_part_operand(part: &Expr) -> String {
    match &part.kind {
        // A binary or unary expression is written parenthesized already.
        ExprKind::Literal(_)
        | ExprKind::Ident(_)
        | ExprKind::This
        | ExprKind::Call { .. }
        | ExprKind::MemberAccess { .. }
        | ExprKind::Index { .. }
        | ExprKind::Template(_)
        | ExprKind::Binary { .. }
        | ExprKind::Unary { .. } => part.to_string(),
        _ => format!("({})", part),
    }
}
