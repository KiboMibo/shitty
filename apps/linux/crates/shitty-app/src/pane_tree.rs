//! One tab's panes as a binary tree: a leaf holds one pane, a split holds
//! two children, a direction and the near child's share of the axis.
//!
//! Port of `lib/shitty/pane_layout.cpp` (A4/A10), with the mini-map layout
//! of `tab_rows.cpp appendTab` and the drag round-up of `session.cpp
//! dragDivider`. Pure logic: no sessions and no focus state — the app owns
//! focus (`Tab::focused`) and passes pane ids in.

use iced::Rectangle;

pub type PaneId = u64;

/// Which axis a split cuts. `Vertical` is side-by-side (the divider stands
/// upright, Ctrl+Shift+D); `Horizontal` stacks (Ctrl+Shift+E / Ctrl+Shift+O).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitDirection {
    Vertical,
    Horizontal,
}

/// Where to look for a neighbour, in window coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Debug)]
pub enum PaneNode {
    Leaf(PaneId),
    Split {
        direction: SplitDirection,
        /// The first (near: left or top) child's share of the axis, out of
        /// [`SHARE_SCALE`].
        ratio: u32,
        first: Box<PaneNode>,
        second: Box<PaneNode>,
    },
}

#[derive(Clone, Debug, Default)]
pub struct PaneTree {
    pub root: Option<PaneNode>,
}

/// The denominator every share is counted in. A power of two so halving a
/// split — all splitting ever does — stays exact.
pub const SHARE_SCALE: u32 = 32768;

/// The seam between two sibling subtrees: what a pointer grabs to change
/// the split's share. Reported whatever the gap is, zero included — a
/// zero-width seam is a line, and a line is still exactly what the pointer
/// grabs once the caller widens it into a grab strip of its own choosing.
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    /// Child indices from the root to this split: 0 = first, 1 = second.
    /// Empty for the root split. Pass to [`PaneTree::set_share`].
    pub path: Vec<usize>,
    pub direction: SplitDirection,
    /// The gap itself: zero extent on the divided axis when the gap is
    /// zero, always the full span across it.
    pub rect: Rectangle,
}

impl PaneTree {
    /// Divides the leaf `focused` in place: it becomes a split at an even
    /// share whose first child keeps the old pane and whose second child
    /// holds `new`. Turning the leaf inside out this way leaves every
    /// ancestor link alone. False when `focused` is not a leaf of this tree.
    pub fn split(&mut self, direction: SplitDirection, focused: PaneId, new: PaneId) -> bool {
        match self.root.as_mut() {
            Some(root) => split_at(root, direction, focused, new),
            None => false,
        }
    }

    /// Drops one pane. Its space goes to the sibling subtree, adopted into
    /// the split's own place so the grandparent's link keeps pointing at a
    /// live node. Returns the first leaf of that subtree — the new focus
    /// when the removed pane held it — or None when the tree is now empty
    /// or `pane` was not present.
    pub fn close(&mut self, pane: PaneId) -> Option<PaneId> {
        if matches!(self.root, Some(PaneNode::Leaf(id)) if id == pane) {
            self.root = None;
            return None;
        }
        self.root.as_mut().and_then(|root| close_at(root, pane))
    }

    /// Every leaf with its rectangle inside `area`, in visual order, plus
    /// the seams. `divider` is the gap left between two siblings, in the
    /// same pixels as `area`. Division leaves its remainder with the far
    /// child, so the panes and the gaps always add back up to `area`.
    pub fn layout(&self, area: Rectangle, divider: f32) -> (Vec<(PaneId, Rectangle)>, Vec<Divider>) {
        let mut panes = Vec::new();
        let mut dividers = Vec::new();
        if let Some(root) = &self.root {
            place(root, area, divider, &mut Vec::new(), &mut panes, &mut dividers);
        }
        (panes, dividers)
    }

    /// Moves one divider, addressed by its [`Divider::path`]. The share is
    /// clamped to `1..=SHARE_SCALE-1` so both sides keep a share of their
    /// own; a minimum in *cells* is the caller's to enforce ([`drag_ratio`]),
    /// because only the caller knows the glyph size. False when the path
    /// does not name a split.
    pub fn set_share(&mut self, path: &[usize], ratio: u32) -> bool {
        let Some(mut node) = self.root.as_mut() else {
            return false;
        };
        for &index in path {
            node = match node {
                PaneNode::Split { first, second, .. } => match index {
                    0 => first.as_mut(),
                    1 => second.as_mut(),
                    _ => return false,
                },
                PaneNode::Leaf(_) => return false,
            };
        }
        match node {
            PaneNode::Split { ratio: share, .. } => {
                *share = ratio.clamp(1, SHARE_SCALE - 1);
                true
            }
            PaneNode::Leaf(_) => false,
        }
    }

    /// The pane one step towards `side` from `from`, descending exactly as
    /// `PaneTree::focusNeighbour` does: climb to the first split on the
    /// crossed axis that `from` sits on the entering side of, then descend
    /// the opposite subtree taking the child against the divider at every
    /// split on that axis, and the near (top/left) child elsewhere. None
    /// when there is no neighbour there or `from` is not in the tree.
    pub fn focus_neighbour(&self, from: PaneId, side: Side) -> Option<PaneId> {
        let (direction, towards_far) = match side {
            Side::Left => (SplitDirection::Vertical, false),
            Side::Right => (SplitDirection::Vertical, true),
            Side::Up => (SplitDirection::Horizontal, false),
            Side::Down => (SplitDirection::Horizontal, true),
        };
        let mut path = Vec::new();
        if !find_path(self.root.as_ref()?, from, &mut path) {
            return None;
        }
        for (split, index) in path.iter().rev() {
            let PaneNode::Split { direction: d, first, second, .. } = split else {
                continue;
            };
            if *d != direction || (*index == 0) != towards_far {
                continue;
            }
            let target = if towards_far { second } else { first };
            return Some(descend(target, direction, !towards_far));
        }
        None
    }

    /// The tab's mini-map: every leaf's rectangle in a `unit`×`unit` box
    /// with no gap, divided back down to `[x, y, w, h]` fractions. Port of
    /// `tab_rows.cpp appendTab`, which lays out at unit 1000 — fine enough
    /// that a share's rounding does not show in a map a couple of dozen
    /// points wide.
    pub fn minimap_fractions(&self, unit: f32) -> Vec<(PaneId, [f32; 4])> {
        let area = Rectangle { x: 0.0, y: 0.0, width: unit, height: unit };
        let (panes, _) = self.layout(area, 0.0);
        panes
            .into_iter()
            .map(|(id, r)| (id, [r.x / unit, r.y / unit, r.width / unit, r.height / unit]))
            .collect()
    }

    pub fn first_leaf(&self) -> Option<PaneId> {
        self.root.as_ref().map(first_leaf_of)
    }

    /// Every live pane in visual order: near child before far child, so
    /// left to right and top to bottom.
    pub fn leaves(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        if let Some(root) = &self.root {
            collect_leaves(root, &mut out);
        }
        out
    }

    pub fn contains(&self, id: PaneId) -> bool {
        self.root.as_ref().is_some_and(|root| holds(root, id))
    }
}

/// Drag math: turn a pointer position into a share. `near` is the pointer's
/// offset from the split box's origin along the divided axis, `extent` the
/// box's extent on that axis. Each side keeps at least `2*border + cell`
/// pixels; the minimum is imposed on both sides at once, so a divider
/// dragged to either end stops rather than crushing the pane it is dragged
/// into.
///
/// Rounded UP because [`PaneTree::layout`] rounds the share back down: the
/// share that puts the seam on the pixel under the pointer is the smallest
/// one whose floor reaches it. Taking the floor here would leave the seam a
/// pixel behind the pointer on nearly every drag. A non-positive extent
/// yields 0 (`set_share` clamps to 1), the degenerate limit of a box too
/// small to hold the floor.
pub fn drag_ratio(near: f32, extent: f32, border: f32, cell: f32) -> u32 {
    if extent <= 0.0 {
        return 0;
    }
    let extent = f64::from(extent);
    let floor = 2.0 * f64::from(border) + f64::from(cell);
    let clamped = f64::from(near).max(floor.min(extent)).min((extent - floor).max(0.0));
    // f64: clamped * SHARE_SCALE stays exact at pixel magnitudes, so the
    // ceil matches the integer round-up of session.cpp dragDivider.
    (clamped * f64::from(SHARE_SCALE) / extent).ceil() as u32
}

fn split_at(node: &mut PaneNode, direction: SplitDirection, focused: PaneId, new: PaneId) -> bool {
    match node {
        PaneNode::Leaf(id) if *id == focused => {
            *node = PaneNode::Split {
                direction,
                ratio: SHARE_SCALE / 2,
                first: Box::new(PaneNode::Leaf(focused)),
                second: Box::new(PaneNode::Leaf(new)),
            };
            true
        }
        PaneNode::Split { first, second, .. } => {
            split_at(first, direction, focused, new) || split_at(second, direction, focused, new)
        }
        PaneNode::Leaf(_) => false,
    }
}

/// Some(first leaf of the adopted subtree) when `pane` was removed at or
/// below `node`; the split whose direct child died becomes that child's
/// sibling in place.
fn close_at(node: &mut PaneNode, pane: PaneId) -> Option<PaneId> {
    if let PaneNode::Split { first, second, .. } = node {
        if matches!(**first, PaneNode::Leaf(id) if id == pane) {
            let sibling = std::mem::replace(second.as_mut(), PaneNode::Leaf(0));
            let focus = first_leaf_of(&sibling);
            *node = sibling;
            return Some(focus);
        }
        if matches!(**second, PaneNode::Leaf(id) if id == pane) {
            let sibling = std::mem::replace(first.as_mut(), PaneNode::Leaf(0));
            let focus = first_leaf_of(&sibling);
            *node = sibling;
            return Some(focus);
        }
        if let Some(focus) = close_at(first, pane) {
            return Some(focus);
        }
        return close_at(second, pane);
    }
    None
}

fn place(
    node: &PaneNode,
    area: Rectangle,
    divider: f32,
    path: &mut Vec<usize>,
    panes: &mut Vec<(PaneId, Rectangle)>,
    dividers: &mut Vec<Divider>,
) {
    match node {
        PaneNode::Leaf(id) => panes.push((*id, area)),
        PaneNode::Split { direction, ratio, first, second } => {
            let vertical = *direction == SplitDirection::Vertical;
            // f64: the share product stays exact at pixel magnitudes, so
            // the floor matches the integer division of pane_layout.cpp.
            let extent = f64::from(if vertical { area.width } else { area.height });
            let gap = f64::from(divider).min(extent);
            let usable = extent - gap;
            let near = (usable * f64::from(*ratio) / f64::from(SHARE_SCALE)).floor();
            let far = usable - near;
            let (near_area, far_area, bar) = if vertical {
                (
                    Rectangle { width: near as f32, ..area },
                    Rectangle { x: area.x + (near + gap) as f32, width: far as f32, ..area },
                    Rectangle { x: area.x + near as f32, width: gap as f32, ..area },
                )
            } else {
                (
                    Rectangle { height: near as f32, ..area },
                    Rectangle { y: area.y + (near + gap) as f32, height: far as f32, ..area },
                    Rectangle { y: area.y + near as f32, height: gap as f32, ..area },
                )
            };
            dividers.push(Divider { path: path.clone(), direction: *direction, rect: bar });
            path.push(0);
            place(first, near_area, divider, path, panes, dividers);
            path.pop();
            path.push(1);
            place(second, far_area, divider, path, panes, dividers);
            path.pop();
        }
    }
}

/// Ancestor splits of `pane`, root first, with the child index taken at
/// each. False (and `path` untouched) when the pane is not in the subtree.
fn find_path<'a>(node: &'a PaneNode, pane: PaneId, path: &mut Vec<(&'a PaneNode, usize)>) -> bool {
    match node {
        PaneNode::Leaf(id) => *id == pane,
        PaneNode::Split { first, second, .. } => {
            path.push((node, 0));
            if find_path(first, pane, path) {
                return true;
            }
            path.pop();
            path.push((node, 1));
            if find_path(second, pane, path) {
                return true;
            }
            path.pop();
            false
        }
    }
}

fn descend(node: &PaneNode, direction: SplitDirection, towards_far: bool) -> PaneId {
    let mut node = node;
    loop {
        match node {
            PaneNode::Leaf(id) => return *id,
            PaneNode::Split { direction: d, first, second, .. } => {
                node = if *d == direction && towards_far { second } else { first };
            }
        }
    }
}

fn first_leaf_of(node: &PaneNode) -> PaneId {
    match node {
        PaneNode::Leaf(id) => *id,
        PaneNode::Split { first, .. } => first_leaf_of(first),
    }
}

fn collect_leaves(node: &PaneNode, out: &mut Vec<PaneId>) {
    match node {
        PaneNode::Leaf(id) => out.push(*id),
        PaneNode::Split { first, second, .. } => {
            collect_leaves(first, out);
            collect_leaves(second, out);
        }
    }
}

fn holds(node: &PaneNode, id: PaneId) -> bool {
    match node {
        PaneNode::Leaf(x) => *x == id,
        PaneNode::Split { first, second, .. } => holds(first, id) || holds(second, id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
        Rectangle { x, y, width, height }
    }

    /// 1 top-left, 2 bottom-left, 3 top-right, 4 bottom-right.
    fn quartered() -> PaneTree {
        let mut tree = PaneTree { root: Some(PaneNode::Leaf(1)) };
        assert!(tree.split(SplitDirection::Vertical, 1, 3));
        assert!(tree.split(SplitDirection::Horizontal, 1, 2));
        assert!(tree.split(SplitDirection::Horizontal, 3, 4));
        tree
    }

    fn assert_distinct(panes: &[(PaneId, Rectangle)]) {
        for i in 0..panes.len() {
            for j in i + 1..panes.len() {
                assert_ne!(panes[i].1, panes[j].1);
            }
        }
    }

    #[test]
    fn split_replaces_focused_leaf_in_place() {
        let mut tree = PaneTree { root: Some(PaneNode::Leaf(1)) };
        assert_eq!(tree.leaves(), vec![1]); // premise: one live pane

        assert!(tree.split(SplitDirection::Vertical, 1, 2));
        assert_eq!(tree.leaves(), vec![1, 2]);
        assert!(matches!(
            tree.root,
            Some(PaneNode::Split { direction: SplitDirection::Vertical, ratio: 16384, .. })
        ));
        let area = rect(0.0, 0.0, 1000.0, 1000.0);
        let (panes, _) = tree.layout(area, 0.0);
        assert_distinct(&panes);
        assert_eq!(panes, vec![(1, rect(0.0, 0.0, 500.0, 1000.0)), (2, rect(500.0, 0.0, 500.0, 1000.0))]);

        assert!(tree.split(SplitDirection::Horizontal, 2, 3));
        assert_eq!(tree.leaves(), vec![1, 2, 3]);
        // in place: pane 1 keeps the root's first child slot, the root stays vertical
        assert!(matches!(tree.root, Some(PaneNode::Split { direction: SplitDirection::Vertical, .. })));
        let (panes, dividers) = tree.layout(area, 0.0);
        assert_distinct(&panes);
        assert_eq!(panes[0], (1, rect(0.0, 0.0, 500.0, 1000.0)));
        assert_eq!(panes[1], (2, rect(500.0, 0.0, 500.0, 500.0)));
        assert_eq!(panes[2], (3, rect(500.0, 500.0, 500.0, 500.0)));
        assert_eq!(dividers.len(), 2);
        assert_eq!(dividers[1].path, vec![1]);
        assert_eq!(dividers[1].direction, SplitDirection::Horizontal);

        // unknown focused pane: nothing changes
        assert!(!tree.split(SplitDirection::Vertical, 99, 4));
        assert_eq!(tree.leaves(), vec![1, 2, 3]);
        assert!(!PaneTree::default().split(SplitDirection::Vertical, 1, 2));
    }

    #[test]
    fn close_adopts_sibling_subtree() {
        let mut tree = PaneTree { root: Some(PaneNode::Leaf(1)) };
        assert!(tree.split(SplitDirection::Vertical, 1, 3));
        assert!(tree.split(SplitDirection::Horizontal, 1, 2));
        // premise: three distinct leaves, pane 3 alone against a two-pane subtree
        assert_eq!(tree.leaves(), vec![1, 2, 3]);

        // closing 3 adopts the whole H{1,2} subtree into the root's place
        assert_eq!(tree.close(3), Some(1));
        assert_eq!(tree.leaves(), vec![1, 2]);
        assert!(matches!(tree.root, Some(PaneNode::Split { direction: SplitDirection::Horizontal, .. })));
        let (panes, _) = tree.layout(rect(0.0, 0.0, 1000.0, 1000.0), 0.0);
        assert_distinct(&panes);
        assert_eq!(panes, vec![(1, rect(0.0, 0.0, 1000.0, 500.0)), (2, rect(0.0, 500.0, 1000.0, 500.0))]);

        assert_eq!(tree.close(2), Some(1));
        assert_eq!(tree.leaves(), vec![1]);
        assert_eq!(tree.close(1), None); // last pane: root None
        assert!(tree.root.is_none());
        assert!(tree.leaves().is_empty());
        assert_eq!(tree.close(1), None); // empty tree
    }

    #[test]
    fn close_deep_leaf_keeps_grandparent_split() {
        let mut tree = PaneTree { root: Some(PaneNode::Leaf(1)) };
        assert!(tree.split(SplitDirection::Vertical, 1, 2));
        assert!(tree.split(SplitDirection::Vertical, 2, 3));
        // premise: 1 | (2 | 3), three distinct panes
        assert_eq!(tree.leaves(), vec![1, 2, 3]);

        assert_eq!(tree.close(2), Some(3));
        assert_eq!(tree.leaves(), vec![1, 3]);
        let (panes, dividers) = tree.layout(rect(0.0, 0.0, 1000.0, 1000.0), 0.0);
        assert_distinct(&panes);
        assert_eq!(panes, vec![(1, rect(0.0, 0.0, 500.0, 1000.0)), (3, rect(500.0, 0.0, 500.0, 1000.0))]);
        assert_eq!(dividers.len(), 1); // the inner split is gone, the root untouched
        assert!(dividers[0].path.is_empty());

        // a pane that is not there changes nothing
        assert_eq!(tree.close(99), None);
        assert_eq!(tree.leaves(), vec![1, 3]);
    }

    #[test]
    fn layout_half_share_in_thousand_box_gap_zero() {
        let mut tree = PaneTree { root: Some(PaneNode::Leaf(1)) };
        assert!(tree.split(SplitDirection::Vertical, 1, 2));
        let (panes, dividers) = tree.layout(rect(0.0, 0.0, 1000.0, 1000.0), 0.0);
        // premise: two distinct, non-empty rectangles
        assert_eq!(panes.len(), 2);
        assert_distinct(&panes);
        assert!(panes[0].1.width > 0.0 && panes[1].1.width > 0.0);

        assert_eq!(panes[0], (1, rect(0.0, 0.0, 500.0, 1000.0)));
        assert_eq!(panes[1], (2, rect(500.0, 0.0, 500.0, 1000.0)));
        assert_eq!(panes[0].1.width + panes[1].1.width, 1000.0);
        // the seam is reported even at gap zero: a zero-width bar, full height
        assert_eq!(
            dividers,
            vec![Divider { path: vec![], direction: SplitDirection::Vertical, rect: rect(500.0, 0.0, 0.0, 1000.0) }]
        );
    }

    #[test]
    fn layout_gap_floor_arithmetic() {
        let mut tree = PaneTree { root: Some(PaneNode::Leaf(1)) };
        assert!(tree.split(SplitDirection::Vertical, 1, 2));
        let area = rect(0.0, 0.0, 1000.0, 1000.0);

        // gap 6: usable 994, near = floor(994 * 16384 / 32768) = 497 = 500 - 6/2
        let (panes, dividers) = tree.layout(area, 6.0);
        assert_distinct(&panes);
        assert_eq!(panes[0].1, rect(0.0, 0.0, 497.0, 1000.0));
        assert_eq!(panes[1].1, rect(503.0, 0.0, 497.0, 1000.0));
        assert_eq!(dividers[0].rect, rect(497.0, 0.0, 6.0, 1000.0));
        assert_eq!(panes[0].1.width + dividers[0].rect.width + panes[1].1.width, 1000.0);

        // odd gap 5: usable 995, near floor(497.5) = 497, remainder 498 to far
        let (panes, _) = tree.layout(area, 5.0);
        assert_eq!(panes[0].1.width, 497.0);
        assert_eq!(panes[1].1.width, 498.0);
        assert_eq!(panes[1].1.x, 502.0);

        // horizontal mirrors on y/height
        let mut stacked = PaneTree { root: Some(PaneNode::Leaf(1)) };
        assert!(stacked.split(SplitDirection::Horizontal, 1, 2));
        let (panes, dividers) = stacked.layout(area, 6.0);
        assert_distinct(&panes);
        assert_eq!(panes[0].1, rect(0.0, 0.0, 1000.0, 497.0));
        assert_eq!(panes[1].1, rect(0.0, 503.0, 1000.0, 497.0));
        assert_eq!(dividers[0].rect, rect(0.0, 497.0, 1000.0, 6.0));
    }

    #[test]
    fn layout_nested_paths_and_offset_area() {
        let tree = quartered();
        let (panes, dividers) = tree.layout(rect(10.0, 20.0, 1000.0, 1000.0), 0.0);
        // premise: four distinct quadrants
        assert_eq!(panes.len(), 4);
        assert_distinct(&panes);

        assert_eq!(panes[0], (1, rect(10.0, 20.0, 500.0, 500.0)));
        assert_eq!(panes[1], (2, rect(10.0, 520.0, 500.0, 500.0)));
        assert_eq!(panes[2], (3, rect(510.0, 20.0, 500.0, 500.0)));
        assert_eq!(panes[3], (4, rect(510.0, 520.0, 500.0, 500.0)));

        assert_eq!(dividers.len(), 3);
        assert_eq!(dividers[0].path, Vec::<usize>::new());
        assert_eq!(dividers[0].rect, rect(510.0, 20.0, 0.0, 1000.0));
        assert_eq!(dividers[1].path, vec![0]);
        assert_eq!(dividers[1].direction, SplitDirection::Horizontal);
        assert_eq!(dividers[1].rect, rect(10.0, 520.0, 500.0, 0.0));
        assert_eq!(dividers[2].path, vec![1]);
        assert_eq!(dividers[2].rect, rect(510.0, 520.0, 500.0, 0.0));
    }

    #[test]
    fn divider_wider_than_area_leaves_zero_panes() {
        let mut tree = PaneTree { root: Some(PaneNode::Leaf(1)) };
        assert!(tree.split(SplitDirection::Vertical, 1, 2));
        let (panes, dividers) = tree.layout(rect(0.0, 0.0, 4.0, 600.0), 40.0);
        assert_eq!(panes[0].1, rect(0.0, 0.0, 0.0, 600.0));
        assert_eq!(panes[1].1, rect(4.0, 0.0, 0.0, 600.0));
        assert_eq!(dividers[0].rect, rect(0.0, 0.0, 4.0, 600.0));
    }

    #[test]
    fn set_share_clamps_and_addresses_by_path() {
        let mut tree = PaneTree { root: Some(PaneNode::Leaf(1)) };
        assert!(tree.split(SplitDirection::Vertical, 1, 2));
        let area = rect(0.0, 0.0, 1000.0, 1000.0);

        assert!(tree.set_share(&[], 8192));
        let (panes, _) = tree.layout(area, 0.0);
        assert_distinct(&panes);
        assert_eq!(panes[0].1.width, 250.0);
        assert_eq!(panes[1].1.width, 750.0);

        // 0 clamps to 1: near floor(1000/32768) = 0
        assert!(tree.set_share(&[], 0));
        let (panes, _) = tree.layout(area, 0.0);
        assert_eq!(panes[0].1.width, 0.0);
        assert_eq!(panes[1].1.width, 1000.0);

        // SHARE_SCALE clamps to 32767: near floor(1000*32767/32768) = 999
        assert!(tree.set_share(&[], SHARE_SCALE));
        let (panes, _) = tree.layout(area, 0.0);
        assert_eq!(panes[0].1.width, 999.0);
        assert_eq!(panes[1].1.width, 1.0);
        assert_eq!(panes[1].1.x, 999.0);

        // paths that do not name a split
        assert!(!tree.set_share(&[0], 8192)); // first child is a leaf
        assert!(!tree.set_share(&[2], 8192));
        assert!(!PaneTree::default().set_share(&[], 8192));

        // a nested path addresses the inner split only
        let mut quad = quartered();
        assert!(quad.set_share(&[1], 8192));
        let (panes, _) = quad.layout(area, 0.0);
        assert_eq!(panes[2].1.height, 250.0); // pane 3, top of the right column
        assert_eq!(panes[3].1.height, 750.0);
        assert_eq!(panes[0].1.height, 500.0); // left column untouched
    }

    #[test]
    fn drag_ratio_rounds_up() {
        // premise: the fixture quotient is fractional, so floor and ceil differ
        let raw = f64::from(SHARE_SCALE) / 3.0;
        assert_ne!(raw.floor(), raw.ceil());

        assert_eq!(drag_ratio(1.0, 3.0, 0.0, 0.0), 10923); // ceil(32768/3), floor would be 10922
        assert_eq!(drag_ratio(500.0, 1000.0, 0.0, 0.0), 16384); // exact half stays exact

        // floor = 2*border + cell = 28, imposed on both sides at once
        assert_eq!(drag_ratio(5.0, 1000.0, 10.0, 8.0), 918); // ceil(28*32768/1000)
        assert_eq!(drag_ratio(995.0, 1000.0, 10.0, 8.0), 31851); // ceil(972*32768/1000)

        // box too small for the floor: clamped to 0 (set_share will clamp to 1)
        assert_eq!(drag_ratio(10.0, 20.0, 10.0, 8.0), 0);
        assert_eq!(drag_ratio(10.0, 0.0, 10.0, 8.0), 0);
    }

    #[test]
    fn drag_ratio_puts_seam_on_the_pointer_pixel() {
        let mut tree = PaneTree { root: Some(PaneNode::Leaf(1)) };
        assert!(tree.split(SplitDirection::Vertical, 1, 2));
        let area = rect(0.0, 0.0, 1000.0, 1000.0);

        let ratio = drag_ratio(333.0, 1000.0, 0.0, 0.0);
        let floored = (333.0f64 * f64::from(SHARE_SCALE) / 1000.0).floor() as u32;
        assert_ne!(ratio, floored); // premise: the rounding direction is observable

        assert!(tree.set_share(&[], ratio));
        let (panes, _) = tree.layout(area, 0.0);
        assert_eq!(panes[0].1.width, 333.0); // seam exactly under the pointer

        assert!(tree.set_share(&[], floored));
        let (panes, _) = tree.layout(area, 0.0);
        assert_eq!(panes[0].1.width, 332.0); // floor would lag a pixel behind
    }

    #[test]
    fn focus_neighbour_descends_quadrants() {
        let tree = quartered();
        // premise: four distinct leaves in four distinct rectangles
        assert_eq!(tree.leaves(), vec![1, 2, 3, 4]);
        let (panes, _) = tree.layout(rect(0.0, 0.0, 1000.0, 1000.0), 0.0);
        assert_distinct(&panes);

        assert_eq!(tree.focus_neighbour(1, Side::Right), Some(3));
        // two levels up: bottom-left enters the right column at its TOP pane
        assert_eq!(tree.focus_neighbour(2, Side::Right), Some(3));
        assert_eq!(tree.focus_neighbour(3, Side::Left), Some(1));
        assert_eq!(tree.focus_neighbour(4, Side::Up), Some(3));
        assert_eq!(tree.focus_neighbour(3, Side::Down), Some(4));
        assert_eq!(tree.focus_neighbour(2, Side::Up), Some(1));

        // no neighbour there
        assert_eq!(tree.focus_neighbour(1, Side::Up), None);
        assert_eq!(tree.focus_neighbour(1, Side::Left), None);
        assert_eq!(tree.focus_neighbour(4, Side::Right), None);
        assert_eq!(tree.focus_neighbour(2, Side::Down), None);
        assert_eq!(tree.focus_neighbour(99, Side::Right), None);
        assert_eq!(PaneTree::default().focus_neighbour(1, Side::Left), None);
    }

    #[test]
    fn focus_neighbour_enters_the_pane_against_the_divider() {
        // 1 | ( (2 | 4) | 3 ) — vertical splits nested on the right
        let mut tree = PaneTree { root: Some(PaneNode::Leaf(1)) };
        assert!(tree.split(SplitDirection::Vertical, 1, 2));
        assert!(tree.split(SplitDirection::Vertical, 2, 3));
        assert!(tree.split(SplitDirection::Vertical, 2, 4));
        // premise: four distinct panes, the right side two splits deep
        assert_eq!(tree.leaves(), vec![1, 2, 4, 3]);

        // entering from the left takes the near child at every vertical split
        assert_eq!(tree.focus_neighbour(1, Side::Right), Some(2));
        // entering from the right takes the far child: 4 is against the divider
        assert_eq!(tree.focus_neighbour(3, Side::Left), Some(4));
        assert_eq!(tree.focus_neighbour(4, Side::Left), Some(2));
        assert_eq!(tree.focus_neighbour(2, Side::Left), Some(1));
    }

    #[test]
    fn minimap_fractions_sum_to_one_per_axis() {
        let tree = quartered();
        let map = tree.minimap_fractions(1000.0);
        // premise: four entries with non-zero extents, all distinct
        assert_eq!(map.len(), 4);
        for (_, f) in &map {
            assert!(f[2] > 0.0 && f[3] > 0.0);
        }
        for i in 0..map.len() {
            for j in i + 1..map.len() {
                assert_ne!(map[i].1, map[j].1);
            }
        }

        assert_eq!(map[0], (1, [0.0, 0.0, 0.5, 0.5]));
        assert_eq!(map[1], (2, [0.0, 0.5, 0.5, 0.5]));
        assert_eq!(map[2], (3, [0.5, 0.0, 0.5, 0.5]));
        assert_eq!(map[3], (4, [0.5, 0.5, 0.5, 0.5]));

        // per-axis sums: top row widths, left column heights, total area
        let top_row: f32 = map.iter().filter(|(_, f)| f[1] == 0.0).map(|(_, f)| f[2]).sum();
        let left_col: f32 = map.iter().filter(|(_, f)| f[0] == 0.0).map(|(_, f)| f[3]).sum();
        let area: f32 = map.iter().map(|(_, f)| f[2] * f[3]).sum();
        assert!((top_row - 1.0).abs() < 1e-6);
        assert!((left_col - 1.0).abs() < 1e-6);
        assert!((area - 1.0).abs() < 1e-6);

        // unit-independent: a 200-unit box gives the same fractions
        assert_eq!(tree.minimap_fractions(200.0), map);
        // a single leaf fills the box; an empty tree maps nothing
        let single = PaneTree { root: Some(PaneNode::Leaf(7)) };
        assert_eq!(single.minimap_fractions(1000.0), vec![(7, [0.0, 0.0, 1.0, 1.0])]);
        assert!(PaneTree::default().minimap_fractions(1000.0).is_empty());
    }

    #[test]
    fn leaves_visual_order_and_contains() {
        let tree = quartered();
        assert_eq!(tree.leaves(), vec![1, 2, 3, 4]);
        assert_eq!(tree.first_leaf(), Some(1));
        for id in 1..=4 {
            assert!(tree.contains(id));
        }
        assert!(!tree.contains(5));

        // near before far on both axes: H{V{1,2},V{3,4}} reads 1,2,3,4
        let mut stacked = PaneTree { root: Some(PaneNode::Leaf(1)) };
        assert!(stacked.split(SplitDirection::Horizontal, 1, 3));
        assert!(stacked.split(SplitDirection::Vertical, 1, 2));
        assert!(stacked.split(SplitDirection::Vertical, 3, 4));
        assert_eq!(stacked.leaves(), vec![1, 2, 3, 4]);

        let empty = PaneTree::default();
        assert!(empty.leaves().is_empty());
        assert_eq!(empty.first_leaf(), None);
        assert!(!empty.contains(1));
    }
}
