//! A CSS selector subset for [`Filter`]: compound selectors of a tag name
//! (or `*`), `#id`, `.class` and `[attr]` / `[attr=value]`, joined by the
//! descendant (space) and child (`>`) combinators. No pseudo-classes, no
//! lists (`,`), no sibling combinators.
//!
//! Matching is streaming, over the HTML converter's element stack: each open
//! element keeps two bit sets over every compound of every selector
//! ([`Matcher::step`]): `M` — the selector's compounds up to this one match
//! with this one at the element — and `A` — `M` holds at the element or an
//! ancestor. A child's bits follow from its parent's alone, so a start tag
//! costs O(compounds) whatever the depth, and nothing is ever backtracked.

use std::collections::HashSet;
use std::fmt::{Display, Formatter, Result as FmtResult};

use html5ever::LocalName;
use html5ever::tokenizer::Tag;

/// Characters of one selector.
pub const MAX_LEN: usize = 200;
/// Compounds of one selector (`a > b c` has three).
pub const MAX_COMPOUNDS: usize = 16;
/// `#id`, `.class` and `[attr]` parts of one selector, all compounds together.
pub const MAX_PARTS: usize = 32;
/// Classes (named by the selectors) and attributes (named by the selectors)
/// of one element looked at; the rest never match.
const MAX_ELEMENT_FACTS: usize = 32;

/// What the HTML conversion keeps: with `include` selectors only the content
/// of a matching element (the outermost one), never the content of an element
/// matching `exclude` (it wins).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub include: Vec<Selector>,
    pub exclude: Vec<Selector>,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        self.include.is_empty() && self.exclude.is_empty()
    }
}

/// One parsed selector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selector {
    compounds: Vec<Compound>,
}

/// Why a selector was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectorError(&'static str);

impl Display for SelectorError {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        f.write_str(self.0)
    }
}

impl std::error::Error for SelectorError {}

/// How a compound relates to the one before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Comb {
    Descendant,
    Child,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Id(String),
    Class(String),
    Attr(LocalName, Option<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Compound {
    /// Ignored for the first compound.
    comb: Comb,
    /// `None`: any element (`*` or no tag name).
    tag: Option<LocalName>,
    parts: Vec<Part>,
}

/// A name character of tags, attributes, ids, classes and bare values.
fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_' || !c.is_ascii()
}

struct Parser<'s> {
    rest: &'s str,
    parts: usize,
}

impl<'s> Parser<'s> {
    fn eat(&mut self, c: char) -> bool {
        match self.rest.strip_prefix(c) {
            Some(r) => {
                self.rest = r;
                true
            }
            None => false,
        }
    }

    /// Skips whitespace; whether there was any.
    fn space(&mut self) -> bool {
        let trimmed = self.rest.trim_start();
        let any = trimmed.len() < self.rest.len();
        self.rest = trimmed;
        any
    }

    fn name(&mut self) -> Result<&'s str, SelectorError> {
        let end = self.rest.find(|c| !is_name(c)).unwrap_or(self.rest.len());
        let (name, rest) = self.rest.split_at(end);
        if name.is_empty() {
            return Err(SelectorError("a name is expected"));
        }
        self.rest = rest;
        Ok(name)
    }

    fn value(&mut self) -> Result<String, SelectorError> {
        for quote in ['"', '\''] {
            if self.eat(quote) {
                let unterminated = SelectorError("unterminated string");
                let end = self.rest.find(quote).ok_or(unterminated)?;
                let value = self.rest.get(..end).unwrap_or_default();
                if value.contains('\n') {
                    return Err(unterminated);
                }
                // The quote is one byte.
                self.rest = self.rest.get(end + 1..).unwrap_or_default();
                return Ok(value.to_string());
            }
        }
        Ok(self.name()?.to_string())
    }

    fn part(&mut self, part: Part) -> Result<Part, SelectorError> {
        self.parts += 1;
        if self.parts > MAX_PARTS {
            return Err(SelectorError("too many parts"));
        }
        Ok(part)
    }

    fn compound(&mut self, comb: Comb) -> Result<Compound, SelectorError> {
        let tag = if self.eat('*') {
            None
        } else if self.rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
            Some(LocalName::from(self.name()?.to_ascii_lowercase()))
        } else {
            None
        };
        let mut parts = Vec::new();
        loop {
            let part = if self.eat('#') {
                Part::Id(self.name()?.to_string())
            } else if self.eat('.') {
                Part::Class(self.name()?.to_string())
            } else if self.eat('[') {
                self.space();
                let name = LocalName::from(self.name()?.to_ascii_lowercase());
                self.space();
                let value = if self.eat('=') {
                    self.space();
                    let v = self.value()?;
                    self.space();
                    Some(v)
                } else {
                    None
                };
                if !self.eat(']') {
                    return Err(SelectorError("`]` is expected"));
                }
                Part::Attr(name, value)
            } else {
                break;
            };
            parts.push(self.part(part)?);
        }
        Ok(Compound { comb, tag, parts })
    }
}

impl Selector {
    /// Parses one selector (surrounding whitespace ignored).
    pub fn parse(text: &str) -> Result<Self, SelectorError> {
        if text.chars().count() > MAX_LEN {
            return Err(SelectorError("too long"));
        }
        let mut p = Parser {
            rest: text.trim(),
            parts: 0,
        };
        if p.rest.is_empty() {
            return Err(SelectorError("empty"));
        }
        let mut compounds = Vec::new();
        let mut comb = Comb::Descendant;
        loop {
            let universal = p.rest.starts_with('*');
            let c = p.compound(comb)?;
            if c.tag.is_none() && c.parts.is_empty() && !universal {
                return Err(SelectorError(if p.rest.is_empty() {
                    "a selector is expected after `>`"
                } else {
                    "unsupported character"
                }));
            }
            compounds.push(c);
            if compounds.len() > MAX_COMPOUNDS {
                return Err(SelectorError("too many compounds"));
            }
            let spaced = p.space();
            if p.rest.is_empty() {
                break;
            }
            comb = if p.eat('>') {
                p.space();
                Comb::Child
            } else if spaced {
                Comb::Descendant
            } else {
                return Err(SelectorError("unsupported character"));
            };
        }
        Ok(Selector { compounds })
    }
}

/// The facts of one start tag a selector may test: its name, id, the
/// classes and attributes the selectors name (at most
/// [`MAX_ELEMENT_FACTS`] of each).
struct Facts<'t> {
    name: &'t LocalName,
    id: Option<&'t str>,
    classes: Vec<&'t str>,
    attrs: Vec<(&'t LocalName, &'t str)>,
}

impl Compound {
    fn matches(&self, f: &Facts) -> bool {
        if self.tag.as_ref().is_some_and(|t| t != f.name) {
            return false;
        }
        self.parts.iter().all(|p| match p {
            Part::Id(id) => f.id == Some(id.as_str()),
            Part::Class(c) => f.classes.contains(&c.as_str()),
            Part::Attr(name, value) => f
                .attrs
                .iter()
                .find(|(n, _)| *n == name)
                .is_some_and(|(_, v)| value.as_ref().is_none_or(|want| want == v)),
        })
    }
}

/// Whether include / exclude selectors match an element.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hit {
    pub include: bool,
    pub exclude: bool,
}

/// The matching state of a [`Filter`] (see the module doc).
pub struct Matcher<'f> {
    filter: &'f Filter,
    /// Words of one bit set (`M` and `A` are stored back to back).
    words: usize,
    /// The state above the outermost element.
    root: Vec<u64>,
    attrs: HashSet<&'f LocalName>,
    classes: HashSet<&'f str>,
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
        let all = || filter.include.iter().chain(&filter.exclude);
        let total: usize = all().map(|s| s.compounds.len()).sum();
        let words = total.div_ceil(64);
        let mut attrs = HashSet::new();
        let mut classes = HashSet::new();
        for part in all().flat_map(|s| &s.compounds).flat_map(|c| &c.parts) {
            match part {
                Part::Class(c) => {
                    classes.insert(c.as_str());
                }
                Part::Attr(name, _) => {
                    attrs.insert(name);
                }
                Part::Id(_) => {}
            }
        }
        Some(Self {
            filter,
            words,
            root: vec![0; 2 * words],
            attrs,
            classes,
        })
    }

    fn facts<'t>(&self, tag: &'t Tag) -> Facts<'t> {
        let mut f = Facts {
            name: &tag.name,
            id: None,
            classes: Vec::new(),
            attrs: Vec::new(),
        };
        for a in &tag.attrs {
            let name = &a.name.local;
            if *name == html5ever::local_name!("id") {
                f.id = Some(&a.value);
            } else if *name == html5ever::local_name!("class") && !self.classes.is_empty() {
                let named = a.value.split_ascii_whitespace();
                f.classes = named
                    .filter(|c| self.classes.contains(c))
                    .take(MAX_ELEMENT_FACTS)
                    .collect();
            }
            if f.attrs.len() < MAX_ELEMENT_FACTS && self.attrs.contains(name) {
                f.attrs.push((name, &a.value));
            }
        }
        f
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
        let mut i = 0;
        let groups = [(&self.filter.include, true), (&self.filter.exclude, false)];
        for (selectors, include) in groups {
            for s in selectors {
                let mut last = false;
                for (n, c) in s.compounds.iter().enumerate() {
                    let ready = n == 0
                        || match c.comb {
                            Comb::Child => bit(pm, i - 1),
                            Comb::Descendant => bit(pa, i - 1),
                        };
                    last = ready && c.matches(&facts);
                    let (m, a) = state.split_at_mut(self.words);
                    if last {
                        set_bit(m, i);
                    }
                    if last || bit(pa, i) {
                        set_bit(a, i);
                    }
                    i += 1;
                }
                if last {
                    if include {
                        hit.include = true;
                    } else {
                        hit.exclude = true;
                    }
                }
            }
        }
        (state, hit)
    }
}
