//! `ArrayList`'s fast paths (D6 and D7 of `kotlin-collections`, owner's decision 9).
//!
//! Code that does not import `/prism/collections/array_list` reads an `ArrayList` through the
//! contract `prism-object` gives the class, never through its layout (the zero-marker
//! invariant: no unit reads another file's layout): its class id is derived from its name
//! (D-019), its own id sits at a fixed entry of its display, and its storage, length and count
//! of changes at the offsets of `ArrayListContents`, which a test compares with the compiler's
//! layout of the class. An object passes the test only when its descriptor has tables and its
//! display names `ArrayList` at that entry; `ArrayList` is final, so nothing else does, and
//! every other object takes the ordinary path.
//!
//! - The `for` loop's index form calls four built-ins the MIR emits ([`BuiltinFunction`]'s
//!   `ArrayList*`), each lowered here inline.
//! - `get` of `MutableList` and the getter of `size` of the collection interfaces, called on
//!   an interface receiver, test the class and read the list inline when it is an `ArrayList`,
//!   and make the interface call otherwise.

use super::{aligned, BodyLowering, UNREACHABLE};
use crate::error::BackendError;
use crate::representation::INT;
use cranelift_codegen::ir::{condcodes::IntCC, types, Block, InstBuilder, MemFlagsData, Value};
use cranelift_module::Module;
use prism_ast::Span;
use prism_mir::Operand;
use prism_object::{
    ARRAY_LIST_DISPLAY_DEPTH, ARRAY_LIST_LENGTH_OFFSET, ARRAY_LIST_MODIFICATIONS_OFFSET,
    ARRAY_LIST_MODULE, ARRAY_LIST_NAME, ARRAY_LIST_STORAGE_OFFSET, DISPLAY_OFFSET,
};
use prism_typed_tree::{BuiltinFunction, DeclarationPath, DispatchKind, NominalId, Type};

/// The member an interface call reaches that has an inline form on an `ArrayList`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ArrayListMember {
    /// `MutableList.get(index)`: the element at `index`, shared, after `IndexOutOfBounds` is
    /// ruled out as `ArrayList.get` rules it out.
    Get,
    /// The getter of `size` of `Collection` (the declaration every collection interface's
    /// `size` reaches): the length.
    Size,
}

impl ArrayListMember {
    /// The member with an inline form that a dispatched call of `member` through `kind` makes,
    /// if any: an interface call of `MutableList.get` or of `Collection.size`.
    pub(super) fn of(member: &DeclarationPath, kind: &DispatchKind) -> Option<ArrayListMember> {
        let DispatchKind::Interface { interface } = kind else {
            return None;
        };
        match (
            interface.module.as_str(),
            interface.name.as_str(),
            member.name.as_str(),
        ) {
            ("prism/collections/list", "List", "get") => Some(ArrayListMember::Get),
            ("prism/collections/collection", "Collection", "size") => Some(ArrayListMember::Size),
            _ => None,
        }
    }
}

/// Whether a call of `member` through `kind`, or of the member `name` of `ArrayList` itself
/// (`kind` `None`), is `set` or `removeAt` of a list, whose index an `ArrayList` checks at the
/// caller's line before the call (task 4.6 of `kotlin-collections`).
pub(super) fn checks_index(module: &str, name: &str, kind: Option<&DispatchKind>) -> bool {
    if !matches!(name, "set" | "removeAt") {
        return false;
    }
    match kind {
        Some(DispatchKind::Interface { interface }) => {
            interface.module == "prism/collections/list" && interface.name == "MutableList"
        }
        Some(_) => false,
        None => module == ARRAY_LIST_MODULE,
    }
}

impl<M: Module> BodyLowering<'_, '_, M> {
    /// The index check of `set` and `removeAt` on an `ArrayList`, before the call and at the
    /// caller's line (task 4.6 of `kotlin-collections`): `IndexOutOfBoundsException` with
    /// Kotlin's message when `index` is outside `0..<length`. The call's operands are no longer
    /// recorded, so the raise first releases what the call would have consumed: the receiver
    /// (`consumed_list`) and the element word `set` takes (`consumed_word`), as `get`'s inline
    /// read does. `test_class` for a receiver of an interface type: any other class takes the
    /// call alone, which checks its own index.
    pub(super) fn array_list_index_check(
        &mut self,
        list: Value,
        index: Value,
        test_class: bool,
        consumed_list: bool,
        consumed_word: Option<Value>,
        span: Span,
    ) -> Result<(), BackendError> {
        let checked = self.builder.create_block();
        if test_class {
            let list_block = self.builder.create_block();
            self.array_list_check(list, list_block, checked)?;
            self.builder.switch_to_block(list_block);
        }
        let length = self.array_list_int(list, ARRAY_LIST_LENGTH_OFFSET);
        let outside = self
            .builder
            .ins()
            .icmp(IntCC::UnsignedGreaterThanOrEqual, index, length);
        let failure = self.builder.create_block();
        self.builder.set_cold_block(failure);
        self.builder.ins().brif(outside, failure, &[], checked, &[]);
        self.builder.switch_to_block(failure);
        if let Some(word) = consumed_word {
            self.call_runtime("prism_rt_word_release", &[word])?;
        }
        if consumed_list {
            self.call_runtime(crate::glue::RELEASE, &[list])?;
        }
        let record = self.location_record(span)?;
        self.call_runtime(
            "prism_rt_raise_index_out_of_bounds",
            &[index, length, record],
        )?;
        self.builder.ins().trap(UNREACHABLE);
        self.builder.switch_to_block(checked);
        Ok(())
    }

    /// Ends the current block with the test of the object word `word` for the class
    /// `ArrayList`: a branch to `pass` when it refers to an object whose descriptor has tables
    /// and whose display names `ArrayList` at its depth, and to `fail` otherwise. Nothing is
    /// loaded through a word that is not a reference.
    pub(super) fn array_list_check(
        &mut self,
        word: Value,
        pass: Block,
        fail: Block,
    ) -> Result<(), BackendError> {
        let pointer = self.pointer();
        let id = self.context.claimed_type_id(&NominalId::new(
            ARRAY_LIST_MODULE.to_string(),
            ARRAY_LIST_NAME.to_string(),
        ));
        let load = self.builder.create_block();
        let tables = self.builder.create_block();
        let reference = crate::word::is_reference(&mut self.builder, word);
        self.builder.ins().brif(reference, load, &[], fail, &[]);
        self.builder.switch_to_block(load);
        let descriptor = crate::word::descriptor_word(&mut self.builder, pointer, word);
        let directory = self.builder.ins().load(
            types::I64,
            MemFlagsData::trusted(),
            descriptor,
            super::dispatch::DIRECTORY_WORD_OFFSET,
        );
        self.builder.ins().brif(directory, tables, &[], fail, &[]);
        self.builder.switch_to_block(tables);
        let found = self.builder.ins().load(
            types::I64,
            MemFlagsData::trusted(),
            descriptor,
            (DISPLAY_OFFSET + 8 * ARRAY_LIST_DISPLAY_DEPTH) as i32,
        );
        let matches = self
            .builder
            .ins()
            .icmp_imm_u(IntCC::Equal, found, id as i64);
        self.builder.ins().brif(matches, pass, &[], fail, &[]);
        Ok(())
    }

    /// The object a built-in of the loop's index form takes: its operand, a shared borrow of
    /// the collection (or the collection itself), read through its references.
    fn array_list_object(&mut self, operand: &Operand, span: Span) -> Result<Value, BackendError> {
        let ty = self
            .operand_type(operand)
            .ok_or_else(|| BackendError::new("operand of unknown type"))?;
        let pointer = self.pointer();
        let mut value = self.operand(operand, span)?.scalar()?;
        let mut referent = &ty;
        while let Type::Reference { inner, .. } = referent {
            value = self.builder.ins().load(pointer, aligned(), value, 0);
            referent = inner;
        }
        Ok(value)
    }

    /// Releases the share of the object `reference` a call would have consumed, in line while
    /// another reference keeps the object (its count stays above one), and through the
    /// runtime's release otherwise, which may destroy it: the same count word as
    /// `prism_rt_object_release` leaves, without a call on the common path.
    pub(super) fn release_object_in_line(&mut self, reference: Value) -> Result<(), BackendError> {
        self.release_object_in_line_calling(reference, crate::glue::RELEASE, &[reference])
    }

    /// [`Self::release_object_in_line`], calling `slow_release` with `arguments` on the cold
    /// path (used by direct class function-typed properties to pass the holder reference to
    /// `prism_rt_part_closure_release_from_owner`, D11 of `shared-function-values`).
    ///
    /// Uses a signed comparison against `2 * ONE_REFERENCE`: every part closure sets bit 63
    /// (`PART_BIT`), making its count word negative so it always takes the runtime path with
    /// zero extra instructions on non-part objects.
    pub(super) fn release_object_in_line_calling(
        &mut self,
        reference: Value,
        slow_release: &'static str,
        arguments: &[Value],
    ) -> Result<(), BackendError> {
        if !self.take_in_line_join() {
            self.call_runtime(slow_release, arguments)?;
            return Ok(());
        }
        let header = -(prism_object::HEADER_SIZE as i32);
        let count = self
            .builder
            .ins()
            .load(types::I64, aligned(), reference, header);
        let kept = self.builder.ins().icmp_imm_s(
            IntCC::SignedGreaterThanOrEqual,
            count,
            (2 * prism_object::ONE_REFERENCE) as i64,
        );
        let in_line = self.builder.create_block();
        let through_runtime = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder
            .ins()
            .brif(kept, in_line, &[], through_runtime, &[]);
        // Each block is sealed once its predecessors are known (as `check_stack` says): a body
        // of many drops would otherwise leave as many unsealed blocks to the end.
        self.builder.seal_block(in_line);
        self.builder.seal_block(through_runtime);
        self.builder.switch_to_block(in_line);
        let lowered = self
            .builder
            .ins()
            .iadd_imm_s(count, -(prism_object::ONE_REFERENCE as i64));
        self.builder
            .ins()
            .store(aligned(), lowered, reference, header);
        self.builder.ins().jump(done, &[]);
        self.builder.switch_to_block(through_runtime);
        self.builder.set_cold_block(through_runtime);
        self.call_runtime(slow_release, arguments)?;
        self.builder.ins().jump(done, &[]);
        self.builder.seal_block(done);
        self.builder.switch_to_block(done);
        Ok(())
    }

    /// The 32-bit field at `offset` of the `ArrayList` `list`.
    fn array_list_int(&mut self, list: Value, offset: usize) -> Value {
        self.builder.ins().load(INT, aligned(), list, offset as i32)
    }

    /// Ends the current block with a cold call that raises `ConcurrentModificationException` at
    /// `span` when `condition` holds, and continues in a fresh block otherwise.
    fn raise_concurrent_modification_if(
        &mut self,
        condition: Value,
        span: Span,
    ) -> Result<(), BackendError> {
        let failure = self.builder.create_block();
        let fine = self.builder.create_block();
        self.builder.set_cold_block(failure);
        self.builder.ins().brif(condition, failure, &[], fine, &[]);
        self.builder.switch_to_block(failure);
        let record = self.location_record(span)?;
        self.call_runtime("prism_rt_raise_concurrent_modification", &[record])?;
        self.builder.ins().trap(UNREACHABLE);
        self.builder.switch_to_block(fine);
        Ok(())
    }

    /// The element at `index` of the `ArrayList` `list`, shared unless `lent` (a lent result,
    /// D6 of `count-optimizer`): its storage's word at `index`, read with the array's own
    /// bounds check, which the list's length (at most the storage's) makes unreachable.
    fn array_list_element(
        &mut self,
        list: Value,
        index: Value,
        lent: bool,
        span: Span,
    ) -> Result<Value, BackendError> {
        let pointer = self.pointer();
        let storage =
            self.builder
                .ins()
                .load(pointer, aligned(), list, ARRAY_LIST_STORAGE_OFFSET as i32);
        let address = self.array_element(storage, index, true, span)?;
        let word = self.builder.ins().load(types::I64, aligned(), address, 0);
        if !lent {
            self.retain_word(word)?;
        }
        Ok(word)
    }

    /// A built-in of the `for` loop's index form (D6 of `kotlin-collections`), inline. Gives
    /// its result.
    pub(super) fn array_list_builtin(
        &mut self,
        builtin: BuiltinFunction,
        arguments: &[Operand],
        lent: bool,
        span: Span,
    ) -> Result<Value, BackendError> {
        let argument = |index: usize| {
            arguments
                .get(index)
                .ok_or_else(|| BackendError::new("an ArrayList built-in without its arguments"))
        };
        let list = self.array_list_object(argument(0)?, span)?;
        match builtin {
            // `0` for an `ArrayList`, `1` for an object whose descriptor names the member that
            // gives its list (D11 of `state-objects`), `2` otherwise.
            BuiltinFunction::IterationForm => {
                let pass = self.builder.create_block();
                let fail = self.builder.create_block();
                let entry = self.builder.create_block();
                let done = self.builder.create_block();
                self.builder.append_block_param(done, types::I32);
                self.array_list_check(list, pass, fail)?;
                self.builder.switch_to_block(pass);
                let array_list = self.builder.ins().iconst(types::I32, 0);
                self.builder.ins().jump(done, &[array_list.into()]);
                self.builder.switch_to_block(fail);
                let other = self.builder.ins().iconst(types::I32, 2);
                let reference = crate::word::is_reference(&mut self.builder, list);
                self.builder
                    .ins()
                    .brif(reference, entry, &[], done, &[other.into()]);
                self.builder.switch_to_block(entry);
                let pointer = self.pointer();
                let descriptor = crate::word::descriptor_word(&mut self.builder, pointer, list);
                let slot = self.builder.ins().load(
                    pointer,
                    MemFlagsData::trusted(),
                    descriptor,
                    crate::unit::DESCRIPTOR_ITERATION_OFFSET as i32,
                );
                let listed = self.builder.ins().icmp_imm_s(IntCC::Equal, slot, 0);
                let form = self.builder.ins().uextend(types::I32, listed);
                let form = self.builder.ins().iadd_imm_s(form, 1);
                self.builder.ins().jump(done, &[form.into()]);
                self.builder.switch_to_block(done);
                Ok(self.builder.block_params(done)[0])
            }
            // The member the descriptor names, called through its slot as a virtual call is,
            // with the object, which a member's receiver lends: it registers the class's reads
            // and gives the list, shared. Only made once `IterationForm` gave `1`.
            BuiltinFunction::IterationList => {
                let pointer = self.pointer();
                let descriptor = crate::word::descriptor_word(&mut self.builder, pointer, list);
                let slot = self.builder.ins().load(
                    pointer,
                    MemFlagsData::trusted(),
                    descriptor,
                    crate::unit::DESCRIPTOR_ITERATION_OFFSET as i32,
                );
                let code = self
                    .builder
                    .ins()
                    .load(pointer, MemFlagsData::trusted(), slot, 0);
                let signature = crate::representation::signature(
                    &[Type::Any],
                    &Type::Any,
                    self.context.call_conv,
                    pointer,
                );
                let signature = self.builder.import_signature(signature);
                let call = self.builder.ins().call_indirect(signature, code, &[list]);
                Ok(self.builder.inst_results(call)[0])
            }
            BuiltinFunction::ArrayListModifications => {
                Ok(self.array_list_int(list, ARRAY_LIST_MODIFICATIONS_OFFSET))
            }
            BuiltinFunction::ArrayListLength => {
                Ok(self.array_list_int(list, ARRAY_LIST_LENGTH_OFFSET))
            }
            BuiltinFunction::ArrayListNext => {
                let cursor = self.operand(argument(1)?, span)?.scalar()?;
                let expected = self.operand(argument(2)?, span)?.scalar()?;
                // Java's `ArrayList.Itr.next`: the count first. Its cursor check against the
                // length (`NoSuchElementException`) is not made: the loop's test found the
                // cursor below the length the count was read with, every change of the length
                // changes the count, and the cursor only steps by one, so once the count is
                // unchanged the cursor is inside the list. The read keeps the array's own
                // bounds check, which holds whatever the list did: the words past the length
                // are null (D25 of `kotlin-collections`).
                let modifications = self.array_list_int(list, ARRAY_LIST_MODIFICATIONS_OFFSET);
                let changed = self
                    .builder
                    .ins()
                    .icmp(IntCC::NotEqual, modifications, expected);
                self.raise_concurrent_modification_if(changed, span)?;
                self.array_list_element(list, cursor, lent, span)
            }
            other => Err(BackendError::new(format!(
                "{:?} is not an ArrayList built-in",
                other
            ))),
        }
    }

    /// The inline form of `member` on the `ArrayList` `list`, the receiver word of an interface
    /// call whose operands are `values` (the receiver first): `get`'s element or `size`. A
    /// receiver the call would have consumed (`consumed`) is released, after the read and
    /// before a raise, as the callee would have.
    pub(super) fn array_list_member(
        &mut self,
        member: ArrayListMember,
        list: Value,
        values: &[Value],
        consumed: bool,
        span: Span,
    ) -> Result<Value, BackendError> {
        let result = match member {
            ArrayListMember::Size => self.array_list_int(list, ARRAY_LIST_LENGTH_OFFSET),
            ArrayListMember::Get => {
                let index = *values
                    .get(1)
                    .ok_or_else(|| BackendError::new("a get without its index"))?;
                let length = self.array_list_int(list, ARRAY_LIST_LENGTH_OFFSET);
                let outside =
                    self.builder
                        .ins()
                        .icmp(IntCC::UnsignedGreaterThanOrEqual, index, length);
                let failure = self.builder.create_block();
                let inside = self.builder.create_block();
                self.builder.set_cold_block(failure);
                self.builder.ins().brif(outside, failure, &[], inside, &[]);
                self.builder.switch_to_block(failure);
                if consumed {
                    self.call_runtime(crate::glue::RELEASE, &[list])?;
                }
                let record = self.location_record(span)?;
                self.call_runtime(
                    "prism_rt_raise_index_out_of_bounds",
                    &[index, length, record],
                )?;
                self.builder.ins().trap(UNREACHABLE);
                self.builder.switch_to_block(inside);
                self.array_list_element(list, index, false, span)?
            }
        };
        if consumed {
            self.release_object_in_line(list)?;
        }
        Ok(result)
    }
}
