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
//! Beginning an access costs a scan of the held accesses, rarely more than a few, and a push;
//! ending one, a mark and the pops it allows.

use std::cell::RefCell;

/// One held access: the memory `[start, end)` and whether it is exclusive.
#[derive(Debug, Clone, Copy)]
struct Access {
    start: usize,
    end: usize,
    exclusive: bool,
    ended: bool,
}

thread_local! {
    static ACCESSES: RefCell<Vec<Access>> = const { RefCell::new(Vec::new()) };
}

/// Begins an access to the `size` bytes at `address`, exclusive when `exclusive` is not 0:
/// its position on the stack, or -1 when it conflicts with a held access, after which
/// generated code raises `field accessed while borrowed` at its location. A zero-sized value
/// counts as one byte, so that two accesses to it still meet.
#[no_mangle]
pub extern "C" fn prism_rt_access_begin(address: *const u8, size: usize, exclusive: u8) -> i64 {
    let start = address as usize;
    let end = start + size.max(1);
    let exclusive = exclusive != 0;
    ACCESSES.with(|accesses| {
        let mut accesses = accesses.borrow_mut();
        let conflicts = accesses.iter().any(|held| {
            !held.ended && (exclusive || held.exclusive) && held.start < end && start < held.end
        });
        if conflicts {
            return -1;
        }
        accesses.push(Access {
            start,
            end,
            exclusive,
            ended: false,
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
        let first = prism_rt_access_begin(base, 24, 0);
        assert_eq!(first, 0);
        let inner = prism_rt_access_begin(base.wrapping_add(8), 8, 0);
        assert_eq!(inner, 1);
        let after = prism_rt_access_begin(base.wrapping_add(24), 8, 1);
        assert_eq!(after, 2);
        assert_eq!(prism_rt_access_depth(), 3);
        // An exclusive access inside the first range conflicts with it.
        assert_eq!(prism_rt_access_begin(base.wrapping_add(16), 8, 1), -1);
        prism_rt_access_end(depth, 3);
        assert_eq!(prism_rt_access_depth(), 0);
        // Once it ended, the same access succeeds.
        let again = prism_rt_access_begin(base.wrapping_add(16), 8, 1);
        assert_eq!(again, 0);
        prism_rt_access_end(again, again + 1);
        assert_eq!(held_accesses(), 0);
    }

    #[test]
    fn an_ended_access_below_a_held_one_stays_until_it_ends() {
        clear_accesses();
        let memory = [0u8; 32];
        let base = memory.as_ptr();
        let statement = prism_rt_access_begin(base, 8, 0);
        let binding = prism_rt_access_begin(base.wrapping_add(8), 8, 0);
        prism_rt_access_end(statement, statement + 1);
        assert_eq!(prism_rt_access_depth(), 2);
        // The ended access no longer conflicts.
        let write = prism_rt_access_begin(base, 8, 1);
        assert_eq!(write, 2);
        prism_rt_access_end(write, write + 1);
        assert_eq!(prism_rt_access_begin(base.wrapping_add(8), 8, 1), -1);
        prism_rt_access_end(binding, binding + 1);
        assert_eq!(prism_rt_access_depth(), 0);
        // A record that holds no access ends nothing.
        prism_rt_access_end(-1, -1);
        assert_eq!(prism_rt_access_depth(), 0);
    }

    #[test]
    fn shared_accesses_never_conflict() {
        clear_accesses();
        let memory = [0u8; 8];
        let base = memory.as_ptr();
        let first = prism_rt_access_begin(base, 8, 0);
        let second = prism_rt_access_begin(base, 8, 0);
        assert_eq!((first, second), (0, 1));
        prism_rt_access_end(first, second + 1);
        assert_eq!(held_accesses(), 0);
    }
}
