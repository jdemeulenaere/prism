//! The error word in generated code (D2, D9 and D15 of `error-returns`).
//!
//! Every function with a slot returns an error word after its result, which its callers test.
//! Glue has none: where glue or an equality expansion calls a hook or an `equals` operator, a
//! word that is not null goes to the runtime's fatal entry ([`fatal_if_error`]).

use crate::error::BackendError;
use crate::unit::UnitContext;
use cranelift_codegen::ir::{self, InstBuilder, Value};
use cranelift_frontend::FunctionBuilder;
use cranelift_module::Module;

/// Whether functions return an error word (`PRISM_ERROR_RETURNS=1`, D19).
pub(crate) fn enabled() -> bool {
    prism_runtime::errors::enabled()
}

/// The machine type of the error word: a word.
pub(crate) const ERROR_WORD: ir::Type = ir::types::I64;

/// The runtime's fatal entry, which reports an error and ends the program.
pub(crate) const FATAL: &str = "prism_rt_fatal";

/// The trap that ends a block after a call that never returns.
const NEVER_RETURNS: ir::TrapCode = match ir::TrapCode::user(1) {
    Some(code) => code,
    None => panic!("1 is a user trap code"),
};

/// Continues in a new block when `word` is zero, and calls the runtime's fatal entry with it in
/// a cold block otherwise: what glue does with the word of a hook or an `equals` operator it
/// called (D15).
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
