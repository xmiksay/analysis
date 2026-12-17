//! The topic tree of one space in memory (pure): ancestry, depth and the move rules.

use std::collections::HashMap;

use uuid::Uuid;

use crate::error::AppError;

/// A topic is at most this deep (a root is depth 1).
pub const MAX_DEPTH: usize = 8;

#[derive(Debug, Default)]
pub struct Tree {
    parent: HashMap<Uuid, Option<Uuid>>,
}

impl Tree {
    pub fn new(edges: impl IntoIterator<Item = (Uuid, Option<Uuid>)>) -> Self {
        Self {
            parent: edges.into_iter().collect(),
        }
    }

    /// `id`, then its parent, … up to the root (bounded: the DB forbids cycles,
    /// a broken row must not loop forever).
    pub fn ancestry(&self, id: Uuid) -> Vec<Uuid> {
        let mut out = vec![id];
        let mut cur = id;
        while let Some(Some(p)) = self.parent.get(&cur) {
            if out.len() > self.parent.len() {
                break;
            }
            out.push(*p);
            cur = *p;
        }
        out
    }

    /// Depth of `id` (root = 1).
    pub fn depth(&self, id: Uuid) -> usize {
        self.ancestry(id).len()
    }

    /// Levels of the subtree under and including `id` (a leaf = 1).
    pub fn height(&self, id: Uuid) -> usize {
        self.parent
            .keys()
            .filter_map(|&n| {
                let up = self.ancestry(n);
                up.iter().position(|&a| a == id).map(|i| i + 1)
            })
            .max()
            .unwrap_or(1)
    }

    /// `node` is `root` or one of its descendants.
    pub fn in_subtree(&self, node: Uuid, root: Uuid) -> bool {
        self.ancestry(node).contains(&root)
    }

    /// Placing `topic` (`None`: a new topic) under `parent`: never under itself or
    /// its own subtree (409 `topic_cycle`), never deeper than [`MAX_DEPTH`] (422).
    pub fn check_parent(&self, topic: Option<Uuid>, parent: Uuid) -> Result<(), AppError> {
        let height = match topic {
            Some(t) if self.in_subtree(parent, t) => {
                return Err(AppError::Conflict("topic_cycle"));
            }
            Some(t) => self.height(t),
            None => 1,
        };
        if self.depth(parent) + height > MAX_DEPTH {
            return Err(AppError::field("parent", "too_deep"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chain root → c1 → … → c(n-1); returns the ids in order.
    fn chain(n: usize) -> (Tree, Vec<Uuid>) {
        let ids: Vec<Uuid> = (0..n).map(|_| Uuid::new_v4()).collect();
        let edges = ids
            .iter()
            .enumerate()
            .map(|(i, &id)| (id, i.checked_sub(1).map(|p| ids[p])));
        (Tree::new(edges), ids)
    }

    #[test]
    fn depth_height_ancestry() {
        let (t, ids) = chain(4);
        assert_eq!(t.depth(ids[0]), 1);
        assert_eq!(t.depth(ids[3]), 4);
        assert_eq!(t.height(ids[0]), 4);
        assert_eq!(t.height(ids[3]), 1);
        assert_eq!(t.ancestry(ids[2]), [ids[2], ids[1], ids[0]]);
        assert!(t.in_subtree(ids[3], ids[1]));
        assert!(!t.in_subtree(ids[0], ids[1]));
    }

    #[test]
    fn cycles_are_conflicts() {
        let (t, ids) = chain(3);
        for parent in [ids[0], ids[1], ids[2]] {
            assert!(matches!(
                t.check_parent(Some(ids[0]), parent),
                Err(AppError::Conflict("topic_cycle"))
            ));
        }
        assert!(t.check_parent(Some(ids[2]), ids[0]).is_ok());
    }

    #[test]
    fn depth_is_capped() {
        let (t, ids) = chain(MAX_DEPTH);
        assert!(t.check_parent(None, ids[MAX_DEPTH - 2]).is_ok());
        assert!(matches!(
            t.check_parent(None, ids[MAX_DEPTH - 1]),
            Err(AppError::Validation(_))
        ));
        // Moving a 2-level subtree under depth 7 would make depth 9.
        let (mut t2, ids2) = chain(MAX_DEPTH - 1);
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        t2.parent.insert(a, None);
        t2.parent.insert(b, Some(a));
        assert!(t2.check_parent(Some(a), ids2[MAX_DEPTH - 3]).is_ok());
        assert!(t2.check_parent(Some(a), ids2[MAX_DEPTH - 2]).is_err());
    }
}
