//! File-local modules, with plain or dotted names (atto-spec
//! import-selectors-v1, sections 2 and 4).
//!
//! `define module foo.bar.baz as ... end` and `define module foo.bar.baz { ... }`
//! declare one flat logical name. It is not nested in `foo.bar`, and no prefix
//! has to exist. The result is a list of edits that turns every member into a
//! plain function, so the parser and everything after it see no modules.
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

const PREFIX: &str = "__atto_module_";
const MAX_COMPONENTS: usize = 8;
const MAX_MODULES: usize = 64;

/// The part of a token that this pass reads.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Piece<'a> {
    Word(&'a str),
    Punct(u8),
    /// A selector such as `::ref`, which makes the name before it a callable.
    #[allow(dead_code)]
    Selector,
    Other,
}
/// Replaces a range of tokens with one name, or removes it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Edit {
    pub(crate) tokens: Range<usize>,
    pub(crate) name: Option<String>,
}
struct Member {
    symbol: String,
    public: bool,
}
type Members<'a> = BTreeMap<&'a str, Member>;
type R<T> = Result<T, &'static str>;

struct Source<'s, 'a>(&'s [Piece<'a>]);
impl<'a> Source<'_, 'a> {
    fn word(&self, at: usize) -> Option<&'a str> {
        match self.0.get(at) {
            Some(Piece::Word(name)) => Some(name),
            _ => None,
        }
    }
    fn is(&self, at: usize, word: &str) -> bool {
        self.word(at) == Some(word)
    }
    fn punct(&self, at: usize, value: u8) -> bool {
        self.0.get(at) == Some(&Piece::Punct(value))
    }
    /// The index of the name, when a module header starts at `at`.
    fn header(&self, at: usize) -> Option<usize> {
        let module = at + 1 + usize::from(self.is(at + 1, "pub"));
        (self.is(at, "define") && self.is(module, "module")).then_some(module + 1)
    }
    fn components(&self, at: usize) -> usize {
        if self.word(at).is_none() {
            return 0;
        }
        let mut count = 1;
        while self.punct(at + 2 * count - 1, b'.') && self.word(at + 2 * count).is_some() {
            count += 1;
        }
        count
    }
    fn path(&self, at: usize, count: usize) -> String {
        (0..count).filter_map(|i| self.word(at + 2 * i)).collect::<Vec<_>>().join(".")
    }
    fn after_dot(&self, at: usize) -> bool {
        at > 0 && self.punct(at - 1, b'.')
    }
    fn called(&self, at: usize) -> bool {
        self.punct(at + 1, b'(') || self.0.get(at + 1) == Some(&Piece::Selector)
    }
    /// The index after the braced body of the function whose name is at `at`.
    fn body_end(&self, at: usize) -> Option<usize> {
        let open = (at..self.0.len()).find(|&i| self.punct(i, b'{') || self.punct(i, b'}'))?;
        let mut depth = 0usize;
        for i in open..self.0.len() {
            depth += usize::from(self.punct(i, b'{'));
            if self.punct(i, b'}') {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
        }
        None
    }
}

/// The keyword table of atto-spec chapter 16. None of them names a module.
const KEYWORDS: &str = "abstract actor arr as async await block break catch cb class conforms const continue \
    contract cpu def default defer define do done elif else elseif end eq extends false fi \
    finally fnc for from generator gpu if ifnot impl implements import interface is isoactor \
    let loop match matches module mut namespace nb neq new nlex null obj of over panic \
    private pub quantum raise readch recover return routine rt select self shared spawn \
    static struct super suspends switch then throw trait trap true try type typeof types \
    unless untrusted val void while writech yield";

pub(crate) fn flatten(pieces: &[Piece], reserved: impl Fn(&str) -> bool) -> R<Vec<Edit>> {
    let t = Source(pieces);
    if !(0..pieces.len()).any(|at| t.header(at).is_some()) {
        return Ok(vec![]);
    }
    if (0..pieces.len()).any(|at| t.word(at).is_some_and(|name| name.starts_with(PREFIX))) {
        return Err("E_RESERVED");
    }
    let mut edits = Vec::new();
    let mut modules: BTreeMap<String, Members> = BTreeMap::new();
    let mut owners: Vec<(Range<usize>, String)> = Vec::new();
    let (mut at, mut depth) = (0, 0usize);
    while at < pieces.len() {
        let Some(name_at) = t.header(at).filter(|_| depth == 0) else {
            depth += usize::from(t.punct(at, b'{'));
            depth = depth.saturating_sub(usize::from(t.punct(at, b'}')));
            at += 1;
            continue;
        };
        let count = t.components(name_at);
        let name = t.path(name_at, count);
        if count == 0 {
            return Err("E_SYNTAX");
        }
        if count > MAX_COMPONENTS || modules.len() == MAX_MODULES {
            return Err("E_SOURCE_LIMIT");
        }
        if name.split('.').any(|part| reserved(part) || KEYWORDS.split_whitespace().any(|word| word == part)) {
            return Err("E_RESERVED");
        }
        if modules.contains_key(&name) {
            return Err("E_DUPLICATE");
        }
        let open = name_at + 2 * count - 1;
        let braced = t.punct(open, b'{');
        if !braced && !t.is(open, "as") {
            return Err("E_SYNTAX");
        }
        edits.push(Edit { tokens: at..open + 1, name: None });
        at = open + 1;
        let mut members = Members::new();
        while !(if braced { t.punct(at, b'}') } else { t.is(at, "end") }) {
            let start = at;
            let public = t.is(at, "pub");
            if public {
                edits.push(Edit { tokens: at..at + 1, name: None });
                at += 1;
            }
            let member = t.word(at + 1).filter(|_| t.is(at, "fnc") && t.punct(at + 2, b'('));
            let (Some(member), Some(end)) = (member, t.body_end(at + 1)) else {
                return Err("E_SYNTAX");
            };
            let symbol = format!("{PREFIX}{}_{}", modules.len(), members.len());
            edits.push(Edit { tokens: at + 1..at + 2, name: Some(symbol.clone()) });
            if members.insert(member, Member { symbol, public }).is_some() {
                return Err("E_DUPLICATE");
            }
            owners.push((start..end, name.clone()));
            at = end;
        }
        edits.push(Edit { tokens: at..at + 1, name: None });
        at += 1;
        modules.insert(name, members);
    }
    let mut at = 0;
    while at < pieces.len() {
        let end = t.word(at + 1).filter(|_| t.is(at, "fnc")).and_then(|_| t.body_end(at + 1));
        let Some(end) = end else {
            at += 1;
            continue;
        };
        let owner = owners.iter().find(|(range, _)| range.contains(&at)).map(|(_, name)| name.as_str());
        resolve(&t, at + 2..end, owner, &modules, &mut edits)?;
        at = end;
    }
    edits.sort_by_key(|edit| edit.tokens.start);
    Ok(edits)
}

/// Rewrites the calls of one function: `module.member` and, inside a module,
/// the bare name of a sibling.
fn resolve(
    t: &Source, range: Range<usize>, owner: Option<&str>,
    modules: &BTreeMap<String, Members>, edits: &mut Vec<Edit>,
) -> R<()> {
    let (mut paths, mut bare, mut names) = (Vec::new(), Vec::new(), BTreeSet::new());
    let mut at = range.start;
    while at < range.end {
        let Some(name) = t.word(at).filter(|_| !t.after_dot(at)) else {
            at += 1;
            continue;
        };
        // The longest declared name that is followed by a member wins.
        let module = (1..=t.components(at).min(MAX_COMPONENTS)).rev()
            .filter(|count| t.punct(at + 2 * count - 1, b'.'))
            .find_map(|count| Some((count, modules.get_key_value(&t.path(at, count))?)));
        if let Some((count, (path, members))) = module {
            paths.push((name, at, count, path, members));
            at += 2 * count;
        } else if t.called(at) {
            bare.push((name, at));
        } else {
            names.insert(name);
        }
        at += 1;
    }
    for (root, at, count, path, members) in paths {
        // Neither reading of `foo.f()` may win silently.
        if names.contains(root) {
            return Err("E_MODULE_PATH_AMBIGUOUS");
        }
        let member = t.word(at + 2 * count).and_then(|name| members.get(name)).ok_or("E_UNBOUND")?;
        if !member.public && owner != Some(path) {
            return Err("E_PRIVATE");
        }
        edits.push(Edit { tokens: at..at + 2 * count + 1, name: Some(member.symbol.clone()) });
    }
    let siblings = owner.and_then(|name| modules.get(name));
    for (name, at) in bare.into_iter().filter(|(name, _)| !names.contains(name)) {
        if let Some(member) = siblings.and_then(|members| members.get(name)) {
            edits.push(Edit { tokens: at..at + 1, name: Some(member.symbol.clone()) });
        }
    }
    Ok(())
}
