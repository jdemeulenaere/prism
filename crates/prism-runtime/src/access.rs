//! Field accesses (D3 and D8 of `mutable-fields-through-references`).
//!
//! Each thread keeps a stack of the accesses its code holds: the memory a borrow of a guarded
//! field (a `var` field of a type that is not `Copy`), or of a place reached through one, keeps
//! from being replaced, as Swift's runtime keeps the active accesses of class properties.
//! Generated code begins an access with [`prism_rt_access_begin`], which fails when the memory
//! overlaps a held access and one of the two is exclusive, and ends the accesses of a scope with
//! [`prism_rt_access_end`]. Scopes nest, but a binding's block may hold an access taken after
//! one of the statement that initializes it, so an ended access below a held one stays on the
//! stack, marked ended, until the ones above it end: ending pops every ended access at the top.
//! A call whose result can hold a borrow is bracketed by [`prism_rt_access_depth`], so its
//! caller ends what the callee left held with its result.
//!
//! A shared access to a value names the guarded fields it holds by value, its holes: writing
//! inside one replaces nothing the access's holder reaches without an access of its own, since
//! every borrow, write and glue walk into a guarded field begins one. So an exclusive access
//! within a hole of a held shared one, or a shared one whose hole holds a held exclusive one,
//! does not conflict with it: a setter or a method with a shared receiver writes a field of a
//! value reached through a guarded `var` field while its caller lends that value, as Kotlin
//! writes through any reference, while replacing the lent value itself still conflicts.
//!
//! Beginning an access costs a scan of the held accesses, rarely more than a few, and a push;
//! ending one, a mark and the pops it allows. Holes are read only when two accesses overlap.

use std::cell::RefCell;

/// One held access: the memory `[start, end)`, whether it is exclusive, and its holes.
#[derive(Debug, Clone, Copy)]
struct Access {
    start: usize,
    end: usize,
    exclusive: bool,
    ended: bool,
    /// Null, or a static table of `u32`s: a count, then the offset from `start` and the size of
    /// each guarded field the accessed value holds by value (its holes), outermost only.
    holes: *const u32,
}

impl Access {
    /// Whether `[start, end)` lies within one of this access's holes.
    fn hole_holds(&self, start: usize, end: usize) -> bool {
        if self.holes.is_null() {
            return false;
        }
        // SAFETY: generated code passes a table it defined as static data, a count and that
        // many pairs, which lives as long as the code that holds the access.
        unsafe {
            let count = std::ptr::read_unaligned(self.holes) as usize;
            (0..count).any(|index| {
                let offset = std::ptr::read_unaligned(self.holes.add(1 + 2 * index)) as usize;
                let size = std::ptr::read_unaligned(self.holes.add(2 + 2 * index)) as usize;
                let hole = self.start + offset;
                hole <= start && end <= hole + size.max(1)
            })
        }
    }

    /// Whether this held access conflicts with a new access to `[start, end)`.
    fn conflicts(&self, start: usize, end: usize, exclusive: bool, holes: *const u32) -> bool {
        if self.ended || !(exclusive || self.exclusive) || !(self.start < end && start < self.end) {
            return false;
        }
        let new = Access {
            start,
            end,
            exclusive,
            ended: false,
            holes,
        };
        let within_hole = match (self.exclusive, exclusive) {
            (false, true) => self.hole_holds(start, end),
            (true, false) => new.hole_holds(self.start, self.end),
            _ => false,
        };
        !within_hole
    }
}

thread_local! {
    static ACCESSES: RefCell<Vec<Access>> = const { RefCell::new(Vec::new()) };
}

/// Begins an access to the `size` bytes at `address`, exclusive when `exclusive` is not 0,
/// with the holes table `holes` (null for none): its position on the stack, or -1 when it
/// conflicts with a held access, after which generated code raises `field accessed while
/// borrowed` at its location. Two accesses conflict when their memory overlaps and one is
/// exclusive, unless the exclusive one lies within a hole of the shared one. A zero-sized value
/// counts as one byte, so that two accesses to it still meet.
#[no_mangle]
pub extern "C" fn prism_rt_access_begin(
    address: *const u8,
    size: usize,
    exclusive: u8,
    holes: *const u32,
) -> i64 {
    let start = address as usize;
    let end = start + size.max(1);
    let exclusive = exclusive != 0;
    ACCESSES.with(|accesses| {
        let mut accesses = accesses.borrow_mut();
        let conflicts = accesses
            .iter()
            .any(|held| held.conflicts(start, end, exclusive, holes));
        if conflicts {
            return -1;
        }
        accesses.push(Access {
            start,
            end,
            exclusive,
            ended: false,
            holes,
        });
        (accesses.len() - 1) as i64
    })
}

/// The depth of the stack: where the accesses a call leaves held start, or end.
#[no_mangle]
pub extern "C" fn prism_rt_access_depth() -> i64 {
    ACCESSES.with(|accesses| accesses.borrow().len() as i64)
}

/// Ends the accesses at the positions from `start` to `end`, excluded, then pops the ended
/// accesses at the top of the stack. A negative `start` ends nothing: a record that holds no
/// access on its path.
#[no_mangle]
pub extern "C" fn prism_rt_access_end(start: i64, end: i64) {
    if start < 0 {
        return;
    }
    ACCESSES.with(|accesses| {
        let mut accesses = accesses.borrow_mut();
        let end = (end.max(start) as usize).min(accesses.len());
        for access in &mut accesses[(start as usize).min(end)..end] {
            access.ended = true;
        }
        while accesses.last().is_some_and(|access| access.ended) {
            accesses.pop();
        }
    })
}

/// Ends every access from the position `position` up, then pops the ended accesses this leaves
/// at the top: what a frame returning an error does, `position` being the lowest its access
/// records hold, since every access above it belongs to the frame (D8 of `error-returns`).
#[no_mangle]
pub extern "C" fn prism_rt_access_truncate(position: i64) {
    if position < 0 {
        return;
    }
    ACCESSES.with(|accesses| {
        let mut accesses = accesses.borrow_mut();
        accesses.truncate(position as usize);
        while accesses.last().is_some_and(|access| access.ended) {
            accesses.pop();
        }
    })
}

/// The number of accesses this thread holds that have not ended.
pub fn held_accesses() -> usize {
    ACCESSES.with(|accesses| {
        accesses
            .borrow()
            .iter()
            .filter(|access| !access.ended)
            .count()
    })
}

/// Forgets every access this thread holds: a new run starts with none.
pub(crate) fn clear_accesses() {
    ACCESSES.with(|accesses| accesses.borrow_mut().clear())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame returning an error ends its accesses: truncation from its lowest record, and
    /// the ended access below that it leaves on top popped too (D8 of `error-returns`).
    #[test]
    fn truncation_below_an_ended_access() {
        clear_accesses();
        let memory = [0u8; 64];
        let address = |offset: usize| memory.as_ptr().wrapping_add(offset);
        let caller = prism_rt_access_begin(address(0), 8, 0, std::ptr::null());
        let ended = prism_rt_access_begin(address(8), 8, 0, std::ptr::null());
        let frame = prism_rt_access_begin(address(16), 8, 1, std::ptr::null());
        prism_rt_access_begin(address(24), 8, 1, std::ptr::null());
        // The caller's second access ended while the frame's were held above it.
        prism_rt_access_end(ended, ended + 1);
        assert_eq!(prism_rt_access_depth(), 4);
        prism_rt_access_truncate(frame);
        assert_eq!(prism_rt_access_depth(), 1, "the ended access is popped");
        assert_eq!(held_accesses(), 1);
        prism_rt_access_end(caller, caller + 1);
        assert_eq!(prism_rt_access_depth(), 0);
        prism_rt_access_truncate(-1);
        assert_eq!(prism_rt_access_depth(), 0);
    }

    /// "Accesses in a Rust test" (the `code-generation` spec): nested shared accesses, an
    /// exclusive one beside them, the depth back to 0, and an exclusive access inside the first
    /// range refused while it is held.
    #[test]
    fn accesses_in_a_rust_test() {
        clear_accesses();
        let memory = [0u8; 32];
        let base = memory.as_ptr();
        let depth = prism_rt_access_depth();
        assert_eq!(depth, 0);
        let first = prism_rt_access_begin(base, 24, 0, std::ptr::null());
        assert_eq!(first, 0);
        let inner = prism_rt_access_begin(base.wrapping_add(8), 8, 0, std::ptr::null());
        assert_eq!(inner, 1);
        let after = prism_rt_access_begin(base.wrapping_add(24), 8, 1, std::ptr::null());
        assert_eq!(after, 2);
        assert_eq!(prism_rt_access_depth(), 3);
        // An exclusive access inside the first range conflicts with it.
        assert_eq!(
            prism_rt_access_begin(base.wrapping_add(16), 8, 1, std::ptr::null()),
            -1
        );
        prism_rt_access_end(depth, 3);
        assert_eq!(prism_rt_access_depth(), 0);
        // Once it ended, the same access succeeds.
        let again = prism_rt_access_begin(base.wrapping_add(16), 8, 1, std::ptr::null());
        assert_eq!(again, 0);
        prism_rt_access_end(again, again + 1);
        assert_eq!(held_accesses(), 0);
    }

    #[test]
    fn an_ended_access_below_a_held_one_stays_until_it_ends() {
        clear_accesses();
        let memory = [0u8; 32];
        let base = memory.as_ptr();
        let statement = prism_rt_access_begin(base, 8, 0, std::ptr::null());
        let binding = prism_rt_access_begin(base.wrapping_add(8), 8, 0, std::ptr::null());
        prism_rt_access_end(statement, statement + 1);
        assert_eq!(prism_rt_access_depth(), 2);
        // The ended access no longer conflicts.
        let write = prism_rt_access_begin(base, 8, 1, std::ptr::null());
        assert_eq!(write, 2);
        prism_rt_access_end(write, write + 1);
        assert_eq!(
            prism_rt_access_begin(base.wrapping_add(8), 8, 1, std::ptr::null()),
            -1
        );
        prism_rt_access_end(binding, binding + 1);
        assert_eq!(prism_rt_access_depth(), 0);
        // A record that holds no access ends nothing.
        prism_rt_access_end(-1, -1);
        assert_eq!(prism_rt_access_depth(), 0);
    }

    /// "Writes within a hole of a shared access" (the `code-generation` spec): a shared access
    /// to a value holding a guarded field at offset 8 lets an exclusive access to that field,
    /// or within it, begin, but not one to the whole value or to its other bytes; and a shared
    /// access whose hole holds a held exclusive one begins beside it.
    #[test]
    fn writes_within_a_hole_of_a_shared_access() {
        clear_accesses();
        let memory = [0u8; 32];
        let base = memory.as_ptr();
        let holes: [u32; 3] = [1, 8, 16];
        let lent = prism_rt_access_begin(base, 24, 0, holes.as_ptr());
        let field = prism_rt_access_begin(base.wrapping_add(8), 16, 1, std::ptr::null());
        assert_eq!((lent, field), (0, 1));
        prism_rt_access_end(field, field + 1);
        let inside = prism_rt_access_begin(base.wrapping_add(16), 8, 1, std::ptr::null());
        assert_eq!(inside, 1);
        prism_rt_access_end(inside, inside + 1);
        assert_eq!(prism_rt_access_begin(base, 24, 1, std::ptr::null()), -1);
        assert_eq!(prism_rt_access_begin(base, 8, 1, std::ptr::null()), -1);
        prism_rt_access_end(lent, lent + 1);
        let write = prism_rt_access_begin(base.wrapping_add(8), 16, 1, std::ptr::null());
        let lent = prism_rt_access_begin(base, 24, 0, holes.as_ptr());
        assert_eq!((write, lent), (0, 1));
        assert_eq!(
            prism_rt_access_begin(base.wrapping_add(8), 8, 0, std::ptr::null()),
            -1
        );
        prism_rt_access_end(write, lent + 1);
        assert_eq!(held_accesses(), 0);
    }

    #[test]
    fn shared_accesses_never_conflict() {
        clear_accesses();
        let memory = [0u8; 8];
        let base = memory.as_ptr();
        let first = prism_rt_access_begin(base, 8, 0, std::ptr::null());
        let second = prism_rt_access_begin(base, 8, 0, std::ptr::null());
        assert_eq!((first, second), (0, 1));
        prism_rt_access_end(first, second + 1);
        assert_eq!(held_accesses(), 0);
    }
}
