use crate::{Process, ProcessKey, Snapshot};

/// Stands for "nobody" in the lists of a [`Tree`].
const NONE: usize = usize::MAX;

/// Who started whom. Processes are named by their place in [`Snapshot::processes`].
///
/// It is built once per look, because the list of processes only knows parents, and looking for
/// children in it again and again would cost more than everything else in a look.
pub struct Tree<'a> {
    processes: &'a [Process],
    parents: Vec<usize>,
    first_children: Vec<usize>,
    next_siblings: Vec<usize>,
}

impl<'a> Tree<'a> {
    pub fn new(snapshot: &'a Snapshot) -> Self {
        let processes = snapshot.processes.as_slice();
        let nobody = vec![NONE; processes.len()];
        let mut tree = Self {
            processes,
            parents: nobody.clone(),
            first_children: nobody.clone(),
            next_siblings: nobody,
        };
        // Backwards, so that children end up in the order of their numbers.
        for (place, process) in processes.iter().enumerate().rev() {
            let Some(parent) =
                tree.place(process.parent).filter(|&parent| is_older(processes, parent, place))
            else {
                continue;
            };
            tree.parents[place] = parent;
            tree.next_siblings[place] = tree.first_children[parent];
            tree.first_children[parent] = place;
        }
        tree
    }

    /// The process at this place.
    pub fn at(&self, place: usize) -> &'a Process {
        &self.processes[place]
    }

    pub fn len(&self) -> usize {
        self.processes.len()
    }

    /// Where the process with this number is.
    pub fn place(&self, pid: u32) -> Option<usize> {
        self.processes.binary_search_by_key(&pid, |process| process.key.pid).ok()
    }

    /// Where this very process is. `None` when it ended, even if its number was used again.
    pub fn place_of(&self, key: ProcessKey) -> Option<usize> {
        self.place(key.pid).filter(|&place| self.processes[place].key == key)
    }

    pub fn parent(&self, place: usize) -> Option<usize> {
        Some(self.parents[place]).filter(|&parent| parent != NONE)
    }

    /// The parent, its parent, and so on.
    pub fn ancestors(&self, place: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(self.parent(place), |&place| self.parent(place))
    }

    pub fn children(&self, place: usize) -> impl Iterator<Item = usize> + '_ {
        let first = Some(self.first_children[place]).filter(|&child| child != NONE);
        std::iter::successors(first, |&child| Some(self.next_siblings[child]).filter(|&next| next != NONE))
    }

    /// `top` and everything below it, parents before children. Leaves out what `keep` refuses,
    /// together with everything below that.
    pub fn family(&self, top: usize, mut keep: impl FnMut(usize) -> bool) -> Vec<usize> {
        let mut family = vec![top];
        let mut next = 0;
        while let Some(&place) = family.get(next) {
            family.extend(self.children(place).filter(|&child| keep(child)));
            next += 1;
        }
        family
    }

    /// Every process, parents before children.
    pub fn all(&self) -> Vec<usize> {
        let mut all: Vec<usize> = Vec::with_capacity(self.len());
        all.extend((0..self.len()).filter(|&place| self.parents[place] == NONE));
        let mut next = 0;
        while let Some(&place) = all.get(next) {
            all.extend(self.children(place));
            next += 1;
        }
        all
    }
}

/// A process is never older than the one that started it. If it seems so, the parent ended during the
/// look and its number was used again. Without this check a family could even go round in circles.
fn is_older(processes: &[Process], parent: usize, child: usize) -> bool {
    let age = |place: usize| (processes[place].key.start_ticks, processes[place].key.pid);
    age(parent) < age(child)
}

/// `top` and everything below it, parents before children. Empty when `top` has ended.
pub fn with_descendants(snapshot: &Snapshot, top: ProcessKey) -> Vec<ProcessKey> {
    let tree = Tree::new(snapshot);
    let Some(top) = tree.place_of(top) else { return Vec::new() };
    tree.family(top, |_| true).into_iter().map(|place| tree.at(place).key).collect()
}
