//! Sélection par date façon filtre Excel : Tout > Année > Mois > Jour.

use super::{date::Day, device::MediaFile};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Off,
    On,
    Partial,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    All,
    Unknown,
    Year(u16),
    Month(u16, u8),
    Day(Day),
}

pub struct Node {
    pub kind: Kind,
    pub parent: Option<usize>,
    pub count: usize,
    pub bytes: u64,
    pub check: Check,
    children: Vec<usize>,
}

/// Les parents précèdent toujours leurs enfants dans `nodes`.
#[derive(Default)]
pub struct DateTree {
    pub nodes: Vec<Node>,
    leaves: BTreeMap<Day, usize>,
}

impl DateTree {
    /// Construit l'arbre, dates récentes en premier, tout étant coché.
    pub fn new(files: &[MediaFile]) -> Self {
        let mut days = BTreeMap::<Day, (usize, u64)>::new();
        for file in files {
            let entry = days.entry(file.day).or_default();
            entry.0 += 1;
            entry.1 += file.size.unwrap_or(0);
        }
        let mut tree = Self::default();
        if days.is_empty() {
            return tree;
        }
        let root = tree.push(Kind::All, None);
        let (mut year, mut month) = (root, root);
        for (&day, &(count, bytes)) in days.iter().rev() {
            let leaf = if day == Day::UNKNOWN {
                tree.push(Kind::Unknown, Some(root))
            } else {
                if tree.nodes[year].kind != Kind::Year(day.year) {
                    year = tree.push(Kind::Year(day.year), Some(root));
                }
                if tree.nodes[month].kind != Kind::Month(day.year, day.month) {
                    month = tree.push(Kind::Month(day.year, day.month), Some(year));
                }
                tree.push(Kind::Day(day), Some(month))
            };
            tree.leaves.insert(day, leaf);
            let mut at = Some(leaf);
            while let Some(i) = at {
                tree.nodes[i].count += count;
                tree.nodes[i].bytes += bytes;
                at = tree.nodes[i].parent;
            }
        }
        tree
    }

    fn push(&mut self, kind: Kind, parent: Option<usize>) -> usize {
        let index = self.nodes.len();
        self.nodes.push(Node {
            kind,
            parent,
            count: 0,
            bytes: 0,
            check: Check::On,
            children: Vec::new(),
        });
        if let Some(p) = parent {
            self.nodes[p].children.push(index);
        }
        index
    }

    pub fn toggle(&mut self, index: usize) {
        let check = if self.nodes[index].check == Check::On { Check::Off } else { Check::On };
        self.set(index, check);
    }

    fn set(&mut self, index: usize, check: Check) {
        let mut stack = vec![index];
        while let Some(i) = stack.pop() {
            self.nodes[i].check = check;
            stack.extend(&self.nodes[i].children);
        }
        let mut at = self.nodes[index].parent;
        while let Some(p) = at {
            let children = &self.nodes[p].children;
            let first = self.nodes[children[0]].check;
            let uniform = children.iter().all(|&c| self.nodes[c].check == first);
            self.nodes[p].check = if uniform { first } else { Check::Partial };
            at = self.nodes[p].parent;
        }
    }

    /// Jours décochés, pour les retrouver après une nouvelle lecture.
    pub fn unselected(&self) -> Vec<Day> {
        let off = self.leaves.iter().filter(|&(_, &i)| self.nodes[i].check == Check::Off);
        off.map(|(&day, _)| day).collect()
    }

    pub fn exclude(&mut self, days: &[Day]) {
        for day in days {
            if let Some(&index) = self.leaves.get(day) {
                self.set(index, Check::Off);
            }
        }
    }

    pub fn is_selected(&self, day: Day) -> bool {
        self.leaves.get(&day).is_some_and(|&i| self.nodes[i].check == Check::On)
    }

    /// Nombre de fichiers et d'octets sélectionnés.
    pub fn selected(&self) -> (usize, u64) {
        self.leaves
            .values()
            .map(|&i| &self.nodes[i])
            .filter(|n| n.check == Check::On)
            .fold((0, 0), |(c, b), n| (c + n.count, b + n.bytes))
    }
}
