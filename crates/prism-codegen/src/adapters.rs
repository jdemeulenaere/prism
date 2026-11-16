//! The unit's adapters (D15 of `interfaces-and-inheritance`): the glue a class's descriptor
//! names as its equality, hash or text entry when the class overrides `equals`, `hashCode` or
//! `toString`, so that the runtime's word operations (`==` on words, `println`, templates, a
//! call through `Any`) reach the override.
//!
//! An adapter has its entry's C signature. It takes one more reference to the object, and for
//! `equals` to the other word, since the member takes its receiver and its argument as owned
//! values while the runtime only lends them; loads the position from the object's own class
//! table, and calls it. One adapter per member serves every class of the unit, so a unit has at
//! most three, declared when a descriptor first needs one.

use crate::error::BackendError;
use crate::glue::retain_share;
use crate::representation::signature;
use crate::unit::UnitContext;
use cranelift_codegen::ir::{
    self, types, AbiParam, Function, InstBuilder, MemFlagsData, UserFuncName,
};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{FuncId, Linkage, Module};
use prism_typed_tree::Type;

/// One of the members of `Any` an adapter calls, by its position in every class table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AnyMember {
    Equals,
    HashCode,
    ToString,
}

impl AnyMember {
    pub const ALL: [AnyMember; 3] = [AnyMember::Equals, AnyMember::HashCode, AnyMember::ToString];

    /// Its position in every class table.
    pub fn position(self) -> usize {
        self as usize
    }

    fn name(self) -> &'static str {
        match self {
            AnyMember::Equals => "equals",
            AnyMember::HashCode => "hashCode",
            AnyMember::ToString => "toString",
        }
    }

    /// The member's parameters, receiver first, and its result, as the slot's code takes them.
    fn member_types(self) -> (Vec<Type>, Type) {
        match self {
            AnyMember::Equals => (vec![Type::Any, Type::Any.nullable()], Type::Bool),
            AnyMember::HashCode => (vec![Type::Any], Type::Int),
            AnyMember::ToString => (vec![Type::Any], Type::String),
        }
    }
}

impl<M: Module> UnitContext<'_, M> {
    /// The unit's adapter for `member`, declared and queued the first time it is asked for.
    pub fn adapter(&mut self, member: AnyMember) -> Result<FuncId, BackendError> {
        if let Some(id) = self.glue.adapters.get(&member) {
            return Ok(*id);
        }
        let symbol = format!("{}#adapter({})", self.name, member.name());
        let signature = self.adapter_signature(member);
        let id = self
            .module
            .declare_function(&symbol, Linkage::Local, &signature)?;
        self.glue.adapters.insert(member, id);
        self.glue.queued_adapters.push((member, symbol, id));
        Ok(id)
    }

    /// The C signature of the descriptor entry `member` fills: `equals(object, word) -> u8`,
    /// `hash(object) -> i32` and `text(result, object)`.
    pub(crate) fn adapter_signature(&self, member: AnyMember) -> ir::Signature {
        let mut signature = ir::Signature::new(self.call_conv);
        match member {
            AnyMember::Equals => {
                signature.params.push(AbiParam::new(self.pointer));
                signature.params.push(AbiParam::new(self.pointer));
                signature.returns.push(AbiParam::new(types::I8));
            }
            AnyMember::HashCode => {
                signature.params.push(AbiParam::new(self.pointer));
                signature.returns.push(AbiParam::new(types::I32));
            }
            AnyMember::ToString => {
                signature.params.push(AbiParam::new(self.pointer));
                signature.params.push(AbiParam::new(self.pointer));
            }
        }
        signature
    }

    /// Lowers the adapter `member` into `function`.
    pub(crate) fn lower_adapter(
        &mut self,
        member: AnyMember,
        id: FuncId,
        builder_context: &mut FunctionBuilderContext,
    ) -> Result<Function, BackendError> {
        let mut function = Function::with_name_signature(
            UserFuncName::user(0, id.as_u32()),
            self.adapter_signature(member),
        );
        let retain = self.runtime_function("prism_rt_word_retain")?;
        let retain = self.module.declare_func_in_func(retain, &mut function);
        function.dfg.ext_funcs[retain].colocated = false;
        let pointer = self.pointer;
        let (parameters, result) = member.member_types();
        let member_signature = signature(&parameters, &result, self.call_conv, pointer);
        let config = self.module.target_config();
        let mut builder = FunctionBuilder::new(&mut function, builder_context);
        let entry = builder.create_block();
        builder.append_block_params_for_function_params(entry);
        builder.switch_to_block(entry);
        let values = builder.block_params(entry).to_vec();
        // The object is the first argument, but for the text entry, whose result address comes
        // first, as the member's own result address does.
        let object = match member {
            AnyMember::ToString => values[1],
            _ => values[0],
        };
        retain_share(&mut builder, object);
        if member == AnyMember::Equals {
            builder.ins().call(retain, &[values[1]]);
        }
        let flags = MemFlagsData::trusted();
        let descriptor = builder.ins().load(pointer, flags, object, -8);
        let offset = prism_object::CLASS_TABLE_OFFSET + 8 * member.position();
        let slot = builder
            .ins()
            .load(pointer, flags, descriptor, offset as i32);
        let code = builder.ins().load(pointer, flags, slot, 0);
        // With errors raised, the member is called through the protected call: an entry has no
        // way to give an error, so one escaping it ends the program (D10 of
        // `error-unwinding`).
        let results = if crate::errors::enabled() {
            let (word, result) = crate::errors::protected_call(&mut builder, self, code, &values)?;
            crate::errors::fatal_if_error(&mut builder, self, word)?;
            match member_signature.returns.first() {
                Some(returned) if returned.value_type.bits() < 64 => {
                    vec![builder.ins().ireduce(returned.value_type, result)]
                }
                Some(_) => vec![result],
                None => Vec::new(),
            }
        } else {
            let member_signature = builder.import_signature(member_signature);
            let call = builder.ins().call_indirect(member_signature, code, &values);
            builder.inst_results(call).to_vec()
        };
        builder.ins().return_(&results);
        builder.seal_all_blocks();
        builder.finalize(config);
        Ok(function)
    }
}
