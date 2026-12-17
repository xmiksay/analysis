//! Streaming matching of a [`Filter`] (see the parent module doc).

use std::collections::HashMap;

use html5ever::LocalName;
use html5ever::tokenizer::Tag;

use super::{Comb, Filter, Part};

/// Whether include / exclude selectors match an element.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hit {
    pub include: bool,
    pub exclude: bool,
}

/// A compound with its parts as interned fact numbers.
struct Compiled<'f> {
    comb: Comb,
    /// The selector's first compound.
    first: bool,
    tag: Option<&'f LocalName>,
    facts: Vec<usize>,
    /// The selector's last compound: `Some(true)` of an include selector,
    /// `Some(false)` of an exclude one.
    last: Option<bool>,
}

/// The interned facts the selectors test, numbered from 0.
#[derive(Default)]
struct Facts<'f> {
    ids: HashMap<&'f str, usize>,
    classes: HashMap<&'f str, usize>,
    /// `[attr]`.
    attrs: HashMap<&'f LocalName, usize>,
    /// `[attr=value]`.
    values: HashMap<(&'f LocalName, &'f str), usize>,
    count: usize,
}

impl<'f> Facts<'f> {
    fn intern<K: Eq + std::hash::Hash>(
        map: &mut HashMap<K, usize>,
        key: K,
        count: &mut usize,
    ) -> usize {
        *map.entry(key).or_insert_with(|| {
            *count += 1;
            *count - 1
        })
    }

    fn part(&mut self, part: &'f Part) -> usize {
        let n = &mut self.count;
        match part {
            Part::Id(id) => Self::intern(&mut self.ids, id.as_str(), n),
            Part::Class(c) => Self::intern(&mut self.classes, c.as_str(), n),
            Part::Attr(name, None) => Self::intern(&mut self.attrs, name, n),
            Part::Attr(name, Some(v)) => Self::intern(&mut self.values, (name, v.as_str()), n),
        }
    }
}

/// The matching state of a [`Filter`] (see the module doc).
pub struct Matcher<'f> {
    /// Every compound of the include, then the exclude selectors.
    compounds: Vec<Compiled<'f>>,
    /// Words of one bit set (`M` and `A` are stored back to back).
    words: usize,
    /// The state above the outermost element.
    root: Vec<u64>,
    facts: Facts<'f>,
}

fn bit(set: &[u64], i: usize) -> bool {
    set.get(i / 64).is_some_and(|w| w & (1 << (i % 64)) != 0)
}

fn set_bit(set: &mut [u64], i: usize) {
    if let Some(w) = set.get_mut(i / 64) {
        *w |= 1 << (i % 64);
    }
}

impl<'f> Matcher<'f> {
    /// `None` for an empty filter.
    pub fn new(filter: &'f Filter) -> Option<Self> {
        if filter.is_empty() {
            return None;
        }
        let mut facts = Facts::default();
        let mut compounds = Vec::new();
        let groups = [(&filter.include, true), (&filter.exclude, false)];
        for (selectors, include) in groups {
            for s in selectors {
                let n = s.compounds.len();
                for (i, c) in s.compounds.iter().enumerate() {
                    compounds.push(Compiled {
                        comb: c.comb,
                        first: i == 0,
                        tag: c.tag.as_ref(),
                        facts: c.parts.iter().map(|p| facts.part(p)).collect(),
                        last: (i + 1 == n).then_some(include),
                    });
                }
            }
        }
        let words = compounds.len().div_ceil(64);
        Some(Self {
            compounds,
            words,
            root: vec![0; 2 * words],
            facts,
        })
    }

    /// The interned facts `tag` has, as a bit set.
    fn facts(&self, tag: &Tag) -> Vec<u64> {
        let f = &self.facts;
        let mut set = vec![0; f.count.div_ceil(64)];
        for a in &tag.attrs {
            let (name, value) = (&a.name.local, &*a.value);
            let found = [
                f.attrs.get(name),
                f.values.get(&(name, value)),
                (*name == html5ever::local_name!("id"))
                    .then(|| f.ids.get(value))
                    .flatten(),
            ];
            for &i in found.into_iter().flatten() {
                set_bit(&mut set, i);
            }
            if *name == html5ever::local_name!("class") && !f.classes.is_empty() {
                for c in value.split_ascii_whitespace() {
                    if let Some(&i) = f.classes.get(c) {
                        set_bit(&mut set, i);
                    }
                }
            }
        }
        set
    }

    /// The state of an element `tag` whose parent's state is `parent`
    /// (`None`: no parent) and what it matches.
    pub fn step(&self, tag: &Tag, parent: Option<&[u64]>) -> (Vec<u64>, Hit) {
        let parent = parent.filter(|p| p.len() == 2 * self.words);
        let parent = parent.unwrap_or(&self.root);
        let (pm, pa) = parent.split_at(self.words);
        let facts = self.facts(tag);
        let mut state = vec![0; 2 * self.words];
        let mut hit = Hit::default();
        for (i, c) in self.compounds.iter().enumerate() {
            let ready = c.first
                || match c.comb {
                    Comb::Child => bit(pm, i - 1),
                    Comb::Descendant => bit(pa, i - 1),
                };
            let here = ready
                && c.tag.is_none_or(|t| *t == tag.name)
                && c.facts.iter().all(|&f| bit(&facts, f));
            let (m, a) = state.split_at_mut(self.words);
            if here {
                set_bit(m, i);
            }
            if here || bit(pa, i) {
                set_bit(a, i);
            }
            match c.last {
                Some(true) if here => hit.include = true,
                Some(false) if here => hit.exclude = true,
                _ => {}
            }
        }
        (state, hit)
    }
}
