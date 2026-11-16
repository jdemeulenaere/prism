//! Errors in generated code that is not a body (D7 and D10 of `error-unwinding`).
//!
//! Calls carry no error: an error unwinds to the nearest protected call. Glue, an equality
//! expansion and a class descriptor's adapters call user code through the register forms of the
//! protected call ([`protected_call`]) and end the program when it returns an error
//! ([`fatal_if_error`]); a top-level value's accessor calls its initializer through it and raises
//! the error again ([`unwind`]).

use crate::error::BackendError;
use crate::unit::UnitContext;
use cranelift_codegen::ir::{self, InstBuilder, Value};
use cranelift_frontend::FunctionBuilder;
use cranelift_module::Module;

/// The runtime's fatal entry, which reports an error and ends the program.
pub(crate) const FATAL: &str = "prism_rt_fatal";

/// The trap that ends a block after a call that never returns.
const NEVER_RETURNS: ir::TrapCode = match ir::TrapCode::user(1) {
    Some(code) => code,
    None => panic!("1 is a user trap code"),
};

/// Continues in a new block when `word` is zero, and calls the runtime's fatal entry with it in
/// a cold block otherwise: what glue does with the error a protected call of a hook or an
/// `equals` operator gave (D10 of `error-unwinding`).
pub(crate) fn fatal_if_error<M: Module>(
    builder: &mut FunctionBuilder,
    context: &mut UnitContext<'_, M>,
    word: Value,
) -> Result<(), BackendError> {
    let failed = builder.create_block();
    let resume = builder.create_block();
    builder.set_cold_block(failed);
    builder.ins().brif(word, failed, &[], resume, &[]);
    builder.switch_to_block(failed);
    let id = context.runtime_function(FATAL)?;
    let function = context.module.declare_func_in_func(id, builder.func);
    builder.ins().call(function, &[word]);
    builder.ins().trap(NEVER_RETURNS);
    builder.switch_to_block(resume);
    Ok(())
}

/// Raises the error `word` again when it is not zero (`prism_rt_unwind`), from a raise site of
/// generated code (D9 of `kotlin-collections`).
pub(crate) fn raise_if_error<M: Module>(
    builder: &mut FunctionBuilder,
    context: &mut UnitContext<'_, M>,
    word: Value,
) -> Result<(), BackendError> {
    let failed = builder.create_block();
    let resume = builder.create_block();
    builder.set_cold_block(failed);
    builder.ins().brif(word, failed, &[], resume, &[]);
    builder.switch_to_block(failed);
    let id = context.runtime_function("prism_rt_unwind")?;
    let function = context.module.declare_func_in_func(id, builder.func);
    builder.ins().call(function, &[word]);
    builder.ins().trap(NEVER_RETURNS);
    builder.switch_to_block(resume);
    Ok(())
}

/// Gives `result` when `word` is zero, else leaves the error `word` pending for the runtime's
/// word operation that called the current entry (`prism_rt_pend_error`) and gives zero (D9 of
/// `kotlin-collections`).
pub(crate) fn pend_if_error<M: Module>(
    builder: &mut FunctionBuilder,
    context: &mut UnitContext<'_, M>,
    word: Value,
    result: Value,
) -> Result<Value, BackendError> {
    let failed = builder.create_block();
    let resume = builder.create_block();
    let pointer = context.pointer;
    builder.append_block_param(resume, pointer);
    builder.set_cold_block(failed);
    builder
        .ins()
        .brif(word, failed, &[], resume, &[result.into()]);
    builder.switch_to_block(failed);
    let id = context.runtime_function("prism_rt_pend_error")?;
    let function = context.module.declare_func_in_func(id, builder.func);
    builder.ins().call(function, &[word]);
    let zero = builder.ins().iconst(pointer, 0);
    builder.ins().jump(resume, &[zero.into()]);
    builder.switch_to_block(resume);
    Ok(builder.block_params(resume)[0])
}

/// Calls `target` with `arguments`, one or two words, through the register form of the runtime's
/// protected call (D7 of `error-unwinding`): the error it gives, or zero, and the callee's
/// integer result.
pub(crate) fn protected_call<M: Module>(
    builder: &mut FunctionBuilder,
    context: &mut UnitContext<'_, M>,
    target: Value,
    arguments: &[Value],
) -> Result<(Value, Value), BackendError> {
    let name = match arguments.len() {
        1 => "prism_rt_protected_call1",
        2 => "prism_rt_protected_call2",
        count => {
            return Err(BackendError::new(format!(
                "a protected call of {} words from generated code",
                count
            )))
        }
    };
    let words: Vec<Value> = arguments
        .iter()
        .map(|argument| {
            let ty = builder.func.dfg.value_type(*argument);
            if ty.is_int() && ty.bits() < 64 {
                builder.ins().uextend(ir::types::I64, *argument)
            } else {
                *argument
            }
        })
        .collect();
    let id = context.runtime_function(name)?;
    let function = context.module.declare_func_in_func(id, builder.func);
    let mut call_arguments = vec![target];
    call_arguments.extend(words);
    let call = builder.ins().call(function, &call_arguments);
    let results = builder.inst_results(call);
    Ok((results[0], results[1]))
}

/// Calls `target` with no argument but `arguments`, up to eight words, through the array form
/// of the protected call: the error, and the address of the array, which holds the callee's two
/// integer results and its first floating result after a normal return.
pub(crate) fn protected_call_through_memory<M: Module>(
    builder: &mut FunctionBuilder,
    context: &mut UnitContext<'_, M>,
    target: Value,
    arguments: &[Value],
) -> Result<(Value, Value), BackendError> {
    let pointer = context.pointer;
    let slot = builder.create_sized_stack_slot(ir::StackSlotData::new(
        ir::StackSlotKind::ExplicitSlot,
        8 * pointer.bytes(),
        pointer.bytes().trailing_zeros() as u8,
    ));
    for (index, argument) in arguments.iter().enumerate() {
        builder.ins().stack_store(
            pointer,
            *argument,
            slot,
            (index as u32 * pointer.bytes()) as i32,
        );
    }
    let address = builder.ins().stack_addr(pointer, slot, 0);
    let id = context.runtime_function("prism_rt_protected_call")?;
    let function = context.module.declare_func_in_func(id, builder.func);
    let call = builder.ins().call(function, &[target, address]);
    Ok((builder.inst_results(call)[0], address))
}

/// Raises the error `word` again from generated code, ending the block.
pub(crate) fn unwind<M: Module>(
    builder: &mut FunctionBuilder,
    context: &mut UnitContext<'_, M>,
    word: Value,
) -> Result<(), BackendError> {
    let id = context.runtime_function("prism_rt_unwind")?;
    let function = context.module.declare_func_in_func(id, builder.func);
    builder.ins().call(function, &[word]);
    builder.ins().trap(NEVER_RETURNS);
    Ok(())
}
