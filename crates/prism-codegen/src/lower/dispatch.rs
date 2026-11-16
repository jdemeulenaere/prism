//! Dispatched calls (D9 of `interfaces-and-inheritance`): where a virtual or an interface call
//! finds the code it calls.
//!
//! - A **virtual call** loads the receiver object's descriptor from its header, the address of
//!   a function-table slot from the class table at its position, and the code from the slot:
//!   three dependent loads, no test, since a value of class type `C` refers to an object of `C`
//!   or of a subclass of `C`.
//! - An **interface call** finds the descriptor of what the word holds (an immediate's from the
//!   registry, in a cold block), tests that it has tables, probes its directory once for the
//!   interface's id, and loads the slot from the table the entry names. A word that holds no
//!   object of the interface ends the program with the failed cast.

use super::{aligned, BodyLowering};
use crate::error::BackendError;
use cranelift_codegen::ir::{condcodes::IntCC, types, InstBuilder, MemFlagsData, Value};
use cranelift_module::Module;
use prism_ast::Span;
use prism_object::{CLASS_TABLE_OFFSET, DIRECTORY_ENTRY_SIZE, DIRECTORY_MASK_SHIFT};
use prism_typed_tree::{Dispatch, DispatchKind};

/// The offset of a descriptor's directory word.
const DIRECTORY_WORD_OFFSET: i32 = 56;

impl<M: Module> BodyLowering<'_, '_, M> {
    /// The code a dispatched call of `dispatch` on `receiver` (an object reference or a word)
    /// calls.
    pub(super) fn dispatched_code(
        &mut self,
        dispatch: &Dispatch,
        receiver: Value,
        span: Span,
    ) -> Result<Value, BackendError> {
        let pointer = self.pointer();
        let table_offset = CLASS_TABLE_OFFSET as i32 + 8 * dispatch.position as i32;
        let slot = match &dispatch.kind {
            DispatchKind::Virtual { .. } => {
                let descriptor = self.builder.ins().load(pointer, aligned(), receiver, -8);
                self.builder
                    .ins()
                    .load(pointer, MemFlagsData::trusted(), descriptor, table_offset)
            }
            DispatchKind::Interface { interface } => {
                let id = self.context.claimed_type_id(interface);
                let name = format!("{}::{}", interface.module, interface.name);
                let table = self.interface_table(receiver, id, &name, span)?;
                self.builder.ins().load(
                    pointer,
                    MemFlagsData::trusted(),
                    table,
                    8 * dispatch.position as i32,
                )
            }
        };
        Ok(self
            .builder
            .ins()
            .load(pointer, MemFlagsData::trusted(), slot, 0))
    }

    /// The address of the table for the interface of id `id`, named `name`, of what the word
    /// `word` holds, or the failed cast when it holds no object of the interface.
    fn interface_table(
        &mut self,
        word: Value,
        id: u64,
        name: &str,
        span: Span,
    ) -> Result<Value, BackendError> {
        let pointer = self.pointer();
        // The descriptor: an object's from its header, an immediate's from the registry.
        let immediate = self.builder.ins().band_imm_u(word, 1);
        let from_registry = self.builder.create_block();
        let from_header = self.builder.create_block();
        let found = self.builder.create_block();
        self.builder.append_block_param(found, pointer);
        self.builder
            .ins()
            .brif(immediate, from_registry, &[], from_header, &[]);
        self.builder.switch_to_block(from_registry);
        self.builder.set_cold_block(from_registry);
        let function = self.runtime_function("prism_rt_word_descriptor")?;
        let call = self.builder.ins().call(function, &[word]);
        let descriptor = self.builder.inst_results(call)[0];
        self.builder.ins().jump(found, &[descriptor.into()]);
        self.builder.switch_to_block(from_header);
        let descriptor = self.builder.ins().load(pointer, aligned(), word, -8);
        self.builder.ins().jump(found, &[descriptor.into()]);
        self.builder.switch_to_block(found);
        let descriptor = self.builder.block_params(found)[0];
        // The directory word; 0 for a type without tables.
        let directory = self.builder.ins().load(
            types::I64,
            MemFlagsData::trusted(),
            descriptor,
            DIRECTORY_WORD_OFFSET,
        );
        let fail = self.builder.create_block();
        let probe = self.builder.create_block();
        self.builder.ins().brif(directory, probe, &[], fail, &[]);
        self.builder.switch_to_block(probe);
        let shift = self.builder.ins().band_imm_u(directory, 0x3F);
        let interface = self.builder.ins().iconst(types::I64, id as i64);
        let shifted = self.builder.ins().ushr(interface, shift);
        let mask = self
            .builder
            .ins()
            .ushr_imm_u(directory, i64::from(DIRECTORY_MASK_SHIFT));
        let index = self.builder.ins().band(shifted, mask);
        // Entry `index` is at `descriptor - 16 * (index + 1)`.
        let offset = self
            .builder
            .ins()
            .imul_imm_u(index, DIRECTORY_ENTRY_SIZE as i64);
        let entry = self.builder.ins().isub(descriptor, offset);
        let entry_id = self.builder.ins().load(
            types::I64,
            MemFlagsData::trusted(),
            entry,
            -(DIRECTORY_ENTRY_SIZE as i32),
        );
        let matches = self
            .builder
            .ins()
            .icmp_imm_u(IntCC::Equal, entry_id, id as i64);
        let hit = self.builder.create_block();
        self.builder.ins().brif(matches, hit, &[], fail, &[]);
        self.builder.switch_to_block(fail);
        self.builder.set_cold_block(fail);
        self.class_cast_failed_named(word, name, span)?;
        self.builder.switch_to_block(hit);
        Ok(self.builder.ins().load(
            pointer,
            MemFlagsData::trusted(),
            entry,
            -(DIRECTORY_ENTRY_SIZE as i32) + 8,
        ))
    }
}
