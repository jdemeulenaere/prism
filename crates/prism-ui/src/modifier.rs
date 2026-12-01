//! Modifier chains (D6, D23 and D25 of `ui-toolkit`, updated by `shared-function-values`):
//! the `#[repr(C)]` mirrors of `/prism/compose/ui`'s `Modifier` object and `ModifierElement`
//! enum, the decoder into a node's chain of [`Element`]s, and the comparison that tells layout,
//! drawing and input changes apart.
//!
//! A `Modifier` is a shared `data class` of `val`s forming a linked chain of at most 16 nodes
//! (`count`, `head: ModifierElement?`, `callback: Any?`, `previous: Modifier?`). Each node
//! directly owns a counted share of its callback function value (when it has one), so a chain
//! holds no borrows and can be stored in state, remembered, or reused across any number of
//! nodes. The layout this decoder reads is verified against `prism dump-layout` in
//! `prism-cli`'s `library_tests`.

use crate::geometry::{clamp_extent, MAX_EXTENT};
use crate::properties::{Alignment, Color, Role, Shape};

/// How many elements a chain holds at most.
pub const CAPACITY: usize = 16;
/// The size of one element in memory.
pub const ELEMENT_SIZE: usize = 32;

/// One element of a chain, as a node holds it: whole-pixel payloads, decoded codes, and the
/// callback closure word (`FunctionValue::reference` as `u64`), kept alive by the node's
/// retained `Modifier` object (or `owned_callbacks` in Rust tests).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Element {
    /// Start, top, end and bottom, never negative.
    Padding {
        start: i64,
        top: i64,
        end: i64,
        bottom: i64,
    },
    /// An exact size on each set axis.
    Size {
        width: Option<i64>,
        height: Option<i64>,
    },
    /// A minimum on each specified axis.
    DefaultMinSize {
        width: Option<i64>,
        height: Option<i64>,
    },
    FillMax {
        width: bool,
        height: bool,
        fraction: f64,
    },
    Weight {
        weight: f64,
        fill: bool,
    },
    Align(Alignment),
    Background {
        color: Color,
        shape: Shape,
    },
    Border {
        width: i64,
        color: Color,
        shape: Shape,
    },
    Clickable {
        callback: u64,
        enabled: bool,
        role: Option<Role>,
    },
    Toggleable {
        callback: u64,
        value: bool,
        enabled: bool,
        role: Option<Role>,
    },
    /// A text field's frame, drawn in its first colour, or its second when focused.
    TextFieldFrame {
        unfocused: Color,
        focused: Color,
    },
    /// The rest of the chain placed at an offset, within `MAX_EXTENT` on each axis.
    Offset {
        x: i64,
        y: i64,
    },
    /// A `Modifier.layout`, whose step is the closure object word the chain owns.
    Layout {
        callback: u64,
    },
}

/// What an element is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementClass {
    /// Changes the constraints or size of the rest of the chain, or the parent's placement.
    Layout,
    /// Draws in the bounds at its position.
    Drawing,
    /// A pointer target in the bounds at its position.
    Input,
}

impl Element {
    pub fn class(&self) -> ElementClass {
        match self {
            Element::Padding { .. }
            | Element::Size { .. }
            | Element::DefaultMinSize { .. }
            | Element::FillMax { .. }
            | Element::Offset { .. }
            | Element::Layout { .. }
            | Element::Weight { .. }
            | Element::Align(_) => ElementClass::Layout,
            Element::Background { .. }
            | Element::Border { .. }
            | Element::TextFieldFrame { .. } => ElementClass::Drawing,
            Element::Clickable { .. } | Element::Toggleable { .. } => ElementClass::Input,
        }
    }

    /// Whether the element is a measurement step (D1 of `layout-in-prism`): a layout element
    /// other than the parent data `weight` and `align`, which pass the constraints on.
    pub fn is_step(&self) -> bool {
        matches!(
            self,
            Element::Padding { .. }
                | Element::Size { .. }
                | Element::DefaultMinSize { .. }
                | Element::FillMax { .. }
                | Element::Offset { .. }
                | Element::Layout { .. }
        )
    }

    /// Whether the element records the bounds at its position (drawing and input elements).
    pub fn records_bounds(&self) -> bool {
        self.class() != ElementClass::Layout
    }

    /// The callback closure word the element names, if any.
    pub fn callback(&self) -> Option<u64> {
        match self {
            Element::Clickable { callback, .. }
            | Element::Toggleable { callback, .. }
            | Element::Layout { callback } => Some(*callback),
            _ => None,
        }
    }

    /// The element naming `new` as its callback word instead.
    pub fn with_callback(mut self, new: u64) -> Element {
        match &mut self {
            Element::Clickable { callback, .. }
            | Element::Toggleable { callback, .. }
            | Element::Layout { callback } => *callback = new,
            _ => {}
        }
        self
    }

    /// Whether two elements are the same variant.
    pub fn same_variant(&self, other: &Element) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

/// One element of a `Modifier` in memory.
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElementMirror {
    pub bytes: [u8; ELEMENT_SIZE],
}

/// The contents of a `Modifier` data class object in memory (directly at the object pointer,
/// after its 16-byte `ObjectHeader`). Fields are laid out by decreasing alignment, with
/// `element` stored as nullable `ModifierElement?` (tag at 0, payload at 8).
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy)]
pub struct ModifierObjectMirror {
    pub element_tag: u8,
    pub _element_pad: [u8; 7],
    pub element: ElementMirror,
    pub callback: u64,
    pub previous: *const u8,
    pub count: i32,
    pub _tail_pad: u32,
}

/// The offset of each payload of each variant of `ModifierElement`, by tag, in declaration
/// order, as `prism dump-layout` prints them. An `Int` is 4 bytes and a `Color` (`Long`) is 8,
/// placed by decreasing alignment after the tag (D10 of `numeric-tower`).
pub const PAYLOAD_OFFSETS: [(&str, &[usize]); 14] = [
    ("None", &[]),
    ("Padding", &PADDING),
    ("Size", &SIZE),
    ("DefaultMinSize", &SIZE),
    ("FillMax", &FILL_MAX),
    ("Weight", &WEIGHT),
    ("Align", &[4]),
    ("Background", &BACKGROUND),
    ("Border", &BORDER),
    ("Clickable", &CLICKABLE),
    ("Toggleable", &TOGGLEABLE),
    ("TextFieldFrame", &TEXT_FIELD_FRAME),
    ("Offset", &SIZE),
    ("LayoutModifier", &[]),
];

/// `Padding(start: Int, top: Int, end: Int, bottom: Int)`.
const PADDING: [usize; 4] = [4, 8, 12, 16];
/// `Size(width: Int, height: Int)`, and the payloads of `DefaultMinSize` and `Offset`.
const SIZE: [usize; 2] = [4, 8];
/// `FillMax(width: Bool, height: Bool, fraction: Double)`.
const FILL_MAX: [usize; 3] = [16, 17, 8];
/// `Weight(weight: Double, fill: Bool)`.
const WEIGHT: [usize; 2] = [8, 16];
/// `Background(color: Color, shape: Shape)`; a `Shape` is its corner radius and percent.
const BACKGROUND: [usize; 2] = [8, 16];
/// `Border(width: Int, color: Color, shape: Shape)`.
const BORDER: [usize; 3] = [16, 8, 20];
/// `Clickable(enabled: Bool, role: Int)`.
const CLICKABLE: [usize; 2] = [8, 4];
/// `Toggleable(value: Bool, enabled: Bool, role: Int)`.
const TOGGLEABLE: [usize; 3] = [8, 9, 4];
/// `TextFieldFrame(unfocused: Color, focused: Color)`.
const TEXT_FIELD_FRAME: [usize; 2] = [8, 16];

const TAG_NONE: u8 = 0;
const TAG_PADDING: u8 = 1;
const TAG_SIZE: u8 = 2;
const TAG_DEFAULT_MIN_SIZE: u8 = 3;
const TAG_FILL_MAX: u8 = 4;
const TAG_WEIGHT: u8 = 5;
const TAG_ALIGN: u8 = 6;
const TAG_BACKGROUND: u8 = 7;
const TAG_BORDER: u8 = 8;
const TAG_CLICKABLE: u8 = 9;
const TAG_TOGGLEABLE: u8 = 10;
const TAG_TEXT_FIELD_FRAME: u8 = 11;
const TAG_OFFSET: u8 = 12;
const TAG_LAYOUT: u8 = 13;

impl ElementMirror {
    pub const NONE: ElementMirror = ElementMirror {
        bytes: [0; ELEMENT_SIZE],
    };

    /// The `Int` at `offset`, widened for the layout pass's arithmetic.
    fn int(&self, offset: usize) -> i64 {
        i64::from(i32::from_ne_bytes(
            self.bytes[offset..offset + 4].try_into().unwrap(),
        ))
    }

    /// The `Long` word at `offset`: a colour or a handler id.
    fn long(&self, offset: usize) -> i64 {
        i64::from_ne_bytes(self.bytes[offset..offset + 8].try_into().unwrap())
    }

    fn bool(&self, offset: usize) -> bool {
        self.bytes[offset] != 0
    }

    fn double(&self, offset: usize) -> f64 {
        f64::from_ne_bytes(self.bytes[offset..offset + 8].try_into().unwrap())
    }

    fn set_int(&mut self, offset: usize, value: i64) {
        self.bytes[offset..offset + 4]
            .copy_from_slice(&crate::runtime::narrow(value).to_ne_bytes());
    }

    fn set_long(&mut self, offset: usize, value: i64) {
        self.bytes[offset..offset + 8].copy_from_slice(&value.to_ne_bytes());
    }

    fn set_bool(&mut self, offset: usize, value: bool) {
        self.bytes[offset] = value as u8;
    }

    fn set_double(&mut self, offset: usize, value: f64) {
        self.bytes[offset..offset + 8].copy_from_slice(&value.to_ne_bytes());
    }

    /// The element this holds, paired with `callback` (the enclosing `Modifier` node's
    /// `callback: Any?` word), or `None` for `ModifierElement.None` and unknown tags.
    pub fn decode(&self, callback: u64) -> Option<Element> {
        // Sizes and paddings are at most `MAX_EXTENT` (D23 of `layout-primitive`).
        let extent = |value: i64| value.clamp(0, MAX_EXTENT);
        // `Size` uses -1 for an axis that is not set; other negative sizes lay out as 0.
        let size = |value: i64| (value != -1).then_some(extent(value));
        // `defaultMinSize` treats every negative value as unspecified.
        let minimum = |value: i64| (value >= 0).then_some(extent(value));
        Some(match self.bytes[0] {
            TAG_PADDING => Element::Padding {
                start: extent(self.int(PADDING[0])),
                top: extent(self.int(PADDING[1])),
                end: extent(self.int(PADDING[2])),
                bottom: extent(self.int(PADDING[3])),
            },
            TAG_SIZE => Element::Size {
                width: size(self.int(SIZE[0])),
                height: size(self.int(SIZE[1])),
            },
            TAG_DEFAULT_MIN_SIZE => Element::DefaultMinSize {
                width: minimum(self.int(SIZE[0])),
                height: minimum(self.int(SIZE[1])),
            },
            TAG_FILL_MAX => Element::FillMax {
                width: self.bool(FILL_MAX[0]),
                height: self.bool(FILL_MAX[1]),
                fraction: self.double(FILL_MAX[2]),
            },
            TAG_WEIGHT => Element::Weight {
                weight: self.double(WEIGHT[0]),
                fill: self.bool(WEIGHT[1]),
            },
            TAG_ALIGN => Element::Align(Alignment::from_code(self.int(4))?),
            TAG_BACKGROUND => Element::Background {
                color: Color(self.long(BACKGROUND[0])),
                shape: Shape::new(self.int(BACKGROUND[1]), self.int(BACKGROUND[1] + 4)),
            },
            TAG_BORDER => Element::Border {
                width: self.int(BORDER[0]).max(0),
                color: Color(self.long(BORDER[1])),
                shape: Shape::new(self.int(BORDER[2]), self.int(BORDER[2] + 4)),
            },
            TAG_CLICKABLE => Element::Clickable {
                callback,
                enabled: self.bool(CLICKABLE[0]),
                role: Role::from_code(self.int(CLICKABLE[1])),
            },
            TAG_TOGGLEABLE => Element::Toggleable {
                callback,
                value: self.bool(TOGGLEABLE[0]),
                enabled: self.bool(TOGGLEABLE[1]),
                role: Role::from_code(self.int(TOGGLEABLE[2])),
            },
            TAG_TEXT_FIELD_FRAME => Element::TextFieldFrame {
                unfocused: Color(self.long(TEXT_FIELD_FRAME[0])),
                focused: Color(self.long(TEXT_FIELD_FRAME[1])),
            },
            TAG_OFFSET => Element::Offset {
                x: clamp_extent(self.int(SIZE[0])),
                y: clamp_extent(self.int(SIZE[1])),
            },
            TAG_LAYOUT => Element::Layout { callback },
            TAG_NONE => return None,
            _ => return None,
        })
    }

    /// The memory of `element`, as Prism code builds it (for passing built-in layout steps to
    /// `measureElement` and round-trip tests).
    pub fn encode(element: &Element) -> ElementMirror {
        let mut mirror = ElementMirror::NONE;
        let axis = |value: Option<i64>| value.unwrap_or(-1);
        match *element {
            Element::Padding {
                start,
                top,
                end,
                bottom,
            } => {
                mirror.bytes[0] = TAG_PADDING;
                mirror.set_int(PADDING[0], start);
                mirror.set_int(PADDING[1], top);
                mirror.set_int(PADDING[2], end);
                mirror.set_int(PADDING[3], bottom);
            }
            Element::Size { width, height } => {
                mirror.bytes[0] = TAG_SIZE;
                mirror.set_int(SIZE[0], axis(width));
                mirror.set_int(SIZE[1], axis(height));
            }
            Element::DefaultMinSize { width, height } => {
                mirror.bytes[0] = TAG_DEFAULT_MIN_SIZE;
                mirror.set_int(SIZE[0], axis(width));
                mirror.set_int(SIZE[1], axis(height));
            }
            Element::FillMax {
                width,
                height,
                fraction,
            } => {
                mirror.bytes[0] = TAG_FILL_MAX;
                mirror.set_bool(FILL_MAX[0], width);
                mirror.set_bool(FILL_MAX[1], height);
                mirror.set_double(FILL_MAX[2], fraction);
            }
            Element::Weight { weight, fill } => {
                mirror.bytes[0] = TAG_WEIGHT;
                mirror.set_double(WEIGHT[0], weight);
                mirror.set_bool(WEIGHT[1], fill);
            }
            Element::Align(alignment) => {
                mirror.bytes[0] = TAG_ALIGN;
                mirror.set_int(4, alignment.code());
            }
            Element::Background { color, shape } => {
                mirror.bytes[0] = TAG_BACKGROUND;
                mirror.set_long(BACKGROUND[0], color.0);
                mirror.set_int(BACKGROUND[1], shape.corner_radius);
                mirror.set_int(BACKGROUND[1] + 4, shape.corner_percent);
            }
            Element::Border {
                width,
                color,
                shape,
            } => {
                mirror.bytes[0] = TAG_BORDER;
                mirror.set_int(BORDER[0], width);
                mirror.set_long(BORDER[1], color.0);
                mirror.set_int(BORDER[2], shape.corner_radius);
                mirror.set_int(BORDER[2] + 4, shape.corner_percent);
            }
            Element::Clickable { enabled, role, .. } => {
                mirror.bytes[0] = TAG_CLICKABLE;
                mirror.set_bool(CLICKABLE[0], enabled);
                mirror.set_int(CLICKABLE[1], role.map_or(0, |role| role as i64));
            }
            Element::Toggleable {
                value,
                enabled,
                role,
                ..
            } => {
                mirror.bytes[0] = TAG_TOGGLEABLE;
                mirror.set_bool(TOGGLEABLE[0], value);
                mirror.set_bool(TOGGLEABLE[1], enabled);
                mirror.set_int(TOGGLEABLE[2], role.map_or(0, |role| role as i64));
            }
            Element::TextFieldFrame { unfocused, focused } => {
                mirror.bytes[0] = TAG_TEXT_FIELD_FRAME;
                mirror.set_long(TEXT_FIELD_FRAME[0], unfocused.0);
                mirror.set_long(TEXT_FIELD_FRAME[1], focused.0);
            }
            Element::Offset { x, y } => {
                mirror.bytes[0] = TAG_OFFSET;
                mirror.set_int(SIZE[0], x);
                mirror.set_int(SIZE[1], y);
            }
            Element::Layout { .. } => {
                mirror.bytes[0] = TAG_LAYOUT;
            }
        }
        mirror
    }
}

/// Decodes a live Prism `Modifier` object linked chain into a stack-allocated [`ChainBuffer`]
/// in forward (outer-to-inner) order, allocating nothing on the heap.
///
/// # Safety
///
/// `ptr` must be null or point at a valid live `Modifier` object whose `previous` links point
/// at valid live `Modifier` objects (or null).
pub unsafe fn decode_modifier_object(ptr: *const u8) -> ChainBuffer {
    if ptr.is_null() {
        return ChainBuffer::new();
    }
    let mut reversed = [ChainBuffer::FILLER; CAPACITY];
    let mut len = 0usize;
    let mut current = ptr;
    while !current.is_null() && len < CAPACITY {
        let node = &*(current as *const ModifierObjectMirror);
        if node.count <= 0 {
            break;
        }
        if node.element_tag != 0 {
            if let Some(element) = node.element.decode(node.callback) {
                reversed[len] = element;
                len += 1;
            }
        }
        current = node.previous;
    }
    let mut buffer = ChainBuffer::new();
    for index in (0..len).rev() {
        buffer.push(reversed[index]);
    }
    buffer
}

/// A decoded chain of at most [`CAPACITY`] elements, on the stack.
#[derive(Debug, Clone, Copy)]
pub struct ChainBuffer {
    elements: [Element; CAPACITY],
    count: usize,
}

impl Default for ChainBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl ChainBuffer {
    const FILLER: Element = Element::Padding {
        start: 0,
        top: 0,
        end: 0,
        bottom: 0,
    };

    pub const fn new() -> ChainBuffer {
        ChainBuffer {
            elements: [Self::FILLER; CAPACITY],
            count: 0,
        }
    }

    /// The chain of `elements`; the elements after the sixteenth are left out.
    pub fn of(elements: &[Element]) -> ChainBuffer {
        let mut buffer = ChainBuffer::new();
        for element in elements.iter().take(CAPACITY) {
            buffer.push(*element);
        }
        buffer
    }

    fn push(&mut self, element: Element) {
        self.elements[self.count] = element;
        self.count += 1;
    }

    pub fn as_slice(&self) -> &[Element] {
        &self.elements[..self.count]
    }
}

/// What a new chain changes on a node.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChainChange {
    /// A layout element changed, or the chain's shape did: the node needs measuring.
    pub layout: bool,
    /// A drawing element changed: the display list is stale.
    pub drawing: bool,
    /// An input element's callback or flags changed: nothing to invalidate.
    pub input: bool,
}

impl ChainChange {
    pub fn any(self) -> bool {
        self.layout || self.drawing || self.input
    }
}

/// Compares two elements at one position, given whether their callbacks are equal (D23),
/// and adds what changed to `change`.
pub fn compare_elements(
    old: &Element,
    new: &Element,
    callbacks_equal: bool,
    change: &mut ChainChange,
) {
    if !old.same_variant(new) {
        change.layout = true;
        change.drawing = true;
        return;
    }
    let payload_equal = old.with_callback(0) == new.with_callback(0);
    match old.class() {
        // A `Modifier.layout`'s step is its callback: another one measures again.
        ElementClass::Layout => change.layout |= !payload_equal || !callbacks_equal,
        ElementClass::Drawing => change.drawing |= !payload_equal,
        ElementClass::Input => change.input |= !payload_equal || !callbacks_equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_chain(elements: &[Element]) -> Vec<ModifierObjectMirror> {
        let mut nodes = Vec::with_capacity(elements.len());
        for (index, element) in elements.iter().enumerate() {
            nodes.push(ModifierObjectMirror {
                element_tag: 1,
                _element_pad: [0; 7],
                element: ElementMirror::encode(element),
                callback: element.callback().unwrap_or(0),
                previous: std::ptr::null(),
                count: (index + 1) as i32,
                _tail_pad: 0,
            });
        }
        for index in 1..nodes.len() {
            let prev = &nodes[index - 1] as *const ModifierObjectMirror as *const u8;
            nodes[index].previous = prev;
        }
        nodes
    }

    fn every_element() -> Vec<Element> {
        vec![
            Element::Padding {
                start: 1,
                top: 2,
                end: 3,
                bottom: 4,
            },
            Element::Size {
                width: Some(10),
                height: None,
            },
            Element::DefaultMinSize {
                width: None,
                height: Some(40),
            },
            Element::FillMax {
                width: true,
                height: false,
                fraction: 0.5,
            },
            Element::Weight {
                weight: 1.0,
                fill: false,
            },
            Element::Align(Alignment::BOTTOM_END),
            Element::Background {
                color: Color(0xFFFF_0000),
                shape: Shape::new(0, 50),
            },
            Element::Border {
                width: 2,
                color: Color(0xFF00_00FF),
                shape: Shape::new(2, 0),
            },
            Element::Clickable {
                callback: 7 | (1 << 32),
                enabled: false,
                role: Some(Role::Button),
            },
            Element::Toggleable {
                callback: 9 | (3 << 32),
                value: true,
                enabled: true,
                role: Some(Role::Checkbox),
            },
            Element::TextFieldFrame {
                unfocused: Color(0xFF79_747E),
                focused: Color(0xFF67_50A4),
            },
            Element::Offset { x: -3, y: 4 },
            Element::Layout {
                callback: 11 | (2 << 32),
            },
        ]
    }

    #[test]
    fn the_mirrors_have_the_layout_of_the_prism_types() {
        assert_eq!(std::mem::size_of::<ElementMirror>(), 32);
        assert_eq!(std::mem::align_of::<ElementMirror>(), 8);
        assert_eq!(std::mem::size_of::<ModifierObjectMirror>(), 64);
        assert_eq!(std::mem::align_of::<ModifierObjectMirror>(), 8);
        assert_eq!(std::mem::offset_of!(ModifierObjectMirror, element_tag), 0);
        assert_eq!(std::mem::offset_of!(ModifierObjectMirror, element), 8);
        assert_eq!(std::mem::offset_of!(ModifierObjectMirror, callback), 40);
        assert_eq!(std::mem::offset_of!(ModifierObjectMirror, previous), 48);
        assert_eq!(std::mem::offset_of!(ModifierObjectMirror, count), 56);
    }

    #[test]
    fn every_element_round_trips_through_memory() {
        let elements = every_element();
        let nodes = encode_chain(&elements);
        let head = nodes.last().unwrap() as *const ModifierObjectMirror as *const u8;
        let decoded = unsafe { decode_modifier_object(head) };
        assert_eq!(decoded.as_slice(), &elements[..]);
    }

    #[test]
    fn payloads_sit_where_prism_puts_them() {
        let mirror = ElementMirror::encode(&Element::FillMax {
            width: true,
            height: true,
            fraction: 0.25,
        });
        assert_eq!(mirror.bytes[0], 4);
        assert_eq!((mirror.bytes[16], mirror.bytes[17]), (1, 1));
        assert_eq!(mirror.bytes[8..16], 0.25f64.to_ne_bytes());
        let mirror = ElementMirror::encode(&Element::Toggleable {
            callback: 5,
            value: false,
            enabled: true,
            role: None,
        });
        assert_eq!(mirror.bytes[0], 10);
        assert_eq!((mirror.bytes[8], mirror.bytes[9]), (0, 1));
        assert_eq!(mirror.bytes[4..8], 0i32.to_ne_bytes());
    }

    #[test]
    fn a_chain_decodes_up_to_sixteen_elements_in_order() {
        let elements: Vec<Element> = (1..=16)
            .map(|n| Element::Padding {
                start: n,
                top: n,
                end: n,
                bottom: n,
            })
            .collect();
        let nodes = encode_chain(&elements);
        let head = nodes.last().unwrap() as *const ModifierObjectMirror as *const u8;
        let decoded = unsafe { decode_modifier_object(head) };
        assert_eq!(decoded.as_slice(), &elements[..]);
    }

    #[test]
    fn negative_and_unset_sizes() {
        let mut mirror = ElementMirror::NONE;
        mirror.bytes[0] = TAG_SIZE;
        mirror.set_int(SIZE[0], -1);
        mirror.set_int(SIZE[1], -5);
        assert_eq!(
            mirror.decode(0),
            Some(Element::Size {
                width: None,
                height: Some(0)
            })
        );
        mirror.bytes[0] = TAG_PADDING;
        mirror.set_int(PADDING[0], -4);
        assert!(matches!(
            mirror.decode(0),
            Some(Element::Padding {
                start: 0,
                top: 0,
                ..
            })
        ));
        mirror.bytes[0] = TAG_DEFAULT_MIN_SIZE;
        mirror.set_int(SIZE[0], -2);
        mirror.set_int(SIZE[1], 3);
        assert_eq!(
            mirror.decode(0),
            Some(Element::DefaultMinSize {
                width: None,
                height: Some(3)
            })
        );
    }

    #[test]
    fn none_elements_unknown_tags_and_empty_chains_are_skipped() {
        let element = Element::Size {
            width: Some(1),
            height: Some(1),
        };
        let mut nodes = encode_chain(&[element, element]);
        nodes[0].element = ElementMirror::NONE;
        let head = nodes.last().unwrap() as *const ModifierObjectMirror as *const u8;
        assert_eq!(
            unsafe { decode_modifier_object(head) }.as_slice(),
            &[element]
        );
        nodes[0].element.bytes[0] = 200;
        assert_eq!(
            unsafe { decode_modifier_object(head) }.as_slice(),
            &[element]
        );
        nodes[1].count = 0;
        assert!(unsafe { decode_modifier_object(head) }
            .as_slice()
            .is_empty());
        nodes[1].count = -3;
        assert!(unsafe { decode_modifier_object(head) }
            .as_slice()
            .is_empty());
        let mut align = ElementMirror::NONE;
        align.bytes[0] = TAG_ALIGN;
        align.set_int(4, 99);
        assert_eq!(align.decode(0), None, "an unknown alignment code");
        assert_eq!(ElementMirror::NONE.decode(0), None);
    }

    #[test]
    fn comparisons_tell_layout_drawing_and_input_apart() {
        let padding = |all| Element::Padding {
            start: all,
            top: all,
            end: all,
            bottom: all,
        };
        let background = |argb| Element::Background {
            color: Color(argb),
            shape: Shape::RECTANGLE,
        };
        let clickable = |callback, enabled| Element::Clickable {
            callback,
            enabled,
            role: None,
        };
        let compare = |old: Element, new: Element, equal: bool| {
            let mut change = ChainChange::default();
            compare_elements(&old, &new, equal, &mut change);
            change
        };
        assert_eq!(
            compare(padding(1), padding(1), true),
            ChainChange::default()
        );
        assert!(compare(padding(1), padding(2), true).layout);
        let change = compare(background(1), background(2), true);
        assert!(change.drawing && !change.layout);
        let change = compare(padding(1), background(1), true);
        assert!(change.layout && change.drawing);
        let change = compare(clickable(1, true), clickable(2, true), true);
        assert!(!change.any(), "equal callbacks");
        let change = compare(clickable(1, true), clickable(2, true), false);
        assert!(change.input && !change.layout && !change.drawing);
        assert!(compare(clickable(1, true), clickable(1, false), true).input);
    }
}
