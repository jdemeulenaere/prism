//! The structural invariants of a file's MIR (D16 of `mir-lowering`), checked over every passing
//! fixture and example.

use crate::mir::{
    AggregateKind, BasicBlock, BitOperator, BlockId, Body, BodyId, Callee, Capture, CaptureMode,
    Constant, LocalId, LocalKind, MirFile, MirPhase, Operand, Place, Projection, Rvalue,
    StatementKind, TemplatePart, TerminatorKind, TryOutSlot,
};
use crate::types::{needs_drop, projection_type};
use prism_typed_tree::{
    foreign_parameters, ArenaId, BinaryOperator, BuiltinFunction, Type, TypeTable, UnaryOperator,
};
use std::collections::VecDeque;

impl MirFile {
    /// Returns the violations of the MIR's structural invariants, empty for well-formed MIR:
    /// every block is reachable and every jump targets a block; locals are ordered (return place,
    /// arguments, captures, then the others) and every local used is declared; projections are
    /// well typed; every assignment's rvalue has its place's type, except a subtyping
    /// conversion, whose operand's type differs from it; copied operands are `Copy`; aggregates
    /// match their fields; a call's operands have its parameter types and it has no successor
    /// exactly when its destination is `Nothing`; a switch reads a `Bool` or an `Int`; no
    /// operand moves a place through a dereference or rooted at a capture; only values needing
    /// a drop are dropped; captures appear only in closures and are never marked or dropped,
    /// and have one capture mode each in elaborated MIR and none as lowered; drop flags appear only
    /// in elaborated MIR, are `Bool`, are assigned only constants and read only by a switch; and
    /// every other local is storage-live wherever it is used, never marked live twice, and dead
    /// on every path to the return.
    pub fn validate(&self) -> Vec<String> {
        let mut violations = Vec::new();
        for (id, body) in self.bodies.iter() {
            let mut validator = Validator {
                file: self,
                body,
                types: &self.types,
                name: self.body_name(id),
                violations: Vec::new(),
                lent_copies: Vec::new(),
            };
            validator.body(id);
            violations.extend(validator.violations);
        }
        violations
    }
}

struct Validator<'a> {
    file: &'a MirFile,
    body: &'a Body,
    types: &'a TypeTable,
    name: String,
    violations: Vec<String>,
    /// In counted MIR, the places the call being validated passes as uncounted copies for
    /// the parameters it lends (D2 and D4 of `count-optimizer`): the one copy of a counted
    /// value an operand may be.
    lent_copies: Vec<Place>,
}

impl Validator<'_> {
    fn report(&mut self, message: String) {
        self.violations.push(format!("{}: {}", self.name, message));
    }

    fn body(&mut self, id: BodyId) {
        self.locals(id);
        if self.body.blocks.is_empty() {
            self.report("the body has no block".to_string());
            return;
        }
        for (block, data) in self.body.blocks.iter() {
            for target in data.terminator.kind.successors() {
                if !self.body.blocks.contains(target) {
                    self.report(format!(
                        "bb{} jumps to bb{}, which does not exist",
                        block.0, target.0
                    ));
                }
            }
        }
        if !self.violations.is_empty() {
            return;
        }
        let reachable = self.reachable();
        for (block, reached) in reachable.iter().enumerate() {
            if !reached {
                self.report(format!("bb{} is not reachable from bb0", block));
            }
        }
        for (block, data) in self.body.blocks.iter() {
            self.block(block, data);
        }
        if self.violations.is_empty() {
            self.storage();
        }
        self.regions();
        if self.file.phase == MirPhase::Counted {
            for violation in crate::counts::check_function_values(self.file, self.body) {
                self.report(violation);
            }
        }
    }

    /// Region markers occur only in composable bodies and are well nested along every path
    /// (D6 of `compose-transform`).
    fn regions(&mut self) {
        if !crate::regions::has_markers(self.body) {
            return;
        }
        if self.file.phase.is_composed() {
            self.report("a region marker in composed MIR".to_string());
            return;
        }
        if !self.body.is_compose {
            self.report("a region marker outside a composable body".to_string());
            return;
        }
        if let Err(message) = crate::regions::open_regions(self.body) {
            self.report(message);
        }
    }

    fn locals(&mut self, id: BodyId) {
        let body = self.body;
        let Some(first) = body.locals.get(LocalId::RETURN) else {
            self.report("the body has no return place".to_string());
            return;
        };
        if first.kind != LocalKind::Return {
            self.report("_0 is not the return place".to_string());
        }
        let has_captures = body.owner.is_closure() || body.owner.is_try();
        if body.capture_count > 0 && !has_captures {
            self.report(format!("{} captures outside a closure", body.capture_count));
        }
        if body.owner.is_try() {
            if body.return_type() != &Type::Int {
                self.report(format!(
                    "try body returns {}, expected Int exit tag",
                    body.return_type()
                ));
            }
            let expected_args = usize::from(body.caller_location);
            if body.argument_count != expected_args {
                self.report(format!(
                    "try body has {} arguments, expected {}",
                    body.argument_count, expected_args
                ));
            }
            for (slot_name, ty) in [
                ("try_result_type", &body.try_result_type),
                ("try_return_type", &body.try_return_type),
            ] {
                if let Some(ty) = ty {
                    for parameter in foreign_parameters(ty, &body.type_parameters) {
                        self.report(format!(
                            "{} mentions type parameter {}, which the body does not declare",
                            slot_name, parameter
                        ));
                    }
                }
            }
            if body
                .capture_modes
                .iter()
                .any(|m| matches!(m, CaptureMode::Owned | CaptureMode::Pointer))
            {
                self.report("a try body owns or pointer-captures a local".to_string());
            }
        } else if body.try_result_type.is_some() || body.try_return_type.is_some() {
            self.report("try_result_type or try_return_type outside a try body".to_string());
        }
        if let Some(parent) = crate::record::parent_of(&body.owner) {
            if parent >= id {
                self.report(format!(
                    "the closure's parent body {} does not precede it",
                    parent.0
                ));
            }
        }
        for (local, declaration) in body.locals.iter().skip(1) {
            let index = local.index();
            let expected = if index <= body.argument_count {
                Some(LocalKind::Argument)
            } else if index <= body.argument_count + body.capture_count {
                Some(LocalKind::Capture)
            } else {
                None
            };
            let fits = match expected {
                Some(kind) => declaration.kind == kind,
                None => matches!(
                    declaration.kind,
                    LocalKind::User
                        | LocalKind::Temporary
                        | LocalKind::DropFlag
                        | LocalKind::AccessRecord
                ),
            };
            if !fits {
                self.report(format!(
                    "_{} is a {:?} local in the position of {}",
                    index,
                    declaration.kind,
                    match expected {
                        Some(kind) => format!("a {:?} local", kind),
                        None => "a binding or temporary".to_string(),
                    }
                ));
            }
        }
        // An instance replaces its type parameters by its type arguments (D6 of
        // `monomorphization`), so it mentions none.
        if !body.type_parameters.is_empty() && !body.type_arguments.is_empty() {
            self.report("both type parameters and type arguments".to_string());
        }
        // A body's types mention its own type parameters only (D9 of `generics`).
        for (local, declaration) in body.locals.iter() {
            for parameter in foreign_parameters(&declaration.ty, &body.type_parameters) {
                self.report(format!(
                    "_{} mentions type parameter {}, which the body does not declare",
                    local.0, parameter
                ));
            }
            // Only an argument of function type (or a `BodyOwner::Try` capture forwarding one)
            // is `escaping` (D4 of `escaping-closures`).
            let allowed_kind = declaration.kind == LocalKind::Argument
                || (body.owner.is_try() && declaration.kind == LocalKind::Capture);
            if declaration.parameter_kind.keeps()
                && (!allowed_kind
                    || !(declaration.ty.is_function_value() || declaration.ty == Type::Error))
            {
                self.report(format!(
                    "_{} is {} but is not an argument of function type",
                    local.0,
                    declaration.parameter_kind.to_string().trim_end()
                ));
            }
        }
        // What the body records of its instance requests is what its calls make, so a file's
        // summary may skip the bodies that make none.
        if body.requests_instances != body.scan_requests_instances() {
            self.report(format!(
                "the body records that it requests instances: {}, but its calls say {}",
                body.requests_instances, !body.requests_instances
            ));
        }
        // Only a closure that owns a capture records why it does.
        let owns = body.capture_modes.contains(&CaptureMode::Owned);
        if self.file.phase == MirPhase::Elaborated && owns && body.ownership_reason.is_none() {
            self.report("a closure owning captures records no reason".to_string());
        }
        if body.is_part {
            if !body.owner.is_closure() {
                self.report("only a closure body may be marked as a part closure".to_string());
            }
            if body.capture_count == 0 {
                self.report(
                    "a part closure must have at least one capture (its owner)".to_string(),
                );
            } else {
                let owner_local = LocalId((body.argument_count + 1) as u32);
                if let Some(decl) = body.locals.get(owner_local) {
                    if !matches!(decl.ty, Type::Rc(_) | Type::Any | Type::Error) {
                        self.report(format!(
                            "part closure capture 0 must be a class share (Rc) or interface word (Any), found {}",
                            decl.ty
                        ));
                    }
                }
                if self.file.phase != MirPhase::Built
                    && body.capture_modes.first() != Some(&CaptureMode::Owned)
                {
                    self.report("part closure capture 0 must have CaptureMode::Owned".to_string());
                }
            }
        }
        if body.locals.len() <= body.argument_count + body.capture_count {
            self.report("fewer locals than arguments and captures".to_string());
        }
        // Capture modes are the borrow checker's: none as lowered, one per capture local once
        // elaborated (D10 of `borrowck-exclusivity`).
        let expected_modes = match self.file.phase {
            MirPhase::Built => 0,
            MirPhase::Elaborated | MirPhase::Composed | MirPhase::Counted => body.capture_count,
        };
        if body.capture_modes.len() != expected_modes {
            self.report(format!(
                "{} capture modes for {} captures in {} MIR",
                body.capture_modes.len(),
                body.capture_count,
                match self.file.phase {
                    MirPhase::Built => "built",
                    MirPhase::Elaborated => "elaborated",
                    MirPhase::Composed => "composed",
                    MirPhase::Counted => "counted",
                }
            ));
        }
        for (local, declaration) in body.locals.iter() {
            if declaration.kind != LocalKind::DropFlag {
                continue;
            }
            if self.file.phase == MirPhase::Built {
                self.report(format!(
                    "_{} is a drop flag in MIR that is not elaborated",
                    local.0
                ));
            }
            if declaration.ty != Type::Bool {
                self.report(format!(
                    "the drop flag _{} has type {}",
                    local.0, declaration.ty
                ));
            }
        }
    }

    fn is_drop_flag(&self, local: LocalId) -> bool {
        self.body.locals.get(local).map(|l| l.kind) == Some(LocalKind::DropFlag)
    }

    /// Reports each drop flag among `used`, which may only be read by a switch (D12 of
    /// `borrowck-moves`).
    fn check_no_drop_flag(&mut self, used: &[LocalId], at: &str) {
        for local in used {
            if self.is_drop_flag(*local) {
                self.report(format!(
                    "{} uses the drop flag _{} outside a switch",
                    at, local.0
                ));
            }
        }
    }

    fn reachable(&self) -> Vec<bool> {
        let mut reached = vec![false; self.body.blocks.len()];
        let mut queue = VecDeque::from([BlockId(0)]);
        reached[0] = true;
        while let Some(block) = queue.pop_front() {
            let data = &self.body.blocks[block];
            for target in data.terminator.kind.successors() {
                if !reached[target.index()] {
                    reached[target.index()] = true;
                    queue.push_back(target);
                }
            }
        }
        reached
    }

    /// The type of `place`, reporting an undeclared local or an ill-typed projection.
    fn place_type(&mut self, place: &Place, at: &str) -> Option<Type> {
        let Some(declaration) = self.body.locals.get(place.local) else {
            self.report(format!(
                "{} uses _{}, which is not declared",
                at, place.local.0
            ));
            return None;
        };
        let mut ty = declaration.ty.clone();
        for projection in &place.projections {
            match projection_type(&ty, *projection, self.types) {
                Some(next) => ty = next,
                None => {
                    self.report(format!("{} projects {:?} out of a {}", at, projection, ty));
                    return None;
                }
            }
        }
        Some(ty)
    }

    fn operand_type(&mut self, operand: &Operand, at: &str) -> Option<Type> {
        match operand {
            Operand::Copy(place, _) => {
                let ty = self.place_type(place, at)?;
                if !self.types.is_copy(&ty) && !self.lent_copies.contains(place) {
                    self.report(format!("{} copies a {}, which is not Copy", at, ty));
                }
                Some(ty)
            }
            Operand::Move(place, _) => {
                if place.projections.contains(&Projection::Deref) {
                    self.report(format!("{} moves out of a dereference", at));
                } else if self.body.is_lent(place.local) {
                    self.report(format!(
                        "{} moves the lent _{} into an owned position",
                        at, place.local.0
                    ));
                }
                // A payload moves only by a destructuring of its whole enum (D15 of
                // `payload-patterns`).
                if place
                    .projections
                    .iter()
                    .any(|p| matches!(p, Projection::VariantField { .. }))
                {
                    self.report(format!("{} moves out of a variant's payload", at));
                }
                // A closure never gives away a capture, whether it borrows or owns it (D11 of
                // `borrowck-exclusivity`, D15 of `escaping-closures`).
                if self
                    .body
                    .locals
                    .get(place.local)
                    .is_some_and(|local| local.kind == LocalKind::Capture)
                {
                    self.report(format!(
                        "{} moves out of the capture _{}",
                        at, place.local.0
                    ));
                }
                self.place_type(place, at)
            }
            Operand::Constant(constant) => constant.ty(),
        }
    }

    /// A destructuring moves a whole local of a struct, or of an enum with the variant, into
    /// whole locals of its part types, listing every non-`Copy` part exactly once (D15 of
    /// `payload-patterns`).
    fn destructure(
        &mut self,
        source: LocalId,
        variant: Option<usize>,
        parts: &[(usize, LocalId)],
        at: &str,
    ) {
        let Some(source_ty) = self.body.locals.get(source).map(|l| l.ty.clone()) else {
            self.report(format!(
                "{} destructures _{}, which is not declared",
                at, source.0
            ));
            return;
        };
        let part_types: Option<Vec<Type>> = match (&source_ty, variant) {
            (Type::Struct { id, arguments }, None) => self
                .types
                .instantiated_fields(id, arguments)
                .map(|fields| fields.into_iter().map(|(_, _, ty)| ty).collect()),
            (Type::Enum { id, arguments }, Some(variant)) => self
                .types
                .instantiated_variants(id, arguments)
                .and_then(|variants| variants.into_iter().nth(variant))
                .map(|(_, payloads)| payloads),
            _ => None,
        };
        let Some(part_types) = part_types else {
            self.report(format!(
                "{} destructures _{}, a {}, as {}",
                at,
                source.0,
                source_ty,
                match variant {
                    Some(variant) => format!("variant {}", variant),
                    None => "a struct".to_string(),
                }
            ));
            return;
        };
        let mut listed = vec![0usize; part_types.len()];
        for (index, target) in parts {
            let Some(part_ty) = part_types.get(*index) else {
                self.report(format!(
                    "{} destructures part {}, which does not exist",
                    at, index
                ));
                continue;
            };
            listed[*index] += 1;
            match self.body.locals.get(*target) {
                Some(local) if &local.ty == part_ty => {}
                Some(local) => self.report(format!(
                    "{} moves part {} (a {}) into _{}, a {}",
                    at, index, part_ty, target.0, local.ty
                )),
                None => self.report(format!(
                    "{} moves into _{}, which is not declared",
                    at, target.0
                )),
            }
        }
        for (index, part_ty) in part_types.iter().enumerate() {
            let needs = !self.types.is_copy(part_ty);
            if listed[index] > 1 || (needs && listed[index] == 0) {
                self.report(format!(
                    "{} lists part {} of _{} {} times",
                    at, index, source.0, listed[index]
                ));
            }
        }
    }

    /// Checks that `record` is a declared `Int` local, which an access statement writes or
    /// reads (D8 of `mutable-fields-through-references`).
    fn access_record(&mut self, record: crate::LocalId, at: &str) {
        let found = self.place_type(&Place::local(record), at);
        self.expect(found, &Type::Long, &format!("{} access record", at));
    }

    /// Whether values of `ty` are the word of an object, which a test or a cast reads like
    /// any word (D16 of `interfaces-and-inheritance`): an interface value, a class value, or
    /// the nullable of one.
    fn is_object_word(&self, ty: &Type) -> bool {
        let inner = match ty {
            Type::Nullable(inner) => inner.as_ref(),
            other => other,
        };
        matches!(inner, Type::Interface { .. }) || self.types.is_object_reference(inner)
    }

    fn expect(&mut self, found: Option<Type>, expected: &Type, what: &str) {
        if let Some(found) = found {
            // An interface value is a word: it moves into an `Any` as it is (D2 of
            // `interfaces-and-inheritance`). A cast to a function type mentioning a class or
            // interface unboxes into a temporary of its written type before moving into its
            // lowered destination (D1 of `shared-function-values`).
            let interface_word = match (&found, expected) {
                (Type::Interface { .. }, Type::Any) => true,
                (Type::Nullable(inner), Type::Nullable(word)) => {
                    matches!(inner.as_ref(), Type::Interface { .. }) && word.as_ref() == &Type::Any
                }
                _ => false,
            };
            let written_function = found.is_function_value()
                && found.mentions_class()
                && &found.lowered_classes() == expected;
            if &found != expected && !interface_word && !written_function {
                self.report(format!(
                    "{} has type {}, expected {}",
                    what, found, expected
                ));
            }
        }
    }

    fn block(&mut self, block: BlockId, data: &BasicBlock) {
        self.lent_copies.clear();
        self.drop_flags(block, data);
        for (index, statement) in data.statements.iter().enumerate() {
            let at = format!("bb{}[{}]", block.0, index);
            match &statement.kind {
                // In counted MIR, an uncounted copy of a counted place into a lent local (D2 of
                // `count-optimizer`); no other MIR copies a counted value.
                StatementKind::Assign(place, rvalue)
                    if self.file.phase == MirPhase::Counted
                        && place.projections.is_empty()
                        && self.body.is_lent(place.local) =>
                {
                    // Or a word that owns nothing, a box of a known immediate.
                    if crate::counts::is_known_immediate(self.body, self.types, rvalue) {
                        if let Some(ty) = self.place_type(place, &at) {
                            self.rvalue(rvalue, &ty, &at);
                        }
                        continue;
                    }
                    // Or a lent closure value: static, borrowing, or an unowning framed
                    // closure (D2 and D3 of `shared-function-values`).
                    if let Rvalue::Closure { body: closure, .. } = &**rvalue {
                        if matches!(
                            crate::counts::closure_place(self.file, *closure),
                            crate::counts::ClosurePlace::Static
                                | crate::counts::ClosurePlace::Borrowing
                                | crate::counts::ClosurePlace::Described { counts: false }
                        ) {
                            if let Some(ty) = self.place_type(place, &at) {
                                self.rvalue(rvalue, &ty, &at);
                            }
                            continue;
                        }
                    }
                    let (Rvalue::Use(Operand::Copy(source, _))
                    | Rvalue::Subtype(Operand::Copy(source, _))
                    | Rvalue::Box(Operand::Copy(source, _))
                    | Rvalue::WrapNullable(Operand::Copy(source, _))) = &**rvalue
                    else {
                        self.report(format!(
                            "{} writes the lent _{} other than by a copy",
                            at, place.local.0
                        ));
                        continue;
                    };
                    let target = self.place_type(place, &at);
                    let found = self.place_type(source, &at);
                    if let Some(ty) = &found {
                        if !crate::counts::is_counted(ty) {
                            self.report(format!("{} lends a {}, which is not counted", at, ty));
                        }
                    }
                    // An upcast, box or nullable wrap of a lent temporary is typed as usual.
                    if matches!(
                        **rvalue,
                        Rvalue::Subtype(_) | Rvalue::Box(_) | Rvalue::WrapNullable(_)
                    ) {
                        self.lent_copies.push(source.clone());
                        if let Some(ty) = target {
                            self.rvalue(rvalue, &ty, &at);
                        }
                        self.lent_copies.clear();
                        continue;
                    }
                    if let Some(ty) = target {
                        self.expect(found, &ty, &format!("{} rvalue", at));
                    }
                }
                StatementKind::Assign(place, rvalue) => {
                    if let Some(ty) = self.place_type(place, &at) {
                        self.rvalue(rvalue, &ty, &at);
                    }
                }
                StatementKind::StorageLive(local) | StatementKind::StorageDead(local) => {
                    if !self.body.locals.contains(*local) {
                        self.report(format!("{} marks _{}, which is not declared", at, local.0));
                    } else if self.body.is_unmarked(*local) {
                        let message = format!(
                            "{} marks _{}, a return place, argument or capture",
                            at, local.0
                        );
                        self.report(message);
                    }
                }
                StatementKind::Read(place) => {
                    self.place_type(place, &at);
                }
                // A check tests the nullable storage of a property (D13 of `classes`).
                StatementKind::CheckInitialized { place, .. } => {
                    if !matches!(self.place_type(place, &at), Some(Type::Nullable(_)) | None) {
                        self.report(format!(
                            "{} checks the initialization of a place that is no nullable",
                            at
                        ));
                    }
                }
                // A share is kept only for a composable call (D3 of
                // `composable-arguments-outlive`).
                StatementKind::KeepShare(place) => {
                    if !matches!(self.place_type(place, &at), Some(Type::Rc(_)) | None) {
                        self.report(format!("{} keeps a share of a place that is no Rc", at));
                    }
                    if !self.body.is_compose {
                        self.report(format!("{} keeps a share outside composable code", at));
                    }
                }
                StatementKind::Destructure {
                    source,
                    variant,
                    parts,
                } => self.destructure(*source, *variant, parts, &at),
                StatementKind::GroupStart(group) | StatementKind::GroupEnd(group) => {
                    if !self.body.groups.contains(*group) {
                        self.report(format!("{} marks g{}, which is not a region", at, group.0));
                    }
                }
                StatementKind::BeginAccess {
                    place,
                    record,
                    holder,
                    ..
                } => {
                    self.place_type(place, &at);
                    self.access_record(*record, &at);
                    if let Some(holder) = holder {
                        self.place_type(&Place::local(*holder), &at);
                    }
                }
                StatementKind::AccessDepth { record, holder } => {
                    self.access_record(*record, &at);
                    if let Some(holder) = holder {
                        self.place_type(&Place::local(*holder), &at);
                    }
                }
                StatementKind::EndAccesses { start, end, .. } => {
                    self.access_record(*start, &at);
                    if let Some(end) = end {
                        self.access_record(*end, &at);
                    }
                }
                StatementKind::WriteOut { slot, value } => {
                    if !self.body.owner.is_try() {
                        self.report(format!("{} writes an out-slot outside a try body", at));
                    } else {
                        let expected = match slot {
                            TryOutSlot::Result => self.body.try_result_type.clone(),
                            TryOutSlot::Return => self.body.try_return_type.clone(),
                        };
                        let found = self.operand_type(value, &at);
                        match expected {
                            Some(expected) => {
                                self.expect(found, &expected, &format!("{} write_out", at));
                            }
                            None => self.report(format!(
                                "{} writes {:?} out-slot, which the try body does not have",
                                at, slot
                            )),
                        }
                    }
                }
            }
        }
        let at = format!("bb{}[terminator]", block.0);
        // What the call lends, which counted MIR passes as uncounted copies.
        self.lent_copies.clear();
        if self.file.phase == MirPhase::Counted {
            if let TerminatorKind::Call {
                callee, arguments, ..
            } = &data.terminator.kind
            {
                let is_keep_value = matches!(
                    callee,
                    Callee::Composer(crate::ComposerOperation::KeepValue(_))
                );
                for (index, argument) in arguments.iter().enumerate() {
                    if let Operand::Copy(place, _) = argument {
                        if crate::counts::lends_argument(&data.terminator.kind, index)
                            || (is_keep_value
                                && index == 1
                                && place.as_local().is_some_and(|local| {
                                    self.body.is_lent(local)
                                        && self.body.locals[local].ty.is_function_value()
                                }))
                        {
                            self.lent_copies.push(place.clone());
                        }
                    }
                }
            }
        }
        match &data.terminator.kind {
            TerminatorKind::Goto(_) | TerminatorKind::Return | TerminatorKind::Unreachable => {}
            TerminatorKind::Remembered {
                composer,
                slot_type,
                destination,
                ..
            } => {
                if !self.file.phase.is_composed() {
                    self.report(format!("{} reads a slot in MIR that is not composed", at));
                }
                let found = self.operand_type(composer, &at);
                self.expect(found, &Type::Long, &format!("{} composer", at));
                // A value that is not `Copy` is lent from its slot (D6 of `owned-state`). The
                // slot's type is written; the value has its representation.
                let slot_type = slot_type.lowered_classes();
                let destination = self.place_type(destination, &at).map(|ty| match ty {
                    Type::Reference { inner, .. } if *inner == slot_type => *inner,
                    other => other,
                });
                self.expect(destination, &slot_type, &format!("{} destination", at));
            }
            TerminatorKind::SwitchInt { value, .. } => {
                if let Some(ty) = self.operand_type(value, &at) {
                    if !matches!(ty, Type::Bool | Type::Int | Type::Long) {
                        self.report(format!("{} switches on a {}", at, ty));
                    }
                }
            }
            TerminatorKind::Call {
                callee,
                arguments,
                parameters,
                parameter_kinds,
                type_arguments,
                destination,
                target,
                ..
            } => {
                if parameter_kinds.len() != parameters.len() {
                    self.report(format!(
                        "{} has {} escaping flags for {} parameters",
                        at,
                        parameter_kinds.len(),
                        parameters.len()
                    ));
                }
                if let Callee::Composer(_) = callee {
                    if !self.file.phase.is_composed() {
                        self.report(format!(
                            "{} calls the composer in MIR that is not composed",
                            at
                        ));
                    }
                }
                // In composed MIR a composable function value also takes the composer and its
                // change words, `Int`s after its declared parameters (D19 of
                // `compose-transform`).
                let all_parameters = parameters;
                let (parameters, parameter_kinds) = match callee {
                    Callee::Value(place, _) if self.file.phase.is_composed() => {
                        match place.try_ty(self.body, self.types) {
                            Some(Type::Fn {
                                is_compose: true,
                                params,
                                ..
                            }) if parameters.len() > params.len() => {
                                if parameters[params.len()..]
                                    .iter()
                                    .any(|ty| *ty != Type::Long)
                                {
                                    self.report(format!(
                                        "{} passes a composable function value other than Int words",
                                        at
                                    ));
                                }
                                (
                                    &parameters[..params.len()],
                                    &parameter_kinds[..params.len().min(parameter_kinds.len())],
                                )
                            }
                            _ => (&parameters[..], &parameter_kinds[..]),
                        }
                    }
                    _ => (&parameters[..], &parameter_kinds[..]),
                };
                if let Callee::Value(place, _) = callee {
                    let callee_ty = self.place_type(place, &at);
                    match callee_ty {
                        Some(Type::Fn { params, .. }) if params != parameters => {
                            self.report(format!(
                                "{} calls a function value of other parameters",
                                at
                            ));
                        }
                        Some(Type::Fn { kinds: flags, .. }) if flags != parameter_kinds => {
                            self.report(format!(
                                "{} calls a function value with other escaping flags",
                                at
                            ));
                        }
                        Some(Type::Fn { .. }) | None => {}
                        Some(other) => self.report(format!("{} calls a {}", at, other)),
                    }
                }
                // A dispatched call's receiver is its first operand: an object of the class or
                // of a subclass, or a word (D9 of `interfaces-and-inheritance`).
                if let Callee::Dispatched(dispatch) = callee {
                    let receiver = arguments
                        .first()
                        .and_then(|argument| self.operand_type(argument, &at));
                    let fits = match (&dispatch.kind, &receiver) {
                        (
                            prism_typed_tree::DispatchKind::Virtual { class },
                            Some(Type::Rc(contents)),
                        ) => match contents.as_ref() {
                            Type::Struct { id, .. } => {
                                use prism_typed_tree::hierarchy::Hierarchy;
                                self.types.is_nominal_subtype(id, class)
                            }
                            _ => false,
                        },
                        (
                            prism_typed_tree::DispatchKind::Interface { .. },
                            Some(Type::Any | Type::Interface { .. }),
                        ) => true,
                        (_, None) => true,
                        _ => false,
                    };
                    if !fits {
                        self.report(format!(
                            "{} dispatches {} on a receiver of type {}",
                            at,
                            dispatch.member,
                            receiver.map_or_else(|| "?".to_string(), |ty| ty.to_string())
                        ));
                    }
                }
                if arguments.len() != all_parameters.len() {
                    let message = format!(
                        "{} passes {} operands for {} parameters",
                        at,
                        arguments.len(),
                        all_parameters.len()
                    );
                    self.report(message);
                }
                for argument in type_arguments {
                    for parameter in foreign_parameters(argument, &self.body.type_parameters) {
                        self.report(format!(
                            "{} has a type argument mentioning type parameter {}, which the body does not declare",
                            at, parameter
                        ));
                    }
                }
                // An operand has its parameter's declared type with the call's type arguments.
                for (index, (argument, parameter)) in
                    arguments.iter().zip(all_parameters).enumerate()
                {
                    let ty = self.operand_type(argument, &at);
                    let parameter = parameter.substitute(type_arguments);
                    self.expect(ty, &parameter, &format!("{} operand {}", at, index));
                }
                if let Some(ty) = self.place_type(destination, &at) {
                    if let Callee::Value(place, _) = callee {
                        if let Some(Type::Fn { ret, .. }) = place.try_ty(self.body, self.types) {
                            self.expect(Some(ty.clone()), &ret, &format!("{} destination", at));
                        }
                    }
                    if (ty == Type::Nothing) != target.is_none() {
                        let message = format!(
                            "{} has a {} destination and {} successor",
                            at,
                            ty,
                            if target.is_some() { "a" } else { "no" }
                        );
                        self.report(message);
                    }
                    if let Callee::Builtin(builtin) = callee {
                        self.box_builtin(&at, *builtin, arguments, type_arguments, &ty);
                        self.list_builtin(&at, *builtin, parameters, type_arguments, &ty);
                        if *builtin == BuiltinFunction::Throw {
                            if arguments.len() != 1 || !type_arguments.is_empty() {
                                self.report(format!(
                                    "{} calls builtin throw with a wrong shape",
                                    at
                                ));
                            }
                            if ty != Type::Nothing {
                                self.report(format!(
                                    "{} throw destination has type {}, expected Nothing",
                                    at, ty
                                ));
                            }
                        } else if *builtin == BuiltinFunction::MaterializeError {
                            if arguments.len() != 1 || !type_arguments.is_empty() {
                                self.report(format!(
                                    "{} calls builtin materializeError with a wrong shape",
                                    at
                                ));
                            }
                            if !matches!(ty, Type::Rc(_)) || !self.types.is_object_reference(&ty) {
                                self.report(format!(
                                    "{} materializeError destination has type {}, expected a class object",
                                    at, ty
                                ));
                            }
                        } else if *builtin == BuiltinFunction::ReRaise {
                            if arguments.len() != 1 || !type_arguments.is_empty() {
                                self.report(format!(
                                    "{} calls builtin reRaise with a wrong shape",
                                    at
                                ));
                            }
                            if ty != Type::Nothing {
                                self.report(format!(
                                    "{} reRaise destination has type {}, expected Nothing",
                                    at, ty
                                ));
                            }
                        }
                    }
                }
            }
            TerminatorKind::ProtectedCall {
                body,
                captures,
                result_slot,
                return_slot,
                exits,
                ..
            } => {
                let found_captures: Vec<Option<Type>> = captures
                    .iter()
                    .map(|place| self.place_type(place, &at))
                    .collect();
                let found_result = result_slot.and_then(|s| self.place_type(&Place::local(s), &at));
                let found_return = return_slot.and_then(|s| self.place_type(&Place::local(s), &at));
                for (i, (tag, _)) in exits.iter().enumerate() {
                    if *tag == 0 {
                        self.report(format!("{} has exit tag 0", at));
                    }
                    if exits[..i].iter().any(|(prev, _)| prev == tag) {
                        self.report(format!("{} has duplicate exit tag {}", at, tag));
                    }
                }
                match self.file.bodies.get(*body) {
                    Some(callee) if callee.owner.is_try() => {
                        if callee.capture_count != captures.len() {
                            self.report(format!(
                                "{} captures {} places for a try body with {} captures",
                                at,
                                captures.len(),
                                callee.capture_count
                            ));
                        }
                        for (index, found) in found_captures.iter().enumerate() {
                            let local = LocalId((callee.argument_count + 1 + index) as u32);
                            if let (Some(found), Some(declared)) = (found, callee.locals.get(local))
                            {
                                if found != &declared.ty {
                                    self.report(format!(
                                        "{} captures a {} for try capture _{} of type {}",
                                        at, found, local.0, declared.ty
                                    ));
                                }
                            }
                        }
                        match (&found_result, &callee.try_result_type) {
                            (Some(found), Some(expected)) => {
                                self.expect(
                                    Some(found.clone()),
                                    expected,
                                    &format!("{} result_slot", at),
                                );
                            }
                            (None, None) => {}
                            _ if result_slot.is_some() != callee.try_result_type.is_some() => {
                                self.report(format!(
                                    "{} result_slot presence does not match try body",
                                    at
                                ));
                            }
                            _ => {}
                        }
                        match (&found_return, &callee.try_return_type) {
                            (Some(found), Some(expected)) => {
                                self.expect(
                                    Some(found.clone()),
                                    expected,
                                    &format!("{} return_slot", at),
                                );
                            }
                            (None, None) => {}
                            _ if return_slot.is_some() != callee.try_return_type.is_some() => {
                                self.report(format!(
                                    "{} return_slot presence does not match try body",
                                    at
                                ));
                            }
                            _ => {}
                        }
                    }
                    _ => self.report(format!("{} calls non-try body {}", at, body.0)),
                }
            }
            TerminatorKind::Drop { place, target } => {
                // A lent local holds no count to release (D2 of `count-optimizer`).
                if !place.projections.contains(&Projection::Deref) && self.body.is_lent(place.local)
                {
                    self.report(format!("{} releases the lent _{}", at, place.local.0));
                }
                if let Some(ty) = self.place_type(place, &at) {
                    if !needs_drop(&ty, self.types) {
                        self.report(format!("{} drops a {}, which needs no drop", at, ty));
                    }
                }
                // The captured binding itself is never dropped by the closure, except for its old
                // value when the closure assigns it, which the assignment at the drop's target
                // then replaces; the old value of a field of it is, when the closure assigns the
                // field.
                let local = place.local;
                let replaced = self.body.blocks.get(*target).is_some_and(|block| {
                    matches!(block.statements.first(), Some(statement)
                        if matches!(&statement.kind, StatementKind::Assign(assigned, _)
                            if assigned == place))
                });
                if place.projections.is_empty()
                    && !replaced
                    && self.body.locals.get(local).map(|l| l.kind) == Some(LocalKind::Capture)
                {
                    self.report(format!("{} drops the capture _{}", at, local.0));
                }
            }
        }
    }

    /// Checks a call of a box built-in (D10 of `heap-boxes`): `Heap` takes one operand of its
    /// type argument `T` into a `Heap<T>`, and `unbox` moves one `Heap<T>` into a `T`.
    fn box_builtin(
        &mut self,
        at: &str,
        builtin: BuiltinFunction,
        arguments: &[Operand],
        type_arguments: &[Type],
        destination: &Type,
    ) {
        match builtin {
            BuiltinFunction::HeapAllocate
            | BuiltinFunction::RcAllocate
            | BuiltinFunction::CellAllocate => {
                let ([_], [contents]) = (arguments, type_arguments) else {
                    self.report(format!(
                        "{} calls builtin {} with a wrong shape",
                        at,
                        builtin.name()
                    ));
                    return;
                };
                let boxed = match builtin {
                    BuiltinFunction::RcAllocate | BuiltinFunction::CellAllocate => {
                        Type::Rc(Box::new(contents.clone()))
                    }
                    _ => Type::Heap(Box::new(contents.clone())),
                };
                self.expect(
                    Some(destination.clone()),
                    &boxed,
                    &format!("{} destination", at),
                );
            }
            // The object of a class, made by its constructor: at most the creation site, into
            // a share of the class's contents (D12 of `classes`).
            BuiltinFunction::ObjectAllocate { .. } => {
                if arguments.len() > 1 || !type_arguments.is_empty() {
                    self.report(format!("{} calls builtin object with a wrong shape", at));
                }
                if !matches!(destination, Type::Rc(_))
                    || !self.types.is_object_reference(destination)
                {
                    self.report(format!(
                        "{} allocates an object of {}, which is no class",
                        at, destination
                    ));
                }
            }
            BuiltinFunction::Unbox => {
                let [argument] = arguments else {
                    self.report(format!("{} calls builtin unbox with a wrong shape", at));
                    return;
                };
                if !matches!(argument, Operand::Move(..)) {
                    self.report(format!("{} unboxes an operand that is not moved", at));
                }
                match argument.try_ty(self.body, self.types) {
                    Some(Type::Heap(contents)) => {
                        let at = format!("{} destination", at);
                        self.expect(Some(destination.clone()), &contents, &at);
                    }
                    Some(other) => self.report(format!("{} unboxes a {}", at, other)),
                    None => {}
                }
            }
            _ => {}
        }
    }

    /// Checks a call of a vararg list built-in (`varargList` or `varargSpread`, D12 of
    /// `kotlin-collections`): one element type argument, the result `List<T>`.
    fn list_builtin(
        &mut self,
        at: &str,
        builtin: BuiltinFunction,
        parameters: &[Type],
        type_arguments: &[Type],
        destination: &Type,
    ) {
        let element = BuiltinFunction::list_element_parameter().as_type();
        let (declared, result) = match builtin {
            BuiltinFunction::VarargList => (
                vec![Type::Nullable(Box::new(Type::Any)); parameters.len()],
                Type::list_of(element),
            ),
            BuiltinFunction::VarargSpread => (parameters.to_vec(), Type::list_of(element)),
            _ => return,
        };
        if type_arguments.len() != 1 || parameters != declared.as_slice() {
            self.report(format!(
                "{} calls builtin {} with a wrong shape",
                at,
                builtin.name()
            ));
            return;
        }
        let result = result.substitute(type_arguments);
        // A vararg's list in a generic class's body may be held as the word its member's
        // declared type is there (`Any`), as any object is.
        if matches!(
            builtin,
            BuiltinFunction::VarargList | BuiltinFunction::VarargSpread
        ) && destination.is_word()
        {
            return;
        }
        self.expect(
            Some(destination.clone()),
            &result,
            &format!("{} destination", at),
        );
    }

    /// The drop flags of `block`: each is assigned only a `Bool` constant, as a whole local, and
    /// read only as the operand of a switch (D12 of `borrowck-moves`).
    fn drop_flags(&mut self, block: BlockId, data: &BasicBlock) {
        for (index, statement) in data.statements.iter().enumerate() {
            let at = format!("bb{}[{}]", block.0, index);
            let mut used = Vec::new();
            match &statement.kind {
                StatementKind::Assign(place, rvalue) => {
                    if self.is_drop_flag(place.local) {
                        let constant = matches!(
                            rvalue.as_ref(),
                            Rvalue::Use(Operand::Constant(Constant::Bool(_)))
                        );
                        if !place.projections.is_empty() || !constant {
                            self.report(format!(
                                "{} assigns the drop flag _{} other than a constant",
                                at, place.local.0
                            ));
                        }
                    } else {
                        used_by_place(place, &mut used);
                    }
                    used_by_rvalue(rvalue, &mut used);
                }
                StatementKind::Read(place)
                | StatementKind::KeepShare(place)
                | StatementKind::CheckInitialized { place, .. } => used_by_place(place, &mut used),
                StatementKind::Destructure { source, parts, .. } => {
                    used.push(*source);
                    used.extend(parts.iter().map(|(_, target)| *target));
                }
                StatementKind::StorageLive(_)
                | StatementKind::StorageDead(_)
                | StatementKind::GroupStart(_)
                | StatementKind::GroupEnd(_) => {}
                StatementKind::WriteOut { value, .. } => used_by_operand(value, &mut used),
                access => used_by_access(access, &mut used),
            }
            self.check_no_drop_flag(&used, &at);
        }
        let at = format!("bb{}[terminator]", block.0);
        let mut used = Vec::new();
        match &data.terminator.kind {
            TerminatorKind::SwitchInt { value, .. } => match value {
                Operand::Copy(place, _) if self.is_drop_flag(place.local) => {}
                _ => used_by_operand(value, &mut used),
            },
            TerminatorKind::Call {
                callee,
                arguments,
                destination,
                ..
            } => {
                if let Callee::Value(place, _) = callee {
                    used_by_place(place, &mut used);
                }
                for argument in arguments {
                    used_by_operand(argument, &mut used);
                }
                used_by_place(destination, &mut used);
            }
            TerminatorKind::ProtectedCall {
                captures,
                result_slot,
                return_slot,
                ..
            } => {
                for capture in captures {
                    used_by_place(capture, &mut used);
                }
                if let Some(slot) = result_slot {
                    used.push(*slot);
                }
                if let Some(slot) = return_slot {
                    used.push(*slot);
                }
            }
            TerminatorKind::Drop { place, .. } => used_by_place(place, &mut used),
            TerminatorKind::Remembered {
                composer,
                destination,
                ..
            } => {
                used_by_operand(composer, &mut used);
                used_by_place(destination, &mut used);
            }
            TerminatorKind::Goto(_) | TerminatorKind::Return | TerminatorKind::Unreachable => {}
        }
        self.check_no_drop_flag(&used, &at);
    }

    fn rvalue(&mut self, rvalue: &Rvalue, ty: &Type, at: &str) {
        let what = format!("{} rvalue", at);
        match rvalue {
            Rvalue::Use(operand) => {
                let found = self.operand_type(operand, at);
                self.expect(found, ty, &what);
            }
            Rvalue::Borrow { mutable, place, .. } => {
                if let Some(referent) = self.place_type(place, at) {
                    let found = Type::Reference {
                        mutable: *mutable,
                        inner: Box::new(referent),
                    };
                    self.expect(Some(found), ty, &what);
                }
            }
            // A bit operator works on two `Int`s, two `Long`s or two `Boolean`s, a shift on a
            // value and an `Int` count (D7 of `numeric-tower`).
            Rvalue::Bits(operator, left, right) => {
                if !matches!(ty, Type::Int | Type::Long | Type::Bool) {
                    self.report(format!("{} computes bits of a {}", what, ty));
                }
                let found = self.operand_type(left, at);
                self.expect(found, ty, &what);
                let count = matches!(
                    operator,
                    BitOperator::ShiftLeft
                        | BitOperator::ShiftRight
                        | BitOperator::ShiftRightArithmetic
                );
                let found = self.operand_type(right, at);
                self.expect(found, if count { &Type::Int } else { ty }, &what);
            }
            Rvalue::Binary(operator, left, right) => {
                let left = self.operand_type(left, at);
                let right = self.operand_type(right, at);
                if let (Some(left), Some(right)) = (&left, &right) {
                    // An interface value is a word, held as an `Any` where its type is erased:
                    // the two compare as words (D2 of `interfaces-and-inheritance`).
                    let word = |ty: &Type| -> Type {
                        match ty {
                            Type::Reference { mutable, inner }
                                if matches!(inner.as_ref(), Type::Interface { .. }) =>
                            {
                                Type::Reference {
                                    mutable: *mutable,
                                    inner: Box::new(Type::Any),
                                }
                            }
                            Type::Interface { .. } => Type::Any,
                            other => other.clone(),
                        }
                    };
                    if left != right && word(left) != word(right) {
                        self.report(format!(
                            "{} compares or combines a {} and a {}",
                            at, left, right
                        ));
                    }
                }
                let result = match operator {
                    BinaryOperator::Add
                    | BinaryOperator::Subtract
                    | BinaryOperator::Multiply
                    | BinaryOperator::Divide
                    | BinaryOperator::Remainder => match left {
                        // Concatenation reads its non-`Copy` operands through borrows (D14).
                        Some(Type::Reference {
                            mutable: false,
                            inner,
                        }) => Some(*inner),
                        other => other,
                    },
                    _ => Some(Type::Bool),
                };
                self.expect(result, ty, &what);
            }
            Rvalue::Template(parts) => {
                // A template reads strings through shared borrows and scalars by value (D10 of
                // `string-templates`).
                self.expect(Some(Type::String), ty, &what);
                for part in parts {
                    let TemplatePart::Value(operand) = part else {
                        continue;
                    };
                    match self.operand_type(operand, at) {
                        Some(ty) if ty.is_scalar() => {}
                        None => {}
                        Some(Type::Reference {
                            mutable: false,
                            inner,
                        }) if *inner == Type::String => {}
                        Some(other) => {
                            self.report(format!("{} inserts a {} into a template", at, other))
                        }
                    }
                }
            }
            // A value kept by the composition gives a shared reference to it (legacy `&T`), or a
            // lent heap function value (`shared-function-values` D10), in composable code only.
            Rvalue::Keep(operand) => {
                let found = self.operand_type(operand, at);
                match ty {
                    Type::Reference {
                        mutable: false,
                        inner,
                    } => self.expect(found, inner, &what),
                    Type::Fn { .. } => self.expect(found, ty, &what),
                    _ => self.report(format!("{} keeps a value as a {}", at, ty)),
                }
                if !self.body.is_compose {
                    self.report(format!("{} keeps a value outside composable code", at));
                }
            }
            Rvalue::Unary(operator, operand) => {
                let found = self.operand_type(operand, at);
                let result = match operator {
                    UnaryOperator::Not => Some(Type::Bool),
                    UnaryOperator::Negate => found,
                };
                self.expect(result, ty, &what);
            }
            // A conversion is between two number types (D4 of `numeric-tower`).
            Rvalue::Convert(operand) => {
                let found = self.operand_type(operand, at);
                let convertible = |ty: &Type| ty.is_number() || *ty == Type::Char;
                if found.as_ref().is_some_and(|found| !convertible(found)) || !convertible(ty) {
                    self.report(format!(
                        "{} converts {} to {}",
                        at,
                        found.map_or_else(|| "?".to_string(), |t| t.to_string()),
                        ty
                    ));
                }
            }
            Rvalue::Discriminant(place) => {
                if let Some(subject) = self.place_type(place, at) {
                    if !matches!(
                        subject,
                        Type::Enum { .. } | Type::EnumClass(_) | Type::Nullable(_)
                    ) {
                        self.report(format!("{} reads the discriminant of a {}", at, subject));
                    }
                }
                self.expect(Some(Type::Int), ty, &what);
            }
            // A share is taken of a share or of a nullable of one, and gives its type (D3 of
            // `classes`); and of a word, which an interface value is (D3 of
            // `interfaces-and-inheritance`).
            Rvalue::Share(place) => {
                let found = self.place_type(place, at);
                if let Some(found) = &found {
                    let shared = match found {
                        Type::Nullable(inner) => inner.as_ref(),
                        other => other,
                    };
                    // And of a string, an immutable object (D1 of `strings-as-objects`).
                    // And of a value of a type parameter shared as its bound (D10 of
                    // `generic-classes`), which each instance resolves.
                    // And of a runtime array (D3 of `kotlin-collections`), counted like a
                    // string; and of a function value (D3 of `shared-function-values`),
                    // lowered as a promoting share.
                    if !matches!(
                        shared,
                        Type::Rc(_) | Type::Any | Type::String | Type::Fn { .. }
                    ) && !found.is_shared_word()
                        && !found.is_array_value()
                    {
                        self.report(format!("{} shares a {}, which is no share", at, found));
                    }
                }
                self.expect(found, ty, &what);
            }
            Rvalue::Aggregate(kind, operands) => {
                // Fields have their declared types with the type arguments substituted.
                let fields = match kind {
                    AggregateKind::Struct { id, arguments } => self
                        .types
                        .instantiated_fields(id, arguments)
                        .map(|f| f.into_iter().map(|(_, _, ty)| ty).collect::<Vec<_>>()),
                    AggregateKind::Variant {
                        enum_id,
                        index,
                        arguments,
                    } => self
                        .types
                        .instantiated_variants(enum_id, arguments)
                        .and_then(|variants| variants.into_iter().nth(*index))
                        .map(|(_, payloads)| payloads),
                };
                let found = kind.ty();
                self.expect(Some(found), ty, &what);
                match fields {
                    Some(fields) if fields.len() == operands.len() => {
                        for (index, (operand, field)) in operands.iter().zip(&fields).enumerate() {
                            let found = self.operand_type(operand, at);
                            self.expect(found, field, &format!("{} field {}", at, index));
                        }
                    }
                    Some(fields) => {
                        let message = format!(
                            "{} builds {} fields of an aggregate with {}",
                            at,
                            operands.len(),
                            fields.len()
                        );
                        self.report(message);
                    }
                    None => {
                        for operand in operands {
                            self.operand_type(operand, at);
                        }
                    }
                }
            }
            Rvalue::WrapNullable(operand) => {
                let found = self.operand_type(operand, at).map(Type::nullable);
                self.expect(found, ty, &what);
            }
            Rvalue::Subtype(operand) => {
                if let Some(found) = self.operand_type(operand, at) {
                    if &found == ty {
                        self.report(format!("{} converts a {} to itself", at, ty));
                    }
                }
            }
            // A box gives a word from a value that has a word form and is not one already (D6
            // of `uniform-words`). The form is the one the type alone gives
            // (`Type::has_word_form`): that a share may carry loans is the type checker's
            // rule, applied where a conversion is written. A body is also validated as an
            // instance, where a share of a type argument (`Rc<T>` at `T = () -> Int`) is a
            // share of a value that holds no borrow, as no type argument does (`generics`).
            Rvalue::Box(operand) => {
                if !ty.is_word() {
                    self.report(format!("{} boxes into a {}", at, ty));
                }
                if let Some(found) = self.operand_type(operand, at) {
                    let nullable = matches!(found, Type::Nullable(_));
                    // A box of a word into the same word, or of an `Any` into an `Any?`, is the
                    // word: an instance of a generic function at `Any?` or at `Any` (D11 of
                    // `generic-classes`).
                    let same_word = found == *ty || (found == Type::Any && ty.is_word());
                    // `null` alone, an instance at `Nothing?`, is the null word of an `Any?`.
                    let null_alone = matches!(&found, Type::Nullable(inner) if **inner == Type::Nothing)
                        && *ty != Type::Any;
                    if null_alone {
                        // The null word.
                    } else if (found.is_word() && !same_word)
                        || (!found.is_word() && !found.has_word_form())
                        || (nullable && *ty == Type::Any)
                    {
                        self.report(format!("{} boxes a {} into a {}", at, found, ty));
                    }
                }
            }
            // An unbox reads a word in place, through a shared borrow, when its result is
            // `Copy`, and consumes the word otherwise (D7 of `uniform-words`).
            // A cast whose result is only read through is a borrow (owner's decision 1 of
            // `kotlin-collections` after its tasks 5.1 to 5.3): a shared borrow of a word, tested
            // in place, gives a shared borrow of the class object it holds.
            Rvalue::Unbox(operand) if matches!(ty, Type::Reference { mutable: false, .. }) => {
                let Type::Reference { inner: class, .. } = ty else {
                    unreachable!()
                };
                if !matches!(class.as_ref(), Type::Rc(_)) || !self.types.is_object_reference(class)
                {
                    self.report(format!("{} unboxes a borrow into a {}", at, ty));
                }
                match self.operand_type(operand, at) {
                    Some(Type::Reference {
                        mutable: false,
                        inner,
                    }) if inner.is_word() || self.is_object_word(&inner) => {}
                    Some(found) => {
                        self.report(format!("{} unboxes a {} into a {}", at, found, ty));
                    }
                    None => {}
                }
            }
            Rvalue::Unbox(operand) | Rvalue::UnboxOrNull(operand) => {
                let safe = matches!(rvalue, Rvalue::UnboxOrNull(_));
                if !(ty.has_word_form() || self.is_object_word(ty))
                    || (safe && !matches!(ty, Type::Nullable(_)))
                {
                    self.report(format!("{} unboxes into a {}", at, ty));
                }
                if let Some(found) = self.operand_type(operand, at) {
                    let fits = match &found {
                        Type::Reference {
                            mutable: false,
                            inner,
                        } => {
                            // A word read in place into a shared value takes a reference
                            // (D3 of `generic-classes`).
                            inner.is_word() || self.is_object_word(inner)
                        }
                        other => {
                            (other.is_word() || self.is_object_word(other))
                                && !self.types.is_copy(ty)
                        }
                    };
                    if !fits {
                        self.report(format!("{} unboxes a {} into a {}", at, found, ty));
                    }
                }
            }
            Rvalue::IsType(operand, tested) => {
                if !tested.has_word_form() && !self.is_object_word(tested) {
                    self.report(format!("{} tests for a {}", at, tested));
                }
                match self.operand_type(operand, at) {
                    Some(Type::Reference {
                        mutable: false,
                        inner,
                    }) if inner.is_word() || self.is_object_word(&inner) => {}
                    Some(found) => self.report(format!("{} tests a {} for a type", at, found)),
                    None => {}
                }
                self.expect(Some(Type::Bool), ty, &what);
            }
            Rvalue::Closure { body, captures } => {
                let found: Vec<Option<Type>> = captures
                    .iter()
                    .map(|capture| match capture {
                        Capture::Borrowed(place) | Capture::Pointer(place) => {
                            self.place_type(place, at)
                        }
                        Capture::Owned(operand) => self.operand_type(operand, at),
                    })
                    .collect();
                match self.file.bodies.get(*body) {
                    Some(closure) if closure.owner.is_closure() => {
                        // Each capture has its capture local's type, and in elaborated MIR the
                        // closure records `Owned` exactly for the captures it moves or copies.
                        for (index, (capture, found)) in captures.iter().zip(&found).enumerate() {
                            let local = LocalId((closure.argument_count + 1 + index) as u32);
                            if let (Some(found), Some(declared)) =
                                (found, closure.locals.get(local))
                            {
                                if found != &declared.ty {
                                    self.report(format!(
                                        "{} captures a {} for the capture local _{} of type {}",
                                        at, found, local.0, declared.ty
                                    ));
                                }
                            }
                            if self.file.phase == MirPhase::Elaborated {
                                // A pointer capture's mode is `Pointer` (D7 of
                                // `composable-arguments-outlive`).
                                let expected = match capture {
                                    Capture::Pointer(_) => CaptureMode::Pointer,
                                    _ if capture.is_owned() => CaptureMode::Owned,
                                    _ => CaptureMode::Shared,
                                };
                                let owned = closure.capture_modes.get(index).is_some_and(|mode| {
                                    matches!(mode, CaptureMode::Owned | CaptureMode::Pointer)
                                });
                                let matches = match expected {
                                    CaptureMode::Shared => !owned,
                                    mode => closure.capture_modes.get(index) == Some(&mode),
                                };
                                if !matches {
                                    self.report(format!(
                                        "{} capture {} is {} but its mode says otherwise",
                                        at,
                                        index,
                                        if capture.is_owned() {
                                            "owned"
                                        } else {
                                            "borrowed"
                                        }
                                    ));
                                }
                            }
                        }
                        if closure.capture_count != captures.len() {
                            let message = format!(
                                "{} captures {} places for a closure with {} captures",
                                at,
                                captures.len(),
                                closure.capture_count
                            );
                            self.report(message);
                        }
                        if let Type::Fn {
                            params,
                            ret,
                            is_compose,
                            ..
                        } = ty
                        {
                            let mut arguments: Vec<Type> = closure
                                .arguments()
                                .map(|l| closure.locals[l].ty.clone())
                                .collect();
                            // A composed composable closure also takes the composer and its
                            // change words (D19 of `compose-transform`).
                            if *is_compose
                                && self.file.phase.is_composed()
                                && arguments.len() > params.len()
                                && arguments[params.len()..].iter().all(|ty| *ty == Type::Long)
                            {
                                arguments.truncate(params.len());
                            }
                            if &arguments != params || closure.return_type() != ret.as_ref() {
                                self.report(format!("{} builds a closure of another type", at));
                            }
                        } else {
                            self.report(format!("{} builds a closure into a {}", at, ty));
                        }
                    }
                    _ => self.report(format!("{} builds a closure of body {}", at, body.0)),
                }
            }
            Rvalue::TryResult => {}
            Rvalue::CaughtError => {
                self.expect(Some(Type::Any), ty, &what);
            }
            Rvalue::ErrorMatches(place, _) | Rvalue::ErrorIsFatal(place) => {
                let found = self.place_type(place, at);
                self.expect(found, &Type::Any, &format!("{} error", at));
                self.expect(Some(Type::Bool), ty, &what);
            }
            Rvalue::TakeNullable(place) => {
                if let Some(found) = self.place_type(place, at) {
                    if let Type::Nullable(inner) = &found {
                        if &found != ty {
                            self.expect(Some(inner.as_ref().clone()), ty, &what);
                        }
                    } else {
                        self.report(format!("{} takes from non-nullable {}", at, found));
                    }
                }
            }
        }
    }

    /// The forward storage dataflow: a local must be live (on every path) where it is used,
    /// must not be live (on any path) where it is marked live, and must be dead on every path
    /// to a return. The return place, the arguments and the captures are exempt.
    fn storage(&mut self) {
        let body = self.body;
        let count = body.locals.len();
        let blocks = body.blocks.len();
        // Per block entry: (maybe live, must live); `None` until reached.
        let mut entry: Vec<Option<(Vec<bool>, Vec<bool>)>> = vec![None; blocks];
        entry[0] = Some((vec![false; count], vec![false; count]));
        let mut queue = VecDeque::from([BlockId(0)]);
        while let Some(block) = queue.pop_front() {
            let (mut maybe, mut must) = entry[block.index()]
                .clone()
                .expect("queued blocks are reached");
            for statement in &body.blocks[block].statements {
                match &statement.kind {
                    StatementKind::StorageLive(local) => {
                        maybe[local.index()] = true;
                        must[local.index()] = true;
                    }
                    StatementKind::StorageDead(local) => {
                        maybe[local.index()] = false;
                        must[local.index()] = false;
                    }
                    _ => {}
                }
            }
            for target in body.blocks[block].terminator.kind.successors() {
                let changed = match &mut entry[target.index()] {
                    None => {
                        entry[target.index()] = Some((maybe.clone(), must.clone()));
                        true
                    }
                    Some((target_maybe, target_must)) => {
                        let mut changed = false;
                        for i in 0..count {
                            if maybe[i] && !target_maybe[i] {
                                target_maybe[i] = true;
                                changed = true;
                            }
                            if !must[i] && target_must[i] {
                                target_must[i] = false;
                                changed = true;
                            }
                        }
                        changed
                    }
                };
                if changed {
                    queue.push_back(target);
                }
            }
        }
        for (block, data) in body.blocks.iter() {
            let Some((mut maybe, mut must)) = entry[block.index()].clone() else {
                continue;
            };
            for (index, statement) in data.statements.iter().enumerate() {
                let at = format!("bb{}[{}]", block.0, index);
                let mut used = Vec::new();
                match &statement.kind {
                    StatementKind::StorageLive(local) => {
                        if maybe[local.index()] {
                            self.report(format!(
                                "{} marks _{} live while it may be live",
                                at, local.0
                            ));
                        }
                        maybe[local.index()] = true;
                        must[local.index()] = true;
                    }
                    StatementKind::StorageDead(local) => {
                        maybe[local.index()] = false;
                        must[local.index()] = false;
                    }
                    StatementKind::Assign(place, rvalue) => {
                        used_by_place(place, &mut used);
                        used_by_rvalue(rvalue, &mut used);
                    }
                    StatementKind::Read(place)
                    | StatementKind::KeepShare(place)
                    | StatementKind::CheckInitialized { place, .. } => {
                        used_by_place(place, &mut used)
                    }
                    StatementKind::Destructure { source, parts, .. } => {
                        used.push(*source);
                        used.extend(parts.iter().map(|(_, target)| *target));
                    }
                    StatementKind::GroupStart(_) | StatementKind::GroupEnd(_) => {}
                    StatementKind::WriteOut { value, .. } => used_by_operand(value, &mut used),
                    access => used_by_access(access, &mut used),
                }
                self.check_live(&used, &must, &at);
            }
            let at = format!("bb{}[terminator]", block.0);
            let mut used = Vec::new();
            match &data.terminator.kind {
                TerminatorKind::SwitchInt { value, .. } => used_by_operand(value, &mut used),
                TerminatorKind::Call {
                    callee,
                    arguments,
                    destination,
                    ..
                } => {
                    if let Callee::Value(place, _) = callee {
                        used_by_place(place, &mut used);
                    }
                    for argument in arguments {
                        used_by_operand(argument, &mut used);
                    }
                    used_by_place(destination, &mut used);
                }
                TerminatorKind::ProtectedCall {
                    captures,
                    result_slot,
                    return_slot,
                    ..
                } => {
                    for capture in captures {
                        used_by_place(capture, &mut used);
                    }
                    if let Some(slot) = result_slot {
                        used.push(*slot);
                    }
                    if let Some(slot) = return_slot {
                        used.push(*slot);
                    }
                }
                TerminatorKind::Drop { place, .. } => used_by_place(place, &mut used),
                TerminatorKind::Remembered {
                    composer,
                    destination,
                    ..
                } => {
                    used_by_operand(composer, &mut used);
                    used_by_place(destination, &mut used);
                }
                TerminatorKind::Return => {
                    for (local, live) in maybe.iter().enumerate() {
                        if *live && !body.is_unmarked(LocalId(local as u32)) {
                            self.report(format!("{} returns while _{} may be live", at, local));
                        }
                    }
                }
                TerminatorKind::Goto(_) | TerminatorKind::Unreachable => {}
            }
            self.check_live(&used, &must, &at);
        }
    }

    fn check_live(&mut self, used: &[LocalId], must: &[bool], at: &str) {
        for local in used {
            if !self.body.is_unmarked(*local) && !must[local.index()] {
                self.report(format!("{} uses _{} while it may be dead", at, local.0));
            }
        }
    }
}

/// Pushes onto `used` the locals an access statement names: its place's, its record and its
/// holder, or the records it ends.
fn used_by_access(statement: &StatementKind, used: &mut Vec<crate::LocalId>) {
    match statement {
        StatementKind::BeginAccess {
            place,
            record,
            holder,
            ..
        } => {
            used_by_place(place, used);
            used.push(*record);
            used.extend(*holder);
        }
        StatementKind::AccessDepth { record, holder } => {
            used.push(*record);
            used.extend(*holder);
        }
        StatementKind::EndAccesses { start, end, .. } => {
            used.push(*start);
            used.extend(*end);
        }
        _ => {}
    }
}

fn used_by_place(place: &Place, used: &mut Vec<LocalId>) {
    used.push(place.local);
}

fn used_by_operand(operand: &Operand, used: &mut Vec<LocalId>) {
    if let Some(place) = operand.place() {
        used_by_place(place, used);
    }
}

fn used_by_rvalue(rvalue: &Rvalue, used: &mut Vec<LocalId>) {
    match rvalue {
        Rvalue::Use(operand)
        | Rvalue::Unary(_, operand)
        | Rvalue::Convert(operand)
        | Rvalue::Box(operand)
        | Rvalue::Unbox(operand)
        | Rvalue::UnboxOrNull(operand)
        | Rvalue::IsType(operand, _)
        | Rvalue::WrapNullable(operand)
        | Rvalue::Subtype(operand)
        | Rvalue::Keep(operand) => used_by_operand(operand, used),
        Rvalue::Binary(_, left, right) | Rvalue::Bits(_, left, right) => {
            used_by_operand(left, used);
            used_by_operand(right, used);
        }
        Rvalue::Borrow { place, .. } | Rvalue::Discriminant(place) | Rvalue::Share(place) => {
            used_by_place(place, used)
        }
        Rvalue::Aggregate(_, operands) => {
            for operand in operands {
                used_by_operand(operand, used);
            }
        }
        Rvalue::Closure { captures, .. } => {
            for capture in captures {
                match capture {
                    Capture::Borrowed(place) | Capture::Pointer(place) => {
                        used_by_place(place, used)
                    }
                    Capture::Owned(operand) => used_by_operand(operand, used),
                }
            }
        }
        Rvalue::Template(_) => {
            for operand in rvalue.template_operands() {
                used_by_operand(operand, used);
            }
        }
        Rvalue::TryResult | Rvalue::CaughtError => {}
        Rvalue::ErrorMatches(place, _)
        | Rvalue::ErrorIsFatal(place)
        | Rvalue::TakeNullable(place) => used_by_place(place, used),
    }
}

#[cfg(test)]
mod tests {
    use crate::dump::tests::{elaborated_file, local, small_file, statement, terminator};
    use crate::mir::*;
    use prism_typed_tree::{BinaryOperator, Type};

    fn body(file: &mut MirFile) -> &mut Body {
        &mut file.bodies[BodyId(0)]
    }

    fn violations(file: &MirFile) -> String {
        file.validate().join("\n")
    }

    fn assert_reports(file: &MirFile, expected: &str) {
        let violations = violations(file);
        assert!(
            violations.contains(expected),
            "expected a violation containing {:?}, got:\n{}",
            expected,
            violations
        );
    }

    #[test]
    fn a_well_formed_body_has_no_violation() {
        assert_eq!(violations(&small_file()), "");
    }

    #[test]
    fn unreachable_blocks_and_missing_targets_are_reported() {
        let mut file = small_file();
        body(&mut file).blocks.alloc(BasicBlock {
            statements: vec![],
            terminator: terminator(TerminatorKind::Return),
        });
        assert_reports(&file, "bb2 is not reachable from bb0");
        let mut file = small_file();
        body(&mut file).blocks[BlockId(0)].terminator =
            terminator(TerminatorKind::Goto(BlockId(7)));
        assert_reports(&file, "bb0 jumps to bb7, which does not exist");
    }

    #[test]
    fn undeclared_locals_and_bad_projections_are_reported() {
        let mut file = small_file();
        body(&mut file).blocks[BlockId(0)].statements[2] =
            statement(StatementKind::Read(Place::local(LocalId(9))));
        assert_reports(&file, "uses _9, which is not declared");
        let mut file = small_file();
        body(&mut file).blocks[BlockId(0)].statements[2] = statement(StatementKind::Read(
            Place::local(LocalId(1)).project(Projection::Payload),
        ));
        assert_reports(&file, "projects Payload out of a &User");
    }

    #[test]
    fn template_rvalues_are_printed_and_checked() {
        let template = |parts| {
            let mut file = small_file();
            body(&mut file).blocks[BlockId(0)].statements[3] = statement(StatementKind::assign(
                Place::return_place(),
                Rvalue::Template(parts),
            ));
            file
        };
        let valid = template(vec![
            TemplatePart::Text("n = ".to_string()),
            TemplatePart::Value(Operand::Constant(Constant::Int(7))),
            TemplatePart::Text("!".to_string()),
        ]);
        assert_eq!(violations(&valid), "");
        assert!(
            valid
                .dump()
                .contains(r#"_0 = template("n = ", const 7, "!")"#),
            "{}",
            valid.dump()
        );
        // A string part is read through a shared borrow, never by value.
        let moved = template(vec![TemplatePart::Value(Operand::Move(
            Place::local(LocalId(2)),
            prism_ast::Span::default(),
        ))]);
        assert_reports(&moved, "inserts a String into a template");
    }

    #[test]
    fn ill_typed_rvalues_are_reported() {
        let mut file = small_file();
        body(&mut file).blocks[BlockId(0)].statements[1] = statement(StatementKind::assign(
            Place::local(LocalId(2)),
            Rvalue::Use(Operand::Constant(Constant::Int(1))),
        ));
        assert_reports(&file, "rvalue has type Int, expected String");
        let mut file = small_file();
        body(&mut file).blocks[BlockId(0)].statements[1] = statement(StatementKind::assign(
            Place::local(LocalId(2)),
            Rvalue::Subtype(Operand::Constant(Constant::String("x".to_string()))),
        ));
        assert_reports(&file, "converts a String to itself");
        let mut file = small_file();
        body(&mut file).blocks[BlockId(0)].statements[3] = statement(StatementKind::assign(
            Place::return_place(),
            Rvalue::Use(Operand::Copy(
                Place::local(LocalId(2)),
                prism_ast::Span::default(),
            )),
        ));
        assert_reports(&file, "copies a String, which is not Copy");
        let mut file = small_file();
        body(&mut file).blocks[BlockId(0)].statements[1] = statement(StatementKind::assign(
            Place::local(LocalId(2)),
            Rvalue::Binary(
                BinaryOperator::Add,
                Operand::Constant(Constant::Int(1)),
                Operand::Constant(Constant::Bool(true)),
            ),
        ));
        assert_reports(&file, "combines a Int and a Bool");
    }

    #[test]
    fn bad_terminators_are_reported() {
        let mut file = small_file();
        body(&mut file).blocks[BlockId(1)].terminator = terminator(TerminatorKind::SwitchInt {
            value: Operand::Constant(Constant::String("x".to_string())),
            targets: vec![],
            otherwise: BlockId(1),
        });
        assert_reports(&file, "switches on a String");
        let mut file = small_file();
        body(&mut file).blocks[BlockId(0)].terminator = terminator(TerminatorKind::Drop {
            place: Place::local(LocalId(1)),
            target: BlockId(1),
        });
        assert_reports(&file, "drops a &User, which needs no drop");
        let mut file = small_file();
        body(&mut file).blocks[BlockId(0)].terminator = terminator(TerminatorKind::Call {
            callee: Callee::Function(prism_typed_tree::DeclarationPath::new("main", "g")),
            arguments: vec![Operand::Constant(Constant::Int(1))],
            parameters: vec![Type::String],
            parameter_kinds: vec![ParameterKind::Plain],
            inline_parameters: crate::InlineParameters::NONE,
            type_arguments: Vec::new(),
            destination: Place::local(LocalId(2)),
            target: None,
            is_compose: false,
            owned_parameters: crate::OwnedParameters::None,
        });
        assert_reports(&file, "operand 0 has type Int, expected String");
        assert_reports(&file, "has a String destination and no successor");
    }

    fn parameter_t() -> Type {
        Type::Parameter(prism_typed_tree::TypeParameter {
            index: 0,
            name: "T".to_string(),
            bound: None,
            ..Default::default()
        })
    }

    #[test]
    fn substituted_call_operands_and_foreign_type_parameters_are_checked() {
        // `g<String>(1)` for `fun <T> g(x: T)`: the operand must be a `String`.
        let mut file = small_file();
        body(&mut file).blocks[BlockId(0)].terminator = terminator(TerminatorKind::Call {
            callee: Callee::Function(prism_typed_tree::DeclarationPath::new("main", "g")),
            arguments: vec![Operand::Constant(Constant::Int(1))],
            parameters: vec![parameter_t()],
            parameter_kinds: vec![ParameterKind::Plain],
            inline_parameters: crate::InlineParameters::NONE,
            type_arguments: vec![Type::String],
            destination: Place::local(LocalId(2)),
            target: Some(BlockId(1)),
            is_compose: false,
            owned_parameters: crate::OwnedParameters::None,
        });
        assert_reports(
            &file,
            "the body records that it requests instances: false, but its calls say true",
        );
        body(&mut file).requests_instances = true;
        assert_reports(&file, "operand 0 has type Int, expected String");
        let mut file = small_file();
        body(&mut file).locals[LocalId(2)].ty = parameter_t();
        assert_reports(
            &file,
            "_2 mentions type parameter T, which the body does not declare",
        );
    }

    #[test]
    fn ill_typed_box_built_ins_are_reported() {
        let call = |builtin, argument, parameter, type_arguments| {
            terminator(TerminatorKind::Call {
                callee: Callee::Builtin(builtin),
                arguments: vec![argument],
                parameters: vec![parameter],
                parameter_kinds: vec![ParameterKind::Plain],
                inline_parameters: crate::InlineParameters::NONE,
                type_arguments,
                destination: Place::local(LocalId(2)),
                target: Some(BlockId(1)),
                is_compose: false,
                owned_parameters: crate::OwnedParameters::None,
            })
        };
        let mut file = small_file();
        body(&mut file).blocks[BlockId(0)].terminator = call(
            prism_typed_tree::BuiltinFunction::HeapAllocate,
            Operand::Constant(Constant::Int(1)),
            parameter_t(),
            vec![Type::Int],
        );
        assert_reports(&file, "destination has type String, expected Heap<Int>");
        let mut file = small_file();
        body(&mut file).blocks[BlockId(0)].terminator = call(
            prism_typed_tree::BuiltinFunction::Unbox,
            Operand::Constant(Constant::Int(1)),
            Type::Int,
            vec![],
        );
        assert_reports(&file, "unboxes an operand that is not moved");
        assert_reports(&file, "unboxes a Int");
    }

    #[test]
    fn local_order_is_checked() {
        let mut file = small_file();
        body(&mut file).locals[LocalId(1)].kind = LocalKind::User;
        assert_reports(
            &file,
            "_1 is a User local in the position of a Argument local",
        );
        let mut file = small_file();
        body(&mut file).capture_count = 1;
        body(&mut file).locals[LocalId(2)].kind = LocalKind::Capture;
        assert_reports(&file, "1 captures outside a closure");
    }

    #[test]
    fn storage_violations_are_reported() {
        // A use before `storage_live`.
        let mut file = small_file();
        body(&mut file).blocks[BlockId(0)].statements.swap(0, 1);
        assert_reports(&file, "bb0[0] uses _2 while it may be dead");
        // Marked live twice.
        let mut file = small_file();
        body(&mut file).blocks[BlockId(1)]
            .statements
            .insert(0, statement(StatementKind::StorageLive(LocalId(2))));
        assert_reports(&file, "marks _2 live while it may be live");
        // Live at the return.
        let mut file = small_file();
        body(&mut file).blocks[BlockId(1)].statements.clear();
        assert_reports(&file, "returns while _2 may be live");
        // Used without ever being marked live.
        let mut file = small_file();
        let user = file.bodies[BodyId(0)].locals[LocalId(1)].ty.clone();
        let b = body(&mut file);
        let flag = b
            .locals
            .alloc(local(Type::Bool, LocalKind::Temporary, None));
        let _ = user;
        b.blocks[BlockId(0)].statements.insert(
            0,
            statement(StatementKind::assign(
                Place::local(flag),
                Rvalue::Use(Operand::Constant(Constant::Bool(true))),
            )),
        );
        assert_reports(&file, "bb0[0] uses _3 while it may be dead");
        // Arguments are never marked.
        let mut file = small_file();
        body(&mut file).blocks[BlockId(0)]
            .statements
            .push(statement(StatementKind::StorageLive(LocalId(1))));
        assert_reports(&file, "marks _1, a return place, argument or capture");
    }

    #[test]
    fn moves_through_a_dereference_are_reported() {
        let mut file = small_file();
        body(&mut file).blocks[BlockId(0)].statements[3] = statement(StatementKind::assign(
            Place::return_place(),
            Rvalue::Use(Operand::Move(
                Place::local(LocalId(1))
                    .project(Projection::Deref)
                    .project(Projection::Field(0)),
                prism_ast::Span::default(),
            )),
        ));
        assert_reports(&file, "bb0[3] moves out of a dereference");
    }

    #[test]
    fn a_well_formed_elaborated_body_has_no_violation() {
        assert_eq!(violations(&elaborated_file()), "");
    }

    #[test]
    fn drop_flag_violations_are_reported() {
        let flag = LocalId(3);
        // A drop flag in MIR that is not elaborated.
        let mut file = elaborated_file();
        file.phase = MirPhase::Built;
        assert_reports(&file, "_3 is a drop flag in MIR that is not elaborated");
        // Not a `Bool`.
        let mut file = elaborated_file();
        body(&mut file).locals[flag].ty = Type::Int;
        assert_reports(&file, "the drop flag _3 has type Int");
        // Storage-marked.
        let mut file = elaborated_file();
        body(&mut file).blocks[BlockId(0)]
            .statements
            .push(statement(StatementKind::StorageLive(flag)));
        assert_reports(&file, "marks _3, a return place, argument or capture");
        // Assigned other than a constant.
        let mut file = elaborated_file();
        body(&mut file).blocks[BlockId(0)].statements[0] = statement(StatementKind::assign(
            Place::local(flag),
            Rvalue::Unary(
                prism_typed_tree::UnaryOperator::Not,
                Operand::Constant(Constant::Bool(true)),
            ),
        ));
        assert_reports(
            &file,
            "bb0[0] assigns the drop flag _3 other than a constant",
        );
        // Read outside a switch.
        let mut file = elaborated_file();
        body(&mut file).blocks[BlockId(0)]
            .statements
            .push(statement(StatementKind::Read(Place::local(flag))));
        assert_reports(&file, "uses the drop flag _3 outside a switch");
        // Dropped.
        let mut file = elaborated_file();
        body(&mut file).blocks[BlockId(2)].terminator = terminator(TerminatorKind::Drop {
            place: Place::local(flag),
            target: BlockId(1),
        });
        assert_reports(
            &file,
            "bb2[terminator] uses the drop flag _3 outside a switch",
        );
    }

    /// `g` building a closure that captures `n`, lowered from source.
    fn closure_file() -> MirFile {
        let source = "inline fun run(f: () -> Int): Int = f()\nfun g(n: Int): Int = run { n }\n";
        let file = prism_parser::parse_source(source).expect("the source parses");
        let mut checker = prism_typechecker::TypeChecker::new(None, "main").with_library_imports();
        let tree = checker.check_module(&file);
        assert!(checker.errors.is_empty(), "{:?}", checker.errors);
        crate::lower_file(&tree)
    }

    fn closure_body(file: &mut MirFile) -> &mut Body {
        let (id, _) = file
            .bodies
            .iter()
            .find(|(_, body)| matches!(body.owner, BodyOwner::Closure { .. }))
            .expect("a closure body");
        &mut file.bodies[id]
    }

    #[test]
    fn capture_modes_are_checked_by_phase() {
        let mut file = closure_file();
        assert_eq!(violations(&file), "");
        closure_body(&mut file).capture_modes = vec![CaptureMode::Shared];
        assert_reports(&file, "1 capture modes for 1 captures in built MIR");
        let mut file = closure_file();
        file.phase = MirPhase::Elaborated;
        assert_reports(&file, "0 capture modes for 1 captures in elaborated MIR");
        closure_body(&mut file).capture_modes = vec![CaptureMode::Mutable];
        assert_eq!(violations(&file), "");
        closure_body(&mut file).capture_modes = vec![CaptureMode::Mutable, CaptureMode::Shared];
        assert_reports(&file, "2 capture modes for 1 captures in elaborated MIR");
    }

    #[test]
    fn moves_of_a_capture_are_reported() {
        let mut file = closure_file();
        let closure = closure_body(&mut file);
        let capture = LocalId((closure.argument_count + 1) as u32);
        closure.blocks[BlockId(0)]
            .statements
            .push(statement(StatementKind::assign(
                Place::return_place(),
                Rvalue::Use(Operand::Move(
                    Place::local(capture),
                    prism_ast::Span::default(),
                )),
            )));
        assert_reports(&file, "moves out of the capture _1");
    }

    #[test]
    fn elaborated_closure_values_print_their_capture_modes() {
        let mut file = closure_file();
        assert!(
            file.dump().contains("closure main::g#closure0 [_1]"),
            "{}",
            file.dump()
        );
        file.phase = MirPhase::Elaborated;
        closure_body(&mut file).capture_modes = vec![CaptureMode::Shared];
        assert!(
            file.dump().contains("closure main::g#closure0 [&_1]"),
            "{}",
            file.dump()
        );
        closure_body(&mut file).capture_modes = vec![CaptureMode::Mutable];
        assert!(
            file.dump().contains("closure main::g#closure0 [&mut _1]"),
            "{}",
            file.dump()
        );
    }

    /// Adds the region `if 0 then` to the small file's body, started at the top of bb0, and
    /// ended in bb1 when `end` holds.
    fn with_region(file: &mut MirFile, end: bool) {
        let body = body(file);
        let group = body.groups.alloc(GroupRegion {
            parent: None,
            step: GroupStep::If {
                ordinal: 0,
                branch: 0,
            },
            span: prism_ast::Span::default(),
            continued: false,
        });
        body.blocks[BlockId(0)]
            .statements
            .insert(0, statement(StatementKind::GroupStart(group)));
        if end {
            body.blocks[BlockId(1)]
                .statements
                .push(statement(StatementKind::GroupEnd(group)));
        }
    }

    #[test]
    fn well_nested_regions_have_no_violation_and_print() {
        let mut file = small_file();
        body(&mut file).is_compose = true;
        with_region(&mut file, true);
        assert_eq!(violations(&file), "");
        let dump = file.dump();
        assert!(dump.contains("group_start g0 /* if 0 then */"), "{}", dump);
        assert!(dump.contains("group_end g0"), "{}", dump);
    }

    #[test]
    fn an_unclosed_region_is_reported() {
        let mut file = small_file();
        body(&mut file).is_compose = true;
        with_region(&mut file, false);
        assert_reports(&file, "returns while g0 is open");
    }

    #[test]
    fn a_region_in_a_plain_body_is_reported() {
        let mut file = small_file();
        with_region(&mut file, true);
        assert_reports(&file, "a region marker outside a composable body");
    }

    /// A composed body by hand: `compose fun f($composer: Long, $changed: Long)` that starts a
    /// group, builds a word with `Rvalue::Bits`, reads a remembered `Int` into `_3`, ends its
    /// group and returns.
    fn composed_file() -> MirFile {
        use crate::dump::tests::{local, small_file};
        let mut file = small_file();
        file.phase = MirPhase::Composed;
        let body = body(&mut file);
        body.is_compose = true;
        let mut locals = prism_typed_tree::Arena::new();
        locals.alloc(local(Type::Unit, LocalKind::Return, None));
        locals.alloc(local(Type::Long, LocalKind::Argument, Some("$composer")));
        locals.alloc(local(Type::Long, LocalKind::Argument, Some("$changed")));
        locals.alloc(local(Type::Int, LocalKind::Temporary, None));
        locals.alloc(local(Type::Long, LocalKind::Temporary, None));
        body.locals = locals;
        body.argument_count = 2;
        let composer = || Operand::Copy(Place::local(LocalId(1)), prism_ast::Span::default());
        let key = GroupKey {
            hash: 0x3f9a_0c12_d4e5_b678,
            label: "body main::f".to_string(),
        };
        let call = |operation: ComposerOperation, arguments: Vec<Operand>, target: u32| {
            terminator(TerminatorKind::Call {
                callee: Callee::Composer(operation),
                parameters: vec![Type::Long; arguments.len()],
                parameter_kinds: vec![ParameterKind::Plain; arguments.len()],
                inline_parameters: crate::InlineParameters::NONE,
                arguments,
                type_arguments: Vec::new(),
                destination: Place::return_place(),
                target: Some(BlockId(target)),
                is_compose: false,
                owned_parameters: crate::OwnedParameters::None,
            })
        };
        let mut blocks = prism_typed_tree::Arena::new();
        blocks.alloc(BasicBlock {
            statements: vec![
                statement(StatementKind::StorageLive(LocalId(3))),
                statement(StatementKind::StorageLive(LocalId(4))),
            ],
            terminator: call(ComposerOperation::StartGroup { key }, vec![composer()], 1),
        });
        blocks.alloc(BasicBlock {
            statements: vec![statement(StatementKind::assign(
                Place::local(LocalId(4)),
                Rvalue::Bits(
                    BitOperator::Or,
                    Operand::Copy(Place::local(LocalId(2)), prism_ast::Span::default()),
                    Operand::Constant(Constant::Long(1)),
                ),
            ))],
            terminator: terminator(TerminatorKind::Remembered {
                composer: composer(),
                slot_type: Type::Int,
                destination: Place::local(LocalId(3)),
                found: BlockId(2),
                missing: BlockId(2),
            }),
        });
        blocks.alloc(BasicBlock {
            statements: Vec::new(),
            terminator: call(ComposerOperation::EndGroup, vec![composer()], 3),
        });
        blocks.alloc(BasicBlock {
            statements: vec![
                statement(StatementKind::StorageDead(LocalId(4))),
                statement(StatementKind::StorageDead(LocalId(3))),
            ],
            terminator: terminator(TerminatorKind::Return),
        });
        body.blocks = blocks;
        file
    }

    #[test]
    fn composed_constructs_validate_and_print() {
        let file = composed_file();
        assert_eq!(violations(&file), "");
        let dump = file.dump();
        for expected in [
            "phase composed",
            "compose composed fun main::f(_1: Long, _2: Long)",
            "call composer start_group key 0x3f9a0c12d4e5b678 /* body main::f */(copy _1)",
            "_4 = bits copy _2 | const 1L",
            "_3 = remembered<Int>(copy _1) -> [found: bb2, missing: bb2]",
            "call composer end_group(copy _1)",
        ] {
            assert!(
                dump.contains(expected),
                "{} is missing from\n{}",
                expected,
                dump
            );
        }
    }

    #[test]
    fn composer_operations_outside_composed_mir_are_reported() {
        let mut file = composed_file();
        file.phase = MirPhase::Elaborated;
        assert_reports(&file, "calls the composer in MIR that is not composed");
        assert_reports(&file, "reads a slot in MIR that is not composed");
    }

    #[test]
    fn a_remembered_value_of_another_type_is_reported() {
        let mut file = composed_file();
        if let TerminatorKind::Remembered { slot_type, .. } =
            &mut body(&mut file).blocks[BlockId(1)].terminator.kind
        {
            *slot_type = Type::Bool;
        }
        assert_reports(&file, "destination");
    }
}
