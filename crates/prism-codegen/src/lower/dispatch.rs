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
pub(super) const DIRECTORY_WORD_OFFSET: i32 = 56;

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
        let fail = self.builder.create_block();
        let hit = self.builder.create_block();
        let entry = self.directory_probe(descriptor, id, hit, fail);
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

    /// Ends the current block with the probe of the directory of `descriptor` for the
    /// interface of id `id` (D8): a branch to `hit` when its entry names the interface, and to
    /// `fail` when the descriptor has no tables or the entry names another. Gives the address
    /// just past the entry, valid in `hit`: its id is 16 bytes before, its table 8 before.
    pub(super) fn directory_probe(
        &mut self,
        descriptor: Value,
        id: u64,
        hit: cranelift_codegen::ir::Block,
        fail: cranelift_codegen::ir::Block,
    ) -> Value {
        // The directory word; 0 for a type without tables.
        let directory = self.builder.ins().load(
            types::I64,
            MemFlagsData::trusted(),
            descriptor,
            DIRECTORY_WORD_OFFSET,
        );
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
        self.builder.ins().brif(matches, hit, &[], fail, &[]);
        entry
    }

    /// Ends the current block with the test of `word` for the class `class` or the interface
    /// `interface` (D16): a branch to `pass` when it holds an object of it or of a subtype, and
    /// to `fail` otherwise. A class at depth `k` below 8 is found at entry `k` of the
    /// descriptor's display, a deeper one by the runtime; an interface by the directory's
    /// probe. Nothing is loaded through the word before it is known to be a reference, and a
    /// descriptor without tables (a box's, a struct share's) fails.
    pub(super) fn hierarchy_check(
        &mut self,
        word: Value,
        target: &prism_typed_tree::NominalId,
        pass: cranelift_codegen::ir::Block,
        fail: cranelift_codegen::ir::Block,
    ) -> Result<(), BackendError> {
        let pointer = self.pointer();
        let id = self.context.claimed_type_id(target);
        if self.context.file.types.is_interface(target)
            && id == prism_object::COMPARABLE_INTERFACE_ID
        {
            // Scalars implement `Comparable` as narrow immediates (D17 of `kotlin-collections`):
            // references take the fast path through their header; non-references check in a cold
            // block whether the word is an immediate (fetching its descriptor from the registry)
            // or `null` (which fails).
            let from_header = self.builder.create_block();
            let not_reference = self.builder.create_block();
            let from_registry = self.builder.create_block();
            let probe = self.builder.create_block();
            self.builder.append_block_param(probe, pointer);
            let reference = crate::word::is_reference(&mut self.builder, word);
            self.builder
                .ins()
                .brif(reference, from_header, &[], not_reference, &[]);
            self.builder.switch_to_block(from_header);
            let descriptor = crate::word::descriptor_word(&mut self.builder, pointer, word);
            self.builder.ins().jump(probe, &[descriptor.into()]);
            self.builder.switch_to_block(not_reference);
            self.builder.set_cold_block(not_reference);
            let immediate = self.builder.ins().band_imm_u(word, 1);
            self.builder
                .ins()
                .brif(immediate, from_registry, &[], fail, &[]);
            self.builder.switch_to_block(from_registry);
            self.builder.set_cold_block(from_registry);
            let function = self.runtime_function("prism_rt_word_descriptor")?;
            let call = self.builder.ins().call(function, &[word]);
            let descriptor = self.builder.inst_results(call)[0];
            self.builder.ins().jump(probe, &[descriptor.into()]);
            self.builder.switch_to_block(probe);
            let descriptor = self.builder.block_params(probe)[0];
            self.directory_probe(descriptor, id, pass, fail);
            return Ok(());
        }
        let load = self.builder.create_block();
        let reference = crate::word::is_reference(&mut self.builder, word);
        self.builder.ins().brif(reference, load, &[], fail, &[]);
        self.builder.switch_to_block(load);
        let descriptor = crate::word::descriptor_word(&mut self.builder, pointer, word);
        if self.context.file.types.is_interface(target) {
            self.directory_probe(descriptor, id, pass, fail);
            return Ok(());
        }
        let tables = self.builder.create_block();
        let directory = self.builder.ins().load(
            types::I64,
            MemFlagsData::trusted(),
            descriptor,
            DIRECTORY_WORD_OFFSET,
        );
        self.builder.ins().brif(directory, tables, &[], fail, &[]);
        self.builder.switch_to_block(tables);
        self.display_check(word, descriptor, target, pass, fail)
    }

    /// [`Self::hierarchy_check`] of a word that refers to an object of a class, which has
    /// tables: an interface is probed for directly, a class read from the display directly.
    pub(super) fn object_hierarchy_check(
        &mut self,
        word: Value,
        target: &prism_typed_tree::NominalId,
        pass: cranelift_codegen::ir::Block,
        fail: cranelift_codegen::ir::Block,
    ) -> Result<(), BackendError> {
        let pointer = self.pointer();
        let descriptor = crate::word::descriptor_word(&mut self.builder, pointer, word);
        if self.context.file.types.is_interface(target) {
            let id = self.context.claimed_type_id(target);
            self.directory_probe(descriptor, id, pass, fail);
            return Ok(());
        }
        self.display_check(word, descriptor, target, pass, fail)
    }

    /// Ends the current block with the test of the descriptor `descriptor` of the object
    /// `word`, which has tables, for the class `target`: entry `k` of the display for a class
    /// at depth `k` below 8, the runtime for a deeper one.
    pub(super) fn display_check(
        &mut self,
        word: Value,
        descriptor: Value,
        target: &prism_typed_tree::NominalId,
        pass: cranelift_codegen::ir::Block,
        fail: cranelift_codegen::ir::Block,
    ) -> Result<(), BackendError> {
        let id = self.context.claimed_type_id(target);
        let depth = self.context.file.types.superclass_chain(target).len() - 1;
        if depth < prism_object::DISPLAY_LENGTH {
            let found = self.builder.ins().load(
                types::I64,
                MemFlagsData::trusted(),
                descriptor,
                (prism_object::DISPLAY_OFFSET + 8 * depth) as i32,
            );
            let matches = self
                .builder
                .ins()
                .icmp_imm_u(IntCC::Equal, found, id as i64);
            self.builder.ins().brif(matches, pass, &[], fail, &[]);
        } else {
            let id = self.builder.ins().iconst(types::I64, id as i64);
            let depth = self.builder.ins().iconst(types::I32, depth as i64);
            let function = self.runtime_function("prism_rt_class_is")?;
            let call = self.builder.ins().call(function, &[word, id, depth]);
            let matches = self.builder.inst_results(call)[0];
            self.builder.ins().brif(matches, pass, &[], fail, &[]);
        }
        Ok(())
    }

    /// The class or interface a test or cast for `ty`, which is not nullable, checks with
    /// [`Self::hierarchy_check`]: an interface, or a class, which is a share of its contents
    /// from MIR on.
    pub(super) fn hierarchy_target(
        &self,
        ty: &prism_typed_tree::Type,
    ) -> Option<prism_typed_tree::NominalId> {
        let types_table = &self.context.file.types;
        match ty {
            prism_typed_tree::Type::Interface { id, .. } => Some(id.clone()),
            prism_typed_tree::Type::Rc(contents) => match contents.as_ref() {
                prism_typed_tree::Type::Struct { id, .. } if types_table.is_class(id) => {
                    Some(id.clone())
                }
                _ => None,
            },
            _ => None,
        }
    }
}
