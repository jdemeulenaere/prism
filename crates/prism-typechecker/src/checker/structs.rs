//! Structs and enums in bodies: constructions, field and variant access, the members of the
//! built-in types read like fields, and field visibility (`E4007`, `field-visibility`).

use super::arguments::{ArgumentChecker, CheckedArguments, GenericSignature};
use super::declarations::parameter_types;
use super::names::is_built_in_type;
use super::ownership::{peel_indirection, peel_references, Site};
use super::{Origin, TypeChecker, THIS};
use crate::error::{HiddenFieldUse, TypeError};
use crate::inference::Unknowns;
use crate::scope::{Symbol, SymbolKind};
use crate::types::{NominalId, Type, TypeDef, BUILTIN_MODULE};
use prism_ast::expr::{CallArg, Expr, ExprKind};
use prism_ast::{Span, Visibility};
use prism_typed_tree::{
    Argument, BorrowOrigin, BuiltinFunction, Call, Callee, ConstructField, ConstructKind,
    ExpressionId, ExpressionKind, ParameterKind, SafeNavigationOrigin,
};
use std::collections::HashSet;

/// The effective visibility of each field of a struct with a marked field, in declaration
/// order, and the struct's package (D1 of `field-visibility`).
#[derive(Debug, Clone)]
pub(super) struct FieldVisibilities {
    package: Option<String>,
    fields: Vec<Visibility>,
}

impl FieldVisibilities {
    /// The record of a struct of visibility `struct_visibility` in `package` whose fields are
    /// marked `fields` (`Public` for an unmarked one), or `None` when no field is marked
    /// narrower than `public`, so every field is visible wherever the struct is.
    pub(super) fn of(
        struct_visibility: Visibility,
        package: Option<String>,
        fields: impl Iterator<Item = Visibility>,
    ) -> Option<Self> {
        let rank = |visibility: Visibility| match visibility {
            Visibility::Private | Visibility::Protected => 0,
            Visibility::Package => 1,
            Visibility::Internal => 2,
            Visibility::Public => 3,
        };
        let mut marked = false;
        let fields: Vec<Visibility> = fields
            .map(|field| {
                marked |= field != Visibility::Public;
                if rank(field) < rank(struct_visibility) {
                    field
                } else {
                    struct_visibility
                }
            })
            .collect();
        marked.then_some(Self { package, fields })
    }
}

impl TypeChecker {
    /// The definition of the nominal type `id`, if this file knows it.
    pub fn type_def(&self, id: &NominalId) -> Option<&TypeDef> {
        self.types.definition(id)
    }

    /// The fields of struct `id`, if its definition is known and its members are visible.
    pub(super) fn struct_fields(&self, id: &NominalId) -> Option<Vec<(String, bool, Type)>> {
        if self.is_layout_only(id) {
            return None;
        }
        self.types.struct_fields(id).map(<[_]>::to_vec)
    }

    /// The variants of enum `id`, if its definition is known and its members are visible.
    pub(super) fn enum_variants(&self, id: &NominalId) -> Option<Vec<(String, Vec<Type>)>> {
        if self.is_layout_only(id) {
            return None;
        }
        self.types.enum_variants(id).map(<[_]>::to_vec)
    }

    /// Whether the definition of struct or enum `id` is known and its members are visible.
    fn members_visible(&self, id: &NominalId) -> bool {
        !self.is_layout_only(id) && self.types.definition(id).is_some()
    }

    /// The visibility of field `index` of struct `id` when this file cannot see it: `private`
    /// outside the struct's file, `package` outside its package (D1 and D3 of
    /// `field-visibility`), `internal` outside its origin (D14 of `packages-and-imports`). `None` for a visible field, at the cost of one table lookup.
    pub(super) fn hidden_field(&self, id: &NominalId, index: usize) -> Option<Visibility> {
        let record = self.field_visibilities.get(id)?;
        match record.fields.get(index)? {
            Visibility::Public => None,
            // A struct field is never `protected`: the parser reads no such modifier there.
            Visibility::Private | Visibility::Protected => {
                (id.module != self.module_path).then_some(Visibility::Private)
            }
            Visibility::Package => {
                let package = record.package.as_deref().unwrap_or("");
                (package != self.current_package.as_deref().unwrap_or(""))
                    .then_some(Visibility::Package)
            }
            Visibility::Internal => (!self.same_origin(&id.module)).then_some(Visibility::Internal),
        }
    }

    /// The first field of struct `id` this file cannot see, with its visibility.
    pub(super) fn first_hidden_field(&self, id: &NominalId) -> Option<(usize, Visibility)> {
        let record = self.field_visibilities.get(id)?;
        (0..record.fields.len()).find_map(|index| Some((index, self.hidden_field(id, index)?)))
    }

    /// Whether field `index` of struct `id` is visible in some files only, by its own marking
    /// or its struct's: what the `E4010` message of an extension named like it says.
    pub(super) fn field_is_marked(&self, id: &NominalId, index: usize) -> bool {
        self.field_visibilities
            .get(id)
            .and_then(|record| record.fields.get(index))
            .is_some_and(|visibility| *visibility != Visibility::Public)
    }

    /// The position of the field `name` of struct `id` if its members are visible and the
    /// field is visible in this file: the only fields that take part in resolution (D5 of
    /// `field-visibility`).
    pub(super) fn visible_field_index(&self, id: &NominalId, name: &str) -> Option<usize> {
        if self.is_layout_only(id) {
            return None;
        }
        let index = self.types.field_index(id, name)?;
        self.hidden_field(id, index).is_none().then_some(index)
    }

    /// The error for a use of the hidden field `index` of struct `id` at `span`.
    pub(super) fn hidden_field_error(
        &self,
        id: &NominalId,
        index: usize,
        visibility: Visibility,
        usage: HiddenFieldUse,
        span: Span,
    ) -> TypeError {
        let field = self
            .types
            .struct_fields(id)
            .and_then(|fields| fields.get(index))
            .map_or(String::new(), |(name, _, _)| name.clone());
        let owner = match visibility {
            Visibility::Package => self
                .field_visibilities
                .get(id)
                .and_then(|record| record.package.clone())
                .unwrap_or_default(),
            // The struct's module, for a `private` field and for an `internal` one.
            _ => id.module.clone(),
        };
        TypeError::HiddenField {
            field,
            struct_name: id.name.clone(),
            visibility,
            owner,
            usage,
            span,
        }
    }

    /// The struct, field position and visibility of a field named `name` of the struct behind
    /// `ty` (through borrows, `Heap<T>` and `?`) that this file cannot see.
    fn hidden_field_named(&self, ty: &Type, name: &str) -> Option<(NominalId, usize, Visibility)> {
        let mut ty = ty;
        while let Type::Reference { inner, .. }
        | Type::Heap(inner)
        | Type::Rc(inner)
        | Type::Nullable(inner) = ty
        {
            ty = inner;
        }
        let id = ty.nominal_id()?;
        if self.is_layout_only(id) {
            return None;
        }
        let index = self.types.field_index(id, name)?;
        let visibility = self.hidden_field(id, index)?;
        Some((id.clone(), index, visibility))
    }

    /// The `E4007` for a bare name `name` at `span` that nothing else resolves, when it names a
    /// field of the current receiver that this file cannot see.
    pub(super) fn hidden_receiver_field(&self, name: &str, span: Span) -> Option<TypeError> {
        let receiver = self.current_receiver()?;
        let (id, index, visibility) = self.hidden_field_named(&receiver, name)?;
        Some(self.hidden_field_error(&id, index, visibility, HiddenFieldUse::Access, span))
    }

    /// The position of the variant `name` of enum `id`, if its definition is known, its members
    /// are visible and it has one.
    pub(super) fn variant_index(&self, id: &NominalId, name: &str) -> Option<usize> {
        if self.is_layout_only(id) {
            return None;
        }
        self.types.variant_index(id, name)
    }

    /// Whether the type checker knows the definition of `id` for layout only: the type is
    /// neither the file's own, built in, nor exported by an import, so it reached the file's
    /// type table through an import's reachable type definitions (D4 of `codegen-aggregates`).
    /// Its members are hidden, as if its definition were unknown.
    fn is_layout_only(&self, id: &NominalId) -> bool {
        id.module != self.module_path
            && id.module != BUILTIN_MODULE
            && !self.exported_nominals.contains(id)
    }

    /// The struct a call of `expr` constructs: a struct name, or the name of a companion value
    /// as a callee (D4 of `ui-toolkit`); or the enum `expr` names, which a call reports.
    pub(super) fn constructor_name_symbol(&self, expr: &Expr) -> Option<Symbol> {
        if let Some(symbol) = self.type_name_symbol(expr) {
            return Some(symbol);
        }
        match &expr.kind {
            ExprKind::Ident(name) => self.env.lookup_constructor(name).cloned(),
            _ => None,
        }
    }

    /// Types `member` on `target` when `target` names a type: an enum name gives access to its
    /// variants, while a struct name has no members (`E4006`). Returns `None` when `target` is
    /// not a type name.
    pub(super) fn type_name_member(
        &mut self,
        target: &Expr,
        member: &str,
        span: Span,
    ) -> Option<(ExpressionId, Option<bool>)> {
        let sym = self.type_name_symbol(target)?;
        if !self.check_visibility(&sym, target.span) {
            return Some((self.error_node(Vec::new(), span), None));
        }
        let generic_callee = std::mem::take(&mut self.generic_callee);
        let ty = sym.ty();
        // An entry, or `entries`, of an enum class (D9 of `data-enum-sealed`).
        if let Type::EnumClass(id) = &ty {
            return Some((self.enum_class_type_member(id, member, span), None));
        }
        if let SymbolKind::Struct { .. } = sym.kind {
            self.errors.push(TypeError::UnknownField {
                target_type: ty,
                field_name: member.to_string(),
                span,
                help: None,
                import_suggestions: Vec::new(),
            });
            return Some((self.error_node(Vec::new(), span), None));
        }
        let (member_ty, is_var) = self.member_type(&ty, member, false, span);
        // A variant of a generic enum needs its type arguments: a call infers them for a
        // payload variant, and an expected type for a payload-free one (D8 of `generics`).
        if member_ty.mentions_parameter() {
            let qualified = format!("{}.{}", sym.name, member);
            if !matches!(member_ty, Type::Fn { .. }) {
                return Some((self.uninferred_unit_variant(&qualified, span), is_var));
            }
            if !generic_callee {
                self.errors.push(TypeError::CannotInferType {
                    help: Some("call it, or wrap the call in a closure".to_string()),
                    message: format!(
                        "cannot infer the type arguments of the generic '{}' used as a value",
                        qualified
                    ),
                    span,
                });
                return Some((self.error_node(Vec::new(), span), is_var));
            }
        }
        Some((self.variant_node(&ty, member, member_ty, span), is_var))
    }

    /// Reports `E4013` for the payload-free variant `name` of a generic enum, used where no
    /// expected type gives its type arguments (`val o = Option.None`).
    pub(super) fn uninferred_unit_variant(&mut self, name: &str, span: Span) -> ExpressionId {
        self.errors.push(TypeError::CannotInferType {
            help: Some(format!(
                "annotate the expected type, as in 'val x: {}<...> = {}'",
                name.split('.').next().unwrap_or(name),
                name
            )),
            message: format!("cannot infer the type arguments of '{}'", name),
            span,
        });
        self.error_node(Vec::new(), span)
    }

    /// The enum and name of the payload-free variant of a generic enum that `expr` names
    /// (`Option.None`, or a bare `None`), whose type arguments come from the expected type.
    pub(super) fn generic_unit_variant(&self, expr: &Expr) -> Option<(NominalId, String)> {
        let (id, member) = match &expr.kind {
            ExprKind::MemberAccess {
                target,
                member,
                is_safe_nav: false,
            } => match self.type_name_symbol(target)?.kind {
                SymbolKind::Enum { id, .. } => (id, member.clone()),
                _ => return None,
            },
            ExprKind::Ident(name)
                if self.variant_owners.contains_key(name) && !self.env.resolves_to_local(name) =>
            {
                match &self.env.lookup(name)?.kind {
                    SymbolKind::Variable {
                        ty: Type::Enum { id, .. },
                        local: None,
                        ..
                    } => (id.clone(), name.clone()),
                    _ => return None,
                }
            }
            _ => return None,
        };
        if self.types.parameters(&id).is_empty() {
            return None;
        }
        let index = self.variant_index(&id, &member)?;
        let payload_free = self.types.enum_variants(&id)?[index].1.is_empty();
        payload_free.then_some((id, member))
    }

    /// Checks the payload-free variant `member` of the generic enum `id` against `expected`,
    /// which gives its type arguments, or reports `E4013`.
    pub(super) fn check_generic_unit_variant(
        &mut self,
        expr: &Expr,
        id: &NominalId,
        member: &str,
        expected: &Type,
    ) -> ExpressionId {
        let parameters = self.types.parameters(id).to_vec();
        let pattern = Type::Enum {
            id: id.clone(),
            arguments: parameter_types(&parameters),
        };
        let mut unknowns = Unknowns::new(parameters.len());
        unknowns.match_exact(&pattern, expected);
        let visible = match &expr.kind {
            ExprKind::MemberAccess { target, .. } => match self.type_name_symbol(target) {
                Some(sym) => self.check_visibility(&sym, target.span),
                None => true,
            },
            ExprKind::Ident(name) => self.resolve_ident(name, expr.span).is_some(),
            _ => true,
        };
        if !visible {
            return self.error_node(Vec::new(), expr.span);
        }
        if !(0..parameters.len()).all(|index| unknowns.is_exact(index)) {
            let name = format!("{}.{}", id.name, member);
            return self.uninferred_unit_variant(&name, expr.span);
        }
        let ty = pattern.substitute(&unknowns.partial());
        let node = self.variant_node(&ty, member, ty.clone(), expr.span);
        self.fit(expr, node, expected, Site::Value, false)
    }

    /// The node of variant `member` of the enum `enum_ty`, whose type `member_ty` is the enum for
    /// a payload-free variant (a construction with no fields) and the constructor's function type
    /// for a variant with a payload.
    pub(super) fn variant_node(
        &mut self,
        enum_ty: &Type,
        member: &str,
        member_ty: Type,
        span: Span,
    ) -> ExpressionId {
        // An entry of an enum class, named bare in its file (D9 of `data-enum-sealed`).
        if let Type::EnumClass(id) = peel_indirection(enum_ty) {
            let id = id.clone();
            return match self.variant_index(&id, member) {
                Some(index) => self.enum_entry_node(&id, index, member, span),
                None => self.error_node(Vec::new(), span),
            };
        }
        let Type::Enum { id: enum_id, .. } = peel_indirection(enum_ty).clone() else {
            return self.error_node(Vec::new(), span);
        };
        let index = self.variant_index(&enum_id, member);
        let Some(index) = index else {
            return self.error_node(Vec::new(), span);
        };
        let name = member.to_string();
        let kind = match &member_ty {
            Type::Error => return self.error_node(Vec::new(), span),
            Type::Fn { .. } => ExpressionKind::VariantConstructor {
                enum_id,
                index,
                name,
            },
            _ => ExpressionKind::Construct {
                kind: ConstructKind::Variant {
                    enum_id,
                    index,
                    name,
                },
                fields: Vec::new(),
                evaluation_order: Vec::new(),
            },
        };
        self.add(kind, member_ty, span)
    }

    /// Checks the construction of struct `id` with `args`, positional or named, building it with
    /// its fields in declaration order (D8 of `typed-tree`). A generic struct's type arguments
    /// are the written ones, or inferred like a call's from the expected type and the arguments
    /// (D8 of `generics`).
    pub(super) fn construct_struct(
        &mut self,
        id: NominalId,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        expected: Option<&Type>,
        span: Span,
    ) -> ExpressionId {
        let fields = self.struct_fields(&id).unwrap_or_default();
        let defaults = self.field_defaults.get(&id).cloned();
        // Every field a construction gives, or leaves out without a default, must be visible
        // (D2 of `field-visibility`, D3 of `struct-field-defaults`): the first hidden one is
        // reported. A hidden field with a default left out is made by its own file's generator.
        if let Some((index, visibility)) =
            self.first_hidden_constructed_field(&id, &fields, defaults.as_deref(), args)
        {
            let usage = match &defaults {
                None => HiddenFieldUse::Construction,
                Some(defaults) if defaults.get(index).is_some_and(Option::is_some) => {
                    HiddenFieldUse::ConstructionGivingDefaulted
                }
                Some(_) => HiddenFieldUse::ConstructionWithoutDefault,
            };
            let error = self.hidden_field_error(&id, index, visibility, usage, span);
            self.errors.push(error);
            let children = args
                .iter()
                .map(|arg| self.with_origin(Origin::Value, |c| c.abandoned_argument(&arg.value)))
                .collect();
            return self.error_node(children, span);
        }
        let type_parameters = self.types.parameters(&id).to_vec();
        let field_types: Vec<Type> = fields.iter().map(|(_, _, ty)| ty.clone()).collect();
        if type_parameters.is_empty() {
            self.reject_type_arguments(&format!("struct '{}'", id.name), type_arguments);
            let mapped = self.construct_struct_with(
                &id,
                &fields,
                defaults.as_deref(),
                args,
                span,
                &mut |c, index, value| {
                    // An overloaded call that chose the constructor left the node (D4 of
                    // `overloads`).
                    if c.is_finished(value) || c.is_preinferred(value) {
                        return Some(c.check_argument(
                            value,
                            &field_types[index],
                            Origin::Argument,
                        ));
                    }
                    Some(c.check_expr_at(value, &field_types[index], Origin::Argument))
                },
            );
            return self.build_construction(
                id,
                Vec::new(),
                &fields,
                defaults.as_deref(),
                mapped,
                span,
            );
        }
        let signature = GenericSignature {
            owner: format!("struct '{}'", id.name),
            type_parameters: type_parameters.clone(),
            params: field_types,
            ret: Type::Struct {
                id: id.clone(),
                arguments: parameter_types(&type_parameters),
            },
            receiver: None,
        };
        let mut state = self.start_generic_arguments(&signature, type_arguments, expected);
        let mapped = self.construct_struct_with(
            &id,
            &fields,
            defaults.as_deref(),
            args,
            span,
            &mut |c, index, value| c.generic_argument(&mut state, index, value),
        );
        let mapped = match mapped {
            Ok((mut values, order)) => {
                let (solution, fitted) = self.finish_generic_arguments(state, span);
                for (index, node) in fitted {
                    values[index] = Some(node);
                }
                (Ok((values, order)), solution)
            }
            Err(children) => (Err(children), Vec::new()),
        };
        self.build_construction(id, mapped.1, &fields, defaults.as_deref(), mapped.0, span)
    }

    /// The first field of struct `id` that a construction with `args` gives, or leaves out
    /// without a default, and that is hidden in this file, with its visibility (D3 of
    /// `struct-field-defaults`). Which fields `args` give is read from their names and
    /// positions alone, as [`Self::construct_struct_with`] binds them: positional arguments in
    /// field order, named ones by name, a trailing lambda to the last field.
    fn first_hidden_constructed_field(
        &self,
        id: &NominalId,
        fields: &[(String, bool, Type)],
        defaults: Option<&[Option<prism_ast::DefaultInputs>]>,
        args: &[CallArg],
    ) -> Option<(usize, Visibility)> {
        let Some(defaults) = defaults else {
            return self.first_hidden_field(id);
        };
        self.field_visibilities.get(id)?;
        let mut given = vec![false; fields.len()];
        let mut position = 0;
        for arg in args {
            let index = if arg.is_trailing_lambda {
                fields.len().checked_sub(1)
            } else if let Some(name) = &arg.name {
                fields.iter().position(|(field, _, _)| field == name)
            } else {
                position += 1;
                Some(position - 1)
            };
            if let Some(slot) = index.and_then(|index| given.get_mut(index)) {
                *slot = true;
            }
        }
        (0..fields.len()).find_map(|index| {
            let visibility = self.hidden_field(id, index)?;
            let has_default = defaults.get(index).is_some_and(Option::is_some);
            (given[index] || !has_default).then_some((index, visibility))
        })
    }

    /// The node of a construction of struct `id` with `type_arguments` whose fields were checked
    /// into `mapped`, or an error node keeping the checked fields. A field left out takes its
    /// default from `defaults` (D2 of `struct-field-defaults`).
    fn build_construction(
        &mut self,
        id: NominalId,
        type_arguments: Vec<Type>,
        fields: &[(String, bool, Type)],
        defaults: Option<&[Option<prism_ast::DefaultInputs>]>,
        mapped: Result<(Vec<Option<ExpressionId>>, Vec<usize>), CheckedArguments>,
        span: Span,
    ) -> ExpressionId {
        let (values, evaluation_order) = match mapped {
            Ok(mapped) => mapped,
            Err(CheckedArguments(checked)) => return self.error_node(checked, span),
        };
        let fields = fields
            .iter()
            .zip(values)
            .enumerate()
            .map(|(index, ((name, _, ty), value))| ConstructField {
                name: Some(name.clone()),
                ty: ty.clone(),
                value: match value {
                    Some(value) => Argument::Written(value),
                    None => Argument::Default(
                        defaults
                            .and_then(|defaults| defaults.get(index).copied().flatten())
                            .expect("every field without a default is given"),
                    ),
                },
            })
            .collect();
        let kind = ExpressionKind::Construct {
            kind: ConstructKind::Struct(id.clone()),
            fields,
            evaluation_order,
        };
        let ty = Type::Struct {
            id,
            arguments: type_arguments,
        };
        self.add(kind, ty, span)
    }

    /// Binds `args` to the fields of struct `id` as a call binds arguments to parameters, and
    /// checks each with `check`: positional arguments in field order, named ones by name, a
    /// trailing lambda to the last field. A field left out must have a default in `defaults`
    /// (D1 of `struct-field-defaults`); its value is `None`.
    fn construct_struct_with<'a>(
        &mut self,
        id: &NominalId,
        fields: &[(String, bool, Type)],
        defaults: Option<&[Option<prism_ast::DefaultInputs>]>,
        args: &'a [CallArg],
        span: Span,
        check: &mut ArgumentChecker<'a, '_>,
    ) -> Result<(Vec<Option<ExpressionId>>, Vec<usize>), CheckedArguments> {
        let has_default = |index: usize| {
            defaults.is_some_and(|defaults| defaults.get(index).is_some_and(Option::is_some))
        };
        let name = id.name.clone();
        let mut values: Vec<Option<ExpressionId>> = vec![None; fields.len()];
        let mut evaluation_order = Vec::new();
        let mut checked = Vec::new();
        let mut failed = false;
        let has_named = args.iter().any(|a| a.name.is_some());
        // A trailing lambda binds to the last field (as to a function's last parameter).
        let trailing_lambda_in_order = args
            .last()
            .is_none_or(|last| !last.is_trailing_lambda || args.len() == fields.len());
        // Fewer positional arguments than fields leave the trailing ones to their defaults,
        // which the binding below reports when one has none.
        let leaves_defaults = args.len() < fields.len() && defaults.is_some();
        if !has_named && trailing_lambda_in_order && !leaves_defaults {
            if args.len() != fields.len() {
                self.errors.push(TypeError::CallSignatureMismatch {
                    message: format!(
                        "struct '{}' expected {} arguments, found {}",
                        name,
                        fields.len(),
                        args.len()
                    ),
                    span,
                });
                return Err(CheckedArguments(Vec::new()));
            }
            for (index, arg) in args.iter().enumerate() {
                let value = check(self, index, &arg.value);
                values[index] = value;
                evaluation_order.push(index);
                checked.extend(value);
            }
        } else {
            let mut field_assigned = vec![false; fields.len()];
            let mut seen_fields = HashSet::new();
            let mut pos_idx = 0;

            for arg in args {
                if arg.is_trailing_lambda {
                    let Some(last) = fields.len().checked_sub(1) else {
                        self.errors.push(TypeError::CallSignatureMismatch {
                            message: format!(
                                "struct '{}' has no fields, so it cannot take a trailing lambda",
                                name
                            ),
                            span: arg.span,
                        });
                        failed = true;
                        continue;
                    };
                    if field_assigned[last] {
                        let given = if seen_fields.contains(&fields[last].0) {
                            "by name"
                        } else {
                            "a positional argument"
                        };
                        self.errors.push(TypeError::CallSignatureMismatch {
                            message: format!(
                                "the trailing lambda is passed to '{}', the last field of struct '{}', which is already given {}",
                                fields[last].0, name, given
                            ),
                            span: arg.span,
                        });
                        failed = true;
                        continue;
                    }
                    field_assigned[last] = true;
                    let value = check(self, last, &arg.value);
                    values[last] = value;
                    evaluation_order.push(last);
                    checked.extend(value);
                } else if let Some(arg_name) = &arg.name {
                    if !seen_fields.insert(arg_name.clone()) {
                        self.errors.push(TypeError::CallSignatureMismatch {
                            message: format!(
                                "duplicate field '{}' provided in struct '{}' instantiation",
                                arg_name, name
                            ),
                            span: arg.span,
                        });
                        failed = true;
                        continue;
                    }
                    if let Some(idx) = fields.iter().position(|(n, _, _)| n == arg_name) {
                        if field_assigned[idx] {
                            self.errors.push(TypeError::CallSignatureMismatch {
                                message: format!(
                                    "field '{}' of struct '{}' is already given a positional argument",
                                    arg_name, name
                                ),
                                span: arg.span,
                            });
                            failed = true;
                        }
                        field_assigned[idx] = true;
                        let value = check(self, idx, &arg.value);
                        values[idx] = value;
                        evaluation_order.push(idx);
                        checked.extend(value);
                    } else {
                        self.errors.push(TypeError::UnknownField {
                            target_type: Type::plain_struct(id.clone()),
                            field_name: arg_name.clone(),
                            span: arg.span,
                            help: None,
                            import_suggestions: Vec::new(),
                        });
                        failed = true;
                    }
                } else if pos_idx < fields.len() {
                    if field_assigned[pos_idx] {
                        self.errors.push(TypeError::CallSignatureMismatch {
                            message: format!(
                                "positional argument assigns field '{}' of struct '{}', which is already given by name",
                                fields[pos_idx].0, name
                            ),
                            span: arg.span,
                        });
                        failed = true;
                    }
                    field_assigned[pos_idx] = true;
                    let value = check(self, pos_idx, &arg.value);
                    values[pos_idx] = value;
                    evaluation_order.push(pos_idx);
                    checked.extend(value);
                    pos_idx += 1;
                } else {
                    self.errors.push(TypeError::CallSignatureMismatch {
                        message: format!(
                            "struct '{}' expected at most {} arguments, found more",
                            name,
                            fields.len()
                        ),
                        span: arg.span,
                    });
                    failed = true;
                }
            }

            for (idx, (f_name, _, _)) in fields.iter().enumerate() {
                if !field_assigned[idx] && !has_default(idx) {
                    self.errors.push(TypeError::CallSignatureMismatch {
                        message: format!(
                            "missing required field '{}' in struct '{}' instantiation",
                            f_name, name
                        ),
                        span,
                    });
                    failed = true;
                }
            }
        }

        if failed {
            return Err(CheckedArguments(checked));
        }
        Ok((values, evaluation_order))
    }

    /// Whether the struct behind `ty` (looking through borrows, `Heap<T>` and `?`) declares a
    /// field named `name`. The built-in `length` of a `String` counts as a field (D6 of
    /// `runtime-strings-and-drops`).
    pub(super) fn has_field(&self, ty: &Type, name: &str) -> bool {
        let mut ty = ty;
        loop {
            match ty {
                Type::Reference { inner, .. }
                | Type::Heap(inner)
                | Type::Rc(inner)
                | Type::Nullable(inner) => ty = inner,
                // By the type table's index of member names, so that a lookup does not cost
                // the struct's fields.
                // Only a field visible in this file counts (D5 of `field-visibility`).
                Type::Struct { id, .. } => return self.visible_field_index(id, name).is_some(),
                // A property of a class reads like a field, stored or computed (D11 of
                // `classes`).
                // `name` and `ordinal` of an enum class (D9 of `data-enum-sealed`).
                Type::EnumClass(_) => return Self::enum_class_property_type(name).is_some(),
                Type::Class { id, .. } | Type::Interface { id, .. } => {
                    return self.class_property(id, name).is_some()
                        || self
                            .inherited_owner(id, name)
                            .is_some_and(|owner| self.class_property(&owner, name).is_some())
                }
                // Member properties read like fields: `length` of a `String`, `size` and
                // `indices` of a list (D7 of `standard-library`, D3 of `core-library-in-prism`).
                _ if is_built_in_type(ty) => return self.has_member_property(ty, name),
                _ => return false,
            }
        }
    }

    /// A call of the built-in string member `builtin` (`length` or `get`) on the string `base`,
    /// with a shared receiver borrow of it and then `arguments` (D5 and D6 of
    /// `runtime-strings-and-drops`). A string that is not a place is borrowed in a temporary.
    /// The built-in of the member property `member` of the built-in type `receiver`, which
    /// [`Self::member_type`] found.
    fn member_property_builtin(&self, receiver: &Type, member: &str) -> BuiltinFunction {
        self.member(receiver, member)
            .and_then(|member| member.builtin)
            .expect("a built-in member property")
    }

    pub(super) fn builtin_member_call(
        &mut self,
        builtin: BuiltinFunction,
        base: ExpressionId,
        arguments: Vec<ExpressionId>,
        span: Span,
    ) -> ExpressionId {
        let result = match builtin {
            BuiltinFunction::StringCharacter => Type::Char,
            BuiltinFunction::EnumName => Type::String,
            _ => Type::Int,
        };
        self.builtin_member_call_typed(builtin, base, arguments, result, span)
    }

    /// [`Self::builtin_member_call`] of a built-in whose result is of type `result`.
    pub(super) fn builtin_member_call_typed(
        &mut self,
        builtin: BuiltinFunction,
        base: ExpressionId,
        arguments: Vec<ExpressionId>,
        result: Type,
        span: Span,
    ) -> ExpressionId {
        let borrow = self.borrow(false, BorrowOrigin::Receiver, base);
        let mut parameters = vec![(Some(THIS.to_string()), self.ty(borrow))];
        let mut written = vec![Argument::Written(borrow)];
        for argument in arguments {
            parameters.push((None, self.ty(argument)));
            written.push(Argument::Written(argument));
        }
        let call = Call {
            callee: Callee::Builtin(builtin),
            evaluation_order: (0..written.len()).collect(),
            parameter_kinds: vec![ParameterKind::Plain; parameters.len()],
            arguments: written,
            parameters,
            type_arguments: Vec::new(),
            has_receiver: true,
            has_context: false,
            is_compose: false,
            operator: None,
            keeps: Vec::new(),
        };
        self.add(ExpressionKind::Call(call), result, span)
    }

    /// A call of the list member `builtin` (`size` or `indices`) on the list `base` of elements
    /// of type `element`, with a shared receiver borrow of it (D6 of `collections`). A list that
    /// is not a place is borrowed in a temporary.
    fn list_member_read(
        &mut self,
        builtin: BuiltinFunction,
        element: Type,
        base: ExpressionId,
        span: Span,
    ) -> ExpressionId {
        let result = builtin
            .list_member_signature()
            .expect("a list member")
            .result;
        let borrow = self.borrow(false, BorrowOrigin::Receiver, base);
        let call = Call {
            callee: Callee::Builtin(builtin),
            arguments: vec![Argument::Written(borrow)],
            parameters: builtin.list_member_parameters().expect("a list member"),
            parameter_kinds: vec![ParameterKind::Plain],
            type_arguments: vec![element],
            evaluation_order: vec![0],
            has_receiver: true,
            has_context: false,
            is_compose: false,
            operator: None,
            keeps: Vec::new(),
        };
        self.add(ExpressionKind::Call(call), result, span)
    }

    pub(super) fn infer_member_access(
        &mut self,
        target: &Expr,
        member: &str,
        is_safe_nav: bool,
        span: Span,
    ) -> ExpressionId {
        if let Some((node, _)) = self.type_name_member(target, member, span) {
            return node;
        }
        // `super.name` reads what the class inherits (D5 of `interfaces-and-inheritance`).
        if let ExprKind::Super { qualifier } = &target.kind {
            let Some(class) = self.super_class(target.span) else {
                return self.error_node(Vec::new(), span);
            };
            let Some(owner) = self.super_target(&class, qualifier.as_ref(), member, span) else {
                return self.error_node(Vec::new(), span);
            };
            let owner = self.super_implementer(&owner, member);
            let Some(receiver) = self.super_receiver(&owner, target.span) else {
                return self.error_node(Vec::new(), span);
            };
            self.builder.super_receivers.insert(receiver);
            return self.build_member_access(receiver, member, false, span).0;
        }
        // The target of `?.` is tested against `null`: its place is read at its declared type,
        // as the operand of `== null` is (D15 and D29 of `smart-casts`).
        let target_id = if is_safe_nav {
            self.infer_declared_read(target)
        } else {
            self.infer_read(target)
        };
        // A member of another type known of a narrowed path (D10 of
        // `class-constructors-and-overloads`).
        let target_ty = match self.read_as_type_with_member(target_id, member) {
            Some(retyped) => retyped,
            None => self.ty(target_id),
        };
        if !self.has_member(&target_ty, member) && self.extension_named(&target_ty, member) {
            // An extension is not a value: only a call reaches it.
            self.errors.push(TypeError::UnknownField {
                target_type: peel_indirection(&target_ty).clone(),
                field_name: member.to_string(),
                span,
                help: Some(format!(
                    "'{}' is an extension function, not a field: call it with '{}{}{}()'",
                    member,
                    target,
                    if is_safe_nav { "?." } else { "." },
                    member
                )),
                import_suggestions: Vec::new(),
            });
            return self.error_node(vec![target_id], span);
        }
        self.build_member_access(target_id, member, is_safe_nav, span)
            .0
    }

    // Also ownership: each reference, box and share layer is an explicit dereference.
    /// Builds `member` accessed on the node `target`, reporting unknown members like
    /// [`Self::member_type`]: a field of the struct reached through every `&`, `&mut` and
    /// `Heap<T>` layer, each an explicit dereference, or a variant of the enum reached; inside a
    /// chain for `?.` on a nullable, which joins a chain `target` is (D5 and D7 of
    /// `typed-tree`). Returns the node and, for a field, whether it is declared `var`.
    pub(super) fn build_member_access(
        &mut self,
        target: ExpressionId,
        member: &str,
        is_safe_nav: bool,
        span: Span,
    ) -> (ExpressionId, Option<bool>) {
        // A member of a type parameter's bound is read on the value as its bound (D6 of
        // `generic-classes`).
        if let Some(bound) = self.bound_receiver(target) {
            return self.build_member_access(bound, member, is_safe_nav, span);
        }
        // A property the type inherits is read through the supertype that declares it (D6 of
        // `interfaces-and-inheritance`).
        if let Some(upcast) = self.receiver_for_inherited(target, member) {
            return self.build_member_access(upcast, member, is_safe_nav, span);
        }
        // A property with a getter is a call of it, never a place (D6 of
        // `core-library-in-prism`).
        if let Some(read) = self.extension_property_read(target, member, is_safe_nav, span) {
            return (read, Some(false));
        }
        let target_ty = self.ty(target);
        let (member_ty, is_var) = self.member_type(&target_ty, member, is_safe_nav, span);
        if member_ty == Type::Error {
            return (self.error_node(vec![target], span), is_var);
        }
        // The navigation `member_type` made: through the references to a nullable for `?.`.
        let navigated = match peel_references(&target_ty) {
            nullable @ Type::Nullable(_) if is_safe_nav => nullable,
            _ => &target_ty,
        };
        let (base_ty, through_nullable) = match navigated {
            Type::Nullable(inner) => (inner.as_ref(), true),
            other => (other, false),
        };
        let reached = peel_indirection(base_ty).clone();
        if let (Type::Enum { .. }, Type::Fn { .. }) = (&reached, &member_ty) {
            // A payload variant read through a value is its constructor; the value is
            // evaluated and discarded.
            let variant = self.variant_node(&reached, member, member_ty, span);
            return (self.discard_then(target, variant), is_var);
        }
        let (joined, base) = if through_nullable {
            self.open_chain(target)
        } else {
            (None, target)
        };
        let base = self.peel_indirection_nodes(base);
        let body = match &reached {
            // A stored property of an object (D11 and D13 of `classes`); one of a type
            // parameter is read out of its word (D3 of `generic-classes`).
            Type::Class { id, .. } => {
                let arguments = self.member_arguments(&reached, id);
                let place = self.property_place(base, id, member, span, false);
                let declared = self
                    .class_property(id, member)
                    .and_then(|property| property.ty.clone());
                match (arguments, declared) {
                    (Some(arguments), Some(declared))
                        if super::generic_members::is_word_position(&declared) =>
                    {
                        self.read_word(
                            place,
                            &declared.substitute_projected(&arguments, true),
                            true,
                            span,
                        )
                    }
                    _ => place,
                }
            }
            Type::Struct { id, arguments } => {
                let index = self
                    .types
                    .field_index(id, member)
                    .expect("member_type found the field");
                let field_ty = self
                    .types
                    .instantiated_field(id, arguments, index)
                    .expect("member_type found the field");
                let base = self.as_place(base);
                let kind = ExpressionKind::Field {
                    base,
                    index,
                    name: member.to_string(),
                };
                self.add(kind, field_ty, span)
            }
            // A built-in member property: `length` of a `String`, `size` of a list (D7 of
            // `standard-library`).
            // `code` of a `Char` (D8 of `numeric-tower`), `size` of an array (D3 of
            // `kotlin-collections`).
            Type::String | Type::Char | Type::WordArray | Type::IntArray => {
                let builtin = self.member_property_builtin(&reached, member);
                self.builtin_member_call(builtin, base, Vec::new(), span)
            }
            Type::List(element) => {
                let builtin = self.member_property_builtin(&reached, member);
                self.list_member_read(builtin, (**element).clone(), base, span)
            }
            // `name` and `ordinal` of an enum class's value (D9 of `data-enum-sealed`).
            Type::EnumClass(_) => {
                let builtin = Self::enum_class_property_builtin(member);
                self.builtin_member_call(builtin, base, Vec::new(), span)
            }
            _ => {
                let variant = self.variant_node(&reached, member, reached.clone(), span);
                self.discard_then(base, variant)
            }
        };
        let node = if through_nullable {
            self.close_chain(joined, body, SafeNavigationOrigin::Written, span)
        } else {
            body
        };
        (node, is_var)
    }

    /// Whether the struct or enum behind `ty` has a field or variant named `name`.
    fn has_member(&self, ty: &Type, name: &str) -> bool {
        if self.has_field(ty, name) {
            return true;
        }
        let mut ty = ty;
        while let Type::Reference { inner, .. }
        | Type::Heap(inner)
        | Type::Rc(inner)
        | Type::Nullable(inner) = ty
        {
            ty = inner;
        }
        match ty {
            Type::Enum { id, .. } => self.variant_index(id, name).is_some(),
            Type::EnumClass(_) => Self::enum_class_property_type(name).is_some(),
            _ => false,
        }
    }

    /// Types `member` accessed on a value of type `target_ty`, reporting unknown members.
    ///
    /// Returns the member's type and, when the member is a struct field, whether that field is
    /// declared `var`.
    fn member_type(
        &mut self,
        target_ty: &Type,
        member: &str,
        is_safe_nav: bool,
        span: Span,
    ) -> (Type, Option<bool>) {
        if target_ty == &Type::Error {
            return (Type::Error, None);
        }
        // Safe navigation reads through references to a nullable, as through `(&T)?` (D8 of
        // `reference-access`).
        let target_ty = match peel_references(target_ty) {
            nullable @ Type::Nullable(_) if is_safe_nav => nullable,
            _ => target_ty,
        };

        let (base_ty, is_nullable) = match target_ty {
            Type::Nullable(inner) => {
                if is_safe_nav {
                    (inner.as_ref(), true)
                } else {
                    self.errors.push(TypeError::UnknownField {
                        target_type: target_ty.clone(),
                        field_name: member.to_string(),
                        span,
                        help: None,
                        import_suggestions: Vec::new(),
                    });
                    return (Type::Error, None);
                }
            }
            other => (other, false),
        };
        let wrap = |ty: Type| if is_nullable { ty.nullable() } else { ty };

        let peeled_ty = peel_indirection(base_ty).clone();
        if self.reject_unimported_members(&peeled_ty, span) {
            return (Type::Error, None);
        }
        match &peeled_ty {
            // `name` and `ordinal` of an enum class's value (D9 of `data-enum-sealed`).
            Type::EnumClass(_) => match Self::enum_class_property_type(member) {
                Some(ty) => (wrap(ty), Some(false)),
                None => {
                    self.errors.push(TypeError::UnknownField {
                        target_type: peeled_ty.clone(),
                        field_name: member.to_string(),
                        span,
                        help: None,
                        import_suggestions: Vec::new(),
                    });
                    (Type::Error, None)
                }
            },
            // A property of a class: its declared type, inferred first when its declaration
            // leaves it to its initializer (D11 and D14 of `classes`).
            Type::Class { id, .. } => {
                self.ensure_property_inferred(id, member, span);
                let property = self
                    .class_property(id, member)
                    .map(|property| (property.ty.clone(), property.is_var));
                match property {
                    Some((Some(ty), is_var)) => (wrap(ty), Some(is_var)),
                    // A type that could not be inferred was reported where it was needed.
                    Some((None, is_var)) => {
                        if !self.classes.get(id).is_some_and(|info| info.own) {
                            self.report_unwritten_member(id, member, span);
                        }
                        (Type::Error, Some(is_var))
                    }
                    None => {
                        match self.hidden_class_member(id, member) {
                            Some(visibility) => {
                                let error = self.hidden_member_error(id, member, visibility, span);
                                self.errors.push(error);
                            }
                            None => match self.unimported_ancestor_with(id, member) {
                                // Inherited from a supertype whose module is not imported.
                                Some(ancestor) => {
                                    self.errors.push(TypeError::MemberOfUnimportedType {
                                        type_name: ancestor.name.clone(),
                                        module: ancestor.module.clone(),
                                        span,
                                    })
                                }
                                None => self.errors.push(TypeError::UnknownField {
                                    target_type: peeled_ty.clone(),
                                    field_name: member.to_string(),
                                    span,
                                    help: None,
                                    import_suggestions: Vec::new(),
                                }),
                            },
                        }
                        (Type::Error, None)
                    }
                }
            }
            Type::Struct { id, arguments } if self.members_visible(id) => {
                // Fields have their declared types with the type arguments substituted.
                let field = self.visible_field_index(id, member).and_then(|index| {
                    let is_var = self.types.struct_fields(id)?[index].1;
                    Some((is_var, self.types.instantiated_field(id, arguments, index)?))
                });
                if let Some((is_var, f_ty)) = field {
                    (wrap(f_ty), Some(is_var))
                } else if let Some((id, index, visibility)) =
                    self.hidden_field_named(&peeled_ty, member)
                {
                    // A hidden field is not "no field" (D3 of `field-visibility`).
                    let error = self.hidden_field_error(
                        &id,
                        index,
                        visibility,
                        HiddenFieldUse::Access,
                        span,
                    );
                    self.errors.push(error);
                    (Type::Error, None)
                } else {
                    self.errors.push(TypeError::UnknownField {
                        target_type: peeled_ty.clone(),
                        field_name: member.to_string(),
                        span,
                        help: None,
                        import_suggestions: Vec::new(),
                    });
                    (Type::Error, None)
                }
            }
            Type::Enum { id, arguments } if self.members_visible(id) => {
                // Through the enum's name (`Option.Some`), the enum is applied to its own
                // parameters, which the use solves (D8 of `generics`).
                let arguments = if arguments.is_empty() {
                    parameter_types(self.types.parameters(id))
                } else {
                    arguments.clone()
                };
                let variant = self
                    .types
                    .variant_index(id, member)
                    .and_then(|index| self.types.instantiated_variant(id, &arguments, index));
                if let Some(payloads) = &variant {
                    let enum_ty = Type::Enum {
                        id: id.clone(),
                        arguments,
                    };
                    if payloads.is_empty() {
                        (wrap(enum_ty), None)
                    } else {
                        let ctor = Type::function(false, payloads.clone(), enum_ty);
                        (ctor, None)
                    }
                } else {
                    self.errors.push(TypeError::UnknownField {
                        target_type: peeled_ty.clone(),
                        field_name: member.to_string(),
                        span,
                        help: None,
                        import_suggestions: Vec::new(),
                    });
                    (Type::Error, None)
                }
            }
            // A built-in member property, which cannot be assigned: `length` of a `String`,
            // `size` of a list (D7 of `standard-library`).
            _ if self
                .member(&peeled_ty, member)
                .is_some_and(|m| m.property && m.builtin.is_some()) =>
            {
                let property_ty = match &self
                    .member(&peeled_ty, member)
                    .expect("a member")
                    .symbol
                    .ty()
                {
                    Type::Fn { ret, .. } => (**ret).clone(),
                    other => other.clone(),
                };
                (wrap(property_ty), Some(false))
            }
            Type::Interface { id, .. } if self.unimported_ancestor_with(id, member).is_some() => {
                let ancestor = self
                    .unimported_ancestor_with(id, member)
                    .expect("tested by the guard");
                self.errors.push(TypeError::MemberOfUnimportedType {
                    type_name: ancestor.name,
                    module: ancestor.module,
                    span,
                });
                (Type::Error, None)
            }
            other => {
                let help = matches!(other, Type::Parameter(_)).then(|| {
                    format!(
                        "'{}' is a type parameter, which has no members until traits exist",
                        other
                    )
                });
                self.errors.push(TypeError::UnknownField {
                    target_type: other.clone(),
                    field_name: member.to_string(),
                    span,
                    help,
                    import_suggestions: Vec::new(),
                });
                (Type::Error, None)
            }
        }
    }
}
