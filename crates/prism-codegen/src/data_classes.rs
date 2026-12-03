//! The glue of data classes (D2 and D4 of `data-enum-sealed`): `equals`, `hashCode` and
//! `toString` generated from the class's layout, as functions of its unit with the signatures
//! of the members they implement. The class's table holds them at the positions of `Any`'s
//! three members and its descriptor's equality, hash and text entries reach them through the
//! unit's adapters, as for any class that overrides them; a call `todo.toString()` calls them
//! like any member.
//!
//! Each reads the primary constructor's properties in place, in order, at the offsets of the
//! class's own layout, with Kotlin's rule of each property's type (D4): numbers, `Char` and
//! `Boolean` inline, `Float` and `Double` by their bits with one NaN (Kotlin's `compare`),
//! strings through the runtime's string entries, and objects and words through the runtime's
//! word operations, which reach their descriptors' entries. A `Copy` struct is compared by its
//! equality, hashed and printed as a nested data class would be.
//!
//! Like any member, each is lent its receiver, and `equals` its argument (D3 of
//! `count-optimizer`): it releases neither.
//!
//! Compile-time cost: one function per generated member, linear in the properties.

use crate::equality::{Compared, Comparison};
use crate::error::BackendError;
use crate::layout::{Layout, Shape};
use crate::representation::{representation, signature, Representation};
use crate::unit::{data_address, LoweredFunction, UnitContext};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    self, types, Function, InstBuilder, MemFlagsData, StackSlotData, StackSlotKind, UserFuncName,
    Value,
};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{FuncId, Module};
use prism_runtime::{
    TEMPLATE_BOOL, TEMPLATE_CHAR, TEMPLATE_DOUBLE, TEMPLATE_FLOAT, TEMPLATE_INT, TEMPLATE_STRING,
    TEMPLATE_TEXT,
};
use prism_typed_tree::{DataClassDef, NominalId, Type};
use std::collections::HashMap;
use std::rc::Rc;

/// The bits of a `Float` NaN that Kotlin's `floatToIntBits` gives every NaN.
const FLOAT_NAN_BITS: i64 = 0x7fc0_0000;
/// The bits of a `Double` NaN that Kotlin's `doubleToLongBits` gives every NaN.
const DOUBLE_NAN_BITS: i64 = 0x7ff8_0000_0000_0000;

/// The size of a part of a string template (D15 of `strings-as-objects`): a kind word, then
/// three words.
const PART_SIZE: u32 = 32;

/// One of the members a data class's unit generates as glue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DataMember {
    Equals,
    HashCode,
    ToString,
}

impl DataMember {
    const ALL: [DataMember; 3] = [
        DataMember::Equals,
        DataMember::HashCode,
        DataMember::ToString,
    ];

    fn bit(self) -> u8 {
        match self {
            DataMember::Equals => DataClassDef::EQUALS,
            DataMember::HashCode => DataClassDef::HASH_CODE,
            DataMember::ToString => DataClassDef::TO_STRING,
        }
    }

    /// Its key in the class's table.
    fn key(self) -> &'static str {
        prism_typed_tree::hierarchy::ANY_MEMBERS[self as usize]
    }

    /// Its parameters, the receiver first, and its result, as the slot's code takes them: the
    /// receiver is an object, whose machine form is a word's.
    fn types(self) -> (Vec<Type>, Type) {
        match self {
            DataMember::Equals => (vec![Type::Any, Type::Any.nullable()], Type::Bool),
            DataMember::HashCode => (vec![Type::Any], Type::Int),
            DataMember::ToString => (vec![Type::Any], Type::String),
        }
    }
}

/// A property as the glue reads it: its type, with classes lowered, and its address.
#[derive(Debug, Clone)]
struct Read {
    ty: Type,
    address: Value,
    is_weak: bool,
}

/// A part of a string template, as glue fills one.
#[derive(Debug, Clone, Copy)]
enum Part {
    /// Literal text: its address, byte length and UTF-16 length.
    Text(Value, Value, Value),
    /// A scalar of the given kind, its value filling the word.
    Scalar(u64, Value),
    /// A string lent for the template.
    Lent(Value),
    /// A string made for the template, released after it.
    Owned(Value),
}

impl<M: Module> UnitContext<'_, M> {
    /// The glue of every data class the unit declares, for each member it generates.
    pub(crate) fn data_class_functions(
        &mut self,
        builder_context: &mut FunctionBuilderContext,
    ) -> Result<Vec<LoweredFunction>, BackendError> {
        let mut classes: Vec<(NominalId, DataClassDef)> = self
            .file
            .types
            .class_ids()
            .filter(|id| !self.file.types.is_imported_class(id))
            .filter_map(|id| {
                let data = self.file.types.class(id)?.data.clone()?;
                (data.glue != 0).then(|| (id.clone(), data))
            })
            .collect();
        classes.sort_by(|a, b| a.0.cmp(&b.0));
        let mut functions = Vec::new();
        for (id, data) in classes {
            // The members it generates are calls of the runtime's entries with its table, but
            // for a class whose properties the table cannot describe.
            let table = self.data_class_table(&id, &data)?;
            for member in DataMember::ALL {
                if data.glue & member.bit() != 0 {
                    functions.push(self.data_member_function(
                        &id,
                        &data,
                        member,
                        false,
                        table,
                        builder_context,
                    )?);
                }
            }
            // `==` calls `equals` with lent operands, without the share each takes as a
            // member's argument (D20 of `data-enum-sealed`).
            if data.glue & DataClassDef::EQUALS != 0 {
                functions.push(self.data_member_function(
                    &id,
                    &data,
                    DataMember::Equals,
                    true,
                    table,
                    builder_context,
                )?);
            }
        }
        Ok(functions)
    }

    fn data_member_function(
        &mut self,
        id: &NominalId,
        data: &DataClassDef,
        member: DataMember,
        lent: bool,
        table: Option<cranelift_module::DataId>,
        builder_context: &mut FunctionBuilderContext,
    ) -> Result<LoweredFunction, BackendError> {
        let owned_symbol = crate::tables::implementation_symbol(&self.file.types, id, member.key());
        let symbol = if lent {
            lent_equals_symbol(&owned_symbol)
        } else {
            owned_symbol.clone()
        };
        let (parameters, result) = member.types();
        let signature = signature(&parameters, &result, self.call_conv, self.pointer);
        // Whether a property's equality, hash or text may run code, this class's members
        // among it: only then can the member recurse, and only then does it check the stack.
        let recursive = self
            .file
            .types
            .struct_fields(id)
            .unwrap_or_default()
            .iter()
            .any(|(_, _, ty)| may_run_code(ty));
        let function_id = self.declare_function(&symbol, &signature)?;
        let mut function =
            Function::with_name_signature(UserFuncName::user(0, function_id.as_u32()), signature);
        // A class with a table: one call of the runtime's entry (`data_class_tables.rs`). The
        // lent `equals`, which `==` on the class's values calls, stays glue of the layout: it
        // compares in half the time of the table's loop (2.7 against 5.8 ns for three
        // properties), for about 0.06 ms of compile time per class.
        if let (Some(table), 0, false) = (table, data.inherited & member.bit(), lent) {
            let entry = match member {
                DataMember::Equals => "prism_rt_data_equals_member",
                DataMember::HashCode => "prism_rt_data_hash_member",
                DataMember::ToString => "prism_rt_data_text_member",
            };
            let config = self.module.target_config();
            let mut builder = FunctionBuilder::new(&mut function, builder_context);
            let entry_block = builder.create_block();
            builder.append_block_params_for_function_params(entry_block);
            builder.switch_to_block(entry_block);
            let arguments = builder.block_params(entry_block).to_vec();
            self.data_table_member(
                &mut builder,
                table,
                entry,
                &arguments,
                member == DataMember::Equals,
                recursive,
            )?;
            builder.seal_all_blocks();
            builder.finalize(config);
            let mut hasher = prism_abi::DeterministicHasher::new();
            hasher.write_str("data class table member");
            hasher.write_str(&symbol);
            hasher.write_str(entry);
            return Ok(LoweredFunction {
                symbol,
                id: function_id,
                function,
                contract: Some(hasher.finish()),
            });
        }
        let contents = Type::plain_struct(id.clone());
        let layout = self.layouts.layout(&contents).map_err(|construct| {
            BackendError::new(format!(
                "no layout for {}: {}",
                contents,
                construct.description()
            ))
        })?;
        let fields = self
            .file
            .types
            .struct_fields(id)
            .unwrap_or_default()
            .to_vec();
        let positions: HashMap<String, usize> = fields
            .iter()
            .enumerate()
            .map(|(index, (field, _, _))| (field.clone(), index))
            .collect();
        let base = self.file.types.foreign_base(id);
        let base_cell = match &base {
            Some(base) => Some(self.base_cell(base)?),
            None => None,
        };
        // A member a superclass declares final is the superclass's: the glue calls it through
        // its slot, with what it was given (D3 of `data-enum-sealed`).
        let inherited = if lent && data.inherited & member.bit() != 0 {
            // The lent form of an inherited `equals` takes the shares the owned one releases.
            Some(self.slot(&owned_symbol)?)
        } else if data.inherited & member.bit() != 0 {
            let owner = self
                .file
                .types
                .superclass(id)
                .and_then(|superclass| {
                    self.file
                        .types
                        .implementation(superclass, member.key())
                        .declared()
                        .cloned()
                })
                .ok_or_else(|| {
                    BackendError::new(format!("no final {} above {}", member.key(), id.name))
                })?;
            let symbol =
                crate::tables::implementation_symbol(&self.file.types, &owner, member.key());
            Some(self.slot(&symbol)?)
        } else {
            None
        };
        let config = self.module.target_config();
        let mut builder = FunctionBuilder::new(&mut function, builder_context);
        let entry = builder.create_block();
        builder.append_block_params_for_function_params(entry);
        builder.switch_to_block(entry);
        let arguments = builder.block_params(entry).to_vec();
        if let Some(slot) = inherited {
            let pointer = self.pointer;
            let slot = data_address(&mut builder, slot, pointer);
            let code = builder
                .ins()
                .load(pointer, MemFlagsData::trusted(), slot, 0);
            if lent {
                let signature = builder.func.signature.clone();
                let signature = builder.import_signature(signature);
                let call = builder.ins().call_indirect(signature, code, &arguments);
                let results = builder.inst_results(call).to_vec();
                builder.ins().return_(&results);
                builder.seal_all_blocks();
                builder.finalize(config);
                let mut hasher = prism_abi::DeterministicHasher::new();
                hasher.write_str("data class glue, lent and inherited");
                hasher.write_str(&symbol);
                return Ok(LoweredFunction {
                    symbol,
                    id: function_id,
                    function,
                    contract: Some(hasher.finish()),
                });
            }
            // Through the protected call, an error ending the program, so that the glue raises
            // nothing and `==` may call it directly (D10 of `error-unwinding`).
            let (word, result) =
                crate::errors::protected_call(&mut builder, self, code, &arguments)?;
            crate::errors::fatal_if_error(&mut builder, self, word)?;
            let returned = builder.func.signature.returns.first().map(|r| r.value_type);
            let result = match returned {
                Some(machine) if machine.bits() < 64 => builder.ins().ireduce(machine, result),
                _ => result,
            };
            builder.ins().return_(&[result]);
            builder.seal_all_blocks();
            builder.finalize(config);
            let mut hasher = prism_abi::DeterministicHasher::new();
            hasher.write_str("data class glue, inherited");
            hasher.write_str(&symbol);
            return Ok(LoweredFunction {
                symbol,
                id: function_id,
                function,
                contract: Some(hasher.finish()),
            });
        }
        // Glue that compares, hashes or prints a property of the class's own type (a data
        // class holding itself through a `var`) calls itself: it checks the stack as a body
        // does, so the recursion raises "stack overflow". It owns nothing to release: its
        // operands are lent (D3 of `count-optimizer`).
        if recursive {
            self.data_table_stack_check(&mut builder, &[])?;
        }
        // The member `equals` calls its lent form, which compares in place, through the
        // protected call, and raises an error an override raised (D4).
        if member == DataMember::Equals && !lent {
            let (this, other) = (arguments[0], arguments[1]);
            let lent_signature = builder.func.signature.clone();
            let lent_id =
                self.declare_function(&lent_equals_symbol(&owned_symbol), &lent_signature)?;
            let lent_function = self.module.declare_func_in_func(lent_id, builder.func);
            let pointer = self.pointer;
            let code = builder.ins().func_addr(pointer, lent_function);
            let (word, result) =
                crate::errors::protected_call(&mut builder, self, code, &[this, other])?;
            crate::errors::raise_if_error(&mut builder, self, word)?;
            let result = builder.ins().ireduce(types::I8, result);
            builder.ins().return_(&[result]);
            builder.seal_all_blocks();
            builder.finalize(config);
            let mut hasher = prism_abi::DeterministicHasher::new();
            hasher.write_str("data class glue, owned through the lent form");
            hasher.write_str(&symbol);
            return Ok(LoweredFunction {
                symbol,
                id: function_id,
                function,
                contract: Some(hasher.finish()),
            });
        }
        let mut lowering = DataGlue {
            context: self,
            builder,
            functions: HashMap::new(),
            pending: !lent,
        };
        // The properties of an object at `object`, in the constructor's order.
        let properties = |lowering: &mut DataGlue<'_, '_, '_, M>, object: Value| {
            let mut start = object;
            if let Some(cell) = base_cell {
                let pointer = lowering.context.pointer;
                let cell = data_address(&mut lowering.builder, cell, pointer);
                let offset =
                    lowering
                        .builder
                        .ins()
                        .load(types::I32, MemFlagsData::trusted(), cell, 0);
                let offset = lowering.builder.ins().uextend(pointer, offset);
                start = lowering.builder.ins().iadd(object, offset);
            }
            let Shape::Struct { fields: laid } = &layout.shape else {
                return Err(BackendError::new(format!(
                    "the contents of {} are no struct",
                    id.name
                )));
            };
            let mut reads = Vec::new();
            for name in &data.properties {
                let index = *positions.get(name).ok_or_else(|| {
                    BackendError::new(format!("no property {} in {}", name, id.name))
                })?;
                let member = &laid[index];
                let address = lowering
                    .builder
                    .ins()
                    .iadd_imm_s(start, i64::from(member.offset));
                reads.push((
                    name.clone(),
                    Read {
                        ty: fields[index].2.lowered_classes(),
                        address,
                        is_weak: lowering.context.file.types.is_weak_property(id, index),
                    },
                ));
            }
            Ok(reads)
        };
        match member {
            DataMember::Equals => {
                let (this, other) = (arguments[0], arguments[1]);
                let result = lowering.equals(this, other, |lowering, object| {
                    properties(lowering, object)
                        .map(|reads| reads.into_iter().map(|(_, read)| read).collect::<Vec<_>>())
                })?;
                lowering.builder.ins().return_(&[result]);
            }
            DataMember::HashCode => {
                let this = arguments[0];
                let reads = properties(&mut lowering, this)?;
                let mut hash = None;
                for (_, read) in reads {
                    let value = if read.is_weak {
                        lowering.weak_hash(read.address)?
                    } else {
                        lowering.hash(&read.ty, read.address)?
                    };
                    hash = Some(match hash {
                        None => value,
                        Some(hash) => {
                            let scaled = lowering.builder.ins().imul_imm_s(hash, 31);
                            lowering.builder.ins().iadd(scaled, value)
                        }
                    });
                }
                let hash = match hash {
                    Some(hash) => hash,
                    None => lowering.builder.ins().iconst(types::I32, 0),
                };
                let nothing = lowering.builder.ins().iconst(lowering.context.pointer, 0);
                lowering.call("prism_rt_raise_pending_releasing", &[nothing])?;
                lowering.builder.ins().return_(&[hash]);
            }
            DataMember::ToString => {
                let this = arguments[0];
                let reads = properties(&mut lowering, this)?;
                let mut parts = Vec::new();
                let mut text = format!("{}(", data.name);
                for (index, (name, read)) in reads.into_iter().enumerate() {
                    if index > 0 {
                        text.push_str(", ");
                    }
                    text.push_str(&name);
                    text.push('=');
                    let value = if read.is_weak {
                        lowering.weak_text_part(read.address)?
                    } else {
                        lowering.text_part(&read.ty, read.address)?
                    };
                    parts.push(lowering.literal(&std::mem::take(&mut text))?);
                    parts.push(value);
                }
                text.push(')');
                parts.push(lowering.literal(&text)?);
                let string = lowering.template(&parts)?;
                lowering.call("prism_rt_raise_pending_releasing", &[string])?;
                lowering.builder.ins().return_(&[string]);
            }
        }
        lowering.builder.seal_all_blocks();
        lowering.builder.finalize(config);
        let mut hasher = prism_abi::DeterministicHasher::new();
        hasher.write_str("data class glue");
        hasher.write_str(&symbol);
        hasher.write_str(&format!("{:?}", layout));
        hasher.write_str(&data.properties.join(","));
        Ok(LoweredFunction {
            symbol,
            id: function_id,
            function,
            contract: Some(hasher.finish()),
        })
    }
}

/// The lowering of one function of a data class's glue.
struct DataGlue<'a, 'c, 'm, M: Module> {
    context: &'c mut UnitContext<'m, M>,
    builder: FunctionBuilder<'a>,
    /// The functions called, declared once in the function.
    functions: HashMap<FuncId, ir::FuncRef>,
    /// Whether the function owns shares: a word's hash and text then leave an error an
    /// override raised pending, raised after the releases (D4 of `data-enum-sealed`).
    pending: bool,
}

impl<M: Module> DataGlue<'_, '_, '_, M> {
    fn layout(&self, ty: &Type) -> Result<Rc<Layout>, BackendError> {
        self.context.layouts.layout(ty).map_err(|construct| {
            BackendError::new(format!("no layout for {}: {}", ty, construct.description()))
        })
    }

    /// Calls the runtime function `name` with `arguments`, giving its result, if any.
    fn call(
        &mut self,
        name: &'static str,
        arguments: &[Value],
    ) -> Result<Option<Value>, BackendError> {
        let id = self.context.runtime_function(name)?;
        let reference = match self.functions.get(&id) {
            Some(reference) => *reference,
            None => {
                let reference = self
                    .context
                    .module
                    .declare_func_in_func(id, self.builder.func);
                self.functions.insert(id, reference);
                reference
            }
        };
        let call = self.builder.ins().call(reference, arguments);
        Ok(self.builder.inst_results(call).first().copied())
    }

    /// Releases the word `word`, which the function owns.
    fn release(&mut self, word: Value) -> Result<(), BackendError> {
        self.call("prism_rt_word_release", &[word])?;
        Ok(())
    }

    /// The value of type `ty` at `address`, as a comparison takes it.
    fn compared(&mut self, ty: &Type, address: Value) -> Compared {
        match representation(ty, self.context.pointer) {
            Some(Representation::Scalar(machine)) => Compared::Scalar(self.builder.ins().load(
                machine,
                MemFlagsData::trusted(),
                address,
                0,
            )),
            Some(Representation::Memory) => Compared::Memory(address),
            _ => Compared::Empty,
        }
    }

    /// The bits of the `Float` or `Double` at `address`, every NaN given one form: what
    /// Kotlin's `compare` and `hashCode` of the number read.
    fn float_bits(&mut self, ty: &Type, address: Value) -> Value {
        let (float, integer, nan) = match ty {
            Type::Float => (types::F32, types::I32, FLOAT_NAN_BITS),
            _ => (types::F64, types::I64, DOUBLE_NAN_BITS),
        };
        let value = self
            .builder
            .ins()
            .load(float, MemFlagsData::trusted(), address, 0);
        let bits = self
            .builder
            .ins()
            .bitcast(integer, MemFlagsData::new(), value);
        let is_nan = self.builder.ins().fcmp(FloatCC::Unordered, value, value);
        let nan = self.builder.ins().iconst(integer, nan);
        self.builder.ins().select(is_nan, nan, bits)
    }

    /// `equals`: true for the same object; false for `null`, an immediate or an object of
    /// another class; otherwise each property by its type's rule, in order, stopping at the
    /// first that differs.
    fn equals(
        &mut self,
        this: Value,
        other: Value,
        properties: impl Fn(&mut Self, Value) -> Result<Vec<Read>, BackendError>,
    ) -> Result<Value, BackendError> {
        let pointer = self.context.pointer;
        let done = self.builder.create_block();
        self.builder.append_block_param(done, types::I8);
        let unequal = self.builder.create_block();
        let one = self.builder.ins().iconst(types::I8, 1);
        let identical = self.builder.ins().icmp(IntCC::Equal, this, other);
        let not_identical = self.builder.create_block();
        self.builder
            .ins()
            .brif(identical, done, &[one.into()], not_identical, &[]);
        self.builder.switch_to_block(not_identical);
        // A reference is a non-null word whose low bits are clear (D4 of `uniform-words`).
        let low = self.builder.ins().band_imm_s(other, 3);
        let is_reference = self.builder.ins().icmp_imm_s(IntCC::Equal, low, 0);
        let present = self.builder.ins().icmp_imm_s(IntCC::NotEqual, other, 0);
        let object = self.builder.ins().band(is_reference, present);
        let same_class = self.builder.create_block();
        let compare_class = self.builder.create_block();
        self.builder
            .ins()
            .brif(object, compare_class, &[], unequal, &[]);
        self.builder.switch_to_block(compare_class);
        let flags = MemFlagsData::trusted();
        let own = self.builder.ins().load(pointer, flags, this, -8);
        let theirs = self.builder.ins().load(pointer, flags, other, -8);
        let same = self.builder.ins().icmp(IntCC::Equal, own, theirs);
        self.builder.ins().brif(same, same_class, &[], unequal, &[]);
        self.builder.switch_to_block(same_class);
        let left = properties(self, this)?;
        let right = properties(self, other)?;
        for (left, right) in left.iter().zip(&right) {
            let equal = if left.is_weak {
                let left_word = self.builder.ins().load(pointer, flags, left.address, 0);
                let right_word = self.builder.ins().load(pointer, flags, right.address, 0);
                self.call("prism_rt_weak_equals", &[left_word, right_word])?
                    .ok_or_else(|| BackendError::new("prism_rt_weak_equals returns nothing"))?
            } else {
                self.property_equal(&left.ty, left.address, right.address)?
            };
            let next = self.builder.create_block();
            self.builder.ins().brif(equal, next, &[], unequal, &[]);
            self.builder.switch_to_block(next);
        }
        self.builder.ins().jump(done, &[one.into()]);
        self.builder.switch_to_block(unequal);
        let zero = self.builder.ins().iconst(types::I8, 0);
        self.builder.ins().jump(done, &[zero.into()]);
        self.builder.switch_to_block(done);
        Ok(self.builder.block_params(done)[0])
    }

    /// Whether the properties of type `ty` at `left` and `right` are equal, as a `Bool`.
    fn property_equal(
        &mut self,
        ty: &Type,
        left: Value,
        right: Value,
    ) -> Result<Value, BackendError> {
        match ty {
            Type::Float | Type::Double => {
                let left = self.float_bits(ty, left);
                let right = self.float_bits(ty, right);
                Ok(self.builder.ins().icmp(IntCC::Equal, left, right))
            }
            Type::Nullable(inner) if matches!(**inner, Type::Float | Type::Double) => {
                let layout = self.layout(ty)?;
                let Shape::Nullable { payload } = &layout.shape else {
                    return Err(BackendError::new(format!("the layout of {}", ty)));
                };
                let flags = MemFlagsData::trusted();
                let left_tag = self.builder.ins().load(types::I8, flags, left, 0);
                let right_tag = self.builder.ins().load(types::I8, flags, right, 0);
                let same = self.builder.ins().icmp(IntCC::Equal, left_tag, right_tag);
                let offset = i64::from(payload.offset);
                let left_payload = self.builder.ins().iadd_imm_s(left, offset);
                let right_payload = self.builder.ins().iadd_imm_s(right, offset);
                let left_bits = self.float_bits(inner, left_payload);
                let right_bits = self.float_bits(inner, right_payload);
                let payload_equal = self.builder.ins().icmp(IntCC::Equal, left_bits, right_bits);
                let absent = self.builder.ins().icmp_imm_s(IntCC::Equal, left_tag, 0);
                let either = self.builder.ins().bor(absent, payload_equal);
                Ok(self.builder.ins().band(same, either))
            }
            _ => {
                let left = self.compared(ty, left);
                let right = self.compared(ty, right);
                let mut comparison =
                    Comparison::new(&mut self.builder, &mut *self.context, &mut self.functions);
                comparison.equality(ty, left, right)
            }
        }
    }

    /// Hashes a `@Weak` property at `address` by reading its target, hashing the resulting word
    /// with pending-error handling, and releasing the temporary target share.
    fn weak_hash(&mut self, address: Value) -> Result<Value, BackendError> {
        let pointer = self.context.pointer;
        let flags = MemFlagsData::trusted();
        let storage = self.builder.ins().load(pointer, flags, address, 0);
        let value = self
            .call("prism_rt_weak_read_word", &[storage])?
            .ok_or_else(|| BackendError::new("prism_rt_weak_read_word returns nothing"))?;
        let slot = self.builder.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            8,
            3,
        ));
        let slot_addr = self.builder.ins().stack_addr(pointer, slot, 0);
        self.builder.ins().store(flags, value, slot_addr, 0);
        let entry = if self.pending {
            "prism_rt_word_hash_pending"
        } else {
            "prism_rt_word_hash"
        };
        let hash = self
            .call(entry, &[slot_addr])?
            .ok_or_else(|| BackendError::new("the word hash returns nothing"))?;
        self.release(value)?;
        Ok(hash)
    }

    /// Formats a `@Weak` property at `address` by reading its target, formatting the resulting
    /// word with pending-error handling, and releasing the temporary target share.
    fn weak_text_part(&mut self, address: Value) -> Result<Part, BackendError> {
        let pointer = self.context.pointer;
        let flags = MemFlagsData::trusted();
        let storage = self.builder.ins().load(pointer, flags, address, 0);
        let value = self
            .call("prism_rt_weak_read_word", &[storage])?
            .ok_or_else(|| BackendError::new("prism_rt_weak_read_word returns nothing"))?;
        let slot = self.builder.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            8,
            3,
        ));
        let slot_addr = self.builder.ins().stack_addr(pointer, slot, 0);
        self.builder.ins().store(flags, value, slot_addr, 0);
        let entry = if self.pending {
            "prism_rt_word_to_string_pending"
        } else {
            "prism_rt_word_to_string"
        };
        let text = self
            .call(entry, &[slot_addr])?
            .ok_or_else(|| BackendError::new("a word's text returns nothing"))?;
        self.release(value)?;
        Ok(Part::Owned(text))
    }

    /// The hash of the property of type `ty` at `address`, an `i32`, Kotlin's (D4).
    fn hash(&mut self, ty: &Type, address: Value) -> Result<Value, BackendError> {
        let flags = MemFlagsData::trusted();
        Ok(match ty {
            Type::Byte | Type::Short => {
                let machine = if *ty == Type::Byte {
                    types::I8
                } else {
                    types::I16
                };
                let value = self.builder.ins().load(machine, flags, address, 0);
                self.builder.ins().sextend(types::I32, value)
            }
            Type::Int | Type::Char => self.builder.ins().load(types::I32, flags, address, 0),
            Type::Bool => {
                let value = self.builder.ins().load(types::I8, flags, address, 0);
                let yes = self.builder.ins().iconst(types::I32, 1231);
                let no = self.builder.ins().iconst(types::I32, 1237);
                self.builder.ins().select(value, yes, no)
            }
            Type::Long => {
                let value = self.builder.ins().load(types::I64, flags, address, 0);
                self.fold(value)
            }
            Type::Float => self.float_bits(ty, address),
            Type::Double => {
                let bits = self.float_bits(ty, address);
                self.fold(bits)
            }
            Type::String => self
                .call("prism_rt_string_hash", &[address])?
                .ok_or_else(|| BackendError::new("the string hash returns nothing"))?,
            Type::Unit | Type::Nothing => self.builder.ins().iconst(types::I32, 0),
            // A word: an object, an interface value, an `Any`, a nullable pointer.
            _ if matches!(
                representation(ty, self.context.pointer),
                Some(Representation::Scalar(machine)) if machine == self.context.pointer
            ) =>
            {
                let entry = if self.pending {
                    "prism_rt_word_hash_pending"
                } else {
                    "prism_rt_word_hash"
                };
                self.call(entry, &[address])?
                    .ok_or_else(|| BackendError::new("the word hash returns nothing"))?
            }
            Type::Nullable(inner) => {
                let layout = self.layout(ty)?;
                let Shape::Nullable { payload } = &layout.shape else {
                    return Err(BackendError::new(format!("the layout of {}", ty)));
                };
                let tag = self.builder.ins().load(types::I8, flags, address, 0);
                let present = self.builder.create_block();
                let done = self.builder.create_block();
                self.builder.append_block_param(done, types::I32);
                let zero = self.builder.ins().iconst(types::I32, 0);
                self.builder
                    .ins()
                    .brif(tag, present, &[], done, &[zero.into()]);
                self.builder.switch_to_block(present);
                let payload_address = self
                    .builder
                    .ins()
                    .iadd_imm_s(address, i64::from(payload.offset));
                let hash = self.hash(inner, payload_address)?;
                self.builder.ins().jump(done, &[hash.into()]);
                self.builder.switch_to_block(done);
                self.builder.block_params(done)[0]
            }
            // A `Copy` struct hashes as a nested data class of its fields.
            Type::Struct { id, arguments } => {
                let fields = self
                    .context
                    .file
                    .types
                    .instantiated_fields(id, arguments)
                    .unwrap_or_default();
                let layout = self.layout(ty)?;
                let Shape::Struct { fields: laid } = &layout.shape else {
                    return Err(BackendError::new(format!("the layout of {}", ty)));
                };
                let laid = laid.clone();
                let mut hash = None;
                for ((_, _, field), member) in fields.iter().zip(&laid) {
                    let field_address = self
                        .builder
                        .ins()
                        .iadd_imm_s(address, i64::from(member.offset));
                    let value = self.hash(&field.lowered_classes(), field_address)?;
                    hash = Some(match hash {
                        None => value,
                        Some(hash) => {
                            let scaled = self.builder.ins().imul_imm_s(hash, 31);
                            self.builder.ins().iadd(scaled, value)
                        }
                    });
                }
                match hash {
                    Some(hash) => hash,
                    None => self.builder.ins().iconst(types::I32, 0),
                }
            }
            // An entry of an enum class hashes as its table says (D9 of `data-enum-sealed`).
            Type::EnumClass(id) => {
                let ordinal = self.builder.ins().load(types::I32, flags, address, 0);
                let count = self.context.file.types.enum_entries(id).len();
                let at = prism_object::enum_table::OFFSET + prism_object::enum_table::hashes(count);
                self.enum_table_read(id, ordinal, at, 4)?
            }
            // A `Copy` enum hashes as its variant's index.
            Type::Enum { .. } => {
                let layout = self.layout(ty)?;
                let Shape::Enum { tag, .. } = &layout.shape else {
                    return Err(BackendError::new(format!("the layout of {}", ty)));
                };
                let value = self.builder.ins().load(*tag, flags, address, 0);
                if tag.bits() < 32 {
                    self.builder.ins().uextend(types::I32, value)
                } else {
                    value
                }
            }
            other => {
                return Err(BackendError::new(format!(
                    "a data class property of type {} has no hash",
                    other
                )))
            }
        })
    }

    /// The item of `width` bytes, 4 or 8, of the entry `ordinal` in the table of the enum
    /// class `id` whose first item is `at` from its descriptor (D9 of `data-enum-sealed`).
    fn enum_table_read(
        &mut self,
        id: &prism_typed_tree::NominalId,
        ordinal: Value,
        at: usize,
        width: i64,
    ) -> Result<Value, BackendError> {
        let pointer = self.context.pointer;
        let descriptor = self.context.enum_descriptor(id)?;
        let table = data_address(&mut self.builder, descriptor, pointer);
        let index = self.builder.ins().uextend(types::I64, ordinal);
        let offset = self.builder.ins().imul_imm_s(index, width);
        let address = self.builder.ins().iadd(table, offset);
        let machine = if width == 8 { types::I64 } else { types::I32 };
        Ok(self
            .builder
            .ins()
            .load(machine, MemFlagsData::trusted(), address, at as i32))
    }

    /// Kotlin's hash of the 64 bits `value`: its two halves exclusive-ored.
    fn fold(&mut self, value: Value) -> Value {
        let high = self.builder.ins().ushr_imm_s(value, 32);
        let folded = self.builder.ins().bxor(value, high);
        self.builder.ins().ireduce(types::I32, folded)
    }

    /// The template part of the literal `text`.
    fn literal(&mut self, text: &str) -> Result<Part, BackendError> {
        let pointer = self.context.pointer;
        let data = self.context.text(text)?;
        let address = data_address(&mut self.builder, data, pointer);
        let bytes = self.builder.ins().iconst(types::I64, text.len() as i64);
        let units = self
            .builder
            .ins()
            .iconst(types::I64, text.encode_utf16().count() as i64);
        Ok(Part::Text(address, bytes, units))
    }

    /// The template part of the text of the property of type `ty` at `address`.
    fn text_part(&mut self, ty: &Type, address: Value) -> Result<Part, BackendError> {
        let flags = MemFlagsData::trusted();
        let scalar = |lowering: &mut Self, kind: u64, machine: ir::Type| {
            let value = lowering.builder.ins().load(machine, flags, address, 0);
            let word = match machine {
                types::I64 | types::F64 => value,
                types::F32 => {
                    let bits =
                        lowering
                            .builder
                            .ins()
                            .bitcast(types::I32, MemFlagsData::new(), value);
                    lowering.builder.ins().uextend(types::I64, bits)
                }
                _ if kind == TEMPLATE_INT => lowering.builder.ins().sextend(types::I64, value),
                _ => lowering.builder.ins().uextend(types::I64, value),
            };
            Part::Scalar(kind, word)
        };
        Ok(match ty {
            Type::Byte => scalar(self, TEMPLATE_INT, types::I8),
            Type::Short => scalar(self, TEMPLATE_INT, types::I16),
            Type::Int => scalar(self, TEMPLATE_INT, types::I32),
            Type::Long => scalar(self, TEMPLATE_INT, types::I64),
            Type::Float => scalar(self, TEMPLATE_FLOAT, types::F32),
            Type::Double => scalar(self, TEMPLATE_DOUBLE, types::F64),
            Type::Bool => scalar(self, TEMPLATE_BOOL, types::I8),
            Type::Char => scalar(self, TEMPLATE_CHAR, types::I32),
            Type::String => {
                let pointer = self.context.pointer;
                Part::Lent(self.builder.ins().load(pointer, flags, address, 0))
            }
            Type::Unit | Type::Nothing => self.literal("kotlin.Unit")?,
            // A word: its text through its descriptor, or `null`.
            _ if matches!(
                representation(ty, self.context.pointer),
                Some(Representation::Scalar(machine)) if machine == self.context.pointer
            ) =>
            {
                let entry = if self.pending {
                    "prism_rt_word_to_string_pending"
                } else {
                    "prism_rt_word_to_string"
                };
                let text = self
                    .call(entry, &[address])?
                    .ok_or_else(|| BackendError::new("a word's text returns nothing"))?;
                Part::Owned(text)
            }
            Type::Nullable(inner) => {
                let layout = self.layout(ty)?;
                let Shape::Nullable { payload } = &layout.shape else {
                    return Err(BackendError::new(format!("the layout of {}", ty)));
                };
                let pointer = self.context.pointer;
                let tag = self.builder.ins().load(types::I8, flags, address, 0);
                let present = self.builder.create_block();
                let absent = self.builder.create_block();
                let done = self.builder.create_block();
                self.builder.append_block_param(done, pointer);
                self.builder.ins().brif(tag, present, &[], absent, &[]);
                self.builder.switch_to_block(absent);
                let null = self.literal("null")?;
                let null = self.template(&[null])?;
                self.builder.ins().jump(done, &[null.into()]);
                self.builder.switch_to_block(present);
                let payload_address = self
                    .builder
                    .ins()
                    .iadd_imm_s(address, i64::from(payload.offset));
                let part = self.text_part(inner, payload_address)?;
                let text = self.template(&[part])?;
                self.builder.ins().jump(done, &[text.into()]);
                self.builder.switch_to_block(done);
                Part::Owned(self.builder.block_params(done)[0])
            }
            // A `Copy` struct prints as a nested data class: `Point(x=1, y=2)`.
            Type::Struct { id, arguments } => {
                let fields = self
                    .context
                    .file
                    .types
                    .instantiated_fields(id, arguments)
                    .unwrap_or_default();
                let layout = self.layout(ty)?;
                let Shape::Struct { fields: laid } = &layout.shape else {
                    return Err(BackendError::new(format!("the layout of {}", ty)));
                };
                let laid = laid.clone();
                let name = id.name.rsplit('.').next().unwrap_or(&id.name);
                let mut text = format!("{}(", name);
                let mut parts = Vec::new();
                for (index, ((field_name, _, field), member)) in
                    fields.iter().zip(&laid).enumerate()
                {
                    if index > 0 {
                        text.push_str(", ");
                    }
                    text.push_str(field_name);
                    text.push('=');
                    let field_address = self
                        .builder
                        .ins()
                        .iadd_imm_s(address, i64::from(member.offset));
                    let value = self.text_part(&field.lowered_classes(), field_address)?;
                    parts.push(self.literal(&std::mem::take(&mut text))?);
                    parts.push(value);
                }
                text.push(')');
                parts.push(self.literal(&text)?);
                Part::Owned(self.template(&parts)?)
            }
            // An entry of an enum class prints its name, a static string (D9 of
            // `data-enum-sealed`).
            Type::EnumClass(id) => {
                let ordinal = self.builder.ins().load(types::I32, flags, address, 0);
                let at = prism_object::enum_table::OFFSET + prism_object::enum_table::NAMES;
                Part::Lent(self.enum_table_read(id, ordinal, at, 8)?)
            }
            // A `Copy` enum prints its variant's name.
            Type::Enum { .. } => {
                let layout = self.layout(ty)?;
                let Shape::Enum { tag, variants } = &layout.shape else {
                    return Err(BackendError::new(format!("the layout of {}", ty)));
                };
                let names: Vec<String> = variants
                    .iter()
                    .map(|variant| variant.name.clone())
                    .collect();
                let tag = *tag;
                let value = self.builder.ins().load(tag, flags, address, 0);
                let Some((last, rest)) = names.split_last() else {
                    return self.literal("");
                };
                let Part::Text(mut text, mut bytes, mut units) = self.literal(last)? else {
                    unreachable!("a literal is text");
                };
                for (index, name) in rest.iter().enumerate().rev() {
                    let Part::Text(t, b, u) = self.literal(name)? else {
                        unreachable!("a literal is text");
                    };
                    let is = self
                        .builder
                        .ins()
                        .icmp_imm_s(IntCC::Equal, value, index as i64);
                    text = self.builder.ins().select(is, t, text);
                    bytes = self.builder.ins().select(is, b, bytes);
                    units = self.builder.ins().select(is, u, units);
                }
                Part::Text(text, bytes, units)
            }
            other => {
                return Err(BackendError::new(format!(
                    "a data class property of type {} has no text",
                    other
                )))
            }
        })
    }

    /// The string of the template `parts`, which the caller owns; the strings made for it are
    /// released.
    fn template(&mut self, parts: &[Part]) -> Result<Value, BackendError> {
        let pointer = self.context.pointer;
        let slot = self.builder.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            PART_SIZE * parts.len() as u32,
            3,
        ));
        let table = self.builder.ins().stack_addr(pointer, slot, 0);
        let flags = MemFlagsData::trusted();
        for (index, part) in parts.iter().enumerate() {
            let offset = (index as u32 * PART_SIZE) as i32;
            let (kind, words): (u64, Vec<Value>) = match *part {
                Part::Text(address, bytes, units) => (TEMPLATE_TEXT, vec![address, bytes, units]),
                Part::Scalar(kind, value) => (kind, vec![value]),
                Part::Lent(string) | Part::Owned(string) => (TEMPLATE_STRING, vec![string]),
            };
            let kind = self.builder.ins().iconst(types::I64, kind as i64);
            self.builder.ins().store(flags, kind, table, offset);
            for (word, value) in words.into_iter().enumerate() {
                self.builder
                    .ins()
                    .store(flags, value, table, offset + 8 * (word as i32 + 1));
            }
        }
        let count = self.builder.ins().iconst(pointer, parts.len() as i64);
        let string = self
            .call("prism_rt_string_template", &[table, count])?
            .ok_or_else(|| BackendError::new("the template returns nothing"))?;
        for part in parts {
            if let Part::Owned(owned) = *part {
                self.release(owned)?;
            }
        }
        Ok(string)
    }
}

/// Whether comparing, hashing or printing a property of type `ty` may run program code: a word
/// (an object, an interface value, `Any`, a type parameter's value) may hold an object whose
/// members are overridden, or a data class holding the one being compared. Numbers, `Char`,
/// `Boolean`, strings, enum class entries and `Copy` structs and enums run none.
fn may_run_code(ty: &Type) -> bool {
    match ty {
        Type::Nullable(inner) => may_run_code(inner),
        Type::Bool
        | Type::Char
        | Type::Byte
        | Type::Short
        | Type::Int
        | Type::Long
        | Type::Float
        | Type::Double
        | Type::String
        | Type::Unit
        | Type::Nothing
        | Type::EnumClass(_)
        | Type::Struct { .. }
        | Type::Enum { .. } => false,
        _ => true,
    }
}

/// The symbol of the lent form of the generated `equals` whose member symbol is `owned`: what
/// `==` calls, with operands it does not give away (D20 of `data-enum-sealed`).
pub(crate) fn lent_equals_symbol(owned: &str) -> String {
    format!("{}#lent", owned)
}
