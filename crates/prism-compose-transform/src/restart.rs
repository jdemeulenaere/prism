//! Restart functions (D10 of `compose-transform`).
//!
//! A skippable composable `F` gets `F#restart`, a closure capturing nothing of type
//! `(Int) -> Unit`: it reads each kept argument from the slots of its scope's group, in
//! parameter order, and calls `F` with them, the composer it was given and change words with
//! the force bit and every parameter the same. Ending a restart group with it allocates
//! nothing.

use crate::rewrite::{bit_position, word_count, FORCE, SAME};
use prism_ast::Span;
use prism_mir::{
    BasicBlock, Body, BodyId, BodyOwner, Callee, ComposerOperation, Constant, LocalDeclaration,
    LocalId, LocalKind, Operand, Place, Statement, StatementKind, Terminator, TerminatorKind,
};
use prism_typed_tree::ParameterKind;
use prism_typed_tree::{Arena, Type};

fn local(ty: Type, kind: LocalKind, name: Option<String>, span: Span) -> LocalDeclaration {
    LocalDeclaration {
        ty,
        kind,
        mutable: false,
        name,
        binding: None,
        parameter_kind: ParameterKind::Plain,
        span,
        scope_rank: 0,
    }
}

fn block(statements: Vec<Statement>, kind: TerminatorKind, span: Span) -> BasicBlock {
    BasicBlock {
        statements,
        terminator: Terminator { kind, span },
    }
}

/// The restart function of the skippable composable `function`, whose body is `original` as
/// elaborated, with `declared` parameters, each kept in a slot of its own type: a `Copy` value,
/// or a reference as its address (D8 of `composable-arguments-outlive`).
pub(crate) fn restart_body(
    original: &Body,
    function: BodyId,
    composed: &Body,
    declared: usize,
    span: Span,
) -> Body {
    let BodyOwner::Function(path) = &original.owner else {
        panic!("internal error: a restart function of a body that is not a function");
    };
    let mut locals = Arena::new();
    locals.alloc(local(Type::Unit, LocalKind::Return, None, span));
    let composer = locals.alloc(local(
        Type::Long,
        LocalKind::Argument,
        Some("$composer".to_string()),
        span,
    ));
    let parameter_types: Vec<Type> = (1..=declared)
        .map(|index| composed.locals[LocalId(index as u32)].ty.clone())
        .collect();
    let kept: Vec<LocalId> = parameter_types
        .iter()
        .enumerate()
        .map(|(index, ty)| {
            let name = composed.locals[LocalId((index + 1) as u32)].name.clone();
            locals.alloc(local(ty.clone(), LocalKind::Temporary, name, span))
        })
        .collect();
    let copy = |local: LocalId| Operand::Copy(Place::local(local), span);
    let mut blocks = Arena::new();
    let lives: Vec<Statement> = kept
        .iter()
        .map(|local| Statement {
            kind: StatementKind::StorageLive(*local),
            span,
        })
        .collect();
    // One block per kept argument, read in parameter order.
    for (index, (local, ty)) in kept.iter().zip(&parameter_types).enumerate() {
        let statements = if index == 0 {
            lives.clone()
        } else {
            Vec::new()
        };
        blocks.alloc(block(
            statements,
            TerminatorKind::Call {
                callee: Callee::Composer(ComposerOperation::KeptParameter {
                    index: index as u32,
                    ty: ty.clone(),
                }),
                arguments: vec![copy(composer)],
                parameters: vec![Type::Long],
                parameter_kinds: vec![ParameterKind::Plain],
                type_arguments: Vec::new(),
                destination: Place::local(*local),
                target: Some(prism_mir::BlockId((index + 1) as u32)),
                is_compose: false,
                error: None,
            },
            span,
        ));
    }
    // The call of the composable: the kept arguments, the composer, and the force bit with
    // every parameter the same.
    let words = word_count(declared);
    let mut constants = vec![0i64; words];
    constants[0] |= FORCE;
    for index in 0..declared {
        let (word, shift) = bit_position(index);
        constants[word] |= SAME << shift;
    }
    let mut arguments: Vec<Operand> = kept.iter().map(|local| copy(*local)).collect();
    arguments.push(copy(composer));
    arguments.extend(
        constants
            .into_iter()
            .map(|word| Operand::Constant(Constant::Long(word))),
    );
    let added = 1 + words;
    let mut parameters = original
        .arguments()
        .map(|local| original.locals[local].ty.clone())
        .collect::<Vec<_>>();
    parameters.extend(std::iter::repeat_n(Type::Long, added));
    let parameter_kinds = original
        .arguments()
        .map(|local| original.locals[local].parameter_kind)
        .chain(std::iter::repeat_n(ParameterKind::Plain, added))
        .collect();
    let type_arguments = original
        .type_parameters
        .iter()
        .map(|parameter| parameter.as_type())
        .collect();
    let call_block = blocks.len();
    let statements = if declared == 0 { lives } else { Vec::new() };
    blocks.alloc(block(
        statements,
        TerminatorKind::Call {
            callee: Callee::Function(path.clone()),
            arguments,
            parameters,
            parameter_kinds,
            type_arguments,
            destination: Place::return_place(),
            target: Some(prism_mir::BlockId((call_block + 1) as u32)),
            is_compose: true,
            // An error of the composable returns from the restart function, after the
            // block of the return: the kept arguments need no drop (D7 of `error-returns`).
            error: prism_mir::error_returns_enabled()
                .then_some(prism_mir::BlockId((call_block + 2) as u32)),
        },
        span,
    ));
    let deads = kept
        .iter()
        .rev()
        .map(|local| Statement {
            kind: StatementKind::StorageDead(*local),
            span,
        })
        .collect();
    blocks.alloc(block(deads, TerminatorKind::Return, span));
    if prism_mir::error_returns_enabled() {
        let error = blocks.alloc(block(Vec::new(), TerminatorKind::ReturnError, span));
        // The entry check raises there too (D17 of `error-returns`).
        blocks[prism_mir::BlockId(0)].statements.insert(
            0,
            Statement {
                kind: StatementKind::OnError(error),
                span,
            },
        );
    }
    let mut body = Body {
        owner: BodyOwner::Restart { function },
        is_compose: false,
        explicit_groups: false,
        type_parameters: original.type_parameters.clone(),
        type_arguments: Vec::new(),
        locals,
        argument_count: 1,
        capture_count: 0,
        capture_modes: Vec::new(),
        ownership_reason: None,
        capture_widenings: Vec::new(),
        blocks,
        groups: Arena::new(),
        origin: None,
        body_key: None,
        requests_instances: false,
        caller_location: false,
        span,
    };
    // The call of a generic composable names its type parameters.
    body.requests_instances = body.scan_requests_instances();
    body
}
