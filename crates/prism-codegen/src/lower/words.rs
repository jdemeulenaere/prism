//! Words in a body (`uniform-words`): the box and unbox coercions, type tests and counts over
//! values of type `Any` and `Any?`, built from the sequences of [`crate::word`].
//!
//! - A **box** ([`BodyLowering::lower_box`], D6) gives the word of a typed value: two
//!   instructions for an immediate kind, one runtime call for a 64-bit number, nothing for a
//!   share. A nullable with a tag byte gives 0 on the path where its tag is 0.
//! - An **unbox** ([`BodyLowering::lower_unbox`], D7) tests the word and reads the value out
//!   of it. A test that fails calls `prism_rt_raise_class_cast` from a cold block of its own
//!   (`as`), or gives `null`, after releasing the word when the cast consumed it (`as?`).
//! - A **type test** ([`BodyLowering::lower_is_type`], D8) is the same test, as a `Bool`.
//!
//! Every test decides from the word alone before anything is loaded through it:
//! [`crate::word::is_reference`] comes before the load of a header or of a box's number, on
//! every path.

use super::{aligned, BodyLowering, Lowered, UNREACHABLE};
use crate::error::BackendError;
use crate::layout::Shape;
use crate::representation::{is_pointer, machine_type};
use crate::unit::DescriptorEntries;
use crate::word::{self, WordForm};
use cranelift_codegen::ir::{condcodes::IntCC, types, Block, InstBuilder, Value};
use cranelift_module::Module;
use prism_ast::Span;
use prism_mir::{Operand, Place};
use prism_typed_tree::Type;

impl<M: Module> BodyLowering<'_, '_, M> {
    /// The word form of `ty`, which is not nullable.
    fn word_form(&self, ty: &Type) -> Result<WordForm, BackendError> {
        word::word_form(ty, machine_type(ty, self.pointer()))
            .ok_or_else(|| BackendError::new(format!("{} has no word form", ty)))
    }

    /// The address of the location record of `span`, where a box is made: the one a body
    /// annotated `@TrackCaller` received, or the record of the expression.
    fn word_site(&mut self, span: Span) -> Result<Value, BackendError> {
        match self.caller_location()? {
            Some(location) => Ok(location),
            None => {
                let record = self.context.caller_location(span.line, span.column)?;
                Ok(self.data(record))
            }
        }
    }

    /// `Rvalue::Box`: the word of the operand, a value with a word form or a nullable of one
    /// (D6 of `uniform-words`).
    pub(super) fn lower_box(
        &mut self,
        operand: &Operand,
        span: Span,
    ) -> Result<Lowered, BackendError> {
        let ty = self
            .operand_type(operand)
            .ok_or_else(|| BackendError::new("a box of an operand of unknown type"))?;
        let value = self.operand(operand, span)?;
        Ok(Lowered::Scalar(self.box_value(&ty, value, span)?))
    }

    /// The word of `value`, of type `ty`.
    fn box_value(&mut self, ty: &Type, value: Lowered, span: Span) -> Result<Value, BackendError> {
        let inner = match ty {
            Type::Nullable(inner) => inner.as_ref(),
            // An immediate kind is tagged in place; a 64-bit number is boxed by the runtime;
            // a share and a word are the word already.
            _ => {
                return Ok(match self.word_form(ty)? {
                    WordForm::Immediate { id, machine } => {
                        word::tag(&mut self.builder, value.scalar()?, machine, id)
                    }
                    WordForm::Box { allocate, .. } => {
                        let site = self.word_site(span)?;
                        self.call_runtime(allocate, &[value.scalar()?, site])?[0]
                    }
                    WordForm::Share | WordForm::Word | WordForm::String | WordForm::Function => {
                        value.scalar()?
                    }
                    WordForm::Enum => {
                        let tag = self.enum_tag(ty)?;
                        let ordinal = self.builder.ins().uextend(types::I64, value.scalar()?);
                        let shifted = self.builder.ins().ishl_imm_s(
                            ordinal,
                            i64::from(prism_runtime::word_layout::PAYLOAD_SHIFT),
                        );
                        let tag = self.builder.ins().uextend(types::I64, tag);
                        self.builder.ins().bor(shifted, tag)
                    }
                })
            }
        };
        // `null` alone (an instance at `Nothing?`) is the null word.
        if *inner == Type::Nothing {
            return Ok(self.builder.ins().iconst(types::I64, 0));
        }
        // A nullable that is one word (a share's, a word's) is the word: `null` is 0 in both.
        if is_pointer(inner) {
            return value.scalar();
        }
        // A nullable with a tag byte: 0 when the tag is 0, else the word of its payload.
        let Lowered::Memory(address) = value else {
            return Err(BackendError::new(format!("a box of {} out of memory", ty)));
        };
        let layout = self.layout(ty)?;
        let Shape::Nullable { payload } = &layout.shape else {
            return Err(BackendError::new(format!("a box of {}", ty)));
        };
        let offset = payload.offset;
        let tag = self.builder.ins().load(types::I8, aligned(), address, 0);
        let present = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.append_block_param(done, types::I64);
        let null = self.builder.ins().iconst(types::I64, 0);
        self.builder
            .ins()
            .brif(tag, present, &[], done, &[null.into()]);
        self.builder.switch_to_block(present);
        let payload_address = self.add(address, offset);
        let payload = self.read_location(super::Location::Memory(payload_address), inner)?;
        let boxed = self.box_value(inner, payload, span)?;
        self.builder.ins().jump(done, &[boxed.into()]);
        self.builder.switch_to_block(done);
        Ok(self.builder.block_params(done)[0])
    }

    /// Ends the current block with the test of `word` for the type `ty`, which is not
    /// nullable: a branch to `pass` when the word holds a value of the type and to `fail`
    /// otherwise (D7 of `uniform-words`). Nothing is loaded through the word before
    /// [`word::is_reference`] holds.
    fn word_check(
        &mut self,
        word: Value,
        ty: &Type,
        pass: Block,
        fail: Block,
    ) -> Result<(), BackendError> {
        let pointer = self.pointer();
        // A class or an interface: its id in the object's tables (D16 of
        // `interfaces-and-inheritance`).
        if let Some(target) = self.hierarchy_target(ty) {
            return self.hierarchy_check(word, &target, pass, fail);
        }
        match self.word_form(ty)? {
            // The low half of the word is the tag.
            WordForm::Immediate { id, .. } => {
                let tagged = word::has_tag(&mut self.builder, word, id);
                self.builder.ins().brif(tagged, pass, &[], fail, &[]);
            }
            // An entry of an enum class: the low half is its tag (D9 of `data-enum-sealed`).
            WordForm::Enum => {
                let tag = self.enum_tag(ty)?;
                let low = self.builder.ins().ireduce(types::I32, word);
                let tagged = self.builder.ins().icmp(IntCC::Equal, low, tag);
                self.builder.ins().brif(tagged, pass, &[], fail, &[]);
            }
            // Every word but `null` is an `Any`.
            WordForm::Word => {
                self.builder.ins().brif(word, pass, &[], fail, &[]);
            }
            // A reference whose header names the runtime's descriptor of the number type, or
            // of every string: there is one per process, and literals name it too.
            WordForm::Box { .. } | WordForm::String => {
                let descriptor = match self.word_form(ty)? {
                    WordForm::Box { descriptor, .. } => descriptor,
                    _ => prism_runtime::STRING_DESCRIPTOR_SYMBOL,
                };
                let load = self.builder.create_block();
                let reference = word::is_reference(&mut self.builder, word);
                self.builder.ins().brif(reference, load, &[], fail, &[]);
                self.builder.switch_to_block(load);
                let found = word::descriptor_word(&mut self.builder, pointer, word);
                let expected = self.context.runtime_data(descriptor)?;
                let expected = self.data(expected);
                let same = self.builder.ins().icmp(IntCC::Equal, found, expected);
                self.builder.ins().brif(same, pass, &[], fail, &[]);
            }
            // A reference whose header names this unit's descriptor of the contents, or, out
            // of line, one that matches it: the record of the type in another unit or in an
            // earlier load of this one.
            WordForm::Share => {
                let Type::Rc(contents) = ty else {
                    return Err(BackendError::new(format!("a share test for {}", ty)));
                };
                let load = self.builder.create_block();
                let other = self.builder.create_block();
                self.builder.set_cold_block(other);
                let reference = word::is_reference(&mut self.builder, word);
                self.builder.ins().brif(reference, load, &[], fail, &[]);
                self.builder.switch_to_block(load);
                let found = word::descriptor_word(&mut self.builder, pointer, word);
                let own = self.descriptor_address(contents, DescriptorEntries::NONE)?;
                let same = self.builder.ins().icmp(IntCC::Equal, found, own);
                self.builder.ins().brif(same, pass, &[], other, &[]);
                self.builder.switch_to_block(other);
                let matches = self.call_runtime(word::IS, &[word, own])?[0];
                self.builder.ins().brif(matches, pass, &[], fail, &[]);
            }
            WordForm::Function => {
                let fingerprint = self.context.function_fingerprint_data(ty)?;
                let expected = self.data(fingerprint);
                let matches = self.call_runtime(word::IS_FUNCTION, &[word, expected])?[0];
                self.builder.ins().brif(matches, pass, &[], fail, &[]);
            }
        }
        Ok(())
    }

    /// Whether `operand` is a class value that is not nullable, or a borrow of one: a word
    /// that refers to an object with tables, which a test reads without testing it first
    /// (D16 of `interfaces-and-inheritance`).
    fn is_class_object(&self, operand: &Operand) -> bool {
        let mut ty = match self.operand_type(operand) {
            Some(ty) => ty,
            None => return false,
        };
        while let Type::Reference { inner, .. } = ty {
            ty = *inner;
        }
        matches!(ty, Type::Rc(_)) && self.context.file.types.is_object_reference(&ty)
    }

    /// [`Self::word_check`], but for a class target over a word known to be an object
    /// (`object`), which is tested by its display alone.
    fn checked_word(
        &mut self,
        word: Value,
        ty: &Type,
        object: bool,
        pass: Block,
        fail: Block,
    ) -> Result<(), BackendError> {
        if object {
            if let Some(target) = self.hierarchy_target(ty) {
                return self.object_hierarchy_check(word, &target, pass, fail);
            }
        }
        self.word_check(word, ty, pass, fail)
    }

    /// Whether values of `ty` are the word of an object: a class value, an interface value, or
    /// the nullable of one.
    fn is_object_word(&self, ty: &Type) -> bool {
        let inner = match ty {
            Type::Nullable(inner) => inner.as_ref(),
            other => other,
        };
        matches!(inner, Type::Interface { .. })
            || self.context.file.types.is_object_reference(inner)
    }

    /// The address of the unit's descriptor of `ty`, after the directory of a class's tables
    /// (D8 of `interfaces-and-inheritance`).
    pub(super) fn descriptor_address(
        &mut self,
        ty: &Type,
        entries: DescriptorEntries,
    ) -> Result<Value, BackendError> {
        let id = self.context.type_descriptor(ty, entries)?;
        let offset = self.context.descriptor_offset(id);
        let address = self.data(id);
        Ok(if offset == 0 {
            address
        } else {
            self.builder.ins().iadd_imm_s(address, offset)
        })
    }

    /// The address of the descriptor a cast to `ty`, which is not nullable, tests a word
    /// against, for the cast error: the unit's own descriptor of a share's contents, the
    /// runtime's of a box, and null for a type tested without one.
    fn tested_descriptor(&mut self, ty: &Type) -> Result<Value, BackendError> {
        let pointer = self.pointer();
        if *ty == Type::Nothing || self.hierarchy_target(ty).is_some() {
            return Ok(self.builder.ins().iconst(pointer, 0));
        }
        match (self.word_form(ty)?, ty) {
            (WordForm::Share, Type::Rc(contents)) => {
                self.descriptor_address(contents, DescriptorEntries::NONE)
            }
            (WordForm::Box { descriptor, .. }, _) => {
                let expected = self.context.runtime_data(descriptor)?;
                Ok(self.data(expected))
            }
            (WordForm::String, _) => {
                let expected = self
                    .context
                    .runtime_data(prism_runtime::STRING_DESCRIPTOR_SYMBOL)?;
                Ok(self.data(expected))
            }
            _ => Ok(self.builder.ins().iconst(pointer, 0)),
        }
    }

    /// The value of the type `ty`, which is not nullable, that `word` holds: `word` must have
    /// passed [`Self::word_check`] for it. The high half of an immediate, a box's number, or
    /// the word itself for a share and a word.
    fn word_contents(&mut self, word: Value, ty: &Type) -> Result<Value, BackendError> {
        Ok(match self.word_form(ty)? {
            WordForm::Immediate { machine, .. } => word::untag(&mut self.builder, word, machine),
            WordForm::Box { machine, .. } => self.builder.ins().load(machine, aligned(), word, 0),
            WordForm::Share | WordForm::Word | WordForm::String | WordForm::Function => word,
            WordForm::Enum => word::untag(&mut self.builder, word, types::I32),
        })
    }

    /// The tag of the narrow immediates of the enum class `ty`: the tag word of the unit's
    /// descriptor of it, which the linker wrote (D9 of `data-enum-sealed`).
    pub(super) fn enum_tag(&mut self, ty: &Type) -> Result<Value, BackendError> {
        let Type::EnumClass(id) = ty else {
            return Err(BackendError::new(format!("the tag of {}", ty)));
        };
        let descriptor = self.context.enum_descriptor(id)?;
        let address = self.data(descriptor);
        const TAG: i32 = std::mem::offset_of!(prism_runtime::TypeDescriptor, tag) as i32;
        Ok(self.builder.ins().load(types::I32, aligned(), address, TAG))
    }

    /// The word an unbox or a type test reads from `operand`: the operand itself when it is a
    /// word, moved, and the word behind it when it is a shared borrow of one. Gives whether
    /// the operand was the word itself.
    fn tested_word(
        &mut self,
        operand: &Operand,
        span: Span,
    ) -> Result<(Value, bool), BackendError> {
        let ty = self
            .operand_type(operand)
            .ok_or_else(|| BackendError::new("a test of an operand of unknown type"))?;
        let value = self.operand(operand, span)?.scalar()?;
        match ty {
            Type::Reference { inner, .. } if inner.is_word() => Ok((
                self.builder.ins().load(types::I64, aligned(), value, 0),
                false,
            )),
            ty if ty.is_word() => Ok((value, true)),
            // A class or an interface value is the word of its object (D16 of
            // `interfaces-and-inheritance`), and so is the nullable of one.
            ty if self.is_object_word(&ty) => Ok((value, true)),
            Type::Reference { inner, .. } if self.is_object_word(&inner) => Ok((
                self.builder.ins().load(types::I64, aligned(), value, 0),
                false,
            )),
            other => Err(BackendError::new(format!(
                "a test of a {}, which is not a word",
                other
            ))),
        }
    }

    /// `Rvalue::Unbox` and `Rvalue::UnboxOrNull` into `place` (D7 of `uniform-words`): the
    /// value of the place's type that the word holds. A word that does not hold one ends the
    /// program with the class-cast error at `span`, raised from a cold block, or, for a safe
    /// cast, gives `null`, the word released first when the operand was the word itself. A
    /// nullable type accepts the word 0, as `null`.
    pub(super) fn lower_unbox(
        &mut self,
        place: &Place,
        operand: &Operand,
        safe: bool,
        span: Span,
    ) -> Result<(), BackendError> {
        let ty = place.ty(self.body, self.types());
        if let Type::Reference { inner, .. } = &ty {
            return self.lower_borrowed_unbox(place, operand, inner, span);
        }
        let (word, consumed) = self.tested_word(operand, span)?;
        let (target, nullable) = match &ty {
            Type::Nullable(inner) => (inner.as_ref().clone(), true),
            other => (other.clone(), false),
        };
        // `Nothing` has no value, so a body never reads one: the word an override of a member
        // of `List<Nothing>` is given (`EmptyList.contains(element: Nothing)`, called through
        // `List<Int>`) is released and nothing is written, as Kotlin's erased parameter is
        // never read.
        if target == Type::Nothing && !nullable {
            if consumed {
                self.release_word(word)?;
            }
            return Ok(());
        }
        // The result is one machine value, joined in `done`, or a nullable with a tag byte,
        // written where it lives on each path.
        let in_memory = self.is_memory(&ty);
        let address = if in_memory {
            Some(self.address(place)?)
        } else {
            None
        };
        let machine = if in_memory {
            None
        } else {
            Some(machine_type(&ty, self.pointer()).ok_or_else(|| {
                BackendError::new(format!("an unbox into {}, which is no scalar", ty))
            })?)
        };
        let pass = self.builder.create_block();
        let fail = self.builder.create_block();
        let done = self.builder.create_block();
        if let Some(machine) = machine {
            self.builder.append_block_param(done, machine);
        }
        // `null`, for a nullable type: the word 0 passes as it.
        let null = nullable.then(|| self.builder.create_block());
        if target == Type::Nothing {
            // `Nothing` has no non-null values: `Nothing?` accepts only the null word 0.
            if let Some(null) = null {
                self.builder.ins().brif(word, fail, &[], null, &[]);
            } else {
                self.builder.ins().jump(fail, &[]);
            }
        } else {
            if let Some(null) = null {
                let test = self.builder.create_block();
                self.builder.ins().brif(word, test, &[], null, &[]);
                self.builder.switch_to_block(test);
            }
            let object = self.is_class_object(operand);
            self.checked_word(word, &target, object, pass, fail)?;

            self.builder.switch_to_block(pass);
            // A word read in place into a value that is not `Copy` takes a reference to what it
            // holds (D3 of `generic-classes`): an instance at a shared type argument.
            if !consumed && !self.types().is_copy(&target) {
                self.retain_word(word)?;
            }
            let contents = self.word_contents(word, &target)?;
            match (address, machine) {
                (Some(address), _) => {
                    // The tag byte, then the payload, at the offset its layout gives.
                    let layout = self.layout(&ty)?;
                    let Shape::Nullable { payload } = &layout.shape else {
                        return Err(BackendError::new(format!("an unbox into {}", ty)));
                    };
                    let offset = payload.offset as i32;
                    let one = self.builder.ins().iconst(types::I8, 1);
                    self.builder.ins().store(aligned(), one, address, 0);
                    self.builder
                        .ins()
                        .store(aligned(), contents, address, offset);
                    self.builder.ins().jump(done, &[]);
                }
                (None, _) => {
                    self.builder.ins().jump(done, &[contents.into()]);
                }
            }
        }

        // The paths that give `null`: the word 0 for a nullable type, and a failed safe cast.
        let write_null = |lowering: &mut Self| -> Result<(), BackendError> {
            match (address, machine) {
                (Some(address), _) => {
                    let zero = lowering.builder.ins().iconst(types::I8, 0);
                    lowering.builder.ins().store(aligned(), zero, address, 0);
                    lowering.builder.ins().jump(done, &[]);
                }
                (None, Some(machine)) => {
                    let zero = lowering.builder.ins().iconst(machine, 0);
                    lowering.builder.ins().jump(done, &[zero.into()]);
                }
                (None, None) => return Err(BackendError::new("an unbox into nothing")),
            }
            Ok(())
        };
        if let Some(null) = null {
            self.builder.switch_to_block(null);
            write_null(self)?;
        }

        self.builder.switch_to_block(fail);
        if safe {
            // The word a safe cast consumed is dropped here: what it held alone is destroyed.
            if consumed {
                self.release_word(word)?;
            }
            write_null(self)?;
        } else {
            self.builder.set_cold_block(fail);
            self.class_cast_failed(word, &target, &ty, span)?;
        }

        self.builder.switch_to_block(done);
        if machine.is_some() {
            let result = self.builder.block_params(done)[0];
            self.write_place(place, Lowered::Scalar(result), false)?;
        }
        Ok(())
    }

    /// `Rvalue::Unbox` of a shared borrow of a word into a shared borrow of the class object
    /// `class` it holds (owner's decision 1 of `kotlin-collections` after its tasks 5.1 to 5.3):
    /// the word is loaded through the borrow and tested as a cast tests it, and the result is
    /// the borrow itself, since an object's word is its reference. No count changes; a word that
    /// holds no `class` raises the class-cast error at `span` from a cold block.
    fn lower_borrowed_unbox(
        &mut self,
        place: &Place,
        operand: &Operand,
        class: &Type,
        span: Span,
    ) -> Result<(), BackendError> {
        let address = self.operand(operand, span)?.scalar()?;
        let word = self.builder.ins().load(types::I64, aligned(), address, 0);
        let pass = self.builder.create_block();
        let fail = self.builder.create_block();
        let object = self.is_class_object(operand);
        self.checked_word(word, class, object, pass, fail)?;
        self.builder.switch_to_block(fail);
        self.builder.set_cold_block(fail);
        self.class_cast_failed(word, class, class, span)?;
        self.builder.switch_to_block(pass);
        self.write_place(place, Lowered::Scalar(address), false)
    }

    /// Raises the error of a failed cast of `word`, which holds no object of the type named
    /// `name` that an interface call needed (D9 of `interfaces-and-inheritance`), at `span`,
    /// and ends the block.
    pub(super) fn class_cast_failed_named(
        &mut self,
        word: Value,
        name: &str,
        span: Span,
    ) -> Result<(), BackendError> {
        let pointer = self.pointer();
        let descriptor = self.builder.ins().iconst(pointer, 0);
        self.raise_class_cast(word, descriptor, name, span)
    }

    /// Raises the error of a failed cast of `word` to the type `ty`, tested for its payload type
    /// `target`, at `span`, and ends the block.
    fn class_cast_failed(
        &mut self,
        word: Value,
        target: &Type,
        ty: &Type,
        span: Span,
    ) -> Result<(), BackendError> {
        let descriptor = self.tested_descriptor(target)?;
        // The cast's type as written, its nominal names qualified: a class by its name, not
        // as the share of its contents it is from MIR on (D2 of `classes`).
        let types = &self.context.file.types;
        let name = match ty {
            Type::Rc(contents) if types.is_class_contents(contents) => contents.qualified(),
            Type::Interface { id, .. } => format!("{}::{}", id.module, id.name),
            Type::Nullable(inner) => match inner.as_ref() {
                Type::Rc(contents) if types.is_class_contents(contents) => {
                    format!("{}?", contents.qualified())
                }
                Type::Fn { .. } => types.written_classes(ty).qualified(),
                _ => ty.qualified(),
            },
            Type::Fn { .. } => types.written_classes(ty).qualified(),
            _ => ty.qualified(),
        };
        self.raise_class_cast(word, descriptor, &name, span)
    }

    /// Calls `prism_rt_raise_class_cast` for `word`, tested against `descriptor` (0 for none),
    /// with the cast's type `name`, at `span`: the entry makes the error and unwinds (D9 of
    /// `error-unwinding`), so the block ends.
    fn raise_class_cast(
        &mut self,
        word: Value,
        descriptor: Value,
        name: &str,
        span: Span,
    ) -> Result<(), BackendError> {
        let pointer = self.pointer();
        let name_data = self.context.text(name)?;
        let name_address = self.data(name_data);
        let name_length = self.builder.ins().iconst(pointer, name.len() as i64);
        let record = self.location_record(span)?;
        self.call_runtime(
            crate::word::RAISE_CLASS_CAST,
            &[word, descriptor, name_address, name_length, record],
        )?;
        self.builder.ins().trap(UNREACHABLE);
        Ok(())
    }

    /// `Rvalue::IsType`: whether the word the operand refers to holds a value of `ty`, as a
    /// `Bool` (D8 of `uniform-words`). A nullable type also accepts the word 0. A type tested
    /// by its tag, and `Any`, are tested without a branch.
    pub(super) fn lower_is_type(
        &mut self,
        operand: &Operand,
        ty: &Type,
        span: Span,
    ) -> Result<Lowered, BackendError> {
        let (word, _) = self.tested_word(operand, span)?;
        let (target, nullable) = match ty {
            Type::Nullable(inner) => (inner.as_ref(), true),
            other => (other, false),
        };
        let form = self.word_form(target)?;
        if word::tests_in_place(form) && self.hierarchy_target(target).is_none() {
            let holds = match form {
                WordForm::Immediate { id, .. } => word::has_tag(&mut self.builder, word, id),
                // An entry of an enum class: the tag of its enum class's id, which tells it
                // from another enum class's entry of the same ordinal (D9 of
                // `data-enum-sealed`).
                WordForm::Enum => {
                    let tag = self.enum_tag(target)?;
                    let low = self.builder.ins().ireduce(types::I32, word);
                    self.builder.ins().icmp(IntCC::Equal, low, tag)
                }
                // Every word is an `Any?`, and every word but 0 an `Any`.
                _ if nullable => self.builder.ins().iconst(types::I8, 1),
                _ => self.builder.ins().icmp_imm_s(IntCC::NotEqual, word, 0),
            };
            if !nullable || matches!(form, WordForm::Word) {
                return Ok(Lowered::Scalar(holds));
            }
            let is_null = self.builder.ins().icmp_imm_s(IntCC::Equal, word, 0);
            return Ok(Lowered::Scalar(self.builder.ins().bor(holds, is_null)));
        }
        let pass = self.builder.create_block();
        let fail = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.append_block_param(done, types::I8);
        if nullable {
            // `null` is a value of every nullable type.
            let test = self.builder.create_block();
            self.builder.ins().brif(word, test, &[], pass, &[]);
            self.builder.switch_to_block(test);
        }
        let object = self.is_class_object(operand);
        self.checked_word(word, target, object, pass, fail)?;
        self.builder.switch_to_block(pass);
        let yes = self.builder.ins().iconst(types::I8, 1);
        self.builder.ins().jump(done, &[yes.into()]);
        self.builder.switch_to_block(fail);
        let no = self.builder.ins().iconst(types::I8, 0);
        self.builder.ins().jump(done, &[no.into()]);
        self.builder.switch_to_block(done);
        Ok(Lowered::Scalar(self.builder.block_params(done)[0]))
    }

    /// Gives up the reference `word` holds, if it holds one: the drop of a word (D10 of
    /// `uniform-words`). The word is tested in place, so `null` and an immediate, which own
    /// nothing, cost a comparison and a branch; a reference is released in line, through the
    /// runtime's entry for objects only when it was the last ([`Self::release_object_in_line`]).
    pub(super) fn release_word(&mut self, word: Value) -> Result<(), BackendError> {
        let release = self.builder.create_block();
        let done = self.builder.create_block();
        let reference = word::is_reference(&mut self.builder, word);
        self.builder.ins().brif(reference, release, &[], done, &[]);
        self.builder.seal_block(release);
        self.builder.switch_to_block(release);
        self.release_object_in_line(word)?;
        self.builder.ins().jump(done, &[]);
        self.builder.seal_block(done);
        self.builder.switch_to_block(done);
        Ok(())
    }

    /// Takes one more reference to the object `word` refers to, in place, on a path taken only
    /// when the word is a reference (D10 of `uniform-words`, D11 of `shared-function-values`):
    /// if the object is a part closure (`PART_FLAG`), retains its owner too on a cold path.
    pub(super) fn retain_word(&mut self, word: Value) -> Result<(), BackendError> {
        if !self.take_in_line_join() {
            self.call_runtime("prism_rt_word_retain", &[word])?;
            return Ok(());
        }
        let retain = self.builder.create_block();
        let retain_owner = self.builder.create_block();
        let done = self.builder.create_block();
        let reference = word::is_reference(&mut self.builder, word);
        self.builder.ins().brif(reference, retain, &[], done, &[]);
        self.builder.seal_block(retain);
        self.builder.switch_to_block(retain);
        let offset = -(prism_runtime::HEADER_SIZE as i32);
        let count = self.builder.ins().load(types::I64, aligned(), word, offset);
        let next = self
            .builder
            .ins()
            .iadd_imm_s(count, prism_runtime::ONE_REFERENCE as i64);
        self.builder.ins().store(aligned(), next, word, offset);
        let is_part = self
            .builder
            .ins()
            .band_imm_s(count, prism_runtime::PART_FLAG as i64);
        self.builder.set_cold_block(retain_owner);
        self.builder
            .ins()
            .brif(is_part, retain_owner, &[], done, &[]);
        self.builder.seal_block(retain_owner);
        self.builder.switch_to_block(retain_owner);
        let pointer = self.pointer();
        let owner = self.builder.ins().load(pointer, aligned(), word, 0);
        crate::glue::retain_share(&mut self.builder, owner);
        self.builder.ins().jump(done, &[]);
        self.builder.seal_block(done);
        self.builder.switch_to_block(done);
        Ok(())
    }
}
