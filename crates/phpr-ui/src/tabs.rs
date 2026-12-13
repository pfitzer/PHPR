//! The tab model of the editor area: order, the active tab, pinned tabs (always on the left), the
//! preview tab and the most-recently-used order.

/// One tab.
#[derive(Debug)]
struct Entry<T> {
    item: T,
    pinned: bool,
    /// The preview tab: replaced by the next file opened as a preview, until it is kept.
    preview: bool,
    /// When the tab was last activated; larger is more recent.
    used: u64,
}

/// Which tabs a "close" action means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloseSet {
    /// All but the active one; pinned tabs stay.
    Others,
    /// All tabs.
    All,
    /// All that are not pinned.
    Unpinned,
    /// Unpinned tabs left of the active one.
    ToTheLeft,
    /// Unpinned tabs right of the active one.
    ToTheRight,
}

/// The open tabs.
#[derive(Debug)]
pub(crate) struct Tabs<T> {
    entries: Vec<Entry<T>>,
    active: Option<usize>,
    clock: u64,
}

impl<T> Tabs<T> {
    pub(crate) fn new() -> Tabs<T> {
        Tabs {
            entries: Vec::new(),
            active: None,
            clock: 0,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// The items in tab order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &T> {
        self.entries.iter().map(|entry| &entry.item)
    }

    pub(crate) fn get(&self, index: usize) -> Option<&T> {
        self.entries.get(index).map(|entry| &entry.item)
    }

    pub(crate) fn active_index(&self) -> Option<usize> {
        self.active
    }

    pub(crate) fn active(&self) -> Option<&T> {
        self.active.and_then(|index| self.get(index))
    }

    pub(crate) fn is_pinned(&self, index: usize) -> bool {
        self.entries.get(index).is_some_and(|entry| entry.pinned)
    }

    /// Whether the tab is the preview tab.
    pub(crate) fn is_preview(&self, index: usize) -> bool {
        self.entries.get(index).is_some_and(|entry| entry.preview)
    }

    /// The preview tab, if there is one: at most one tab is.
    pub(crate) fn preview_index(&self) -> Option<usize> {
        self.entries.iter().position(|entry| entry.preview)
    }

    /// Makes a tab the preview tab (the one before is kept as a regular tab), or keeps it. A pinned
    /// tab is never a preview.
    pub(crate) fn set_preview(&mut self, index: usize, preview: bool) {
        if preview {
            for entry in &mut self.entries {
                entry.preview = false;
            }
        }
        if let Some(entry) = self.entries.get_mut(index) {
            entry.preview = preview && !entry.pinned;
        }
    }

    fn pinned_count(&self) -> usize {
        self.entries.iter().filter(|entry| entry.pinned).count()
    }

    /// Appends a tab without activating it and returns its index.
    pub(crate) fn push(&mut self, item: T) -> usize {
        self.entries.push(Entry {
            item,
            pinned: false,
            preview: false,
            used: 0,
        });
        self.entries.len() - 1
    }

    /// Makes a tab the active and most recently used one. Returns whether it exists.
    pub(crate) fn activate(&mut self, index: usize) -> bool {
        let Some(entry) = self.entries.get_mut(index) else {
            return false;
        };
        self.clock += 1;
        entry.used = self.clock;
        self.active = Some(index);
        true
    }

    /// Removes a tab. If it was active, the tab to its left becomes active (or the first one).
    pub(crate) fn remove(&mut self, index: usize) -> Option<T> {
        if index >= self.entries.len() {
            return None;
        }
        let removed = self.entries.remove(index);
        match self.active {
            _ if self.entries.is_empty() => self.active = None,
            Some(active) if active > index => self.active = Some(active - 1),
            Some(active) if active == index => {
                self.activate(index.saturating_sub(1));
            }
            _ => {}
        }
        Some(removed.item)
    }

    /// Moves the tab at `from` to the position `to`, keeping pinned tabs on the left of the
    /// others. Returns where it ended up.
    pub(crate) fn move_to(&mut self, from: usize, to: usize) -> Option<usize> {
        if from >= self.entries.len() {
            return None;
        }
        let entry = self.entries.remove(from);
        let pinned = self.pinned_count();
        let to = if entry.pinned {
            to.min(pinned)
        } else {
            to.clamp(pinned, self.entries.len())
        };
        self.entries.insert(to, entry);
        self.active = self.active.map(|active| {
            if active == from {
                to
            } else {
                let without = active - usize::from(active > from);
                without + usize::from(without >= to)
            }
        });
        Some(to)
    }

    /// Pins or unpins a tab and moves it to the border between the two groups.
    pub(crate) fn toggle_pin(&mut self, index: usize) {
        let Some(entry) = self.entries.get_mut(index) else {
            return;
        };
        entry.pinned = !entry.pinned;
        // Pinning keeps the tab.
        entry.preview = entry.preview && !entry.pinned;
        let border = self.pinned_count() - usize::from(self.is_pinned(index));
        self.move_to(index, border);
    }

    /// The tab after (or before) the active one, wrapping around.
    pub(crate) fn neighbor(&self, forward: bool) -> Option<usize> {
        let len = self.entries.len();
        let step = if forward { 1 } else { len.checked_sub(1)? };
        Some((self.active? + step) % len.max(1))
    }

    /// The indexes of all tabs, most recently used first.
    pub(crate) fn recently_used(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.entries.len()).collect();
        order.sort_by_key(|&index| std::cmp::Reverse(self.entries[index].used));
        order
    }

    /// The tabs a close action means, highest index first so they can be removed one by one.
    pub(crate) fn close_set(&self, set: CloseSet) -> Vec<usize> {
        self.close_set_around(set, self.active.unwrap_or(0))
    }

    /// The same for the tab at `reference`, which the context menu of a tab means.
    pub(crate) fn close_set_around(&self, set: CloseSet, reference: usize) -> Vec<usize> {
        let active = reference;
        (0..self.entries.len())
            .rev()
            .filter(|&index| match set {
                CloseSet::All => true,
                CloseSet::Unpinned => !self.is_pinned(index),
                CloseSet::Others => index != active && !self.is_pinned(index),
                CloseSet::ToTheLeft => index < active && !self.is_pinned(index),
                CloseSet::ToTheRight => index > active && !self.is_pinned(index),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tabs(names: &str) -> Tabs<char> {
        let mut tabs = Tabs::new();
        for name in names.chars() {
            let index = tabs.push(name);
            tabs.activate(index);
        }
        tabs
    }

    fn order(tabs: &Tabs<char>) -> String {
        tabs.iter().collect()
    }

    #[test]
    fn closing_the_active_tab_activates_the_left_one() {
        let mut t = tabs("abc");
        t.activate(1);
        assert_eq!(t.remove(1), Some('b'));
        assert_eq!(t.active(), Some(&'a'));
        t.remove(0);
        assert_eq!(t.active(), Some(&'c'));
        t.remove(0);
        assert_eq!(t.active(), None);
        assert_eq!(t.remove(0), None);
    }

    #[test]
    fn pinned_tabs_stay_on_the_left() {
        let mut t = tabs("abcd");
        t.toggle_pin(2);
        assert_eq!(order(&t), "cabd");
        t.toggle_pin(3);
        assert_eq!(order(&t), "cdab");
        assert_eq!(t.active(), Some(&'d'), "the active tab moved along");
        assert_eq!(t.move_to(2, 0), Some(2), "cannot move before pinned tabs");
        assert_eq!(t.move_to(0, 3), Some(1), "pinned stays among pinned");
        assert_eq!(order(&t), "dcab");
        t.toggle_pin(0);
        assert_eq!(order(&t), "cdab");
        assert!(t.is_pinned(0) && !t.is_pinned(1));
    }

    #[test]
    fn there_is_one_preview_tab_and_pinning_or_editing_keeps_it() {
        let mut t = tabs("abc");
        assert_eq!(t.preview_index(), None);
        t.set_preview(1, true);
        assert_eq!((t.preview_index(), t.is_preview(1)), (Some(1), true));
        // A new preview takes over: the one before is a regular tab now.
        t.set_preview(2, true);
        assert_eq!(t.preview_index(), Some(2));
        assert!(!t.is_preview(1));
        // Moving keeps the mark, with the tab.
        t.move_to(2, 0);
        assert_eq!(t.preview_index(), Some(0));
        // Pinning keeps it, and a pinned tab cannot be one.
        t.toggle_pin(0);
        assert_eq!(t.preview_index(), None);
        t.set_preview(0, true);
        assert_eq!(t.preview_index(), None);
        t.set_preview(1, true);
        t.set_preview(1, false);
        assert_eq!(t.preview_index(), None);
    }

    #[test]
    fn neighbors_wrap_and_recent_order_follows_activation() {
        let mut t = tabs("abc");
        assert_eq!(t.neighbor(true), Some(0));
        assert_eq!(t.neighbor(false), Some(1));
        t.activate(0);
        assert_eq!(t.recently_used(), [0, 2, 1]);
        assert_eq!(Tabs::<char>::new().neighbor(true), None);
    }

    #[test]
    fn close_sets_spare_pinned_tabs() {
        let mut t = tabs("abcd");
        t.toggle_pin(0);
        t.activate(2);
        assert_eq!(t.close_set(CloseSet::Others), [3, 1]);
        assert_eq!(t.close_set(CloseSet::ToTheLeft), [1]);
        assert_eq!(t.close_set(CloseSet::ToTheRight), [3]);
        assert_eq!(t.close_set(CloseSet::Unpinned), [3, 2, 1]);
        assert_eq!(t.close_set(CloseSet::All), [3, 2, 1, 0]);
    }

    #[test]
    fn close_sets_can_be_taken_around_another_tab_than_the_active_one() {
        let mut t = tabs("abcd");
        t.toggle_pin(0);
        t.activate(3);
        // The menu of the tab at 2: the active tab (3) is closed like any other.
        assert_eq!(t.close_set_around(CloseSet::Others, 2), [3, 1]);
        assert_eq!(t.close_set_around(CloseSet::ToTheLeft, 2), [1]);
        assert_eq!(t.close_set_around(CloseSet::ToTheRight, 2), [3]);
        assert_eq!(
            t.close_set_around(CloseSet::Others, 3),
            t.close_set(CloseSet::Others)
        );
    }

    /// Random operations never break the invariants: pinned tabs form a prefix, the active tab
    /// exists, no item is lost or doubled and moving keeps the active item.
    #[test]
    fn invariants_hold_under_random_operations() {
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        let mut random = move |bound: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % bound.max(1) as u64) as usize
        };
        let mut t: Tabs<u32> = Tabs::new();
        let mut next = 0;
        for _ in 0..5_000 {
            let len = t.len();
            let before = t.active().copied();
            match random(5) {
                0 => {
                    let index = t.push(next);
                    t.activate(index);
                    next += 1;
                }
                1 => {
                    t.remove(random(len));
                }
                2 => {
                    t.move_to(random(len), random(len + 1));
                    assert_eq!(t.active().copied(), before);
                }
                3 => {
                    t.toggle_pin(random(len));
                    assert_eq!(t.active().copied(), before);
                }
                _ => {
                    t.activate(random(len));
                }
            }
            let pinned = t.pinned_count();
            assert!((0..t.len()).all(|i| t.is_pinned(i) == (i < pinned)));
            assert_eq!(t.active().is_some(), t.len() > 0);
            let mut items: Vec<u32> = t.iter().copied().collect();
            items.sort_unstable();
            items.dedup();
            assert_eq!(items.len(), t.len());
        }
    }
}
