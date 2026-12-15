//! The editor groups of the editor area: each group has its own tabs, and the groups are laid out
//! side by side or one below the other (`Split Right`, `Split Down`).
//!
//! The groups behave like the tabs of the active group (`Deref`), so everything that works on "the
//! tabs" works on the group that has the focus.

use std::ops::{Deref, DerefMut};

use crate::tabs::Tabs;

/// Identifies a group; stays the same while other groups come and go.
pub(crate) type GroupId = u64;

/// How the groups are arranged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Layout {
    /// One group.
    Group(GroupId),
    /// Two parts next to each other (`vertical` splits: left and right) or one above the other.
    Split {
        /// The parts are side by side.
        vertical: bool,
        /// The left or upper part.
        first: Box<Layout>,
        /// The right or lower part.
        second: Box<Layout>,
    },
}

impl Layout {
    /// The groups from left to right and top to bottom.
    fn collect(&self, ids: &mut Vec<GroupId>) {
        match self {
            Layout::Group(id) => ids.push(*id),
            Layout::Split { first, second, .. } => {
                first.collect(ids);
                second.collect(ids);
            }
        }
    }

    /// Turns the split that has the group `id` as one of its two parts: side by side becomes one
    /// above the other and the other way round. Returns whether the group is in a split.
    fn flip_around(&mut self, id: GroupId) -> bool {
        match self {
            Layout::Group(_) => false,
            Layout::Split {
                vertical,
                first,
                second,
            } => {
                if **first == Layout::Group(id) || **second == Layout::Group(id) {
                    *vertical = !*vertical;
                    true
                } else {
                    first.flip_around(id) || second.flip_around(id)
                }
            }
        }
    }

    /// The first group of the part that is next to the group `id`.
    fn neighbor_of(&self, id: GroupId) -> Option<GroupId> {
        let Layout::Split { first, second, .. } = self else {
            return None;
        };
        let part = if **first == Layout::Group(id) {
            Some(second)
        } else if **second == Layout::Group(id) {
            Some(first)
        } else {
            None
        };
        match part {
            Some(part) => {
                let mut ids = Vec::new();
                part.collect(&mut ids);
                ids.first().copied()
            }
            None => first.neighbor_of(id).or_else(|| second.neighbor_of(id)),
        }
    }

    /// Replaces the group `id` by `with`. Returns whether it was found.
    fn replace(&mut self, id: GroupId, with: &mut Option<Layout>) -> bool {
        match self {
            Layout::Group(found) if *found == id => {
                if let Some(layout) = with.take() {
                    *self = layout;
                }
                true
            }
            Layout::Group(_) => false,
            Layout::Split { first, second, .. } => {
                first.replace(id, with) || second.replace(id, with)
            }
        }
    }

    /// Takes the group `id` out; its sibling takes the place of the split. Returns whether it was
    /// found.
    fn remove(&mut self, id: GroupId) -> bool {
        let Layout::Split { first, second, .. } = self else {
            return false;
        };
        let sibling = if **first == Layout::Group(id) {
            Some(std::mem::replace(&mut **second, Layout::Group(0)))
        } else if **second == Layout::Group(id) {
            Some(std::mem::replace(&mut **first, Layout::Group(0)))
        } else {
            None
        };
        match sibling {
            Some(sibling) => {
                *self = sibling;
                true
            }
            None => first.remove(id) || second.remove(id),
        }
    }
}

/// The arrangement of the groups without their ids: the groups are numbered from left to right and
/// top to bottom. It is what is saved, and what [`EditorGroups::rebuild`] makes again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Shape {
    /// The group with this number.
    Group(usize),
    /// Two parts, side by side (`vertical`) or one above the other.
    Split {
        vertical: bool,
        first: Box<Shape>,
        second: Box<Shape>,
    },
}

#[derive(Debug)]
struct Group<T> {
    id: GroupId,
    tabs: Tabs<T>,
}

impl<T> Group<T> {
    fn new(id: GroupId) -> Group<T> {
        Group {
            id,
            tabs: Tabs::new(),
        }
    }
}

/// What is left of a group that was taken out: its tabs in order, whether each is pinned, and
/// which one was active.
#[derive(Debug)]
pub(crate) struct Taken<T> {
    pub(crate) items: Vec<(T, bool)>,
    pub(crate) active: Option<usize>,
}

/// All editor groups; at least one exists, and one is active.
#[derive(Debug)]
pub(crate) struct EditorGroups<T> {
    /// The active group, held on its own so that it is always there.
    current: Group<T>,
    /// The other groups.
    others: Vec<Group<T>>,
    layout: Layout,
    next: GroupId,
}

impl<T> EditorGroups<T> {
    /// One empty group.
    pub(crate) fn new() -> EditorGroups<T> {
        EditorGroups {
            current: Group::new(1),
            others: Vec::new(),
            layout: Layout::Group(1),
            next: 2,
        }
    }

    /// The arrangement of the groups.
    pub(crate) fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The arrangement, with the groups numbered as [`ids`](Self::ids) lists them.
    pub(crate) fn shape(&self) -> Shape {
        fn of(layout: &Layout, next: &mut usize) -> Shape {
            match layout {
                Layout::Group(_) => {
                    *next += 1;
                    Shape::Group(*next - 1)
                }
                Layout::Split {
                    vertical,
                    first,
                    second,
                } => {
                    let first = Box::new(of(first, next));
                    let second = Box::new(of(second, next));
                    Shape::Split {
                        vertical: *vertical,
                        first,
                        second,
                    }
                }
            }
        }
        of(&self.layout, &mut 0)
    }

    /// Arranges empty groups as `shape` says, starting from the one group there is. Returns the
    /// id of every group by its number. Only for a new `EditorGroups`.
    pub(crate) fn rebuild(&mut self, shape: &Shape) -> Vec<GroupId> {
        fn count(shape: &Shape) -> usize {
            match shape {
                Shape::Group(index) => index + 1,
                Shape::Split { first, second, .. } => count(first).max(count(second)),
            }
        }
        fn build<T>(
            groups: &mut EditorGroups<T>,
            shape: &Shape,
            group: GroupId,
            ids: &mut [Option<GroupId>],
        ) {
            match shape {
                Shape::Group(index) => {
                    if let Some(slot) = ids.get_mut(*index) {
                        *slot = Some(group);
                    }
                }
                Shape::Split {
                    vertical,
                    first,
                    second,
                } => {
                    // The group is split, and each part is built in one of the two.
                    groups.set_active(group);
                    let other = groups.split(*vertical);
                    build(groups, first, group, ids);
                    build(groups, second, other, ids);
                }
            }
        }
        let first = self.active_id();
        let mut ids = vec![None; count(shape)];
        build(self, shape, first, &mut ids);
        self.set_active(first);
        ids.into_iter().flatten().collect()
    }

    /// The groups from left to right and top to bottom.
    pub(crate) fn ids(&self) -> Vec<GroupId> {
        let mut ids = Vec::new();
        self.layout.collect(&mut ids);
        ids
    }

    pub(crate) fn group_count(&self) -> usize {
        self.others.len() + 1
    }

    pub(crate) fn active_id(&self) -> GroupId {
        self.current.id
    }

    /// Makes a group the active one. Returns whether it exists.
    pub(crate) fn set_active(&mut self, id: GroupId) -> bool {
        if self.current.id == id {
            return true;
        }
        match self.others.iter_mut().find(|group| group.id == id) {
            Some(group) => {
                std::mem::swap(&mut self.current, group);
                true
            }
            None => false,
        }
    }

    /// The tabs of a group.
    pub(crate) fn group(&self, id: GroupId) -> Option<&Tabs<T>> {
        if self.current.id == id {
            return Some(&self.current.tabs);
        }
        self.others
            .iter()
            .find(|group| group.id == id)
            .map(|group| &group.tabs)
    }

    /// The tabs of a group, to change them.
    pub(crate) fn group_mut(&mut self, id: GroupId) -> Option<&mut Tabs<T>> {
        if self.current.id == id {
            return Some(&mut self.current.tabs);
        }
        self.others
            .iter_mut()
            .find(|group| group.id == id)
            .map(|group| &mut group.tabs)
    }

    /// Every item of every group, the groups from left to right and top to bottom.
    pub(crate) fn all(&self) -> impl Iterator<Item = &T> {
        self.ids()
            .into_iter()
            .filter_map(|id| self.group(id))
            .flat_map(Tabs::iter)
    }

    /// The group and tab index of the first item that satisfies `found`.
    pub(crate) fn find(&self, found: impl Fn(&T) -> bool) -> Option<(GroupId, usize)> {
        self.ids().into_iter().find_map(|id| {
            let index = self.group(id)?.iter().position(&found)?;
            Some((id, index))
        })
    }

    /// Adds an empty group next to the active one: to its right if `vertical`, else below it. The
    /// new group becomes the active one.
    pub(crate) fn split(&mut self, vertical: bool) -> GroupId {
        let id = self.next;
        self.next += 1;
        let before = std::mem::replace(&mut self.current, Group::new(id));
        let mut with = Some(Layout::Split {
            vertical,
            first: Box::new(Layout::Group(before.id)),
            second: Box::new(Layout::Group(id)),
        });
        self.layout.replace(before.id, &mut with);
        self.others.push(before);
        id
    }

    /// Turns the split the active group is in (`Change Splitter Orientation`). Returns whether
    /// there is one.
    pub(crate) fn change_orientation(&mut self) -> bool {
        let id = self.current.id;
        self.layout.flip_around(id)
    }

    /// The group whose place a group takes over when it goes: the first of the part next to it.
    pub(crate) fn sibling_of(&self, id: GroupId) -> Option<GroupId> {
        self.layout.neighbor_of(id)
    }

    /// Takes a group out, with its tabs, and gives its space to its neighbor. The neighbor
    /// becomes the active group if this one was. `None` for the only group.
    pub(crate) fn take_group(&mut self, id: GroupId) -> Option<Taken<T>> {
        let target = self.sibling_of(id)?;
        let tabs = self.group_mut(id)?;
        let pinned: Vec<bool> = (0..tabs.len()).map(|index| tabs.is_pinned(index)).collect();
        let active = tabs.active_index();
        let mut items = Vec::with_capacity(pinned.len());
        for pinned in pinned {
            if let Some(item) = tabs.remove(0) {
                items.push((item, pinned));
            }
        }
        self.layout.remove(id);
        if self.current.id == id {
            self.set_active(target);
        }
        self.others.retain(|group| group.id != id);
        Some(Taken { items, active })
    }

    /// Removes a group that has no tabs, unless it is the only one; the neighbor that takes its
    /// space becomes the active group if this one was. Returns whether it was removed.
    pub(crate) fn remove_if_empty(&mut self, id: GroupId) -> bool {
        let empty = self.group(id).is_some_and(|tabs| tabs.len() == 0);
        if !empty || self.group_count() < 2 {
            return false;
        }
        let order = self.ids();
        let at = order.iter().position(|&other| other == id).unwrap_or(0);
        self.layout.remove(id);
        if self.current.id == id {
            // The group before it, else the one after.
            let remaining = self.ids();
            let next = remaining
                .get(at.saturating_sub(1))
                .or_else(|| remaining.first())
                .copied()
                .unwrap_or(id);
            self.set_active(next);
        }
        self.others.retain(|group| group.id != id);
        true
    }

    /// Takes every item that satisfies `matches` out of every group; groups that become empty go
    /// (the last one stays).
    pub(crate) fn remove_matching(&mut self, matches: impl Fn(&T) -> bool) -> Vec<T> {
        let mut removed = Vec::new();
        for id in self.ids() {
            let Some(tabs) = self.group_mut(id) else {
                continue;
            };
            let found: Vec<usize> = (0..tabs.len())
                .rev()
                .filter(|&index| tabs.get(index).is_some_and(&matches))
                .collect();
            for index in found {
                removed.extend(tabs.remove(index));
            }
            self.remove_if_empty(id);
        }
        removed
    }

    /// The group after or before the active one, wrapping around.
    pub(crate) fn group_neighbor(&self, forward: bool) -> GroupId {
        let order = self.ids();
        let at = order.iter().position(|&id| id == self.current.id);
        match (at, order.len()) {
            (Some(at), len) if len > 0 => {
                let next = if forward { at + 1 } else { at + len - 1 };
                order.get(next % len).copied().unwrap_or(self.current.id)
            }
            _ => self.current.id,
        }
    }
}

impl<T> Deref for EditorGroups<T> {
    type Target = Tabs<T>;

    fn deref(&self) -> &Tabs<T> {
        &self.current.tabs
    }
}

impl<T> DerefMut for EditorGroups<T> {
    fn deref_mut(&mut self) -> &mut Tabs<T> {
        &mut self.current.tabs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(items: &[&'static str]) -> EditorGroups<&'static str> {
        let mut groups = EditorGroups::new();
        for item in items {
            let index = groups.push(*item);
            groups.activate(index);
        }
        groups
    }

    #[test]
    fn starts_with_one_empty_group() {
        let groups: EditorGroups<&str> = EditorGroups::new();
        assert_eq!(groups.ids(), [1]);
        assert_eq!(groups.group_count(), 1);
        assert_eq!(groups.len(), 0);
        assert!(groups.active().is_none());
    }

    #[test]
    fn the_groups_behave_like_the_tabs_of_the_active_group() {
        let mut groups = filled(&["a", "b"]);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups.active(), Some(&"b"));
        let right = groups.split(true);
        assert_eq!(groups.active_id(), right);
        assert_eq!(groups.len(), 0, "the new group is empty");
        let index = groups.push("c");
        groups.activate(index);
        assert_eq!(groups.active(), Some(&"c"));
        // The first group is untouched.
        assert_eq!(groups.group(1).map(Tabs::len), Some(2));
        groups.set_active(1);
        assert_eq!(groups.active(), Some(&"b"));
    }

    #[test]
    fn splits_nest_and_keep_the_order_left_to_right_and_top_to_bottom() {
        let mut groups = filled(&["a"]);
        let right = groups.split(true);
        let below = groups.split(false);
        assert_eq!(groups.ids(), [1, right, below]);
        assert_eq!(
            groups.layout(),
            &Layout::Split {
                vertical: true,
                first: Box::new(Layout::Group(1)),
                second: Box::new(Layout::Split {
                    vertical: false,
                    first: Box::new(Layout::Group(right)),
                    second: Box::new(Layout::Group(below)),
                }),
            }
        );
        // Splitting the first group puts the new one beside it, inside the first part.
        groups.set_active(1);
        let beside = groups.split(true);
        assert_eq!(groups.ids(), [1, beside, right, below]);
    }

    #[test]
    fn all_items_come_from_every_group_in_layout_order() {
        let mut groups = filled(&["a", "b"]);
        groups.split(true);
        let index = groups.push("c");
        groups.activate(index);
        assert_eq!(groups.all().copied().collect::<Vec<_>>(), ["a", "b", "c"]);
        assert_eq!(groups.find(|item| *item == "c"), Some((2, 0)));
        assert_eq!(groups.find(|item| *item == "b"), Some((1, 1)));
        assert_eq!(groups.find(|item| *item == "x"), None);
    }

    #[test]
    fn an_empty_group_goes_and_its_neighbor_takes_the_space() {
        let mut groups = filled(&["a"]);
        let right = groups.split(true);
        let below = groups.split(false);
        // Not empty: stays. The only group of a layout: stays.
        assert!(!groups.remove_if_empty(1));
        assert!(groups.remove_if_empty(below));
        assert_eq!(groups.ids(), [1, right]);
        assert_eq!(groups.active_id(), right, "the group before it");
        assert_eq!(
            groups.layout(),
            &Layout::Split {
                vertical: true,
                first: Box::new(Layout::Group(1)),
                second: Box::new(Layout::Group(right)),
            }
        );
        assert!(groups.remove_if_empty(right));
        assert_eq!(groups.layout(), &Layout::Group(1));
        assert_eq!(groups.active_id(), 1);
        // The last group is never removed.
        groups.remove(0);
        assert!(!groups.remove_if_empty(1));
        assert_eq!(groups.group_count(), 1);
    }

    #[test]
    fn removing_the_first_group_makes_the_one_after_it_active() {
        let mut groups: EditorGroups<&str> = EditorGroups::new();
        let right = groups.split(true);
        groups.set_active(1);
        assert!(groups.remove_if_empty(1));
        assert_eq!(groups.ids(), [right]);
        assert_eq!(groups.active_id(), right);
    }

    #[test]
    fn the_shape_is_numbered_from_left_to_right_and_top_to_bottom() {
        let mut groups: EditorGroups<&str> = EditorGroups::new();
        assert_eq!(groups.shape(), Shape::Group(0));
        groups.split(true);
        groups.split(false);
        assert_eq!(
            groups.shape(),
            Shape::Split {
                vertical: true,
                first: Box::new(Shape::Group(0)),
                second: Box::new(Shape::Split {
                    vertical: false,
                    first: Box::new(Shape::Group(1)),
                    second: Box::new(Shape::Group(2)),
                }),
            }
        );
    }

    #[test]
    fn a_shape_is_built_again_the_way_it_was() {
        // A split inside the first part, and one inside the second.
        let mut original: EditorGroups<&str> = EditorGroups::new();
        original.split(true);
        let right = original.active_id();
        original.set_active(1);
        original.split(false);
        original.set_active(right);
        original.split(false);
        original.split(true);
        let shape = original.shape();
        assert_eq!(original.group_count(), 5);

        let mut rebuilt: EditorGroups<&str> = EditorGroups::new();
        let ids = rebuilt.rebuild(&shape);
        assert_eq!(ids.len(), 5);
        assert_eq!(rebuilt.shape(), shape);
        // The numbers are the order of the layout.
        assert_eq!(ids, rebuilt.ids());
        assert_eq!(
            rebuilt.active_id(),
            ids[0],
            "the first group is the active one"
        );
    }

    #[test]
    fn a_single_group_is_built_as_it_is() {
        let mut groups: EditorGroups<&str> = EditorGroups::new();
        let ids = groups.rebuild(&Shape::Group(0));
        assert_eq!(ids, [1]);
        assert_eq!(groups.group_count(), 1);
    }

    #[test]
    fn the_orientation_of_the_split_around_the_active_group_turns() {
        let mut groups: EditorGroups<&str> = EditorGroups::new();
        assert!(!groups.change_orientation(), "one group has no split");
        let right = groups.split(true);
        let below = groups.split(false);
        // The active group is the lowest: the inner split turns.
        assert!(groups.change_orientation());
        assert_eq!(
            groups.layout(),
            &Layout::Split {
                vertical: true,
                first: Box::new(Layout::Group(1)),
                second: Box::new(Layout::Split {
                    vertical: true,
                    first: Box::new(Layout::Group(right)),
                    second: Box::new(Layout::Group(below)),
                }),
            }
        );
        // The first group: the outer one.
        groups.set_active(1);
        assert!(groups.change_orientation());
        assert!(matches!(
            groups.layout(),
            Layout::Split {
                vertical: false,
                ..
            }
        ));
    }

    #[test]
    fn a_group_that_is_taken_out_gives_its_tabs_and_its_space_to_the_neighbor() {
        let mut groups = filled(&["a", "b", "c"]);
        groups.toggle_pin(0);
        groups.activate(1);
        let right = groups.split(true);
        let below = groups.split(false);
        assert_eq!(groups.sibling_of(1), Some(right));
        assert_eq!(groups.sibling_of(right), Some(below));
        assert_eq!(groups.sibling_of(below), Some(right));
        // The first group has three tabs, `a` pinned, `b` active.
        let taken = groups.take_group(1).unwrap();
        assert_eq!(taken.items, [("a", true), ("b", false), ("c", false)]);
        assert_eq!(taken.active, Some(1));
        assert_eq!(groups.ids(), [right, below]);
        assert_eq!(groups.group_count(), 2);
        // The active group was `below`; it stays. A taken active group hands over.
        assert_eq!(groups.active_id(), below);
        let taken = groups.take_group(below).unwrap();
        assert!(taken.items.is_empty());
        assert_eq!(groups.active_id(), right);
        assert_eq!(groups.layout(), &Layout::Group(right));
        assert!(groups.take_group(right).is_none(), "the only group stays");
    }

    #[test]
    fn neighbors_wrap_around() {
        let mut groups: EditorGroups<&str> = EditorGroups::new();
        let right = groups.split(true);
        assert_eq!(groups.group_neighbor(true), 1);
        assert_eq!(groups.group_neighbor(false), 1);
        groups.set_active(1);
        assert_eq!(groups.group_neighbor(true), right);
    }
}
