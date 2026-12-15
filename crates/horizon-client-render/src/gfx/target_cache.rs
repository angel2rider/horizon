//! The render target a pass last wrote: a draw that goes on writing it does not
//! begin another pass over the same attachments.
//!
//! wgpu has no framebuffer bind: a pass's attachments are its target, and a
//! second pass over the same ones is a begin/end, a load and a store that the
//! first pass's open state already has. The cache is per encoder (or per pass
//! sequence): nothing is shared between passes that another target or another
//! encoder began.

/// The last target bound, so binding it again is skipped.
pub(crate) struct TargetCache<K> {
    bound: Option<K>,
}

impl<K> Default for TargetCache<K> {
    fn default() -> Self {
        Self { bound: None }
    }
}

impl<K: PartialEq> TargetCache<K> {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Binds `target`: whether it differs from the one already bound. A target
    /// bound twice in a row is skipped (false), and any other target binds (true).
    pub(crate) fn bind(&mut self, target: K) -> bool {
        if self.bound.as_ref() == Some(&target) {
            return false;
        }
        self.bound = Some(target);
        true
    }

    /// Nothing is bound: the next target binds again. Called when the pass the
    /// target was bound in ends.
    pub(crate) fn reset(&mut self) {
        self.bound = None;
    }
}

#[cfg(test)]
mod tests {
    use super::TargetCache;

    /// A, A, B, A binds A, then B, then A: the repeated A is skipped, and A after
    /// B is a real change, not a memory of the first bind.
    #[test]
    fn a_target_bound_twice_in_a_row_is_skipped_until_another_binds() {
        let mut cache = TargetCache::new();
        let mut bound = Vec::new();
        for target in ["a", "a", "b", "a"] {
            if cache.bind(target) {
                bound.push(target);
            }
        }
        assert_eq!(bound, ["a", "b", "a"]);
    }

    /// Ending the pass forgets its target: the same one after it binds again.
    #[test]
    fn reset_binds_the_same_target_again() {
        let mut cache = TargetCache::new();
        assert!(cache.bind(7));
        assert!(!cache.bind(7));
        cache.reset();
        assert!(cache.bind(7));
    }
}
