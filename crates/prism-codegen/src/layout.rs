//! Memory layouts of values (D5 to D8 of `codegen-aggregates`), and `prism dump-layout`'s text
//! (D18).
//!
//! A struct is stored inline, its fields placed by decreasing alignment (declaration order among
//! equals); an enum is the smallest unsigned tag numbering its variants, at offset 0, followed by
//! the current variant's payload, laid out like a struct's fields after the tag; a `T?` is a tag
//! byte (0 for `null`) followed by `T`, except that a nullable reference or `Heap<T>` is one
//! pointer whose `null` is 0. `Int`, `Double` and pointers take 8 bytes, `Char` 4, `Bool` 1,
//! `Unit` and fieldless structs none. A `String` is one pointer, a reference to a string object,
//! and a `String?` the same pointer, 0 for `null` (D1 of `strings-as-objects`); a function value
//! is one pointer too, a reference to a closure object, and a nullable one the same pointer,
//! 0 for `null` (D1 of `shared-function-values`).
//!
//! A closure's environment, the contents of its objects (D2 of `shared-function-values`), is
//! laid out like a struct whose fields are its owned captures, by value, and one pointer per
//! borrowed capture ([`LayoutTable::environment_layout`]).
//!
//! Layouts depend only on the type table of the file, which holds the definition of every type
//! its bodies can hold a value of (D2 and D4), so a file lays out every value from its own
//! declarations and its direct imports' ABIs.

use crate::supported::Construct;
use cranelift_codegen::ir::{types, Type as MachineType};
use prism_mir::{Body, CaptureMode, MirFile};
use prism_typed_tree::{NominalId, Type, TypeDef, TypeTable};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;
use std::rc::Rc;

/// How deep a layout may nest structs and enums by value. Infinitely sized types are rejected
/// by the type checker (`E4023`), so only a broken type table reaches the limit. Shared with
/// [`prism_mir::counts::MAXIMUM_CAPTURE_DEPTH`] so capture classification and layout stay exact.
const MAXIMUM_DEPTH: usize = prism_mir::counts::MAXIMUM_CAPTURE_DEPTH;

/// The size, alignment and shape of the values of a type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// In bytes, a multiple of `align`.
    pub size: u32,
    /// In bytes, a power of two.
    pub align: u32,
    pub shape: Shape,
}

/// A field of a struct or a payload of an enum variant or nullable: its type, with type
/// arguments substituted, and its offset from the start of the value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// The field's name, or empty for a payload.
    pub name: String,
    pub ty: Type,
    pub offset: u32,
}

/// A variant of an enum: its name and its payloads, in declaration order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantLayout {
    pub name: String,
    pub payloads: Vec<Member>,
}

/// What a value is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    /// `Unit`: no bytes.
    Empty,
    /// `Nothing` and enums without variants: there is no value.
    Uninhabited,
    /// One machine value: `Int`, `Double`, `Bool`, `Char`, a reference or a `Heap<T>`.
    Scalar(MachineType),
    /// A nullable reference or `Heap<T>`: one pointer, 0 for `null`.
    NullPointer,
    /// A struct's fields, in declaration order, with their offsets.
    Struct { fields: Vec<Member> },
    /// An enum: its tag at offset 0, then each variant's payloads, in declaration order.
    Enum {
        tag: MachineType,
        variants: Vec<VariantLayout>,
    },
    /// A `T?` other than a nullable pointer: a tag byte at offset 0 (0 for `null`, 1 otherwise),
    /// then the payload.
    Nullable { payload: Member },
    /// A `List<T>`: the runtime's `PrismList`, three pointer-sized words ([`ListField`]).
    List,
}

/// A word of a `List<T>` value (D13 of `collections`), in layout order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListField {
    /// The address of the first element, never null: the element type's alignment when the
    /// list owns no buffer.
    Pointer = 0,
    /// The number of elements.
    Size = 1,
    /// The number of elements the buffer holds: 0 when the list owns none, and the largest
    /// `Int` for zero-sized elements, which never need one.
    Capacity = 2,
}

impl ListField {
    /// The field's offset in a `List<T>` on a target whose pointers are `pointer`.
    pub fn offset(self, pointer: MachineType) -> u32 {
        self as u32 * pointer.bytes()
    }

    /// The field's name in `prism dump-layout`.
    pub fn name(self) -> &'static str {
        match self {
            ListField::Pointer => "pointer",
            ListField::Size => "size",
            ListField::Capacity => "capacity",
        }
    }
}

impl Layout {
    /// The machine type of a value held in one machine value, a scalar or a nullable pointer.
    pub fn machine_type(&self, pointer: MachineType) -> Option<MachineType> {
        match self.shape {
            Shape::Scalar(machine) => Some(machine),
            Shape::NullPointer => Some(pointer),
            _ => None,
        }
    }

    /// The size of storage holding a value: at least one byte, so every value has an address.
    pub fn storage_size(&self) -> u32 {
        self.size.max(1)
    }

    fn scalar(machine: MachineType) -> Self {
        Layout {
            size: machine.bytes(),
            align: machine.bytes(),
            shape: Shape::Scalar(machine),
        }
    }
}

/// The layouts of the types of one file, computed on demand and memoized.
pub struct LayoutTable<'t> {
    types: &'t TypeTable,
    pointer: MachineType,
    layouts: RefCell<HashMap<Type, Rc<Layout>>>,
    /// The structs and enums being laid out, which a layout must not contain by value.
    in_progress: RefCell<HashSet<Type>>,
}

impl<'t> LayoutTable<'t> {
    /// The layouts of the types of `types`, for a target whose pointers are `pointer`.
    pub fn new(types: &'t TypeTable, pointer: MachineType) -> Self {
        Self {
            types,
            pointer,
            layouts: RefCell::new(HashMap::new()),
            in_progress: RefCell::new(HashSet::new()),
        }
    }

    /// The type table the layouts come from.
    pub fn types(&self) -> &'t TypeTable {
        self.types
    }

    /// The layout of `ty`, or the construct it waits for: a type parameter (only generic bodies
    /// hold one) or an unknown type.
    pub fn layout(&self, ty: &Type) -> Result<Rc<Layout>, Construct> {
        if let Some(layout) = self.layouts.borrow().get(ty) {
            return Ok(layout.clone());
        }
        let layout = Rc::new(self.compute(ty)?);
        self.layouts.borrow_mut().insert(ty.clone(), layout.clone());
        Ok(layout)
    }

    fn compute(&self, ty: &Type) -> Result<Layout, Construct> {
        let pointer = self.pointer;
        Ok(match ty {
            Type::Byte => Layout::scalar(types::I8),
            Type::Short => Layout::scalar(types::I16),
            Type::Int => Layout::scalar(crate::representation::INT),
            Type::Long => Layout::scalar(types::I64),
            Type::Float => Layout::scalar(types::F32),
            Type::Double => Layout::scalar(types::F64),
            Type::Bool => Layout::scalar(types::I8),
            Type::Char => Layout::scalar(types::I32),
            // An enum class's value is its ordinal (D9 of `data-enum-sealed`).
            Type::EnumClass(_) => Layout::scalar(types::I32),
            // A word: 8 bytes, whatever it holds (D4 of `uniform-words`).
            Type::Reference { .. }
            | Type::Heap(_)
            | Type::Rc(_)
            | Type::Class { .. }
            | Type::Interface { .. }
            | Type::Any => Layout::scalar(pointer),
            // A reference to the runtime's array object (D3 of `kotlin-collections`).
            Type::WordArray | Type::IntArray => Layout::scalar(pointer),
            Type::Unit => Layout {
                size: 0,
                align: 1,
                shape: Shape::Empty,
            },
            Type::Nothing => Layout {
                size: 0,
                align: 1,
                shape: Shape::Uninhabited,
            },
            Type::Nullable(inner) => match inner.as_ref() {
                Type::Reference { .. }
                | Type::Heap(_)
                | Type::Rc(_)
                | Type::Class { .. }
                | Type::Interface { .. }
                | Type::String
                | Type::WordArray
                | Type::IntArray
                | Type::Fn { .. }
                | Type::Any => Layout {
                    size: pointer.bytes(),
                    align: pointer.bytes(),
                    shape: Shape::NullPointer,
                },
                inner => {
                    let payload = self.layout(inner)?;
                    let offset = round_up(1, payload.align);
                    let align = payload.align.max(1);
                    Layout {
                        size: round_up(offset + payload.size, align),
                        align,
                        shape: Shape::Nullable {
                            payload: Member {
                                name: String::new(),
                                ty: inner.clone(),
                                offset,
                            },
                        },
                    }
                }
            },
            Type::Struct { .. } | Type::Enum { .. } => self.nominal(ty)?,
            Type::String => Layout {
                size: pointer.bytes(),
                align: pointer.bytes(),
                shape: Shape::Scalar(pointer),
            },
            // A reference to a closure object (D1 of `shared-function-values`).
            Type::Fn { .. } => Layout {
                size: pointer.bytes(),
                align: pointer.bytes(),
                shape: Shape::Scalar(pointer),
            },
            Type::List(_) => Layout {
                size: 3 * pointer.bytes(),
                align: pointer.bytes(),
                shape: Shape::List,
            },
            Type::Parameter(parameter) => {
                return Err(Construct::TypeParameter(parameter.name.clone()))
            }
            Type::Opaque(name) => return Err(Construct::UnknownType(name.clone())),
            Type::Error => return Err(Construct::UnknownType("<error>".to_string())),
        })
    }

    /// The layout of the struct or enum `ty`, whose arguments are substituted into its
    /// definition.
    fn nominal(&self, ty: &Type) -> Result<Layout, Construct> {
        let unknown = || Construct::UnknownType(ty.to_string());
        if self.in_progress.borrow().len() > MAXIMUM_DEPTH
            || !self.in_progress.borrow_mut().insert(ty.clone())
        {
            return Err(unknown());
        }
        let result = match ty {
            Type::Struct { id, arguments } => match self.types.instantiated_fields(id, arguments) {
                // A subclass's own part follows its superclass's contents, at their size
                // rounded up to 8 (D13 of `interfaces-and-inheritance`).
                Some(fields) => match self.types.superclass(id) {
                    // Another file's superclass has a size this unit cannot know (its private
                    // properties): the own part is laid out from 0 and reached from the base
                    // cell the linker fills, which is a multiple of 8.
                    Some(superclass) if self.types.is_imported_class(superclass) => {
                        let mut own = self.struct_layout(&fields)?;
                        own.align = own.align.max(8);
                        own.size = round_up(own.size, own.align);
                        Ok(own)
                    }
                    Some(superclass) => {
                        let base = self.layout(&Type::plain_struct(superclass.clone()))?;
                        let start = round_up(base.size, 8);
                        let mut own = self.struct_layout_from(&fields, start)?;
                        own.align = own.align.max(base.align);
                        own.size = round_up(own.size.max(start), own.align);
                        Ok(own)
                    }
                    None => self.struct_layout(&fields),
                },
                None => Err(unknown()),
            },
            Type::Enum { id, arguments } => match self.types.instantiated_variants(id, arguments) {
                Some(variants) => self.enum_layout(&variants),
                None => Err(unknown()),
            },
            _ => Err(unknown()),
        };
        self.in_progress.borrow_mut().remove(ty);
        result
    }

    /// The environment of the closure `closure`, a closure body of elaborated MIR: its owned
    /// captures by value and its borrowed ones as pointers, in capture order, placed like a
    /// struct's fields; where its objects are built; and the records of its captures, when
    /// they describe every one (D2 and D9 of `shared-function-values`).
    pub fn environment_layout(&self, closure: &Body) -> Result<EnvironmentLayout, Construct> {
        if closure.capture_count == 0 {
            return Ok(EnvironmentLayout {
                kind: EnvironmentKind::None,
                size: 0,
                align: 1,
                captures: Vec::new(),
                needs_drop: false,
                records: Some(Vec::new()),
            });
        }
        // A pointer capture is an address the closure owns, so its environment is never the
        // frame's (D7 of `composable-arguments-outlive`).
        let held = (0..closure.capture_count).any(|index| {
            matches!(
                closure.capture_modes.get(index),
                Some(CaptureMode::Owned | CaptureMode::Pointer)
            )
        });
        // A borrowing closure holds one pointer per capture, in capture order: no type
        // layout lookups or sorting needed.
        if !held {
            let word = self.pointer.bytes();
            let mut captures = Vec::with_capacity(closure.capture_count);
            let mut records = Vec::with_capacity(closure.capture_count);
            for index in 0..closure.capture_count {
                let offset = index as u32 * word;
                captures.push(EnvironmentField {
                    offset,
                    owned: false,
                    ty: Type::Unit,
                });
                records.push(CaptureRecord {
                    kind: prism_runtime::closure::CAPTURE_ADDRESS,
                    offset,
                });
            }
            return Ok(EnvironmentLayout {
                kind: EnvironmentKind::Frame,
                size: closure.capture_count as u32 * word,
                align: word,
                captures,
                needs_drop: false,
                records: Some(records),
            });
        }
        let mut members = Vec::with_capacity(closure.capture_count);
        let mut owned = Vec::with_capacity(closure.capture_count);
        let mut needs_drop = false;
        for index in 0..closure.capture_count {
            let local = prism_mir::LocalId((closure.argument_count + 1 + index) as u32);
            let mode = closure.capture_modes.get(index);
            let is_owned = mode == Some(&CaptureMode::Owned);
            if is_owned {
                let ty = closure.locals[local].ty.clone();
                needs_drop |= crate::glue::needs_glue(crate::glue::GlueKind::Drop, &ty, self.types);
                members.push((String::new(), ty));
            } else {
                // `Type::Any` has pointer size and alignment without allocating a boxed referent.
                members.push((String::new(), Type::Any));
            }
            owned.push(is_owned);
        }
        let (placed, end, align) = self.place(&members, 0)?;
        let size = round_up(end, align);
        let captures: Vec<EnvironmentField> = placed
            .into_iter()
            .zip(owned)
            .map(|(member, owned)| EnvironmentField {
                offset: member.offset,
                owned,
                ty: if owned { member.ty } else { Type::Unit },
            })
            .collect();
        // One record per word the runtime must know of, or none when a capture is a value
        // the records cannot describe (D9).
        let mut records = Some(Vec::with_capacity(captures.len()));
        for field in &captures {
            let described = records
                .as_mut()
                .is_some_and(|records| self.capture_records(field, records, 0));
            if !described {
                records = None;
            }
        }
        Ok(EnvironmentLayout {
            kind: EnvironmentKind::Allocated,
            size,
            align,
            captures,
            needs_drop,
            records,
        })
    }

    /// Appends to `records` the records of the capture `field` (D9 of
    /// `shared-function-values`): one for a scalar, a string, an object, a word or an
    /// address, and those of each field of a `Copy` struct of such values. `false` when a
    /// part of the capture is none of these: a single-owner value, which keeps generated glue,
    /// or a value whose `==` is not a comparison of its parts.
    fn capture_records(
        &self,
        field: &EnvironmentField,
        records: &mut Vec<CaptureRecord>,
        depth: usize,
    ) -> bool {
        use prism_runtime::closure;
        if !field.owned {
            records.push(CaptureRecord {
                kind: closure::CAPTURE_ADDRESS,
                offset: field.offset,
            });
            return true;
        }
        let kind = match &field.ty {
            Type::Unit => return true,
            Type::Bool | Type::Byte => closure::CAPTURE_BITS_8,
            Type::Short => closure::CAPTURE_BITS_16,
            Type::Int | Type::Char | Type::EnumClass(_) => closure::CAPTURE_BITS_32,
            Type::Long => closure::CAPTURE_BITS_64,
            Type::Float => closure::CAPTURE_FLOAT,
            Type::Double => closure::CAPTURE_DOUBLE,
            Type::String => closure::CAPTURE_STRING,
            Type::Rc(_) | Type::WordArray | Type::IntArray | Type::Fn { .. } => {
                closure::CAPTURE_OBJECT
            }
            Type::Reference { .. } => closure::CAPTURE_ADDRESS,
            ty if ty.is_word_value() || ty.is_counted_reference() || ty.is_function_value() => {
                closure::CAPTURE_WORD
            }
            Type::Nullable(inner) if matches!(**inner, Type::Rc(_)) => closure::CAPTURE_WORD,
            Type::Struct { id, .. }
                if depth < MAXIMUM_DEPTH
                    && !self.types.is_class(id)
                    && self.types.is_copy(&field.ty) =>
            {
                let Ok(layout) = self.layout(&field.ty) else {
                    return false;
                };
                let Shape::Struct { fields } = &layout.shape else {
                    return layout.size == 0;
                };
                return fields.iter().all(|member| {
                    self.capture_records(
                        &EnvironmentField {
                            offset: field.offset + member.offset,
                            owned: true,
                            ty: member.ty.clone(),
                        },
                        records,
                        depth + 1,
                    )
                });
            }
            _ => return false,
        };
        records.push(CaptureRecord {
            kind,
            offset: field.offset,
        });
        true
    }

    fn struct_layout(&self, fields: &[(String, bool, Type)]) -> Result<Layout, Construct> {
        self.struct_layout_from(fields, 0)
    }

    /// The layout of a struct whose fields start at `start`: a subclass's own part.
    fn struct_layout_from(
        &self,
        fields: &[(String, bool, Type)],
        start: u32,
    ) -> Result<Layout, Construct> {
        let members: Vec<(String, Type)> = fields
            .iter()
            .map(|(name, _, ty)| (name.clone(), ty.clone()))
            .collect();
        let (members, end, align) = self.place(&members, start)?;
        Ok(Layout {
            size: round_up(end, align),
            align,
            shape: Shape::Struct { fields: members },
        })
    }

    fn enum_layout(&self, variants: &[(String, Vec<Type>)]) -> Result<Layout, Construct> {
        if variants.is_empty() {
            return Ok(Layout {
                size: 0,
                align: 1,
                shape: Shape::Uninhabited,
            });
        }
        let tag = tag_type(variants.len());
        let mut align = tag.bytes();
        let mut end = tag.bytes();
        let mut laid_out = Vec::new();
        for (name, payloads) in variants {
            let members: Vec<(String, Type)> = payloads
                .iter()
                .map(|ty| (String::new(), ty.clone()))
                .collect();
            let (payloads, variant_end, variant_align) = self.place(&members, tag.bytes())?;
            align = align.max(variant_align);
            end = end.max(variant_end);
            laid_out.push(VariantLayout {
                name: name.clone(),
                payloads,
            });
        }
        Ok(Layout {
            size: round_up(end, align),
            align,
            shape: Shape::Enum {
                tag,
                variants: laid_out,
            },
        })
    }

    /// Places `members` from offset `start` by decreasing alignment, members of equal alignment
    /// in order, each at the next multiple of its alignment (D5). Returns them in their own
    /// order with their offsets, the end of the last one, and the largest alignment (1 without
    /// members).
    fn place(
        &self,
        members: &[(String, Type)],
        start: u32,
    ) -> Result<(Vec<Member>, u32, u32), Construct> {
        let layouts: Vec<Rc<Layout>> = members
            .iter()
            .map(|(_, ty)| self.layout(ty))
            .collect::<Result<_, _>>()?;
        let mut order: Vec<usize> = (0..members.len()).collect();
        order.sort_by_key(|index| std::cmp::Reverse(layouts[*index].align));
        let mut offsets = vec![0; members.len()];
        let mut end = start;
        let mut align = 1;
        for index in order {
            let layout = &layouts[index];
            let offset = round_up(end, layout.align);
            offsets[index] = offset;
            end = offset + layout.size;
            align = align.max(layout.align);
        }
        let placed = members
            .iter()
            .zip(offsets)
            .map(|((name, ty), offset)| Member {
                name: name.clone(),
                ty: ty.clone(),
                offset,
            })
            .collect();
        Ok((placed, end, align))
    }
}

/// Where a closure's objects are built (D2 of `shared-function-values`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvironmentKind {
    /// No captures: one static object of the unit.
    None,
    /// Only borrowed captures: an object in the frame of the building function, holding the
    /// address of each captured place, which is never promoted (a borrowing closure, D5).
    Frame,
    /// Owned captures: an object on the heap, counted, or in the frame of the building
    /// function while the composition decides whether to keep it (an owning closure).
    Allocated,
}

/// One record of a closure's capture table (`prism_object::closure::Capture`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureRecord {
    /// One of `prism_object::closure`'s `CAPTURE_*` kinds.
    pub kind: u32,
    /// The capture's offset in the environment.
    pub offset: u32,
}

/// One capture's place in an environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentField {
    pub offset: u32,
    /// Whether the capture is held by value; otherwise the field is the captured place's
    /// address.
    pub owned: bool,
    /// The capture's type when owned; [`Type::Unit`] otherwise (the field holds an address).
    pub ty: Type,
}

/// The layout of a closure's environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentLayout {
    pub kind: EnvironmentKind,
    pub size: u32,
    pub align: u32,
    /// One field per capture, in capture order.
    pub captures: Vec<EnvironmentField>,
    /// Whether an owned capture needs drop glue, so that the environment has a drop entry.
    pub needs_drop: bool,
    /// The records of the captures, in capture order, when they describe every one: the
    /// runtime then releases, traces, compares and promotes the closure's objects, and the
    /// unit generates no glue for it (D9 of `shared-function-values`). `None` for a closure
    /// that holds a value the records cannot describe.
    pub records: Option<Vec<CaptureRecord>>,
}

impl EnvironmentLayout {
    /// Whether a record is of a capture the runtime counts: a string, an object or a word.
    pub fn counts(&self) -> bool {
        self.records.as_ref().is_some_and(|records| {
            records.iter().any(|record| {
                matches!(
                    record.kind,
                    prism_runtime::closure::CAPTURE_STRING
                        | prism_runtime::closure::CAPTURE_OBJECT
                        | prism_runtime::closure::CAPTURE_WORD
                )
            })
        })
    }
}

/// The smallest unsigned integer numbering `count` variants: 8, 16 or 32 bits (D6).
fn tag_type(count: usize) -> MachineType {
    if count <= 1 << 8 {
        types::I8
    } else if count <= 1 << 16 {
        types::I16
    } else {
        types::I32
    }
}

/// `value` rounded up to a multiple of `align`, a power of two.
fn round_up(value: u32, align: u32) -> u32 {
    let align = align.max(1);
    value.div_ceil(align) * align
}

/// The layouts of `file` as `prism dump-layout` prints them (D18): first each struct and enum
/// of `declared`, the file's own in declaration order, then every other struct, enum and
/// nullable type that a compiled body holds, in the order of their rendered names. Each entry
/// gives the size and alignment, then the offset of every field, tag and payload; a type with
/// no layout yet names the construct it waits for, and a generic declaration is laid out per
/// instance.
pub fn dump_layouts(file: &MirFile, declared: &[NominalId], pointer: MachineType) -> String {
    let types = &file.types;
    let layouts = LayoutTable::new(types, pointer);
    let mut text = String::new();
    for id in declared {
        let Some(definition) = types.definition(id) else {
            continue;
        };
        let (kind, ty) = match definition {
            TypeDef::Struct { .. } => ("struct", Type::plain_struct(id.clone())),
            TypeDef::Enum { .. } => ("enum", Type::plain_enum(id.clone())),
        };
        let parameters = definition.parameters();
        // A class value is one word, a reference that is never zero; its contents follow
        // (D19 of `classes`).
        if types.is_class(id) {
            let pointer = pointer.bytes();
            writeln!(
                text,
                "class {}::{} (size {}, align {}, reference)",
                id.module, id.name, pointer, pointer
            )
            .unwrap();
        }
        if parameters.is_empty() {
            write_entry(&mut text, &layouts, &ty);
            write_tables(&mut text, types, id);
        } else {
            let rendered: Vec<String> = parameters.iter().map(|p| p.name.clone()).collect();
            writeln!(
                text,
                "{} {}::{}<{}> (generic: laid out per instance)",
                kind,
                id.module,
                id.name,
                rendered.join(", ")
            )
            .unwrap();
        }
    }
    let declared: HashSet<&NominalId> = declared.iter().collect();
    let mut held: BTreeMap<String, Type> = BTreeMap::new();
    for (_, body) in file.bodies.iter() {
        if !crate::supported::is_compiled(body) {
            continue;
        }
        for ty in body_types(body) {
            collect_held(&ty, types, &mut held, 0);
        }
    }
    for ty in held.values() {
        let own = matches!(ty, Type::Struct { id, arguments } | Type::Enum { id, arguments }
            if arguments.is_empty() && declared.contains(id));
        if !own {
            write_entry(&mut text, &layouts, ty);
        }
    }
    text
}

/// The tables of the class `id` (D8 and D10 of `interfaces-and-inheritance`), for a class in a
/// hierarchy that is not abstract: its display, one line per position with the member's key and
/// the function that fills it, and a block per interface in id order. A final class without a
/// supertype prints none: its tables hold only `Any`'s members and itself.
fn write_tables(text: &mut String, types: &prism_typed_tree::TypeTable, id: &NominalId) {
    let Some(hierarchy) = types.class_hierarchy(id) else {
        return;
    };
    let in_hierarchy =
        hierarchy.superclass.is_some() || !hierarchy.interfaces.is_empty() || hierarchy.is_open;
    if !in_hierarchy || hierarchy.is_abstract || types.class(id).is_some_and(|c| c.imported) {
        return;
    }
    let tables = crate::tables::class_tables(types, id);
    let names: Vec<String> = tables
        .ancestors
        .iter()
        .map(|ancestor| format!("{}::{}", ancestor.module, ancestor.name))
        .collect();
    writeln!(text, "  tables of {}::{}", id.module, id.name).unwrap();
    writeln!(text, "    display {}", names.join(", ")).unwrap();
    let line = |text: &mut String, index: usize, key: &str, filler: &crate::tables::Filler| {
        let filled = match filler {
            crate::tables::Filler::Slot(symbol) => symbol.clone(),
            crate::tables::Filler::Empty => "<Any>".to_string(),
        };
        writeln!(text, "    {} {} -> {}", index, key, filled).unwrap();
    };
    for (index, (key, filler)) in tables.table.iter().enumerate() {
        line(text, index, key, filler);
    }
    let mut interfaces: Vec<&(NominalId, Vec<(String, crate::tables::Filler)>)> =
        tables.interface_tables.iter().collect();
    interfaces.sort_by_key(|(interface, _)| crate::tables::type_id(interface));
    for (interface, members) in interfaces {
        writeln!(text, "    as {}::{}", interface.module, interface.name).unwrap();
        for (index, (key, filler)) in members.iter().enumerate() {
            line(text, index, key, filler);
        }
    }
}

fn body_types(body: &Body) -> impl Iterator<Item = Type> + '_ {
    body.locals.iter().map(|(_, local)| local.ty.clone())
}

/// Records in `held` every struct, enum, nullable and list type a value of
/// `ty` holds: `ty` itself, the referent of a reference, and the fields and payloads of structs,
/// enums and nullables, but not what a `Heap<T>` points at or the elements of a list, which live
/// in their buffer.
fn collect_held(ty: &Type, types: &TypeTable, held: &mut BTreeMap<String, Type>, depth: usize) {
    if depth > MAXIMUM_DEPTH {
        return;
    }
    let members: Vec<Type> = match ty {
        Type::Reference { inner, .. } => vec![inner.as_ref().clone()],
        Type::Nullable(inner) => vec![inner.as_ref().clone()],
        Type::Struct { id, arguments } => types
            .instantiated_fields(id, arguments)
            .unwrap_or_default()
            .into_iter()
            .map(|(_, _, ty)| ty)
            .collect(),
        Type::Enum { id, arguments } => types
            .instantiated_variants(id, arguments)
            .unwrap_or_default()
            .into_iter()
            .flat_map(|(_, payloads)| payloads)
            .collect(),
        Type::List(_) => Vec::new(),
        _ => return,
    };
    if matches!(
        ty,
        Type::Nullable(_) | Type::Struct { .. } | Type::Enum { .. } | Type::List(_)
    ) && held.insert(rendered_name(ty, types), ty.clone()).is_some()
    {
        return;
    }
    for member in members {
        collect_held(&member, types, held, depth + 1);
    }
}

/// The name an entry of the dump gives `ty`: a struct or enum qualified by its module, with its
/// type arguments as written; any other type as written.
fn rendered_name(ty: &Type, types: &TypeTable) -> String {
    match ty {
        // A class value is named as its class, not as the share of its contents it is from
        // MIR on (D2 of `classes`).
        Type::Nullable(inner) if types.is_object_reference(inner) => match inner.as_ref() {
            Type::Rc(contents) => format!("{}?", contents),
            other => format!("{}?", other),
        },
        Type::Struct { id, arguments } | Type::Enum { id, arguments } => {
            let mut name = format!("{}::{}", id.module, id.name);
            if !arguments.is_empty() {
                let arguments: Vec<String> = arguments.iter().map(Type::to_string).collect();
                write!(name, "<{}>", arguments.join(", ")).unwrap();
            }
            name
        }
        other => other.to_string(),
    }
}

/// Writes the entry of `ty`: its header, then one line per field, variant or payload.
fn write_entry(text: &mut String, layouts: &LayoutTable, ty: &Type) {
    let kind = match ty {
        Type::Struct { id, .. } if layouts.types().is_class(id) => "contents of",
        Type::Struct { .. } => "struct",
        Type::Enum { .. } => "enum",
        Type::List(_) => "list",
        _ => "nullable",
    };
    let marker = ty
        .nominal_id()
        .and_then(|id| layouts.types().marker(id))
        .map_or(String::new(), |marker| format!(" : {}", marker.as_str()));
    let name = format!("{} {}{}", kind, rendered_name(ty, layouts.types()), marker);
    let layout = match layouts.layout(ty) {
        Ok(layout) => layout,
        Err(construct) => {
            writeln!(
                text,
                "{} (no layout yet: {})",
                name,
                construct.description()
            )
            .unwrap();
            return;
        }
    };
    // The own part of a subclass of another file's class starts at its base cell (D13 of
    // `interfaces-and-inheritance`): its size and offsets are counted from there.
    let base = match ty {
        Type::Struct { id, .. } => layouts.types().foreign_base(id),
        _ => None,
    };
    let size = match &base {
        Some(base) => format!(
            "size {} after the base of {}::{}, align {}",
            layout.size, base.module, base.name, layout.align
        ),
        None => format!("size {}, align {}", layout.size, layout.align),
    };
    match &layout.shape {
        Shape::Struct { fields } => {
            writeln!(text, "{} ({})", name, size).unwrap();
            for field in fields {
                writeln!(text, "  {}: {} at {}", field.name, field.ty, field.offset).unwrap();
            }
        }
        Shape::Enum { tag, variants } => {
            writeln!(text, "{} ({}, tag u{} at 0)", name, size, tag.bits()).unwrap();
            for variant in variants {
                if variant.payloads.is_empty() {
                    writeln!(text, "  {}", variant.name).unwrap();
                } else {
                    let payloads: Vec<String> = variant
                        .payloads
                        .iter()
                        .map(|payload| format!("{} at {}", payload.ty, payload.offset))
                        .collect();
                    writeln!(text, "  {}({})", variant.name, payloads.join(", ")).unwrap();
                }
            }
        }
        Shape::Nullable { payload } => {
            writeln!(text, "{} ({}, tag u8 at 0)", name, size).unwrap();
            writeln!(text, "  payload {} at {}", payload.ty, payload.offset).unwrap();
        }
        // A word that may be `null`: the word 0, with no tag (D4 of `uniform-words`).
        Shape::NullPointer if ty.is_word() => {
            writeln!(text, "{} ({}, null word)", name, size).unwrap()
        }
        Shape::NullPointer => writeln!(text, "{} ({}, null pointer)", name, size).unwrap(),
        Shape::Uninhabited => writeln!(text, "{} ({}, uninhabited)", name, size).unwrap(),
        Shape::List => {
            writeln!(text, "{} ({})", name, size).unwrap();
            let pointer = layouts.pointer;
            let element = match ty {
                Type::List(element) => element.to_string(),
                other => other.to_string(),
            };
            for field in [ListField::Pointer, ListField::Size, ListField::Capacity] {
                let ty = match field {
                    ListField::Pointer => format!("&{}", element),
                    ListField::Size | ListField::Capacity => "Int".to_string(),
                };
                let offset = field.offset(pointer);
                writeln!(text, "  {}: {} at {}", field.name(), ty, offset).unwrap();
            }
        }
        Shape::Empty | Shape::Scalar(_) => writeln!(text, "{} ({})", name, size).unwrap(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::lower_source;

    const POINTER: MachineType = types::I64;

    /// The layout of `ty` in the type table of the MIR of `source`.
    fn layout_in(source: &str, ty: &Type) -> Layout {
        let file = lower_source(source);
        let layouts = LayoutTable::new(&file.types, POINTER);
        let layout = layouts.layout(ty).unwrap_or_else(|c| panic!("{:?}", c));
        (*layout).clone()
    }

    fn main_struct(name: &str) -> Type {
        Type::plain_struct(NominalId::new("main", name))
    }

    fn main_enum(name: &str) -> Type {
        Type::plain_enum(NominalId::new("main", name))
    }

    fn offsets(layout: &Layout) -> Vec<u32> {
        match &layout.shape {
            Shape::Struct { fields } => fields.iter().map(|f| f.offset).collect(),
            Shape::Nullable { payload } => vec![payload.offset],
            other => panic!("no offsets in {:?}", other),
        }
    }

    fn variant_offsets(layout: &Layout) -> Vec<Vec<u32>> {
        match &layout.shape {
            Shape::Enum { variants, .. } => variants
                .iter()
                .map(|v| v.payloads.iter().map(|p| p.offset).collect())
                .collect(),
            other => panic!("not an enum: {:?}", other),
        }
    }

    /// Each kind of environment of `environment_layout` (D8 and D9 of `escaping-closures`).
    #[test]
    fn environments_by_kind() {
        let file = crate::test_support::lower_source(
            "struct Handle : Copy { val id: Int }\n\
             fun run(f: () -> Int): Int = f()\n\
             fun store(f: escaping () -> Int): Int = f()\n\
             fun none(): Int = store { 1 }\n\
             fun frame(n: Int): Int { var count = n; return run { count += 1; count } }\n\
             fun inline(h: Handle): Int = store { h.id }\n\
             fun allocated(s: String, n: Int): Int = store { s.length + n }\n",
        );
        let table = LayoutTable::new(&file.types, types::I64);
        let kind_of = |name: &str| {
            let closure = file
                .bodies
                .iter()
                .find(|(_, body)| {
                    matches!(&body.owner, prism_mir::BodyOwner::Closure { parent, .. }
                        if matches!(&file.bodies[*parent].owner,
                            prism_mir::BodyOwner::Function(path) if path.name == name))
                })
                .map(|(_, body)| body)
                .unwrap_or_else(|| panic!("no closure in {}", name));
            table.environment_layout(closure).unwrap()
        };
        use prism_runtime::closure;
        let record = |kind, offset| CaptureRecord { kind, offset };
        let none = kind_of("none");
        assert_eq!(none.kind, EnvironmentKind::None);
        assert_eq!(none.records, Some(Vec::new()));
        let frame = kind_of("frame");
        assert_eq!((frame.kind, frame.size), (EnvironmentKind::Frame, 8));
        assert_eq!(
            frame.records,
            Some(vec![record(closure::CAPTURE_ADDRESS, 0)])
        );
        // A `Copy` struct is described by its fields. One word holds the reference now, so
        // its closure is an object like the others (D1 of `shared-function-values`).
        let inline = kind_of("inline");
        assert_eq!((inline.kind, inline.size), (EnvironmentKind::Allocated, 4));
        assert_eq!(
            inline.records,
            Some(vec![record(closure::CAPTURE_BITS_32, 0)])
        );
        assert!(!inline.counts());
        let allocated = kind_of("allocated");
        assert_eq!(allocated.kind, EnvironmentKind::Allocated);
        assert_eq!(
            allocated.records,
            Some(vec![
                record(closure::CAPTURE_STRING, 0),
                record(closure::CAPTURE_BITS_32, 8)
            ])
        );
        assert!(allocated.counts());
        // The string (a reference) and the `Int`, by decreasing alignment, in capture order.
        assert_eq!((allocated.size, allocated.align), (16, 8));
        let offsets: Vec<u32> = allocated.captures.iter().map(|c| c.offset).collect();
        assert_eq!(offsets, [0, 8]);
        assert!(allocated.captures.iter().all(|c| c.owned));
    }

    /// D13 of `collections`: three words, whatever the element, laid out like any field.
    #[test]
    fn lists_are_three_words() {
        let list = Type::List(Box::new(Type::Char));
        let layout = layout_in("fun f() {}\n", &list);
        assert_eq!(
            (layout.size, layout.align, &layout.shape),
            (24, 8, &Shape::List)
        );
        assert_eq!(
            [ListField::Pointer, ListField::Size, ListField::Capacity].map(|f| f.offset(POINTER)),
            [0, 8, 16]
        );
    }

    #[test]
    fn structs_are_laid_out_inline_by_decreasing_alignment() {
        let point = layout_in(
            "struct Point { val x: Double, val y: Double }\n",
            &main_struct("Point"),
        );
        assert_eq!(
            (point.size, point.align, offsets(&point)),
            (16, 8, vec![0, 8])
        );
        let s = layout_in(
            "struct S { val a: Bool, val n: Int, val b: Bool }\n",
            &main_struct("S"),
        );
        assert_eq!((s.size, s.align, offsets(&s)), (8, 4, vec![4, 0, 5]));
        let empty = layout_in("struct E {}\n", &main_struct("E"));
        assert_eq!((empty.size, empty.align, empty.storage_size()), (0, 1, 1));
        let nested = layout_in(
            "struct C { val c: Char, val b: Bool }\nstruct N { val b: Bool, val c: C, val n: Int }\n",
            &main_struct("N"),
        );
        // `c` (size 5 rounded to 8, align 4) at 0, `n` (align 4) at 8, `b` at 12.
        assert_eq!((nested.size, offsets(&nested)), (16, vec![12, 0, 8]));
    }

    #[test]
    fn enums_are_a_tag_and_payloads() {
        let color = layout_in("enum Color { Red, Green, Blue }\n", &main_enum("Color"));
        assert_eq!((color.size, color.align), (1, 1));
        assert!(matches!(color.shape, Shape::Enum { tag, .. } if tag == types::I8));
        let expr = layout_in(
            "enum Expr { Literal(Int), Add(Heap<Expr>, Heap<Expr>) }\n",
            &main_enum("Expr"),
        );
        assert_eq!((expr.size, expr.align), (24, 8));
        assert_eq!(variant_offsets(&expr), [vec![4], vec![8, 16]]);
        let flag = layout_in("enum Flag { On(Bool), Off }\n", &main_enum("Flag"));
        assert_eq!((flag.size, flag.align), (2, 1));
        assert_eq!(variant_offsets(&flag), [vec![1], vec![]]);
        let never = layout_in("enum Never {}\n", &main_enum("Never"));
        assert_eq!((never.size, never.shape), (0, Shape::Uninhabited));
    }

    #[test]
    fn an_enum_of_300_variants_has_a_16_bit_tag() {
        let variants: Vec<String> = (0..300).map(|i| format!("V{}", i)).collect();
        let source = format!("enum Many {{ {}, Last(Bool) }}\n", variants.join(", "));
        let many = layout_in(&source, &main_enum("Many"));
        assert!(matches!(many.shape, Shape::Enum { tag, .. } if tag == types::I16));
        assert_eq!((many.size, many.align), (4, 2));
        assert_eq!(variant_offsets(&many)[300], [2]);
    }

    #[test]
    fn nullables_have_a_tag_or_are_a_null_pointer() {
        let source = "struct Point { val x: Double, val y: Double }\n";
        let nullable = |ty: Type| layout_in(source, &ty.nullable());
        let int = nullable(Type::Int);
        assert_eq!((int.size, int.align, offsets(&int)), (8, 4, vec![4]));
        let boolean = nullable(Type::Bool);
        assert_eq!(
            (boolean.size, boolean.align, offsets(&boolean)),
            (2, 1, vec![1])
        );
        let point = nullable(main_struct("Point"));
        assert_eq!((point.size, offsets(&point)), (24, vec![8]));
        let unit = nullable(Type::Unit);
        assert_eq!((unit.size, unit.align), (1, 1));
        for inner in [
            Type::Reference {
                mutable: false,
                inner: Box::new(main_struct("Point")),
            },
            Type::Reference {
                mutable: true,
                inner: Box::new(main_struct("Point")),
            },
            Type::Heap(Box::new(Type::Int)),
        ] {
            let layout = nullable(inner);
            assert_eq!(
                (layout.size, layout.align, layout.shape),
                (8, 8, Shape::NullPointer)
            );
        }
        let heap = layout_in(source, &Type::Heap(Box::new(Type::Int)));
        assert_eq!((heap.size, heap.shape), (8, Shape::Scalar(POINTER)));
    }

    #[test]
    fn instances_of_generic_types_are_laid_out_by_substitution() {
        let source = "struct Pair<A, B>(val a: A, val b: B)\nenum Option<T> { Some(T), None }\n";
        let pair = Type::Struct {
            id: NominalId::new("main", "Pair"),
            arguments: vec![Type::Int, Type::Bool],
        };
        let layout = layout_in(source, &pair);
        assert_eq!((layout.size, offsets(&layout)), (8, vec![0, 4]));
        let option = Type::Enum {
            id: NominalId::new("main", "Option"),
            arguments: vec![Type::Char],
        };
        let layout = layout_in(source, &option);
        assert_eq!(
            (layout.size, variant_offsets(&layout)),
            (8, vec![vec![4], vec![]])
        );
    }

    #[test]
    /// code-generation: "A struct holding a string" and "A nullable string".
    fn a_string_is_one_word() {
        let source = "struct User { val name: String, val age: Int }\n";
        let string = layout_in(source, &Type::String);
        assert_eq!(
            (string.size, string.align, string.shape),
            (8, 8, Shape::Scalar(POINTER))
        );
        let user = layout_in(source, &main_struct("User"));
        assert_eq!((user.size, user.align, offsets(&user)), (16, 8, vec![0, 8]));
        let nullable = layout_in(source, &Type::String.nullable());
        assert_eq!(
            (nullable.size, nullable.align, nullable.shape),
            (8, 8, Shape::NullPointer)
        );
    }

    #[test]
    fn function_values_are_one_word() {
        let source = "struct Task { val run: () -> Unit, val id: Int }\n";
        let task = layout_in(source, &main_struct("Task"));
        assert_eq!((task.size, task.align, offsets(&task)), (16, 8, vec![0, 8]));
        let function = Type::function(false, Vec::new(), Type::Unit);
        let layout = layout_in(source, &function);
        assert_eq!(
            (layout.size, layout.align, layout.shape),
            (8, 8, Shape::Scalar(POINTER))
        );
        let nullable = layout_in(source, &function.nullable());
        assert_eq!(
            (nullable.size, nullable.align, nullable.shape),
            (8, 8, Shape::NullPointer)
        );
    }

    #[test]
    fn types_without_a_layout_name_their_construct() {
        let file = lower_source("struct Odd { val w: Widget }\nstruct Box<T>(val v: T)\n");
        let layouts = LayoutTable::new(&file.types, POINTER);
        assert_eq!(
            layouts.layout(&main_struct("Odd")),
            Err(Construct::UnknownType("Widget".to_string()))
        );
        let generic = Type::Struct {
            id: NominalId::new("main", "Box"),
            arguments: Vec::new(),
        };
        assert!(matches!(
            layouts.layout(&generic),
            Err(Construct::TypeParameter(_))
        ));
    }

    #[test]
    fn dumping_layouts() {
        let source = "struct Point : Copy { val x: Double, val y: Double }\n\
             enum Expr { Literal(Int), Add(Heap<Expr>, Heap<Expr>) }\n\
             struct User { val name: String }\n\
             struct Task { val run: () -> Unit }\n\
             struct Box<T>(val v: T)\n\
             fun f(a: (&Point)?, n: Int?, s: &String?): Int { val b = Box(true); return 1 }\n";
        let file = lower_source(source);
        let declared: Vec<NominalId> = ["Point", "Expr", "User", "Task", "Box"]
            .iter()
            .map(|name| NominalId::new("main", *name))
            .collect();
        let first = dump_layouts(&file, &declared, POINTER);
        let second = dump_layouts(&lower_source(source), &declared, POINTER);
        assert_eq!(first, second);
        assert_eq!(
            first,
            "struct main::Point : Copy (size 16, align 8)\n\
             \x20 x: Double at 0\n\
             \x20 y: Double at 8\n\
             enum main::Expr (size 24, align 8, tag u8 at 0)\n\
             \x20 Literal(Int at 4)\n\
             \x20 Add(Heap<Expr> at 8, Heap<Expr> at 16)\n\
             struct main::User (size 8, align 8)\n\
             \x20 name: String at 0\n\
             struct main::Task (size 8, align 8)\n\
             \x20 run: () -> Unit at 0\n\
             struct main::Box<T> (generic: laid out per instance)\n\
             nullable (&Point)? (size 8, align 8, null pointer)\n\
             nullable Int? (size 8, align 4, tag u8 at 0)\n\
             \x20 payload Int at 4\n\
             nullable String? (size 8, align 8, null pointer)\n\
             struct main::Box<Boolean> (size 1, align 1)\n\
             \x20 v: Boolean at 0\n"
        );
    }
}
