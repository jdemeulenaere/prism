//! Property delegation (`val`/`var x by e`, D2 and D3 of `property-delegation`).
//!
//! A delegated local evaluates its delegate expression once into a hidden `val` local and resolves
//! `operator fun getValue(thisRef, property)` (and `operator fun setValue(thisRef, property, value)`
//! for `var`) once at `by`, checking class/interface members before file extensions before imported
//! extensions. Every read lowers to a call to the resolved `getValue` passing a static
//! `KProperty<*>` descriptor, and every write (including compound assignments and `++`/`--`) lowers
//! to `setValue`. Because reads and writes refer directly to the hidden `val` delegate local,
//! lambdas capture the delegate by value/share with no mutable cell and no `E4028`, and delegated
//! locals are never smart cast.

use super::bodies::InferenceKey;
use super::extensions::{Extension, ReceiverKey};
use super::method_calls::{FoundExtension, MethodCall};
use super::ownership::{peel_indirection, peel_references, Coercion, Layer, Site};
use super::TypeChecker;
use crate::error::TypeError;
use crate::inference::Unknowns;
use crate::scope::{Mutability, Symbol, SymbolKind};
use crate::types::{NominalId, Type, TypeRelations};
use prism_ast::decl::ReceiverMode;
use prism_ast::expr::{BinaryOp, CallArg, Expr, ExprKind, Literal};
use prism_ast::Span;
use prism_typed_tree::{
    ExpressionId, ExpressionKind, Local, LocalId, LocalKind, ParameterKind, StatementId,
    StatementKind as TreeStatementKind,
};

/// Which delegation operator is being resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DelegateOpKind {
    GetValue,
    SetValue,
}

impl DelegateOpKind {
    pub(super) fn name(self) -> &'static str {
        match self {
            DelegateOpKind::GetValue => "getValue",
            DelegateOpKind::SetValue => "setValue",
        }
    }

    fn arity(self) -> usize {
        match self {
            DelegateOpKind::GetValue => 2,
            DelegateOpKind::SetValue => 3,
        }
    }
}

/// A resolved `getValue` or `setValue` operator, chosen once at `by` (D2 of
/// `property-delegation`).
#[derive(Debug, Clone)]
pub(crate) struct ResolvedDelegateOperator {
    pub(crate) extension: Box<Extension>,
    pub(crate) own: bool,
    /// The type the operator was found on (e.g. `State<Int>` when delegating to
    /// `MutableState<Int>`).
    pub(crate) reached: Type,
    /// Indirection layers peeled from the delegate type to reach `reached` (empty when
    /// `needs_upcast` is true).
    pub(crate) layers: Vec<Layer>,
    /// Whether the delegate receiver must be upcast to `reached` (an inherited member or an
    /// extension on a supertype such as `State<T>.getValue` on `MutableState<Int>`).
    pub(crate) needs_upcast: bool,
    /// Instantiated parameter types `(thisRef, property[, value])`.
    pub(crate) param_types: Vec<Type>,
    /// Instantiated return type of the operator.
    pub(crate) return_type: Type,
}

/// A delegated local binding (`val`/`var name[: T] by expr`) recorded on the active
/// [`crate::builder::BodyBuilder`].
#[derive(Debug, Clone)]
pub(crate) struct DelegatedLocal {
    pub(crate) name: String,
    pub(crate) property_id: u32,
    pub(crate) delegate_local: LocalId,
    pub(crate) delegate_ty: Type,
    pub(crate) property_ty: Type,
    pub(crate) is_var: bool,
    pub(crate) getter: Option<ResolvedDelegateOperator>,
    pub(crate) setter: Option<ResolvedDelegateOperator>,
}

/// A raw candidate operator discovered on the delegate type before argument/type-parameter
/// checking.
struct RawCandidate {
    level: u8,
    module: String,
    extension: Extension,
    own: bool,
    reached: Type,
    layers: Vec<Layer>,
    needs_upcast: bool,
    member_owner: Option<NominalId>,
}

/// Why a candidate failed to fit the delegation site, kept for clear diagnostics when no
/// candidate succeeds.
enum CandidateReject {
    ReturnMismatch { found: Type, expected: Type },
    SignatureMismatch,
    Visibility,
}

struct EvaluatedCandidate {
    level: u8,
    module: String,
    is_member: bool,
    resolved: ResolvedDelegateOperator,
}

impl TypeChecker {
    /// Allocates the next per-file static `KProperty` id (D4 of `property-delegation`).
    pub(super) fn alloc_property_id(&mut self) -> u32 {
        let id = self.next_property_id;
        self.next_property_id += 1;
        id
    }

    /// Typechecks a delegated local declaration `val`/`var name[: ty] by initializer` (D2 and D3
    /// of `property-delegation`).
    pub(super) fn check_delegated_local(
        &mut self,
        is_var: bool,
        name: &str,
        ty: Option<&prism_ast::Type>,
        initializer: &Expr,
        by_span: Span,
        span: Span,
    ) -> StatementId {
        let written_ty = ty.map(|annotation| self.lower_type(annotation));
        let delegate_expr = self.with_consuming(true, |c| c.infer_expr(initializer));
        let delegate_ty = self.ty(delegate_expr);

        let property_id = self.alloc_property_id();
        let delegate_local = self.builder.add_local(Local {
            name: format!("$delegate_{}", name),
            ty: delegate_ty.clone(),
            mutable: false,
            is_cell: false,
            kind: LocalKind::Let,
            parameter_kind: ParameterKind::Plain,
            is_inline_parameter: false,
            span,
        });

        let this_ref_ty = Type::Nothing.nullable();
        let (getter, property_ty) = if delegate_ty == Type::Error {
            (None, written_ty.clone().unwrap_or(Type::Error))
        } else {
            match self.resolve_delegate_operator(
                DelegateOpKind::GetValue,
                name,
                &delegate_ty,
                &this_ref_ty,
                None,
                written_ty.as_ref(),
                by_span,
            ) {
                Some(resolved) => {
                    let prop_ty = written_ty
                        .clone()
                        .unwrap_or_else(|| resolved.return_type.clone());
                    (Some(resolved), prop_ty)
                }
                None => (None, written_ty.clone().unwrap_or(Type::Error)),
            }
        };

        let setter = if is_var && delegate_ty != Type::Error && property_ty != Type::Error {
            self.resolve_delegate_operator(
                DelegateOpKind::SetValue,
                name,
                &delegate_ty,
                &this_ref_ty,
                Some(&property_ty),
                None,
                by_span,
            )
        } else {
            None
        };

        let delegated_index = self.builder.delegated_locals.len() as u32;
        self.builder.delegated_locals.push(DelegatedLocal {
            name: name.to_string(),
            property_id,
            delegate_local,
            delegate_ty,
            property_ty: property_ty.clone(),
            is_var,
            getter,
            setter,
        });

        let mutability = if is_var {
            Mutability::Var
        } else {
            Mutability::Val
        };
        let sym = Symbol::delegated_local(name, property_ty, mutability, delegated_index, span);
        self.define_local(sym);

        self.builder.add_statement(
            TreeStatementKind::Let {
                local: delegate_local,
                initializer: delegate_expr,
            },
            span,
        )
    }

    /// Resolves `getValue` or `setValue` once at `by_span` for a delegated local or class
    /// property (D2 of `property-delegation`), reporting `E4002` at `by_span` on any miss.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_delegate_operator(
        &mut self,
        op_kind: DelegateOpKind,
        property_name: &str,
        delegate_ty: &Type,
        this_ref_ty: &Type,
        value_ty: Option<&Type>,
        expected_return: Option<&Type>,
        by_span: Span,
    ) -> Option<ResolvedDelegateOperator> {
        let op_name = op_kind.name();
        if *delegate_ty == Type::Error {
            return None;
        }
        let peeled_ref = peel_references(delegate_ty);
        if let Type::Nullable(payload) = peeled_ref {
            let sig = self.expected_delegate_signature(
                op_kind,
                payload,
                this_ref_ty,
                value_ty,
                expected_return,
            );
            self.errors.push(TypeError::MissingOperatorFunction {
                message: format!(
                    "cannot delegate '{}' to nullable type '{}': unwrap the delegate before 'by'",
                    property_name, delegate_ty
                ),
                receiver: payload.as_ref().clone(),
                function: op_name.to_string(),
                help: Some(format!("unwrap the nullable delegate or declare '{}'", sig)),
                span: by_span,
                import_suggestions: Vec::new(),
            });
            return None;
        }

        let (raw_candidates, saw_unmarked) =
            self.collect_delegate_candidates(delegate_ty, op_name, by_span);

        let mut fitting: Vec<EvaluatedCandidate> = Vec::new();
        let mut return_mismatch: Option<(Type, Type)> = None;
        let mut saw_signature_mismatch = false;
        let mut visibility_error_candidate: Option<RawCandidate> = None;

        for raw in raw_candidates {
            match self.evaluate_delegate_candidate(
                &raw,
                op_kind,
                this_ref_ty,
                value_ty,
                expected_return,
                by_span,
            ) {
                Ok(evaluated) => fitting.push(evaluated),
                Err(CandidateReject::ReturnMismatch { found, expected }) => {
                    if return_mismatch.is_none() {
                        return_mismatch = Some((found, expected));
                    }
                }
                Err(CandidateReject::SignatureMismatch) => {
                    saw_signature_mismatch = true;
                }
                Err(CandidateReject::Visibility) => {
                    if visibility_error_candidate.is_none() {
                        visibility_error_candidate = Some(raw);
                    }
                }
            }
        }

        if let Some(best_level) = fitting.iter().map(|c| c.level).min() {
            let mut at_level: Vec<EvaluatedCandidate> = fitting
                .into_iter()
                .filter(|c| c.level == best_level)
                .collect();
            if at_level.len() == 1 {
                let winner = at_level.pop().expect("single candidate");
                // If this is a member of a class whose defining file is not imported, report E4014.
                if winner.is_member
                    && self.reject_unimported_members(&winner.resolved.reached, by_span)
                {
                    return None;
                }
                return Some(winner.resolved);
            }
            // Check ambiguity across distinct imported modules.
            let first_module = at_level[0].module.clone();
            if !at_level[0].is_member && at_level.iter().any(|c| c.module != first_module) {
                let mut modules: Vec<String> = at_level.iter().map(|c| c.module.clone()).collect();
                modules.sort();
                modules.dedup();
                self.errors.push(TypeError::AmbiguousImport {
                    name: format!("{}.{}", at_level[0].resolved.reached, op_name),
                    modules,
                    span: by_span,
                });
                return None;
            }
            // Pick the most specific overload by parameter types (thisRef, then value).
            if let Some(index) = self.most_specific_delegate(&at_level) {
                let winner = at_level.swap_remove(index);
                if winner.is_member
                    && self.reject_unimported_members(&winner.resolved.reached, by_span)
                {
                    return None;
                }
                return Some(winner.resolved);
            }
            let sig = self.expected_delegate_signature(
                op_kind,
                peel_indirection(delegate_ty),
                this_ref_ty,
                value_ty,
                expected_return,
            );
            self.errors.push(TypeError::MissingOperatorFunction {
                message: format!(
                    "ambiguous '{}' operator for delegating '{}' to '{}'",
                    op_name, property_name, delegate_ty
                ),
                receiver: peel_indirection(delegate_ty).clone(),
                function: op_name.to_string(),
                help: Some(format!("expected a single match for '{}'", sig)),
                span: by_span,
                import_suggestions: Vec::new(),
            });
            return None;
        }

        // If the only matching candidate was inaccessible, report its visibility error (`E4007`).
        if let Some(raw) = visibility_error_candidate {
            self.check_visibility(&raw.extension.symbol, by_span);
            return None;
        }

        let receiver = peel_indirection(delegate_ty).clone();
        let sig = self.expected_delegate_signature(
            op_kind,
            &receiver,
            this_ref_ty,
            value_ty,
            expected_return,
        );
        if let Some((found, expected)) = return_mismatch {
            self.errors.push(TypeError::MissingOperatorFunction {
                message: format!(
                    "cannot delegate '{}' to '{}': '{}' returns '{}', which is not compatible with declared type '{}'",
                    property_name, delegate_ty, op_name, found, expected
                ),
                receiver,
                function: op_name.to_string(),
                help: Some(format!(
                    "change the declared type of '{}' to '{}', or provide '{}'",
                    property_name, found, sig
                )),
                span: by_span,
                import_suggestions: Vec::new(),
            });
            return None;
        }
        if saw_unmarked && !saw_signature_mismatch {
            self.errors.push(TypeError::MissingOperatorFunction {
                message: format!(
                    "cannot delegate '{}' to '{}': '{}' is not declared 'operator'",
                    property_name, delegate_ty, op_name
                ),
                receiver,
                function: op_name.to_string(),
                help: Some(format!(
                    "mark '{}' with 'operator', as in '{}'",
                    op_name, sig
                )),
                span: by_span,
                import_suggestions: Vec::new(),
            });
            return None;
        }
        let message = if saw_signature_mismatch {
            format!(
                "cannot delegate '{}' to '{}': no matching 'operator fun {}' for '{}'",
                property_name, delegate_ty, op_name, sig
            )
        } else {
            format!(
                "cannot delegate '{}' to '{}': no 'operator fun {}' found",
                property_name, delegate_ty, op_name
            )
        };
        let help = match self.unimported_module_help(&receiver) {
            Some(import) => format!(
                "{} if it declares '{}', or declare '{}'",
                import, op_name, sig
            ),
            None => format!("declare '{}'", sig),
        };
        self.errors.push(TypeError::MissingOperatorFunction {
            message,
            receiver,
            function: op_name.to_string(),
            help: Some(help),
            span: by_span,
            import_suggestions: Vec::new(),
        });
        None
    }

    /// Formats the expected `operator fun getValue/setValue` signature for diagnostics.
    fn expected_delegate_signature(
        &self,
        op_kind: DelegateOpKind,
        receiver: &Type,
        this_ref_ty: &Type,
        value_ty: Option<&Type>,
        expected_return: Option<&Type>,
    ) -> String {
        let this_ref_hint = match this_ref_ty {
            Type::Nullable(inner) if **inner == Type::Nothing => "Any?".to_string(),
            other => other.to_string(),
        };
        match op_kind {
            DelegateOpKind::GetValue => {
                let ret = expected_return
                    .filter(|ty| **ty != Type::Error)
                    .map_or_else(|| "T".to_string(), |ty| ty.to_string());
                format!(
                    "operator fun {}.getValue(thisRef: {}, property: KProperty<*>): {}",
                    receiver, this_ref_hint, ret
                )
            }
            DelegateOpKind::SetValue => {
                let val = value_ty
                    .filter(|ty| **ty != Type::Error)
                    .map_or_else(|| "T".to_string(), |ty| ty.to_string());
                format!(
                    "operator fun {}.setValue(thisRef: {}, property: KProperty<*>, value: {})",
                    receiver, this_ref_hint, val
                )
            }
        }
    }

    /// Collects operator candidates for `op_name` on `delegate_ty` across indirection layers,
    /// ordered by priority: class/interface members (level 0), file extensions (level 1),
    /// imported extensions (level 2), ancestor extensions (levels 3–4).
    fn collect_delegate_candidates(
        &mut self,
        delegate_ty: &Type,
        op_name: &str,
        span: Span,
    ) -> (Vec<RawCandidate>, bool) {
        let mut out = Vec::new();
        let mut saw_unmarked = false;
        let mut layers = Vec::new();
        let mut current = delegate_ty.clone();

        loop {
            let mut found_at_layer = false;

            // Level 0: Class or interface member functions (including inherited members).
            if let Type::Class { id, .. } | Type::Interface { id, .. } = &current {
                let id = id.clone();
                let visible = self.visible_member_functions(&id, op_name);
                for (owner, key) in visible {
                    // Refine own member return type if unannotated.
                    if self.classes.get(&owner).is_some_and(|info| info.own) {
                        if let Some(member_fn) = self.member_function_with_key(&owner, &key) {
                            if !member_fn.written {
                                let inf_key = InferenceKey::Extension {
                                    receiver: ReceiverKey::Nominal(owner.clone()),
                                    name: op_name.to_string(),
                                    context: None,
                                    at: member_fn.span.start,
                                };
                                self.ensure_key_inferred(&inf_key, span);
                            }
                        }
                    }
                    let Some(member_fn) = self.member_function_with_key(&owner, &key).cloned()
                    else {
                        continue;
                    };
                    let is_op =
                        member_fn.extension.is_operator || self.overrides_operator(&owner, &key);
                    if !is_op {
                        saw_unmarked = true;
                        continue;
                    }
                    let (reached, needs_upcast) = if owner == id {
                        (current.clone(), false)
                    } else {
                        let owner_ty = self.object_type(&owner);
                        match self.owner_target(&current, &owner_ty) {
                            Some(target) => (target, true),
                            None => (current.clone(), false),
                        }
                    };
                    let cand_layers = if needs_upcast {
                        Vec::new()
                    } else {
                        layers.clone()
                    };
                    out.push(RawCandidate {
                        level: 0,
                        module: member_fn.extension.module.clone(),
                        extension: member_fn.extension,
                        own: false,
                        reached,
                        layers: cand_layers,
                        needs_upcast,
                        member_owner: Some(owner),
                    });
                    found_at_layer = true;
                }
            }

            // Levels 1 & 2: File extensions (1) and imported extensions (2) directly on `current`.
            let ext_key = (ReceiverKey::of(&current), op_name.to_string());
            let direct_exts: Vec<(u8, String, Extension, bool)> = self
                .extension_candidates(&ext_key)
                .into_iter()
                .map(|(level, module, ext, own)| (level, module.to_string(), ext.clone(), own))
                .collect();
            for (ext_level, module, ext, own) in direct_exts {
                if !self.receiver_matches(&ext, &current) {
                    continue;
                }
                if !ext.is_operator {
                    saw_unmarked = true;
                    continue;
                }
                let ext = if own {
                    let table_name = ext.table_name(op_name);
                    *self.inferred_own_extension(Box::new(ext), &current, &table_name, span)
                } else {
                    ext
                };
                out.push(RawCandidate {
                    level: 1 + ext_level,
                    module,
                    extension: ext,
                    own,
                    reached: current.clone(),
                    layers: layers.clone(),
                    needs_upcast: false,
                    member_owner: None,
                });
                found_at_layer = true;
            }

            // Levels 3 & 4: Extensions on supertypes (e.g. `State<T>.getValue` on `MutableState<Int>`).
            if let Type::Class { id, .. } | Type::Interface { id, .. } = &current {
                let ancestors: Vec<NominalId> = self.types.ancestors(id).to_vec();
                for ancestor in ancestors {
                    let arguments = if self.types.nominal_parameters(&ancestor).is_empty() {
                        Vec::new()
                    } else {
                        match self.arguments_toward(&current, &ancestor) {
                            Some(args) => args,
                            None => continue,
                        }
                    };
                    let ancestor_ty = match self.object_type(&ancestor) {
                        Type::Class { id, .. } => Type::Class { id, arguments },
                        Type::Interface { id, .. } => Type::Interface { id, arguments },
                        _ => continue,
                    };
                    let anc_key = (ReceiverKey::of(&ancestor_ty), op_name.to_string());
                    let anc_exts: Vec<(u8, String, Extension, bool)> = self
                        .extension_candidates(&anc_key)
                        .into_iter()
                        .map(|(level, module, ext, own)| {
                            (level, module.to_string(), ext.clone(), own)
                        })
                        .collect();
                    for (ext_level, module, ext, own) in anc_exts {
                        if !self.receiver_matches(&ext, &ancestor_ty) {
                            continue;
                        }
                        if !ext.is_operator {
                            saw_unmarked = true;
                            continue;
                        }
                        let ext = if own {
                            let table_name = ext.table_name(op_name);
                            *self.inferred_own_extension(
                                Box::new(ext),
                                &ancestor_ty,
                                &table_name,
                                span,
                            )
                        } else {
                            ext
                        };
                        out.push(RawCandidate {
                            level: 3 + ext_level,
                            module,
                            extension: ext,
                            own,
                            reached: ancestor_ty.clone(),
                            layers: Vec::new(),
                            needs_upcast: true,
                            member_owner: None,
                        });
                        found_at_layer = true;
                    }
                }
            }

            if found_at_layer {
                break;
            }

            match current {
                Type::Reference { mutable, inner } => {
                    layers.push(Layer::Reference { mutable });
                    current = *inner;
                }
                Type::Heap(inner) => {
                    layers.push(Layer::Heap);
                    current = *inner;
                }
                Type::Rc(inner) => {
                    layers.push(Layer::Rc);
                    current = *inner;
                }
                _ => break,
            }
        }

        (out, saw_unmarked)
    }

    /// Evaluates one candidate `getValue` or `setValue` operator purely on types, solving any
    /// function type parameters and checking `thisRef`, `KProperty<*>`, `value` and return type.
    fn evaluate_delegate_candidate(
        &self,
        raw: &RawCandidate,
        op_kind: DelegateOpKind,
        this_ref_ty: &Type,
        value_ty: Option<&Type>,
        expected_return: Option<&Type>,
        span: Span,
    ) -> Result<EvaluatedCandidate, CandidateReject> {
        // Hidden delegate is an immutable `val`, so a `mut` receiver extension cannot apply.
        if raw.extension.mode == ReceiverMode::Mutable
            && !matches!(raw.reached, Type::Class { .. } | Type::Interface { .. })
        {
            return Err(CandidateReject::SignatureMismatch);
        }

        let symbol = match &raw.member_owner {
            Some(owner) => match self.member_arguments(&raw.reached, owner) {
                Some(args) => raw.extension.symbol.clone().with_class_arguments(&args),
                None => raw.extension.symbol.clone(),
            },
            None => raw.extension.symbol.clone(),
        };

        let SymbolKind::Function {
            fn_type: Type::Fn { params, ret, .. },
            type_parameters,
            ..
        } = &symbol.kind
        else {
            return Err(CandidateReject::SignatureMismatch);
        };

        if params.len() != op_kind.arity() {
            return Err(CandidateReject::SignatureMismatch);
        }

        let kprop_ty = Type::k_property_star();
        let (inst_params, inst_ret) = if type_parameters.is_empty() {
            (params.clone(), ret.as_ref().clone())
        } else {
            let mut unknowns = Unknowns::new(type_parameters.len());
            unknowns.match_exact(&raw.extension.receiver, &raw.reached);
            unknowns.match_lower(&params[0], this_ref_ty, span);
            unknowns.match_lower(&params[1], &kprop_ty, span);
            if let Some(val_ty) = value_ty {
                unknowns.match_lower(&params[2], val_ty, span);
            }
            if op_kind == DelegateOpKind::GetValue {
                if let Some(expected) = expected_return.filter(|ty| **ty != Type::Error) {
                    if unknowns.mentions_unsolved(ret) {
                        unknowns.match_exact(ret, expected);
                    }
                }
            }
            let (solutions, unsolved, conflict) = unknowns.solve_in(&self.types);
            if unsolved.is_some() || conflict.is_some() {
                return Err(CandidateReject::SignatureMismatch);
            }
            let inst_params = params.iter().map(|p| p.substitute(&solutions)).collect();
            let inst_ret = ret.substitute(&solutions);
            (inst_params, inst_ret)
        };

        // Check `thisRef`, `property`, and (for `setValue`) `value`.
        let arg_site = Site::Argument { is_place: false };
        if !matches!(
            self.coerce(this_ref_ty, &inst_params[0], arg_site),
            Coercion::Fits(_)
        ) {
            return Err(CandidateReject::SignatureMismatch);
        }
        if !matches!(
            self.coerce(&kprop_ty, &inst_params[1], arg_site),
            Coercion::Fits(_)
        ) {
            return Err(CandidateReject::SignatureMismatch);
        }
        if let Some(val_ty) = value_ty {
            if !matches!(
                self.coerce(val_ty, &inst_params[2], arg_site),
                Coercion::Fits(_)
            ) {
                return Err(CandidateReject::SignatureMismatch);
            }
        }

        // Check visibility without emitting diagnostics yet.
        if self.visibility_error(&raw.extension.symbol, span).is_some() {
            return Err(CandidateReject::Visibility);
        }

        // Check `getValue`'s return type against the explicit annotation when written.
        if op_kind == DelegateOpKind::GetValue {
            if let Some(expected) = expected_return.filter(|ty| **ty != Type::Error) {
                if !matches!(
                    self.coerce(&inst_ret, expected, Site::Value),
                    Coercion::Fits(_)
                ) {
                    return Err(CandidateReject::ReturnMismatch {
                        found: inst_ret,
                        expected: expected.clone(),
                    });
                }
            }
        }

        Ok(EvaluatedCandidate {
            level: raw.level,
            module: raw.module.clone(),
            is_member: raw.member_owner.is_some(),
            resolved: ResolvedDelegateOperator {
                extension: Box::new(raw.extension.clone()),
                own: raw.own,
                reached: raw.reached.clone(),
                layers: raw.layers.clone(),
                needs_upcast: raw.needs_upcast,
                param_types: inst_params,
                return_type: inst_ret,
            },
        })
    }

    /// Picks the uniquely most specific candidate among overloads at one priority level, if one
    /// exists (every parameter type is at least as specific as every other candidate's).
    fn most_specific_delegate(&self, candidates: &[EvaluatedCandidate]) -> Option<usize> {
        let mut best: Option<usize> = None;
        for (i, cand) in candidates.iter().enumerate() {
            let dominates_all = candidates.iter().enumerate().all(|(j, other)| {
                if i == j {
                    return true;
                }
                let at_least_as_specific = cand
                    .resolved
                    .param_types
                    .iter()
                    .zip(&other.resolved.param_types)
                    .all(|(a, b)| a.is_assignable_in(b, &self.types));
                let strictly_more_specific = cand
                    .resolved
                    .param_types
                    .iter()
                    .zip(&other.resolved.param_types)
                    .any(|(a, b)| a != b && !b.is_assignable_in(a, &self.types));
                at_least_as_specific && strictly_more_specific
            });
            if dominates_all {
                if best.is_some() {
                    return None;
                }
                best = Some(i);
            }
        }
        best
    }

    /// Emits a read of the delegated local `delegated_index`: calls its pre-resolved `getValue`
    /// with `(null, kproperty(name))`, recording a use of the hidden delegate local so enclosing
    /// lambdas capture the delegate directly (D2 and D3 of `property-delegation`).
    pub(super) fn emit_delegated_local_read(
        &mut self,
        delegated_index: u32,
        span: Span,
    ) -> ExpressionId {
        let Some(info) = self
            .builder
            .delegated_locals
            .get(delegated_index as usize)
            .cloned()
        else {
            return self.error_node(Vec::new(), span);
        };
        let Some(getter) = &info.getter else {
            return self.error_node(Vec::new(), span);
        };
        self.builder.use_local(info.delegate_local, span);
        let receiver = self.add(
            ExpressionKind::Local(info.delegate_local),
            info.delegate_ty.clone(),
            span,
        );
        let call = self.emit_resolved_delegate_call(
            DelegateOpKind::GetValue,
            getter,
            receiver,
            true,
            None,
            info.property_id,
            &info.name,
            None,
            Some(&info.property_ty),
            span,
        );
        let result = if self.ty(call) != info.property_ty
            && info.property_ty != Type::Error
            && self.ty(call) != Type::Error
        {
            self.coerce_to(call, &info.property_ty)
        } else {
            call
        };
        self.builder
            .delegated_read_spans
            .insert(span, info.name.clone());
        result
    }

    /// Handles `name = value` or `name op= value` when `name` is a delegated local. Returns `None`
    /// if `name` is not a delegated local.
    pub(super) fn check_delegated_local_write(
        &mut self,
        target: &Expr,
        compound: Option<BinaryOp>,
        value: &Expr,
        span: Span,
    ) -> Option<StatementId> {
        let ExprKind::Ident(name) = &target.kind else {
            return None;
        };
        let sym = self.env.lookup(name)?.clone();
        let SymbolKind::Variable {
            delegated: Some(delegated_index),
            ..
        } = &sym.kind
        else {
            return None;
        };
        let info = self
            .builder
            .delegated_locals
            .get(*delegated_index as usize)?
            .clone();

        if !info.is_var {
            self.errors.push(TypeError::ImmutabilityViolation {
                message: format!("cannot reassign to immutable 'val' binding '{}'", info.name),
                span,
                help: None,
            });
            let checked = if let Some(op) = compound {
                let combined = Expr::new(
                    ExprKind::Binary {
                        op,
                        left: Box::new(target.clone()),
                        right: Box::new(value.clone()),
                    },
                    span,
                );
                self.with_consuming(true, |c| c.check_expr(&combined, &info.property_ty))
            } else {
                self.with_consuming(true, |c| c.check_expr(value, &info.property_ty))
            };
            let err = self.error_node(vec![checked], span);
            return Some(
                self.builder
                    .add_statement(TreeStatementKind::Expression { value: err }, span),
            );
        }

        let Some(setter) = &info.setter else {
            // `setValue` error was already reported at `by`; still typecheck the RHS.
            let checked = self.with_consuming(true, |c| c.infer_expr(value));
            let err = self.error_node(vec![checked], span);
            return Some(
                self.builder
                    .add_statement(TreeStatementKind::Expression { value: err }, span),
            );
        };

        let rhs_expr = match compound {
            Some(op) => Expr::new(
                ExprKind::Binary {
                    op,
                    left: Box::new(target.clone()),
                    right: Box::new(value.clone()),
                },
                span,
            ),
            None => value.clone(),
        };

        let checked_val = self.with_consuming(true, |c| c.check_expr(&rhs_expr, &info.property_ty));
        self.builder.use_local(info.delegate_local, span);
        let receiver = self.add(
            ExpressionKind::Local(info.delegate_local),
            info.delegate_ty.clone(),
            span,
        );
        let call = self.emit_resolved_delegate_call(
            DelegateOpKind::SetValue,
            setter,
            receiver,
            true,
            None,
            info.property_id,
            &info.name,
            Some(checked_val),
            None,
            span,
        );
        Some(
            self.builder
                .add_statement(TreeStatementKind::Expression { value: call }, span),
        )
    }

    /// Emits a call to a pre-resolved `getValue` or `setValue` operator on `receiver`.
    ///
    /// When `this_ref` is `None`, passes `null` (for delegated locals); when `Some(expr_id)`,
    /// passes that expression (for delegated class properties, passing `this`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_resolved_delegate_call(
        &mut self,
        op_kind: DelegateOpKind,
        resolved: &ResolvedDelegateOperator,
        mut receiver: ExpressionId,
        mut is_place: bool,
        this_ref: Option<ExpressionId>,
        property_id: u32,
        property_name: &str,
        value_arg: Option<ExpressionId>,
        expected: Option<&Type>,
        span: Span,
    ) -> ExpressionId {
        let mut receiver_ty = self.ty(receiver);
        let mut reached = resolved.reached.clone();
        if resolved.needs_upcast {
            let value_type = peel_references(&receiver_ty).clone();
            if let Some((upcast, target)) =
                self.upcast_to_owner(receiver, &value_type, &resolved.reached)
            {
                receiver = upcast;
                receiver_ty = self.ty(receiver);
                reached = target;
                is_place = false;
            }
        }

        let prop_id = self.add(
            ExpressionKind::PropertyDescriptor {
                module: self.module_path.clone(),
                id: property_id,
                name: property_name.to_string(),
            },
            Type::k_property_star(),
            span,
        );

        let this_ref_expr = Expr::new(ExprKind::Literal(Literal::Null), span);
        let prop_expr = Expr::new(ExprKind::Ident(format!("$kprop_{}", property_name)), span);
        let value_expr = Expr::new(ExprKind::Ident("$delegate_value".to_string()), span);

        let mut args = vec![
            CallArg {
                name: None,
                span,
                value: this_ref_expr,
                is_trailing_lambda: false,
                is_spread: false,
            },
            CallArg {
                name: None,
                span,
                value: prop_expr,
                is_trailing_lambda: false,
                is_spread: false,
            },
        ];
        if value_arg.is_some() {
            args.push(CallArg {
                name: None,
                span,
                value: value_expr,
                is_trailing_lambda: false,
                is_spread: false,
            });
        }

        let mut preinferred_keys = Vec::new();
        if let Some(this_id) = this_ref {
            let key = &args[0].value as *const Expr as usize;
            self.preinferred_arguments.insert(key, (this_id, false));
            preinferred_keys.push(key);
        }
        {
            let key = &args[1].value as *const Expr as usize;
            self.preinferred_arguments.insert(key, (prop_id, false));
            preinferred_keys.push(key);
        }
        if let Some(val_id) = value_arg {
            let key = &args[2].value as *const Expr as usize;
            self.preinferred_arguments.insert(key, (val_id, false));
            preinferred_keys.push(key);
        }

        let member = op_kind.name();
        let callee = Expr::new(ExprKind::Ident(member.to_string()), span);
        let target = Expr::new(
            ExprKind::Ident(format!("$delegate_{}", property_name)),
            span,
        );
        let call = self.call_found_extension(
            MethodCall {
                callee: &callee,
                target: &target,
                member,
                is_safe_nav: false,
                type_arguments: &[],
                args: &args,
                expected,
            },
            FoundExtension {
                extension: resolved.extension.clone(),
                own: resolved.own,
                reached,
                receiver,
                receiver_ty,
                is_place,
                writable: false,
                layers: &resolved.layers,
                through_nullable: false,
            },
            span,
        );

        for key in preinferred_keys {
            self.preinferred_arguments.remove(&key);
        }
        call
    }
}
