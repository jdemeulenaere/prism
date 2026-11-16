//! The tables of data classes (D2 of `data-enum-sealed`, `prism_object::data_class`): static
//! data from which the runtime's `prism_rt_data_*` entries compare, hash and print an object
//! of the class, and the members `equals`, `hashCode` and `toString` as one call of them each.
//!
//! A data class whose properties all have a kind of the table, and that extends no class of
//! another unit (whose properties sit after a base only known at link), gets a table; any
//! other keeps glue compiled from its layout (`data_classes.rs`). So the unit of a data class
//! compiles three functions of a few instructions each, the lent `equals` that `==` calls as
//! glue (`data_classes.rs`), and some 300 bytes of data.
//!
//! Compile-time cost: linear in the properties, with no code per property.

use crate::error::BackendError;
use crate::layout::Shape;
use crate::representation::{representation, Representation};
use crate::unit::{data_address, UnitContext};
use cranelift_codegen::ir::{types, InstBuilder, Value};
use cranelift_frontend::FunctionBuilder;
use cranelift_module::{DataDescription, DataId, Linkage, Module};
use prism_object::data_class::{
    data_class_table_size, DataClassTable, DataProperty, EqualityStep, DATA_BITS, DATA_BOOLEAN,
    DATA_BYTE, DATA_CHAR, DATA_DOUBLE, DATA_FLOAT, DATA_INT, DATA_LONG, DATA_NULLABLE, DATA_SHORT,
    DATA_STRING, DATA_UNIT, DATA_WORD,
};
use prism_typed_tree::{DataClassDef, NominalId, Type};
use std::mem::{offset_of, size_of};

/// A property as the table records it.
struct TableProperty {
    name: String,
    offset: u32,
    kind: u32,
    payload: u32,
}

/// The size of a scalar of kind `kind` compared by its bits, or `None` for a kind that is not.
fn bits_size(kind: u32) -> Option<u32> {
    match kind {
        DATA_BYTE | DATA_BOOLEAN => Some(1),
        DATA_SHORT => Some(2),
        DATA_INT | DATA_CHAR => Some(4),
        DATA_LONG => Some(8),
        _ => None,
    }
}

impl<M: Module> UnitContext<'_, M> {
    /// The kind of a property of type `ty` in a table, and for the nullable of a scalar the
    /// offset of its scalar; `None` for a type whose equality, hash or text the table cannot
    /// give (a struct or an enum of the old forms).
    fn table_kind(&mut self, ty: &Type) -> Result<Option<(u32, u32)>, BackendError> {
        let scalar = |ty: &Type| match ty {
            Type::Byte => Some(DATA_BYTE),
            Type::Short => Some(DATA_SHORT),
            Type::Int => Some(DATA_INT),
            Type::Long => Some(DATA_LONG),
            Type::Char => Some(DATA_CHAR),
            Type::Bool => Some(DATA_BOOLEAN),
            Type::Float => Some(DATA_FLOAT),
            Type::Double => Some(DATA_DOUBLE),
            _ => None,
        };
        if let Some(kind) = scalar(ty) {
            return Ok(Some((kind, 0)));
        }
        match ty {
            Type::String => return Ok(Some((DATA_STRING, 0))),
            Type::Unit => return Ok(Some((DATA_UNIT, 0))),
            _ => {}
        }
        // A word: an object, an interface value, an `Any`, a nullable reference.
        if matches!(
            representation(ty, self.pointer),
            Some(Representation::Scalar(machine)) if machine == self.pointer
        ) {
            return Ok(Some((DATA_WORD, 0)));
        }
        if let Type::Nullable(inner) = ty {
            if let Some(kind) = scalar(inner) {
                let layout = self.layouts.layout(ty).map_err(|construct| {
                    BackendError::new(format!("no layout for {}: {}", ty, construct.description()))
                })?;
                if let Shape::Nullable { payload } = &layout.shape {
                    return Ok(Some((DATA_NULLABLE | kind, payload.offset)));
                }
            }
        }
        Ok(None)
    }

    /// The table of the data class `id`, defined in the unit, or `None` when its members are
    /// glue compiled from its layout.
    pub(crate) fn data_class_table(
        &mut self,
        id: &NominalId,
        data: &DataClassDef,
    ) -> Result<Option<DataId>, BackendError> {
        if self.file.types.foreign_base(id).is_some() {
            return Ok(None);
        }
        let contents = Type::plain_struct(id.clone());
        let layout = self.layouts.layout(&contents).map_err(|construct| {
            BackendError::new(format!(
                "no layout for {}: {}",
                contents,
                construct.description()
            ))
        })?;
        let Shape::Struct { fields: laid } = &layout.shape else {
            return Ok(None);
        };
        let laid = laid.clone();
        let fields = self
            .file
            .types
            .struct_fields(id)
            .unwrap_or_default()
            .to_vec();
        // By name, so that a class of many properties costs linear time.
        let positions: std::collections::HashMap<&str, usize> = fields
            .iter()
            .enumerate()
            .map(|(index, (field, _, _))| (field.as_str(), index))
            .collect();
        let mut properties = Vec::new();
        for name in &data.properties {
            let Some(&index) = positions.get(name.as_str()) else {
                return Ok(None);
            };
            let Some((kind, payload)) = self.table_kind(&fields[index].2.lowered_classes())? else {
                return Ok(None);
            };
            properties.push(TableProperty {
                name: name.clone(),
                offset: laid[index].offset,
                kind,
                payload,
            });
        }
        // Equality's steps: properties compared by their bits that follow each other in the
        // object without a gap are one range of bytes.
        let mut steps: Vec<EqualityStep> = Vec::new();
        for property in &properties {
            let bits = bits_size(property.kind);
            if let (Some(size), Some(last)) = (bits, steps.last_mut()) {
                if last.kind == DATA_BITS && last.offset + last.length == property.offset {
                    last.length += size;
                    continue;
                }
            }
            steps.push(match bits {
                Some(size) => EqualityStep {
                    kind: DATA_BITS,
                    offset: property.offset,
                    length: size,
                    payload: 0,
                },
                None => EqualityStep {
                    kind: property.kind,
                    offset: property.offset,
                    length: 0,
                    payload: property.payload,
                },
            });
        }
        let mut bytes = vec![0u8; data_class_table_size(properties.len(), steps.len())];
        let header = size_of::<DataClassTable>();
        let write32 = |bytes: &mut [u8], at: usize, value: u32| {
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        };
        write32(
            &mut bytes,
            offset_of!(DataClassTable, name_length),
            data.name.len() as u32,
        );
        write32(
            &mut bytes,
            offset_of!(DataClassTable, property_count),
            properties.len() as u32,
        );
        write32(
            &mut bytes,
            offset_of!(DataClassTable, step_count),
            steps.len() as u32,
        );
        for (index, property) in properties.iter().enumerate() {
            let at = header + index * size_of::<DataProperty>();
            write32(
                &mut bytes,
                at + offset_of!(DataProperty, name_length),
                property.name.len() as u32,
            );
            write32(
                &mut bytes,
                at + offset_of!(DataProperty, offset),
                property.offset,
            );
            write32(
                &mut bytes,
                at + offset_of!(DataProperty, kind),
                property.kind,
            );
            write32(
                &mut bytes,
                at + offset_of!(DataProperty, payload),
                property.payload,
            );
        }
        let steps_at = header + properties.len() * size_of::<DataProperty>();
        for (index, step) in steps.iter().enumerate() {
            let at = steps_at + index * size_of::<EqualityStep>();
            write32(&mut bytes, at + offset_of!(EqualityStep, kind), step.kind);
            write32(
                &mut bytes,
                at + offset_of!(EqualityStep, offset),
                step.offset,
            );
            write32(
                &mut bytes,
                at + offset_of!(EqualityStep, length),
                step.length,
            );
            write32(
                &mut bytes,
                at + offset_of!(EqualityStep, payload),
                step.payload,
            );
        }
        let symbol = format!("{}#data-table({})", self.name, id.name);
        let table = self
            .module
            .declare_data(&symbol, Linkage::Local, false, false)?;
        let mut description = DataDescription::new();
        description.define(bytes.into_boxed_slice());
        description.set_align(8);
        let name = self.text(&data.name)?;
        let name = self.module.declare_data_in_data(name, &mut description);
        description.write_data_addr(offset_of!(DataClassTable, name) as u32, name, 0);
        for (index, property) in properties.iter().enumerate() {
            let text = self.text(&property.name)?;
            let text = self.module.declare_data_in_data(text, &mut description);
            let at = header + index * size_of::<DataProperty>() + offset_of!(DataProperty, name);
            description.write_data_addr(at as u32, text, 0);
        }
        self.module.define_data(table, &description)?;
        Ok(Some(table))
    }

    /// The body of a member of a data class that has a table: a call of the runtime's entry
    /// `entry` with the table and the member's arguments, its result returned. `equals` first
    /// answers `true` for the same object inline, its fastest case.
    pub(crate) fn data_table_member(
        &mut self,
        builder: &mut FunctionBuilder,
        table: DataId,
        entry: &'static str,
        arguments: &[Value],
        equals: bool,
    ) -> Result<(), BackendError> {
        let pointer = self.pointer;
        let function = self.runtime_function(entry)?;
        let function = self.module.declare_func_in_func(function, builder.func);
        if equals {
            let same = builder.ins().icmp(
                cranelift_codegen::ir::condcodes::IntCC::Equal,
                arguments[0],
                arguments[1],
            );
            let compare = builder.create_block();
            let identical = builder.create_block();
            builder.ins().brif(same, identical, &[], compare, &[]);
            builder.switch_to_block(identical);
            if entry == "prism_rt_data_equals_owned" {
                // The owned form releases its two shares of the one object.
                let release = self.runtime_function("prism_rt_word_release")?;
                let release = self.module.declare_func_in_func(release, builder.func);
                builder.ins().call(release, &[arguments[0]]);
                builder.ins().call(release, &[arguments[1]]);
            }
            let one = builder.ins().iconst(types::I8, 1);
            builder.ins().return_(&[one]);
            builder.switch_to_block(compare);
        }
        let table = data_address(builder, table, pointer);
        let mut all = vec![table];
        all.extend_from_slice(arguments);
        let call = builder.ins().call(function, &all);
        let results = builder.inst_results(call).to_vec();
        builder.ins().return_(&results);
        Ok(())
    }
}
