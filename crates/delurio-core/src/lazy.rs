//! The walk `check` and the page make (SPEC.md §2, A starting value read only where it is needed). A flow's variables
//! with `initial: any` start from every value: the walk of every start (`explore`) walks every combination of them,
//! which is millions of starts for a flow with two dozen of them. This walk starts once, with each such variable's value
//! not read yet, and branches into its values where a guard first reads it: a value nothing read yet changes no step,
//! so the situations that differ only in it are walked as one. One pair of the walk stands for every situation that
//! gives each variable not read yet any of its values.
//!
//! Each finding is the one the walk of every start gives, the way to it and its starting situation included. That
//! walk reaches the situations breadth first, from the starts in their order (the first variable slowest), and so the
//! first situation of a finding is the one with the fewest steps, then the first start, then the first steps (each
//! step by its place among the steps of the situation it leaves). This walk keeps that order:
//! - its pairs are walked a level (a number of steps) at a time, and in a level in the order of the starting values
//!   they read (a value not read counts as the first) and then of their steps; a pair that branches is walked again
//!   as one pair for each value, each in its place in that order;
//! - a pair reached again is walked once, by the first way in that order, as the walk of every start keeps the first;
//! - a search for the first situation of a finding (`Lazy::first`) reads each pair of a level, gives the variables not
//!   read yet that the finding reads each of their values, the first first, and keeps the least of the level by its
//!   starting values, then its steps; the first level that has one has the first situation.
//!
//! A flow whose pairs' keys may hold two values alike (`Keyer`), or that starts from no situation, is walked as before,
//! every start apart (`Lazy::every`), and so is one whose walk fails, so that the failure says what it said.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};

use crate::error::{ErrorPlace, Result};
use crate::js::{self, Value};
use crate::model::{
    AssertionResult, Ctx, Exploration, FinalPath, Layout, Model, NONE, PathResult, Violation, explore_folded,
    initial_name, mix, model_error, parse_source,
};
use crate::story::PathStep;

#[derive(Default)]
struct MixHasher(u64);

impl Hasher for MixHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut b = [0u8; 8];
            b[..chunk.len()].copy_from_slice(chunk);
            self.0 = mix(self.0 ^ u64::from_le_bytes(b));
        }
    }
    fn write_u64(&mut self, x: u64) {
        self.0 = mix(self.0 ^ x);
    }
    fn write_usize(&mut self, x: usize) {
        self.write_u64(x as u64);
    }
}

type Mix = BuildHasherDefault<MixHasher>;

/// the walk's pairs: the walk of `explore`, or the lazy one
pub struct Lazy {
    /// the pairs, in the order a walk of every situation reaches the first situation each stands for: a level at a
    /// time; the counts (`at_state`, `branch_counts`, `starts`, `taken`) are of the pairs
    pub ex: Exploration,
    lazy: Option<Box<Lazily>>,
    /// each state's pairs, by the state's place among the model's state names
    by_state: Vec<Vec<u32>>,
}

/// what a lazy walk holds besides its pairs
struct Lazily {
    /// for each variable, the code of its starting value not read yet; None for one that starts known
    unknown: Vec<Option<u16>>,
    /// for each variable, the codes of its starting values, in their order
    choices: Vec<Vec<u16>>,
    /// for each pair, its starting values read so far (`pinned`)
    pins: Vec<u32>,
    /// for each variable, the place among its starting values of the one read; 0 for one not read, which stands
    /// first. Each list once.
    pinned: Vec<Rc<[u16]>>,
    /// for each pair, the place of its steps among those of its level: pairs that differ only in the values read on
    /// the way share one
    sigma: Vec<u32>,
    /// the first pair of each level, and the number of pairs
    levels: Vec<usize>,
}

/// A situation a search found (`Lazy::first`): the pair that stands for it, its context, the context it starts from,
/// and what the search found there.
#[derive(Debug, Clone)]
pub struct Found<R> {
    pub pair: usize,
    pub ctx: Ctx,
    pub start: Ctx,
    pub value: R,
}

/// where a situation stands in the order a walk of every situation reaches them: its pair's place, for a walk of every
/// start; else its level, its starting values (their places among each variable's values) and its steps' place
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Order {
    At(usize),
    Lazily(usize, Vec<u16>, u32),
}

impl Lazy {
    /// the walk of every start, as `explore` walks it
    pub fn every(m: &Model, fold: &[usize]) -> Result<Lazy> {
        let ex = explore_folded(m, None, None, fold)?;
        Ok(Lazy::of(m, ex, None))
    }

    /// The walk `check` makes: lazy where it can be, else that of every start; a lazy walk that fails is walked again
    /// with every start, so that its failure is worded and placed as that walk's.
    pub fn walk(m: &Model, fold: &[usize]) -> Result<Lazy> {
        Lazy::walk_live(m, fold, &[])
    }

    /// `walk`, going on from the first alone of the situations of a state that differ only in variables nothing reads
    /// there or later: `unread` gives each state's, by its place (`crate::live::unread`). For what reads the walk as
    /// those reads were collected, `check`; its counts are of the situations it goes on from.
    pub fn walk_live(m: &Model, fold: &[usize], unread: &[Vec<usize>]) -> Result<Lazy> {
        match lazy_walk(m, fold, unread) {
            Some(Ok(lazy)) => Ok(lazy),
            _ => Lazy::every(m, fold),
        }
    }

    fn of(m: &Model, ex: Exploration, lazy: Option<Box<Lazily>>) -> Lazy {
        let mut by_state: Vec<Vec<u32>> = vec![Vec::new(); m.state_names.len()];
        for i in 0..ex.len() {
            if let Some(v) = by_state.get_mut(ex.state_at(i) as usize) {
                v.push(i as u32);
            }
        }
        Lazy { ex, lazy, by_state }
    }

    /// whether the walk is lazy: a pair stands for many situations
    pub fn is_lazy(&self) -> bool {
        self.lazy.is_some()
    }

    /// the pairs of the walk
    pub fn len(&self) -> usize {
        self.ex.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ex.is_empty()
    }

    /// every pair, in order
    pub fn all(&self) -> Vec<u32> {
        (0..self.ex.len() as u32).collect()
    }

    /// the pairs in a state, by its place among the model's state names, in order
    pub fn in_state(&self, at: u32) -> &[u32] {
        self.by_state.get(at as usize).map_or(&[], Vec::as_slice)
    }

    /// whether a situation the walk reached is in the state
    pub fn reached(&self, state: &str) -> bool {
        self.ex.at_state.contains_key(state)
    }

    /// the level of a pair: the steps from its start
    fn level(l: &Lazily, p: usize) -> usize {
        l.levels.partition_point(|&s| s <= p).saturating_sub(1)
    }

    /// the order of the least situation a pair stands for: its starting values read, then its steps
    fn least(l: &Lazily, p: usize) -> (usize, &[u16], u32) {
        (Lazy::level(l, p), &l.pinned[l.pins[p] as usize], l.sigma[p])
    }

    /// The first situation, in the order a walk of every situation reaches them, among those the pairs `pairs` (in the
    /// walk's order) stand for, at which `f` gives something; `f` is given the state and the context, in which a value
    /// not read yet reads as nothing and is then given each of its values. What `f` gives where it read such a value is
    /// not kept: it is asked again with the value.
    pub fn first<R>(
        &self,
        m: &Model,
        pairs: &[u32],
        f: &mut dyn FnMut(&str, &[u16]) -> Option<R>,
    ) -> Option<(Order, Found<R>)> {
        let Some(l) = &self.lazy else {
            let mut ctx = Vec::new();
            for &p in pairs {
                let p = p as usize;
                self.ex.ctx_into(p, &mut ctx);
                if let Some(value) = f(self.ex.state(p), &ctx) {
                    let start = self.ex.ctx(self.root(p));
                    return Some((Order::At(p), Found { pair: p, ctx: ctx.into(), start, value }));
                }
            }
            return None;
        };
        let mut best: Best<R> = None;
        let (mut ctx, mut t) = (Vec::new(), Vec::new());
        for &p in pairs {
            let p = p as usize;
            let (level, pins, sigma) = Lazy::least(l, p);
            if let Some((bl, bt, bs, ..)) = &best {
                // the pairs of a level come in the order of their least situations
                if level > *bl || (pins, sigma) >= (bt.as_slice(), *bs) {
                    break;
                }
            }
            self.ex.ctx_into(p, &mut ctx);
            t.clear();
            t.extend_from_slice(pins);
            let bound = best.as_ref().map(|(_, bt, bs, ..)| (bt.clone(), *bs));
            let mut here: Option<(Vec<u16>, Vec<u16>, R)> = None;
            self.dfs(m, l, self.ex.state(p), &mut ctx, &mut t, sigma, bound.as_ref(), &mut here, f);
            if let Some((t, ctx, value)) = here {
                best = Some((level, t, sigma, p, ctx, value));
            }
        }
        let (level, t, sigma, p, ctx, value) = best?;
        let ctx = self.concrete(l, &ctx, &t);
        let start = self.concrete(l, &self.ex.ctx(self.root(p)), &t);
        Some((Order::Lazily(level, t, sigma), Found { pair: p, ctx, start, value }))
    }

    // the least completion of `t` at which f gives something, below `bound` and `here` (of the same steps as this pair)
    #[allow(clippy::too_many_arguments)]
    fn dfs<R>(
        &self,
        m: &Model,
        l: &Lazily,
        state: &str,
        ctx: &mut Vec<u16>,
        t: &mut Vec<u16>,
        sigma: u32,
        bound: Option<&(Vec<u16>, u32)>,
        here: &mut Option<(Vec<u16>, Vec<u16>, R)>,
        f: &mut dyn FnMut(&str, &[u16]) -> Option<R>,
    ) {
        let below = |t: &[u16], here: &Option<(Vec<u16>, Vec<u16>, R)>| {
            here.as_ref().is_none_or(|(h, ..)| t < h.as_slice())
                && bound.is_none_or(|(bt, bs)| (t, sigma) < (bt.as_slice(), *bs))
        };
        m.clear_touched();
        let found = f(state, ctx);
        let read = m.take_touched();
        let Some(x) = read.into_iter().filter(|&i| l.unknown.get(i).copied().flatten() == ctx.get(i).copied()).min()
        else {
            if let Some(value) = found
                && below(t, here)
            {
                *here = Some((t.clone(), ctx.clone(), value));
            }
            return;
        };
        let unknown = ctx[x];
        for (k, &code) in l.choices[x].iter().enumerate() {
            t[x] = k as u16;
            ctx[x] = code;
            // no completion of these values is less than they are with the others' first
            if !below(t, here) {
                break;
            }
            self.dfs(m, l, state, ctx, t, sigma, bound, here, f);
        }
        t[x] = 0;
        ctx[x] = unknown;
    }

    /// Every situation a pair stands for, as far as `f` reads it: `f` is asked of the pair's context, and where it read
    /// a value not read yet, again with each of that value's values; `each` is given each answer that read none, with
    /// the starting values it stands for (a value not read as the first) and the context. `each` returns whether to go
    /// on.
    pub fn each<R>(
        &self,
        m: &Model,
        p: usize,
        ctx: &[u16],
        f: &mut dyn FnMut(&str, &[u16]) -> R,
        each: &mut dyn FnMut(Order, &[u16], R) -> bool,
    ) {
        let state = self.ex.state(p);
        let Some(l) = &self.lazy else {
            let r = f(state, ctx);
            each(Order::At(p), ctx, r);
            return;
        };
        let (level, pins, sigma) = Lazy::least(l, p);
        let mut ctx = ctx.to_vec();
        let mut t = pins.to_vec();
        let mut go = true;
        self.leaves(
            m,
            l,
            state,
            &mut ctx,
            &mut t,
            &mut |t, ctx, r| {
                go = each(Order::Lazily(level, t.to_vec(), sigma), ctx, r);
                go
            },
            f,
        );
    }

    // every answer of f that read no value not read yet, in the order of the starting values
    #[allow(clippy::too_many_arguments)]
    fn leaves<R>(
        &self,
        m: &Model,
        l: &Lazily,
        state: &str,
        ctx: &mut Vec<u16>,
        t: &mut Vec<u16>,
        each: &mut Leaf<'_, R>,
        f: &mut dyn FnMut(&str, &[u16]) -> R,
    ) -> bool {
        m.clear_touched();
        let r = f(state, ctx);
        let read = m.take_touched();
        let Some(x) = read.into_iter().filter(|&i| l.unknown.get(i).copied().flatten() == ctx.get(i).copied()).min()
        else {
            return each(t, ctx, r);
        };
        let unknown = ctx[x];
        let mut go = true;
        for (k, &code) in l.choices[x].iter().enumerate() {
            t[x] = k as u16;
            ctx[x] = code;
            if !self.leaves(m, l, state, ctx, t, each, f) {
                go = false;
                break;
            }
        }
        t[x] = 0;
        ctx[x] = unknown;
        go
    }

    /// a context of the walk with each value not read yet given: the one of `t`
    fn concrete(&self, l: &Lazily, ctx: &[u16], t: &[u16]) -> Ctx {
        ctx.iter()
            .enumerate()
            .map(|(i, &c)| match l.unknown.get(i).copied().flatten() {
                Some(u) if u == c => l.choices[i][t.get(i).copied().unwrap_or(0) as usize],
                _ => c,
            })
            .collect()
    }

    /// a context of a pair, read as the situation of the starting values `start` gives (a context a search found
    /// starts from): each value not read yet given its value there
    pub fn ctx_from(&self, p: usize, start: &[u16]) -> Ctx {
        let ctx = self.ex.ctx(p);
        let Some(l) = &self.lazy else { return ctx };
        ctx.iter()
            .enumerate()
            .map(|(i, &c)| match l.unknown.get(i).copied().flatten() {
                Some(u) if u == c => start.get(i).copied().unwrap_or(c),
                _ => c,
            })
            .collect()
    }

    /// the start a pair was reached from
    pub fn root(&self, p: usize) -> usize {
        let mut c = p;
        while let Some(parent) = self.ex.parent(c) {
            c = parent;
        }
        c
    }

    /// the way to a situation a search found, as `path_to` gives it: the events from its start, and the starting
    /// situation
    pub fn path<R>(&self, m: &Model, found: &Found<R>) -> PathResult {
        let mut events = Vec::new();
        let mut c = found.pair;
        while let Some(p) = self.ex.parent(c) {
            if let Some(e) = self.ex.event(c) {
                events.push(e.to_string());
            }
            c = p;
        }
        events.reverse();
        PathResult { events, start: m.scenario(&found.start) }
    }
}

/// what is set aside to be walked: a pair, the start values it read, and the way it was reached
struct Entry {
    at: u32,
    ctx: Box<[u16]>,
    pins: u32,
    parent: u32,
    way: u32,
    /// the place of its step among those of its parent
    j: u32,
    level: u32,
    alive: bool,
}

/// a pair of the level being walked that a branch set aside, by its order: its starting values, its steps', its place
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Queued {
    pins: Rc<[u16]>,
    sigma: u32,
    j: u32,
    id: u32,
}

const DONE: u32 = u32::MAX;

/// the pairs seen: a key's pair set aside (its level's parity and its place there), or DONE once walked
enum Seen {
    One(HashMap<u64, u32, Mix>),
    Many(HashMap<Box<[u64]>, u32, Mix>),
}

impl Seen {
    fn get(&self, key: &[u64]) -> Option<u32> {
        match self {
            Seen::One(m) => m.get(&key[0]).copied(),
            Seen::Many(m) => m.get(key).copied(),
        }
    }
    fn set(&mut self, key: &[u64], v: u32) {
        match self {
            Seen::One(m) => {
                m.insert(key[0], v);
            }
            Seen::Many(m) => {
                if let Some(slot) = m.get_mut(key) {
                    *slot = v;
                } else {
                    m.insert(key.into(), v);
                }
            }
        }
    }
}

/// the lazy walk; None where it cannot be made (the walk of every start is made instead)
fn lazy_walk(m: &Model, fold: &[usize], unread: &[Vec<usize>]) -> Option<Result<Lazy>> {
    let (choices, total) = m.initial_choices();
    if total == 0 || m.ambiguous_keys() {
        return None;
    }
    let n = m.vars.len();
    let fold: Vec<usize> = fold.iter().copied().filter(|&i| i < n).collect();
    // for each state, what tells no two of its pairs apart: what every state folds, and what nothing reads from there on
    let apart: Vec<Vec<usize>> = (0..m.state_names.len())
        .map(|at| {
            let mut out = fold.clone();
            out.extend(unread.get(at).into_iter().flatten().copied().filter(|i| *i < n && !fold.contains(i)));
            out
        })
        .collect();
    let mut unknown: Vec<Option<u16>> = vec![None; n];
    for i in 0..n {
        if m.initial_codes[i].is_none() && choices[i].len() > 1 && !fold.contains(&i) {
            unknown[i] = Some(m.unknown_code(i)?);
        }
    }
    if unknown.iter().all(Option::is_none) || (0..n).any(|i| m.alike_codes(i)) {
        return None;
    }
    Some(Walker::new(m, apart, unknown, choices).run())
}

struct Walker<'a> {
    m: &'a Model,
    /// for each state, by its place, the variables that tell no two of its pairs apart
    fold: Vec<Vec<usize>>,
    unknown: Vec<Option<u16>>,
    choices: Vec<Vec<u16>>,
    layout: Rc<Layout>,
    seen: Seen,
    /// the pairs set aside, by their level's parity
    arenas: [Vec<Entry>; 2],
    pinned: Vec<Rc<[u16]>>,
    pinned_at: HashMap<Rc<[u16]>, u32>,
    /// the level being walked
    level: u32,
    /// the pairs of the next level, in their order
    next: Vec<u32>,
    /// the pairs of this level a branch set aside
    heap: BinaryHeap<Reverse<Queued>>,
    // the pairs walked
    packed: Vec<u64>,
    parents: Vec<u32>,
    ways: Vec<u32>,
    pins: Vec<u32>,
    js: Vec<u32>,
    sigma: Vec<u32>,
    levels: Vec<usize>,
    key: Vec<u64>,
    back: Vec<u16>,
}

impl<'a> Walker<'a> {
    fn new(m: &'a Model, fold: Vec<Vec<usize>>, unknown: Vec<Option<u16>>, choices: Vec<Vec<u16>>) -> Walker<'a> {
        let counts: Vec<usize> = (0..m.vars.len())
            .map(|i| m.code_count(i).max(choices[i].iter().map(|&c| usize::from(c) + 1).max().unwrap_or(0)))
            .collect();
        let layout = Rc::new(Layout::new(m.state_names.clone(), m.way_events.clone(), &counts));
        let seen = if layout.words == 1 { Seen::One(HashMap::default()) } else { Seen::Many(HashMap::default()) };
        Walker {
            m,
            fold,
            unknown,
            choices,
            layout,
            seen,
            arenas: [Vec::new(), Vec::new()],
            pinned: Vec::new(),
            pinned_at: HashMap::new(),
            level: 0,
            next: Vec::new(),
            heap: BinaryHeap::new(),
            packed: Vec::new(),
            parents: Vec::new(),
            ways: Vec::new(),
            pins: Vec::new(),
            js: Vec::new(),
            sigma: Vec::new(),
            levels: Vec::new(),
            key: Vec::new(),
            back: Vec::new(),
        }
    }

    fn pin(&mut self, values: Rc<[u16]>) -> u32 {
        if let Some(&id) = self.pinned_at.get(&values) {
            return id;
        }
        let id = self.pinned.len() as u32;
        self.pinned.push(values.clone());
        self.pinned_at.insert(values, id);
        id
    }

    fn make_key(&mut self, at: u32, ctx: &[u16]) {
        self.key.clear();
        let fold = self.fold.get(at as usize).map_or(&[][..], Vec::as_slice);
        if fold.is_empty() {
            self.layout.pack(at, ctx, &mut self.key);
            return;
        }
        self.back.clear();
        self.back.extend_from_slice(ctx);
        for &i in fold {
            self.back[i] = 0;
        }
        self.layout.pack(at, &self.back, &mut self.key);
    }

    /// the order of a pair set aside in the level being walked, whose parent's level is ordered
    fn order(&self, e: &Entry) -> (Rc<[u16]>, u32, u32) {
        let sigma = if e.parent == NONE { 0 } else { self.sigma[e.parent as usize] };
        (self.pinned[e.pins as usize].clone(), sigma, e.j)
    }

    /// sets a pair aside, unless it is seen; one of the level being walked takes the place of the same pair set aside
    /// in the next level, or later in this one
    fn put(&mut self, e: Entry) {
        self.make_key(e.at, &e.ctx);
        let key = std::mem::take(&mut self.key);
        let here = e.level == self.level;
        match self.seen.get(&key) {
            None => {}
            Some(DONE) => {
                self.key = key;
                return;
            }
            Some(slot) => {
                let (parity, id) = ((slot >> 31) as usize, (slot & 0x7fff_ffff) as usize);
                let old = &self.arenas[parity][id];
                let replace = here
                    && (old.level > e.level
                        || (old.level == e.level && {
                            let (a, b) = (self.order(&e), self.order(old));
                            (&*a.0, a.1, a.2) < (&*b.0, b.1, b.2)
                        }));
                if !replace {
                    self.key = key;
                    return;
                }
                self.arenas[parity][id].alive = false;
            }
        }
        let parity = (e.level & 1) as usize;
        let id = self.arenas[parity].len() as u32;
        let queued = here.then(|| {
            let (pins, sigma, j) = self.order(&e);
            Queued { pins, sigma, j, id }
        });
        self.arenas[parity].push(e);
        self.seen.set(&key, ((parity as u32) << 31) | id);
        match queued {
            Some(q) => self.heap.push(Reverse(q)),
            None => self.next.push(id),
        }
        self.key = key;
    }

    fn run(mut self) -> Result<Lazy> {
        let m = self.m;
        let n = m.vars.len();
        let start: Box<[u16]> = (0..n)
            .map(|i| match self.unknown[i] {
                Some(u) => u,
                None => self.choices[i].first().copied().unwrap_or(0),
            })
            .collect();
        let none = self.pin(Rc::from(vec![0u16; n]));
        let initial_at = m.state_index(&initial_name(m.flow()));
        self.put(Entry {
            at: initial_at,
            ctx: start,
            pins: none,
            parent: NONE,
            way: NONE,
            j: 0,
            level: 0,
            alive: true,
        });
        // the start was set aside in the heap, as one of the level being walked
        let mut list: Vec<u32> = Vec::new();
        let mut taken = IndexSet::new();
        let mut taken_seen = vec![false; m.way_names.len()];
        let mut at_state: IndexMap<Rc<str>, usize> = IndexMap::new();
        let mut branch_counts: IndexMap<Rc<str>, Vec<usize>> = IndexMap::new();
        let mut scratch = (Vec::new(), Vec::new());
        let mut steps: Vec<(u32, u32, Box<[u16]>, usize)> = Vec::new();
        loop {
            let first = self.parents.len();
            let mut at_list = 0;
            loop {
                let parity = (self.level & 1) as usize;
                while at_list < list.len() && !self.arenas[parity][list[at_list] as usize].alive {
                    at_list += 1;
                }
                while let Some(Reverse(q)) = self.heap.peek() {
                    if self.arenas[parity][q.id as usize].alive {
                        break;
                    }
                    self.heap.pop();
                }
                let from_list = match (at_list < list.len(), self.heap.peek()) {
                    (false, None) => break,
                    (true, None) => true,
                    (false, Some(_)) => false,
                    (true, Some(Reverse(q))) => {
                        let (pins, sigma, j) = self.order(&self.arenas[parity][list[at_list] as usize]);
                        (&*pins, sigma, j) < (&*q.pins, q.sigma, q.j)
                    }
                };
                let id = if from_list {
                    at_list += 1;
                    list[at_list - 1]
                } else {
                    self.heap.pop().map(|Reverse(q)| q.id).unwrap_or(0)
                };
                let e = &mut self.arenas[parity][id as usize];
                e.alive = false;
                let (at, ctx, pins, parent, way, j, level) =
                    (e.at, std::mem::take(&mut e.ctx), e.pins, e.parent, e.way, e.j, e.level);
                self.make_key(at, &ctx);
                let key = std::mem::take(&mut self.key);
                self.seen.set(&key, DONE);
                self.key = key;
                let state = self.layout.names.get(at as usize).cloned().unwrap_or_else(|| Rc::from(""));
                steps.clear();
                m.clear_touched();
                let stepped = m.each_step(at, &state, &ctx, &mut scratch, &mut |a, c| {
                    steps.push((a.id as u32, a.target_at, c.into(), a.alt));
                });
                let read = m.take_touched();
                if let Some(x) = read.into_iter().find(|&i| self.unknown[i].is_some_and(|u| ctx.get(i) == Some(&u))) {
                    // a guard read a starting value: the pair is walked once for each of its values, in their order
                    debug_assert!(!self.fold[at as usize].contains(&x), "{state} reads a variable said to be unread");
                    for k in 0..self.choices[x].len() {
                        let mut c = ctx.clone();
                        c[x] = self.choices[x][k];
                        let mut values = self.pinned[pins as usize].to_vec();
                        values[x] = k as u16;
                        let pins = self.pin(Rc::from(values));
                        self.put(Entry { at, ctx: c, pins, parent, way, j, level, alive: true });
                    }
                    continue;
                }
                stepped?;
                let index = self.parents.len() as u32;
                self.layout.pack(at, &ctx, &mut self.packed);
                self.parents.push(parent);
                self.ways.push(way);
                self.pins.push(pins);
                self.js.push(j);
                *at_state.entry(state.clone()).or_insert(0) += 1;
                if let (Some((_, _, _, alt)), Some(rules)) = (steps.first(), m.always_rules(at)) {
                    let counts = branch_counts.entry(state.clone()).or_insert_with(|| vec![0; rules]);
                    if let Some(c) = counts.get_mut(*alt) {
                        *c += 1;
                    }
                }
                for (k, (way, target, c, _)) in std::mem::take(&mut steps).into_iter().enumerate() {
                    if !taken_seen[way as usize] {
                        taken_seen[way as usize] = true;
                        taken.insert(m.way_names[way as usize].clone());
                    }
                    self.put(Entry {
                        at: target,
                        ctx: c,
                        pins,
                        parent: index,
                        way,
                        j: k as u32,
                        level: self.level + 1,
                        alive: true,
                    });
                }
            }
            let last = self.parents.len();
            if last > first {
                self.levels.push(first);
                // the order of the level's steps: by their parent's, then by their place among its steps
                let mut order: Vec<usize> = (first..last).collect();
                let of = |i: usize, sigma: &[u32], parents: &[u32], js: &[u32]| {
                    let p = parents[i];
                    (if p == NONE { 0 } else { sigma[p as usize] }, js[i])
                };
                order.sort_by_key(|&i| of(i, &self.sigma, &self.parents, &self.js));
                self.sigma.resize(last, 0);
                let mut rank = 0u32;
                for (k, &i) in order.iter().enumerate() {
                    if k > 0
                        && of(i, &self.sigma, &self.parents, &self.js)
                            != of(order[k - 1], &self.sigma, &self.parents, &self.js)
                    {
                        rank += 1;
                    }
                    self.sigma[i] = rank;
                }
            }
            let parity = (self.level & 1) as usize;
            self.arenas[parity].clear();
            if self.next.is_empty() {
                break;
            }
            list = std::mem::take(&mut self.next);
            self.level += 1;
        }
        let starts = self.levels.get(1).copied().unwrap_or(self.parents.len());
        self.levels.push(self.parents.len());
        let ex = Exploration {
            layout: self.layout.clone(),
            packed: self.packed,
            parents: self.parents,
            ways: self.ways,
            starts,
            taken,
            at_state,
            branch_counts,
        };
        let lazily = Lazily {
            unknown: self.unknown,
            choices: self.choices,
            pins: self.pins,
            pinned: self.pinned,
            sigma: self.sigma,
            levels: self.levels,
        };
        Ok(Lazy::of(m, ex, Some(Box::new(lazily))))
    }
}

/// A search for the first situation at which an expression holds: the first at which it holds or throws, as
/// `first_hit` reads the pairs of a walk of every start. An expression that cannot throw is not read in a state where
/// the state alone decides it.
pub(crate) fn first_holding(m: &Model, lz: &Lazy, src: &str) -> Result<Option<Found<()>>> {
    if lz.is_empty() {
        return Ok(None);
    }
    let test = m.tester(src)?;
    // a pair of a state that alone says it does not hold is not read
    let mut pairs = lz.all();
    if m.pure(src) {
        let ruled_out: Vec<bool> =
            lz.ex.state_places().map(|s| matches!(m.in_state(src, s), Ok(Some(v)) if !v.truthy())).collect();
        pairs.retain(|&p| ruled_out.get(lz.ex.state_at(p as usize) as usize) != Some(&true));
    }
    let found = lz.first(m, &pairs, &mut |state, ctx| match test(state, ctx) {
        Ok(true) => Some(Ok(())),
        Ok(false) => None,
        Err(e) => Some(Err(e)),
    });
    match found {
        None => Ok(None),
        Some((_, f)) => match f.value {
            Ok(()) => Ok(Some(Found { pair: f.pair, ctx: f.ctx, start: f.start, value: () })),
            Err(e) => Err(e),
        },
    }
}

/// `check_assertions` over the walk `check` makes: each assertion's first situation, the way to it and its start,
/// as over every situation
pub fn check_assertions(m: &Model, lz: &Lazy) -> Result<Vec<AssertionResult>> {
    if !lz.is_lazy() {
        return crate::model::check_assertions(m, &lz.ex);
    }
    let mut out = Vec::new();
    for (i, a) in m.flow().assertions().into_iter().enumerate() {
        let place = || ErrorPlace {
            file: "flow.yaml".into(),
            path: Some(vec!["assertions".into(), i.to_string(), "never".into()]),
            line: None,
            column: None,
        };
        let never = a.get("never");
        let hit = match never {
            Some(Value::String(src)) => first_holding(m, lz, src),
            // an expression that is no string is read at the first pair, as the TS model read it
            _ if lz.is_empty() => Ok(None),
            other => Err(model_error(parse_source(other).err().unwrap_or_default(), None)),
        };
        let hit = hit.map_err(|err| err.placed(place()))?;
        let id = a.get("id").map_or_else(|| "undefined".to_string(), js::to_js_string);
        let never = never.map_or_else(|| "undefined".to_string(), js::to_js_string);
        let say = crate::graph::given(a, "say").map(js::to_js_string);
        let violation = hit.map(|h| {
            let p = lz.path(m, &h);
            Violation { events: p.events, start: p.start, state: lz.ex.state(h.pair).to_string() }
        });
        out.push(AssertionResult { id, never, say, violation });
    }
    Ok(out)
}

/// an exit the walk reaches: the way to its first situation, and that situation's start
#[derive(Debug, Clone)]
pub struct Exit {
    pub path: FinalPath,
    pub found: Found<()>,
}

/// `final_paths` over the walk `check` makes: the first situation of each exit, in the order of the flow's states
pub fn final_paths(m: &Model, lz: &Lazy) -> Vec<Exit> {
    if !lz.is_lazy() {
        return crate::model::final_paths(m, &lz.ex)
            .into_iter()
            .map(|path| {
                let found = Found {
                    pair: path.index,
                    ctx: lz.ex.ctx(path.index),
                    start: lz.ex.ctx(lz.root(path.index)),
                    value: (),
                };
                Exit { path, found }
            })
            .collect();
    }
    let mut out = Vec::new();
    for (k, (name, st)) in m.flow().states().enumerate() {
        if !st.is_final() {
            continue;
        }
        if let Some((_, found)) = lz.first(m, lz.in_state(k as u32), &mut |_, _| Some(())) {
            let p = lz.path(m, &found);
            let path = FinalPath { state: name.to_string(), index: found.pair, events: p.events, start: p.start };
            out.push(Exit { path, found });
        }
    }
    out
}

/// `steps_to` of a situation a search found: the steps from its start, each with its context as that situation's start
/// gives it
pub fn steps_to<R>(m: &Model, lz: &Lazy, found: &Found<R>) -> Result<Vec<PathStep>> {
    let mut chain: Vec<usize> = Vec::new();
    let mut i = Some(found.pair);
    while let Some(k) = i.filter(|&k| k < lz.ex.len()) {
        chain.push(k);
        i = lz.ex.parent(k);
    }
    chain.reverse();
    let mut out: Vec<PathStep> = Vec::with_capacity(chain.len());
    for &ci in &chain {
        let Some(c) = lz.ex.config(ci) else { break };
        let ctx = lz.ctx_from(ci, &found.start);
        let mut taken = None;
        if let Some(prev) = out.last() {
            let joined = m.joined(&ctx);
            let hit = m
                .steps(&prev.state, &prev.ctx)?
                .into_iter()
                .find(|s| s.target == c.state && s.event == c.event && m.joined(&s.ctx) == joined);
            taken = hit.map(|s| s.taken);
        }
        out.push(PathStep { state: c.state, ctx, event: c.event, taken });
    }
    Ok(out)
}

/// The first start, in the order of the starts (the first variable slowest), from which `f` gives something, with
/// what it gave: `allowed` gives each variable's starting values to try (their places among its values), and a
/// variable with more than one is not read until `f` reads it, then given each in turn. `f` is given the starting
/// context, in which such a value not read yet reads as nothing; what it gives where it read one is not kept. The
/// context found gives each value not read its first allowed one. None when no start gives anything, and when the
/// starts cannot be searched so (a variable's table full): `every` then reads them one at a time.
pub fn first_start<R>(
    m: &Model,
    allowed: &[Vec<u16>],
    f: &mut dyn FnMut(&[u16]) -> Option<R>,
) -> Option<std::result::Result<(Ctx, R), ()>> {
    let (choices, _) = m.initial_choices();
    let n = m.vars.len();
    let mut unknown: Vec<Option<u16>> = vec![None; n];
    let mut ctx: Vec<u16> = Vec::with_capacity(n);
    let mut t: Vec<u16> = Vec::with_capacity(n);
    for i in 0..n {
        let first = *allowed.get(i)?.first()?;
        t.push(first);
        if allowed[i].len() > 1 {
            let Some(u) = m.unknown_code(i) else { return Some(Err(())) };
            unknown[i] = Some(u);
            ctx.push(u);
        } else {
            ctx.push(choices[i][first as usize]);
        }
    }
    let mut best: Option<(Vec<u16>, Vec<u16>, R)> = None;
    starts_dfs(m, &unknown, &choices, allowed, &mut ctx, &mut t, &mut best, f);
    let (t, ctx, r) = best?;
    let ctx: Ctx = ctx
        .iter()
        .enumerate()
        .map(|(i, &c)| if unknown[i] == Some(c) { choices[i][t[i] as usize] } else { c })
        .collect();
    Some(Ok((ctx, r)))
}

#[allow(clippy::too_many_arguments)]
fn starts_dfs<R>(
    m: &Model,
    unknown: &[Option<u16>],
    choices: &[Vec<u16>],
    allowed: &[Vec<u16>],
    ctx: &mut Vec<u16>,
    t: &mut Vec<u16>,
    best: &mut Option<(Vec<u16>, Vec<u16>, R)>,
    f: &mut dyn FnMut(&[u16]) -> Option<R>,
) {
    m.clear_touched();
    let found = f(ctx);
    let read = m.take_touched();
    let Some(x) = read.into_iter().filter(|&i| unknown.get(i).copied().flatten() == ctx.get(i).copied()).min() else {
        if let Some(value) = found
            && best.as_ref().is_none_or(|(b, ..)| &*t < b)
        {
            *best = Some((t.clone(), ctx.clone(), value));
        }
        return;
    };
    let (u, first) = (ctx[x], t[x]);
    for &k in &allowed[x] {
        t[x] = k;
        ctx[x] = choices[x][k as usize];
        if best.as_ref().is_some_and(|(b, ..)| &*t >= b) {
            break;
        }
        starts_dfs(m, unknown, choices, allowed, ctx, t, best, f);
    }
    t[x] = first;
    ctx[x] = u;
}

/// a pair stands for more situations than `Lazy::first_canonical` reads: the walk of every start answers
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooMany;

/// the best answer `Lazy::first` has found yet: its level, its starting values, its order among the ways, its pair, its
/// context and the answer
type Best<R> = Option<(usize, Vec<u16>, u32, usize, Vec<u16>, R)>;

/// what `Lazy::leaves` gives each answer to: the starting values, the context, the answer; false to stop
type Leaf<'a, R> = dyn FnMut(&[u16], &[u16], R) -> bool + 'a;

/// how many situations of one pair `Lazy::first_canonical` reads before it gives up
const MOST_CANONICAL: usize = 100_000;

impl Lazy {
    /// The first situation of a state, in the order a walk of every situation reaches them, whose own way to it (the
    /// first way that walk reaches it by) passes a pair `via` marks: `via` is read along the pairs' ways, and so says
    /// something of the way, which a situation two pairs stand for has two of. Each situation a marked pair stands for
    /// is taken in its order, and kept when no pair stands for it by an earlier way. Err when a pair has more such
    /// situations to read than `MOST_CANONICAL`: the walk of every start answers then.
    pub fn first_canonical(&self, at: u32, via: &[bool]) -> std::result::Result<Option<Found<()>>, TooMany> {
        let pairs = self.in_state(at);
        let Some(l) = &self.lazy else {
            return Ok(pairs.iter().map(|&p| p as usize).find(|&p| via[p]).map(|p| Found {
                pair: p,
                ctx: self.ex.ctx(p),
                start: self.ex.ctx(self.root(p)),
                value: (),
            }));
        };
        let ctxs: Vec<Ctx> = pairs.iter().map(|&p| self.ex.ctx(p as usize)).collect();
        let mut best: Option<(usize, Vec<u16>, u32, usize, Ctx)> = None;
        for (k, &p) in pairs.iter().enumerate() {
            let p = p as usize;
            let (level, pins, sigma) = Lazy::least(l, p);
            if let Some((bl, bt, bs, ..)) = &best
                && (level > *bl || (pins, sigma) >= (bt.as_slice(), *bs))
            {
                break;
            }
            if !via[p] {
                continue;
            }
            let ctx = &ctxs[k];
            let open: Vec<usize> = (0..ctx.len()).filter(|&i| l.unknown[i] == Some(ctx[i])).collect();
            let mut t = pins.to_vec();
            let mut q = ctx.to_vec();
            for (n, _) in (0..MOST_CANONICAL).zip(std::iter::repeat(())) {
                for &i in &open {
                    q[i] = l.choices[i][t[i] as usize];
                }
                if let Some((_, bt, bs, ..)) = &best
                    && (t.as_slice(), sigma) >= (bt.as_slice(), *bs)
                {
                    break;
                }
                if self.canonical(l, pairs, &ctxs, k, &q, level, &t, sigma) {
                    best = Some((level, t.clone(), sigma, p, q.clone().into()));
                    break;
                }
                // the next situation of the pair, in order: the last open variable fastest
                let mut carried = true;
                for &i in open.iter().rev() {
                    t[i] += 1;
                    if (t[i] as usize) < l.choices[i].len() {
                        carried = false;
                        break;
                    }
                    t[i] = 0;
                }
                if carried {
                    break;
                }
                if n + 1 == MOST_CANONICAL {
                    return Err(TooMany);
                }
            }
        }
        Ok(best.map(|(_, t, _, p, ctx)| {
            let start = self.concrete(l, &self.ex.ctx(self.root(p)), &t);
            Found { pair: p, ctx, start, value: () }
        }))
    }

    /// whether no pair of the state but the k-th stands for the situation `q` by an earlier way: one of an earlier
    /// level, or of the same level whose order for it is less
    #[allow(clippy::too_many_arguments)]
    fn canonical(
        &self,
        l: &Lazily,
        pairs: &[u32],
        ctxs: &[Ctx],
        k: usize,
        q: &[u16],
        level: usize,
        t: &[u16],
        sigma: u32,
    ) -> bool {
        for (j, &p) in pairs.iter().enumerate() {
            if j == k {
                continue;
            }
            let p = p as usize;
            let (lv, pins, sg) = Lazy::least(l, p);
            if lv > level {
                break;
            }
            let c = &ctxs[j];
            let stands =
                (0..q.len()).all(|i| c[i] == q[i] || (l.unknown[i] == Some(c[i]) && l.choices[i].contains(&q[i])));
            if !stands {
                continue;
            }
            if lv < level {
                return false;
            }
            let tp: Vec<u16> = (0..q.len())
                .map(|i| {
                    if l.unknown[i] == Some(c[i]) {
                        l.choices[i].iter().position(|&x| x == q[i]).unwrap_or(0) as u16
                    } else {
                        pins[i]
                    }
                })
                .collect();
            if (tp.as_slice(), sg) < (t, sigma) {
                return false;
            }
        }
        true
    }
}
