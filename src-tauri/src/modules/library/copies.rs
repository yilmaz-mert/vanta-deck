//! One game in several copies (Steam, a repack, another store): which records
//! are the same game, and what their time comes to. Pure; the SQL is in
//! `repo::copies_shelf`. Playtime is added up only here.
//!
//! # Interface
//! - [`Record`] — a copy: a listed game, one set aside, or one whose record
//!   was deleted (`kept_copies`). [`Record::node`] is what an answer is about:
//!   a Steam copy goes by its app id, so one added again is the same copy.
//! - [`Shelf`] — every copy with the user's answers. [`Shelf::fill`] gives a
//!   game its shown time and what there is to say about its other copies;
//!   [`Shelf::answer`] turns an answer from its page into the rows to store.
//! - [`SteamTime`] — Steam's own number for one app, with our time that it has
//!   not counted yet on top ([`SteamTime::raised`], [`SteamTime::shown`]).
//!
//! Two copies are joined only by the user. They are offered to be when their
//! titles are the same ([`key`]), Steam's patch notes name the same app, or one
//! has from Drive what was played in the other; two different Steam apps never are.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::model::{Game, GameCopies, OtherCopy, PlaytimePart, Source, Store};
use crate::core::title::normalize_title;

/// Joining a removed copy that adds less than this is not worth a question.
const WORTH_ASKING_SECS: i64 = 60;
/// Steam counts whole minutes and starts its clock elsewhere: a smaller rest
/// of ours is not time it missed, and such rests must not add up.
const STEAM_ROUNDS_SECS: i64 = 300;

/// What a store or a repack adds to the end of a title.
const EDITIONS: [&str; 17] = [
    "game of the year edition",
    "goty edition",
    "goty",
    "directors cut",
    "digital deluxe edition",
    "deluxe edition",
    "ultimate edition",
    "complete edition",
    "definitive edition",
    "gold edition",
    "premium edition",
    "enhanced edition",
    "special edition",
    "collectors edition",
    "anniversary edition",
    "legendary edition",
    "standard edition",
];

/// The same for every spelling and edition of one title. Never stored.
pub fn key(title: &str) -> String {
    let normal = normalize_title(title);
    let mut rest = normal.as_str();
    let without = |rest: &str| -> Option<usize> {
        EDITIONS.iter().filter_map(|e| rest.strip_suffix(e)?.strip_suffix(' ')).map(str::len).filter(|len| *len > 0).min()
    };
    while let Some(len) = without(rest) {
        rest = &rest[..len];
    }
    rest.replace(' ', "")
}

/// The node of the Steam copies of `app`.
pub fn steam_node(app: u32) -> String {
    format!("steam:{app}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Standing {
    Listed,
    /// Not on this PC now (`games.gone_at`).
    Aside,
    /// Its record was deleted, its hours are kept.
    Kept,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub id: String,
    pub title: String,
    pub source: Source,
    /// Of a Steam copy, once it is known.
    pub app: Option<u32>,
    /// The Steam app whose patch notes a copy from elsewhere shows.
    pub hint: Option<u32>,
    pub standing: Standing,
}

impl Record {
    fn is_steam(&self) -> bool {
        self.source == Source::Store(Store::Steam)
    }

    fn steam_app(&self) -> Option<u32> {
        if self.is_steam() { self.app } else { None }
    }

    /// What an answer is about.
    fn node(&self) -> String {
        self.steam_app().map_or_else(|| self.id.clone(), steam_node)
    }

    /// Which Steam app counts a session that says nothing itself
    /// (`store_roots::steam_mark`, for the columns this was read from).
    fn mark(&self) -> Option<u32> {
        if self.is_steam() { self.app } else { Some(0) }
    }
}

/// One play session of a copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    pub started_at: i64,
    pub secs: i64,
    /// Still running (or never closed): not in any total yet.
    pub open: bool,
    /// From Drive; anything else this PC recorded itself.
    pub cloud: bool,
    /// The Steam app that counted it too, 0 = Steam did not, `None` = as its copy is now.
    pub mark: Option<u32>,
}

/// `same`: are `a` and `b` (nodes, `a` the smaller one) one game?
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Answer {
    pub a: String,
    pub b: String,
    pub same: bool,
}

impl Answer {
    fn new(one: &str, other: &str, same: bool) -> Self {
        let (a, b) = if one < other { (one, other) } else { (other, one) };
        Self { a: a.into(), b: b.into(), same }
    }
}

/// Steam's number for one app (`steam_playtime`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SteamTime {
    pub secs: i64,
    /// How much of the time we recorded ourselves is in `secs` already.
    pub own_secs: i64,
}

impl SteamTime {
    /// Steam says `secs` now, and we recorded `ours` so far (running sessions
    /// too). `None`: nothing to store, the number only rises. A rise uses up
    /// only as much of our time on top as it is itself, so the sum does not
    /// fall when Steam has written one of two sessions.
    pub fn raised(old: Option<Self>, secs: i64, ours: i64) -> Option<Self> {
        let Some(old) = old else {
            return (secs > 0).then_some(Self { secs, own_secs: ours });
        };
        if secs <= old.secs {
            return None;
        }
        let ahead = ours.saturating_sub(old.own_secs).saturating_sub(secs - old.secs);
        let ahead = if ahead < STEAM_ROUNDS_SECS { 0 } else { ahead };
        Some(Self { secs, own_secs: ours - ahead })
    }

    /// Steam's number and what we recorded (`ours`, finished sessions) since.
    pub fn shown(self, ours: i64) -> i64 {
        self.secs.saturating_add((ours - self.own_secs).max(0))
    }
}

/// The copies an answer takes together: the records of one Steam app, or one record.
#[derive(Debug)]
struct Node {
    name: String,
    app: Option<u32>,
    /// Best standing first.
    records: Vec<usize>,
    /// Nodes that look like the same game.
    alike: BTreeSet<usize>,
    /// Nodes the user said are not to be added up with it.
    apart: BTreeSet<usize>,
    group: usize,
    cluster: usize,
}

/// What two groups are to each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Relation {
    Alike,
    Apart,
}

/// Every copy, sorted into joined groups. A cluster is what has to be looked
/// at together: groups that look alike or were asked about.
#[derive(Debug)]
pub struct Shelf {
    records: Vec<Record>,
    nodes: Vec<Node>,
    node_of: HashMap<String, usize>,
    groups: Vec<Vec<usize>>,
    clusters: Vec<Vec<usize>>,
    /// Per app: Steam's number with ours on top.
    steam: HashMap<u32, i64>,
    sessions: HashMap<String, Vec<Session>>,
}

/// Each node's part of a group's time.
struct Tally(Vec<(usize, Source, i64)>);

impl Tally {
    fn total(&self) -> i64 {
        self.0.iter().fold(0, |sum, (_, _, secs)| sum.saturating_add(*secs))
    }

    fn of(&self, node: usize) -> i64 {
        self.0.iter().filter(|(n, _, _)| *n == node).fold(0, |sum, (_, _, secs)| sum.saturating_add(*secs))
    }
}

/// Sets of numbers that are merged pair by pair: `label[i]` is the set of `i`.
struct Merged(Vec<usize>);

impl Merged {
    fn join(&mut self, a: usize, b: usize) {
        let (from, to) = (self.0[a], self.0[b]);
        if from != to {
            self.0.iter_mut().filter(|l| **l == from).for_each(|l| *l = to);
        }
    }

    /// The sets, and the number of each one's own.
    fn sets(self) -> (Vec<Vec<usize>>, Vec<usize>) {
        let mut number = HashMap::new();
        let mut sets: Vec<Vec<usize>> = Vec::new();
        let mut own = Vec::with_capacity(self.0.len());
        for (i, label) in self.0.into_iter().enumerate() {
            let n = *number.entry(label).or_insert_with(|| {
                sets.push(Vec::new());
                sets.len() - 1
            });
            sets[n].push(i);
            own.push(n);
        }
        (sets, own)
    }
}

impl Shelf {
    /// `shared`: records (ids) of which one has a session from Drive that this
    /// PC recorded in the other. `steam`: [`SteamTime::shown`] of every app
    /// Steam told us about.
    pub fn new(records: Vec<Record>, shared: &[(String, String)], answers: &[Answer], steam: HashMap<u32, i64>) -> Self {
        let mut nodes: Vec<Node> = Vec::with_capacity(records.len());
        let mut by_name: HashMap<String, usize> = HashMap::with_capacity(records.len());
        let mut node_of = HashMap::with_capacity(records.len());
        for (i, record) in records.iter().enumerate() {
            let name = record.node();
            let at = *by_name.entry(name.clone()).or_insert_with(|| {
                nodes.push(Node {
                    name,
                    app: record.steam_app(),
                    records: Vec::new(),
                    alike: BTreeSet::new(),
                    apart: BTreeSet::new(),
                    group: 0,
                    cluster: 0,
                });
                nodes.len() - 1
            });
            nodes[at].records.push(i);
            node_of.insert(record.id.clone(), at);
        }
        for node in &mut nodes {
            node.records.sort_by_key(|r| records[*r].standing);
        }
        let mut shelf = Self { records, nodes, node_of, groups: Vec::new(), clusters: Vec::new(), steam, sessions: HashMap::new() };
        shelf.find_alike(&by_name, shared);
        shelf.sort_out(answers, &by_name);
        shelf
    }

    fn find_alike(&mut self, by_name: &HashMap<String, usize>, shared: &[(String, String)]) {
        let mut by_key: HashMap<String, BTreeSet<usize>> = HashMap::new();
        // Whatever they are called: Drive took them for one game already.
        let mut alike: Vec<(usize, usize)> = shared.iter().filter_map(|(a, b)| Some((*self.node_of.get(a)?, *self.node_of.get(b)?))).collect();
        for (at, node) in self.nodes.iter().enumerate() {
            for record in node.records.iter().map(|r| &self.records[*r]) {
                let key = key(&record.title);
                if !key.is_empty() {
                    by_key.entry(key).or_default().insert(at);
                }
                let named = record.hint.filter(|_| !record.is_steam()).and_then(|app| by_name.get(&steam_node(app)));
                alike.extend(named.map(|other| (at, *other)));
            }
        }
        for same in by_key.into_values().filter(|same| same.len() > 1) {
            let pairs = same.iter().flat_map(|a| same.range(a + 1..).map(|b| (*a, *b)));
            alike.extend(pairs.filter(|(a, b)| self.comparable(*a, *b)));
        }
        for (a, b) in alike {
            if a != b && (self.nodes[a].app.is_none() || self.nodes[b].app.is_none()) {
                self.nodes[a].alike.insert(b);
                self.nodes[b].alike.insert(a);
            }
        }
    }

    /// Whether the titles of two nodes say anything. A Steam copy without an app
    /// id gets it with the first look at Steam, and until then is nobody's twin.
    /// A removed one never does: its title is all there is, also for a copy that
    /// lies in Steam's folder again without Steam knowing it.
    fn comparable(&self, one: usize, other: usize) -> bool {
        let unknown = |n| Some(self.leading(n)).filter(|r| r.is_steam() && r.app.is_none()).map(|r| r.standing == Standing::Kept);
        !matches!((unknown(one), unknown(other)), (Some(false), None | Some(false)) | (None, Some(false)))
    }

    fn sort_out(&mut self, answers: &[Answer], by_name: &HashMap<String, usize>) {
        let mut groups = Merged((0..self.nodes.len()).collect());
        let mut clusters = Merged((0..self.nodes.len()).collect());
        let app_of = |groups: &Merged, nodes: &[Node], at: usize| {
            nodes.iter().zip(&groups.0).filter(|(_, label)| **label == groups.0[at]).find_map(|(n, _)| n.app)
        };
        for answer in answers {
            let (Some(&a), Some(&b)) = (by_name.get(&answer.a), by_name.get(&answer.b)) else { continue };
            clusters.join(a, b);
            if !answer.same {
                self.nodes[a].apart.insert(b);
                self.nodes[b].apart.insert(a);
            } else if groups.0[a] != groups.0[b] && (app_of(&groups, &self.nodes, a).is_none() || app_of(&groups, &self.nodes, b).is_none()) {
                groups.join(a, b);
            }
        }
        for (a, node) in self.nodes.iter().enumerate() {
            node.alike.iter().for_each(|b| clusters.join(a, *b));
        }
        let (sets, own) = groups.sets();
        self.groups = sets;
        let (sets, own_cluster) = clusters.sets();
        self.clusters = sets;
        for (node, (group, cluster)) in self.nodes.iter_mut().zip(own.into_iter().zip(own_cluster)) {
            (node.group, node.cluster) = (group, cluster);
        }
    }

    /// Whether a cluster's time is more than the count its one record keeps itself.
    fn counts_anew(&self, cluster: usize) -> bool {
        let nodes = &self.clusters[cluster];
        nodes.iter().map(|n| self.nodes[*n].records.len()).sum::<usize>() > 1
            || nodes.iter().any(|n| self.nodes[*n].app.is_some_and(|app| self.steam.contains_key(&app)))
    }

    /// The records whose sessions are needed ([`Self::add_sessions`]) before
    /// [`Self::fill`]: for every game, or for the one with this id.
    pub fn wanted(&self, only: Option<&str>) -> Vec<(String, Standing)> {
        let one = only.map(|id| self.node_of.get(id).map(|n| self.nodes[*n].cluster));
        (0..self.clusters.len())
            .filter(|c| one.is_none_or(|one| one == Some(*c)) && self.counts_anew(*c))
            .flat_map(|c| self.clusters[c].iter().flat_map(|n| &self.nodes[*n].records))
            .map(|r| (self.records[*r].id.clone(), self.records[*r].standing))
            .collect()
    }

    pub fn add_sessions(&mut self, id: String, sessions: Vec<Session>) {
        self.sessions.insert(id, sessions);
    }

    /// The time shown for `game` and its other copies. An ordinary game keeps
    /// the count of its record.
    pub fn fill(&self, game: &mut Game) {
        if let Some((total, copies)) = self.look(&game.id) {
            game.total_playtime_secs = total;
            game.copies = copies;
        }
    }

    fn look(&self, id: &str) -> Option<(i64, Option<GameCopies>)> {
        let at = *self.node_of.get(id)?;
        let node = &self.nodes[at];
        if !self.counts_anew(node.cluster) {
            return None;
        }
        let tally = self.tally(&[node.group]);
        Some((tally.total(), self.copies(id, at, &tally)))
    }

    /// The time of `groups` as if they were one.
    fn tally(&self, groups: &[usize]) -> Tally {
        let nodes: Vec<usize> = groups.iter().flat_map(|g| self.groups[*g].iter().copied()).collect();
        let app = nodes.iter().find_map(|n| self.nodes[*n].app.map(|app| (*n, app)));
        // Not known whether Steam counted it (a removed copy without an app id):
        // taken as counted beside Steam's own copy, so nothing is there twice.
        let steam_counts = |mark: Option<u32>| app.is_some_and(|(_, app)| mark.is_none_or(|mark| mark == app));
        let sessions_of = |n: usize| {
            let records = self.nodes[n].records.iter().map(|r| &self.records[*r]);
            records.flat_map(|r| self.sessions.get(&r.id).into_iter().flatten().map(|s| (*s, s.mark.or(r.mark()))))
        };
        // What this PC recorded in any copy of the game belongs to that copy,
        // also while another one has it from Drive.
        let cluster = groups.first().map_or(&[][..], |g| &self.clusters[self.nodes[self.groups[*g][0]].cluster]);
        let recorded: HashSet<i64> = cluster.iter().flat_map(|n| sessions_of(*n)).filter(|(s, _)| !s.cloud).map(|(s, _)| s.started_at).collect();

        let mut steam_saw = 0i64;
        let mut elsewhere: BTreeMap<usize, i64> = BTreeMap::new();
        let mut from_drive: BTreeMap<i64, (usize, i64, bool)> = BTreeMap::new();
        let mut count = |node: usize, secs: i64, by_steam: bool| {
            let sum = if by_steam { &mut steam_saw } else { elsewhere.entry(node).or_default() };
            *sum = sum.saturating_add(secs);
        };
        for n in &nodes {
            for (session, mark) in sessions_of(*n).filter(|(s, _)| !s.open) {
                let by_steam = steam_counts(mark);
                if !session.cloud {
                    count(*n, session.secs, by_steam);
                } else if !recorded.contains(&session.started_at) {
                    // One start is one session: the longer one, and of two alike the one Steam has in its number.
                    let kept = from_drive.entry(session.started_at).or_insert((*n, session.secs, by_steam));
                    if (session.secs, by_steam) > (kept.1, kept.2) {
                        *kept = (*n, session.secs, by_steam);
                    }
                }
            }
        }
        for (node, secs, by_steam) in from_drive.into_values() {
            count(node, secs, by_steam);
        }

        let mut parts = Vec::with_capacity(elsewhere.len() + 1);
        if let Some((node, app)) = app {
            parts.push((node, Source::Store(Store::Steam), self.steam.get(&app).copied().unwrap_or(0).max(steam_saw)));
        }
        parts.extend(elsewhere.into_iter().map(|(node, secs)| {
            let source = self.leading(node).source;
            // Played in Steam's record, but not counted by Steam.
            (node, if source == Source::Store(Store::Steam) && self.nodes[node].app.is_some() { Source::Other } else { source }, secs)
        }));
        parts.retain(|(_, _, secs)| *secs > 0);
        Tally(parts)
    }

    /// The record a node is named after.
    fn leading(&self, node: usize) -> &Record {
        &self.records[self.nodes[node].records[0]]
    }

    fn removed(&self, node: usize) -> bool {
        self.leading(node).standing != Standing::Listed
    }

    fn app_in(&self, group: usize) -> Option<u32> {
        self.groups[group].iter().find_map(|n| self.nodes[*n].app)
    }

    /// The groups that look like `group`'s game or were asked about, in order.
    fn neighbours(&self, group: usize) -> Vec<(usize, Relation)> {
        let mut found = Vec::new();
        for node in &self.clusters[self.nodes[self.groups[group][0]].cluster] {
            let other = self.nodes[*node].group;
            if other != group && !found.iter().any(|(g, _)| *g == other)
                && let Some(relation) = self.relation(group, other)
            {
                found.push((other, relation));
            }
        }
        found
    }

    fn relation(&self, one: usize, other: usize) -> Option<Relation> {
        if self.app_in(one).is_some() && self.app_in(other).is_some() {
            return None;
        }
        let between = |pick: fn(&Node) -> &BTreeSet<usize>| {
            self.groups[one].iter().any(|a| self.groups[other].iter().any(|b| pick(&self.nodes[*a]).contains(b)))
        };
        if between(|n| &n.apart) {
            Some(Relation::Apart)
        } else {
            between(|n| &n.alike).then_some(Relation::Alike)
        }
    }

    /// Of several Steam games one copy may be, the one it is taken for: the
    /// one with exactly its title, then by title.
    fn best_steam(&self, group: usize, relation: Relation) -> Option<usize> {
        let titles = |g: usize| {
            let records = self.groups[g].iter().flat_map(|n| &self.nodes[*n].records);
            records.map(|r| normalize_title(&self.records[*r].title)).collect::<BTreeSet<_>>()
        };
        let own = titles(group);
        self.neighbours(group)
            .into_iter()
            .filter(|(_, r)| *r == relation)
            .filter_map(|(g, _)| Some((g, self.app_in(g)?)))
            .min_by_key(|(g, app)| {
                let theirs = titles(*g);
                (theirs.is_disjoint(&own), theirs, *app)
            })
            .map(|(g, _)| g)
    }

    fn copies(&self, id: &str, at: usize, tally: &Tally) -> Option<GameCopies> {
        let group = self.nodes[at].group;
        let neighbours = self.neighbours(group);
        let names = |g: usize| self.groups[g].iter().map(|n| self.nodes[*n].name.clone());
        let listed = |g: usize| {
            let mut records = self.groups[g].iter().flat_map(|n| &self.nodes[*n].records).map(|r| &self.records[*r]);
            records.any(|r| r.standing == Standing::Listed && r.id != id)
        };
        let twin = listed(group) || neighbours.iter().any(|(g, _)| listed(*g));
        let mut joined: Vec<String> = names(group).filter(|name| *name != self.nodes[at].name).collect();
        joined.sort();

        let (mut offered, mut apart) = (Vec::new(), Vec::new());
        for (other, relation) in neighbours {
            let steam_elsewhere = self.app_in(group).is_none() && self.app_in(other).is_some();
            match relation {
                // One button joins all that are offered: never two Steam games.
                _ if steam_elsewhere && self.best_steam(group, relation) != Some(other) => {}
                Relation::Apart => apart.extend(names(other)),
                Relation::Alike => {
                    if self.app_in(group).is_some() && self.best_steam(other, Relation::Alike) != Some(group) {
                        continue;
                    }
                    // A removed copy gets no more time; one in the library counts from then on.
                    let adds = || self.tally(&[group, other]).total() - tally.total();
                    if self.groups[other].iter().all(|n| self.removed(*n)) && adds() < WORTH_ASKING_SECS {
                        continue;
                    }
                    let theirs = self.tally(&[other]);
                    offered.extend(self.groups[other].iter().map(|n| OtherCopy {
                        node: self.nodes[*n].name.clone(),
                        title: self.leading(*n).title.clone(),
                        source: self.leading(*n).source,
                        removed: self.removed(*n),
                        secs: theirs.of(*n),
                    }));
                }
            }
        }
        if !twin && joined.is_empty() && offered.is_empty() && apart.is_empty() {
            return None;
        }
        let mut parts: Vec<PlaytimePart> = Vec::new();
        if !joined.is_empty() {
            parts = tally.0.iter().map(|(n, source, secs)| PlaytimePart { source: *source, removed: self.removed(*n), secs: *secs }).collect();
            parts.sort_by_key(|p| std::cmp::Reverse(p.secs));
        }
        let own_name = names(group).min().unwrap_or_default();
        Some(GameCopies { group: own_name, twin, parts, joined, offered, apart })
    }

    /// The rows that store "these are one game" (`same`) or "count it on its
    /// own" for the copies in `others`, as the page of `id` listed them.
    /// `None`: one of them is not listed there (any more), or two Steam games
    /// would become one.
    ///
    /// Joining says so for every pair of the new group, so that one of three
    /// can be separated later without parting the other two.
    pub fn answer(&self, id: &str, others: &[String], same: bool) -> Option<Vec<Answer>> {
        let at = *self.node_of.get(id)?;
        let own = &self.nodes[at];
        let copies = self.look(id)?.1?;
        let shown: HashSet<&String> = copies.joined.iter().chain(&copies.apart).chain(copies.offered.iter().map(|o| &o.node)).collect();
        if others.is_empty() || !others.iter().all(|o| shown.contains(o)) {
            return None;
        }
        let cluster = &self.clusters[own.cluster];
        let groups: BTreeSet<usize> = cluster.iter().filter(|n| others.contains(&self.nodes[**n].name)).map(|n| self.nodes[*n].group).collect();
        let mut answers = BTreeSet::new();
        if same {
            let all: Vec<usize> = groups.iter().copied().filter(|g| *g != own.group).chain([own.group]).flat_map(|g| self.groups[g].iter().copied()).collect();
            if all.iter().filter(|n| self.nodes[**n].app.is_some()).count() > 1 {
                return None;
            }
            for (i, a) in all.iter().enumerate() {
                answers.extend(all[i + 1..].iter().map(|b| Answer::new(&self.nodes[*a].name, &self.nodes[*b].name, true)));
            }
        } else {
            for group in groups {
                // Out of its own group this copy goes alone; the rest stays joined.
                let mine: &[usize] = if group == own.group { &[at] } else { &self.groups[own.group] };
                for a in mine {
                    let theirs = self.groups[group].iter().filter(|b| **b != at);
                    answers.extend(theirs.map(|b| Answer::new(&self.nodes[*a].name, &self.nodes[*b].name, false)));
                }
            }
        }
        Some(answers.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::Origin;
    use super::*;

    const H: i64 = 3_600;
    const HADES: u32 = 1_145_360;
    const FITGIRL: Source = Source::Origin(Origin::Fitgirl);
    const STEAM: Source = Source::Store(Store::Steam);

    /// The rows `repo` would read, and what its two queries add up from them.
    #[derive(Default, Clone)]
    struct World {
        records: Vec<Record>,
        sessions: Vec<(String, Session)>,
        answers: Vec<Answer>,
        steam: HashMap<u32, SteamTime>,
    }

    impl World {
        fn copy(&mut self, id: &str, title: &str, source: Source, app: Option<u32>) -> &mut Self {
            self.records.push(Record { id: id.into(), title: title.into(), source, app, hint: None, standing: Standing::Listed });
            self
        }

        /// The usual pair: a FitGirl copy `f` and Steam's own `s`.
        fn pair() -> Self {
            let mut world = Self::default();
            world.copy("f", "Hades", FITGIRL, None).copy("s", "Hades", STEAM, Some(HADES));
            world
        }

        fn standing(&mut self, id: &str, standing: Standing) -> &mut Self {
            self.records.iter_mut().filter(|r| r.id == id).for_each(|r| r.standing = standing);
            self
        }

        fn hint(&mut self, id: &str, app: u32) -> &mut Self {
            self.records.iter_mut().filter(|r| r.id == id).for_each(|r| r.hint = Some(app));
            self
        }

        fn played(&mut self, id: &str, started_at: i64, secs: i64) -> &mut Self {
            self.session(id, Session { started_at, secs, open: false, cloud: false, mark: None })
        }

        fn drive_has(&mut self, id: &str, started_at: i64, secs: i64, mark: Option<u32>) -> &mut Self {
            self.session(id, Session { started_at, secs, open: false, cloud: true, mark })
        }

        fn session(&mut self, id: &str, session: Session) -> &mut Self {
            self.sessions.push((id.into(), session));
            self
        }

        fn recorded(&self, app: u32, running: bool) -> i64 {
            let mark = |id: &str| self.records.iter().find(|r| r.id == id).and_then(Record::mark);
            let counted = self.sessions.iter().filter(|(id, s)| !s.cloud && (running || !s.open) && s.mark.or(mark(id)) == Some(app));
            counted.map(|(_, s)| s.secs).sum()
        }

        /// Steam's files say `secs` for Hades and are read now.
        fn steam_says(&mut self, secs: i64) -> &mut Self {
            let ours = self.recorded(HADES, true);
            if let Some(now) = SteamTime::raised(self.steam.get(&HADES).copied(), secs, ours) {
                self.steam.insert(HADES, now);
            }
            self
        }

        fn shelf(&self) -> Shelf {
            let steam = self.steam.iter().map(|(app, time)| (*app, time.shown(self.recorded(*app, false)))).collect();
            let mut shared = Vec::new();
            for (id, there) in self.sessions.iter().filter(|(_, s)| s.cloud) {
                let here = self.sessions.iter().filter(|(of, s)| of != id && !s.cloud && s.started_at == there.started_at);
                shared.extend(here.map(|(of, _)| (id.clone(), of.clone())));
            }
            let mut shelf = Shelf::new(self.records.clone(), &shared, &self.answers, steam);
            for (id, _) in shelf.wanted(None) {
                let sessions = self.sessions.iter().filter(|(of, _)| *of == id).map(|(_, s)| *s).collect();
                shelf.add_sessions(id, sessions);
            }
            shelf
        }

        /// The shown time; an ordinary game keeps its record's own count.
        fn total(&self, id: &str) -> i64 {
            let own = self.sessions.iter().filter(|(of, s)| of == id && !s.open).map(|(_, s)| s.secs).sum();
            self.shelf().look(id).map_or(own, |(total, _)| total)
        }

        fn copies(&self, id: &str) -> Option<GameCopies> {
            self.shelf().look(id).and_then(|(_, copies)| copies)
        }

        /// `false`: refused.
        fn answer(&mut self, id: &str, others: &[&str], same: bool) -> bool {
            let others: Vec<String> = others.iter().map(|o| (*o).to_owned()).collect();
            let Some(answers) = self.shelf().answer(id, &others, same) else { return false };
            for answer in answers {
                self.answers.retain(|a| (&a.a, &a.b) != (&answer.a, &answer.b));
                self.answers.push(answer);
            }
            true
        }

        fn joined(&self, id: &str) -> Vec<String> {
            self.copies(id).map(|c| c.joined).unwrap_or_default()
        }

        fn offered(&self, id: &str) -> Vec<String> {
            self.copies(id).map(|c| c.offered.into_iter().map(|o| o.node).collect()).unwrap_or_default()
        }
    }

    /// The last hours of a copy whose app counted 3 h of ours when it was first read.
    fn steam_with_100_h() -> World {
        let mut world = World::pair();
        world.played("f", 10, 2 * H).played("s", 100_000, 3 * H).steam_says(100 * H);
        world
    }

    #[test]
    fn the_total_of_every_case() {
        // 1, 2
        let base = steam_with_100_h();
        assert_eq!(World::pair().played("f", 10, 2 * H).total("f"), 7_200);
        assert_eq!(base.total("s"), 360_000);

        // 3, 4: one session, then Steam writes it
        let mut one = base.clone();
        assert_eq!(one.played("s", 200_000, H).total("s"), 363_600);
        assert_eq!(one.steam_says(101 * H).total("s"), 363_600);

        // 5: two sessions, Steam writes them one after the other
        let mut two = base.clone();
        two.played("s", 200_000, H).played("s", 300_000, H);
        assert_eq!(two.total("s"), 367_200);
        assert_eq!(two.steam_says(101 * H).total("s"), 367_200, "it does not fall while Steam is one behind");
        assert_eq!(two.steam_says(102 * H).total("s"), 367_200);

        // 6: an hour with Steam closed stays on top
        let mut closed = base.clone();
        closed.played("s", 200_000, H).played("s", 300_000, H).steam_says(101 * H);
        assert_eq!(closed.total("s"), 367_200);

        // 7: Steam's number is smaller than what we saw
        let mut more = World::pair();
        more.played("s", 10, 5 * H).steam_says(2 * H);
        assert_eq!(more.total("s"), 18_000);

        // 8, 9, 19
        let apart = one.clone();
        assert_eq!((apart.total("f"), apart.total("s")), (7_200, 363_600));
        assert!(one.answer("f", &["steam:1145360"], true));
        assert_eq!((one.total("f"), one.total("s")), (370_800, 370_800));
        let mut separated = one.clone();
        assert!(separated.answer("s", &["f"], false));
        assert_eq!((separated.total("f"), separated.total("s")), (7_200, 363_600));

        // 13, 14: Steam's record goes, and comes back under another id
        let mut without = one.clone();
        without.standing("s", Standing::Kept);
        assert_eq!(without.total("f"), 370_800);
        without.copy("again", "Hades", STEAM, Some(HADES));
        assert_eq!((without.total("f"), without.total("again")), (370_800, 370_800));
        assert_eq!((without.offered("f"), without.offered("again")), (vec![], vec![]), "nobody is asked twice");

        // 10: the repack is gone, Steam's comes later
        let mut later = World::pair();
        later.played("f", 10, 2 * H).standing("f", Standing::Kept).steam_says(100 * H);
        assert_eq!(later.total("s"), 360_000);
        assert!(later.answer("s", &["f"], true));
        assert_eq!(later.total("s"), 367_200);

        // 12: from Drive, Steam counted it
        let mut drive = World::pair();
        drive.drive_has("s", 10, 4 * H, Some(HADES)).steam_says(100 * H);
        assert_eq!(drive.total("s"), 360_000);

        // 15: no account picked
        let mut none = World::pair();
        none.played("f", 10, 2 * H).played("s", 100_000, 4 * H);
        assert!(none.answer("f", &["steam:1145360"], true));
        assert_eq!((none.total("f"), none.total("s")), (21_600, 21_600));

        // 16: Steam writes while a session runs
        let mut running = base.clone();
        running.played("s", 200_000, H).steam_says(101 * H);
        let mut ended = running.clone();
        running.session("s", Session { started_at: 300_000, secs: H / 2, open: true, cloud: false, mark: None }).steam_says(101 * H + H / 2);
        ended.steam = running.steam;
        assert_eq!(ended.played("s", 300_000, H).total("s"), 367_200);

        // 17: another PC's Steam hours in the repack's folder on Drive
        let mut mixed = World::pair();
        mixed.played("f", 10, 2 * H).drive_has("f", 100_000, 30 * H, Some(HADES)).steam_says(100 * H);
        assert_eq!(mixed.total("f"), 32 * H, "on its own card, as long as it is on its own");
        assert!(mixed.answer("f", &["steam:1145360"], true));
        assert_eq!(mixed.total("f"), 367_200);

        // 18: Steam counts whole minutes
        let mut minutes = base;
        minutes.played("s", 200_000, 3_700).steam_says(101 * H);
        assert_eq!(minutes.total("s"), 101 * H, "a rest of 100 s is not time Steam missed");
    }

    #[test]
    fn a_session_this_pc_recorded_belongs_to_its_copy_until_they_are_joined() {
        let mut world = World::pair();
        world.played("f", 1_000, H).standing("f", Standing::Kept).drive_has("s", 1_000, H, Some(0)).steam_says(100 * H);
        assert_eq!(world.total("s"), 360_000);
        assert_eq!(world.offered("s"), ["f"], "joining adds its hour");
        assert!(world.answer("s", &["f"], true));
        assert_eq!(world.total("s"), 363_600, "once");

        // Two copies that both have a session of another PC: one session.
        let mut both = World::pair();
        both.drive_has("f", 1_000, 60, Some(0)).drive_has("s", 1_000, 90, None).drive_has("s", 5_000, 60, None);
        assert_eq!((both.total("f"), both.total("s")), (60, 150));
        assert!(both.answer("f", &["steam:1145360"], true));
        assert_eq!(both.total("f"), 150);
    }

    #[test]
    fn a_new_name_does_not_add_the_hours_of_another_copy() {
        let mut world = World::pair();
        world.played("f", 1_000, 2 * H).standing("f", Standing::Kept).drive_has("s", 1_000, 2 * H, Some(0)).steam_says(100 * H);
        world.records[1].title = "Hades (Steam)".into();
        assert_eq!(world.total("s"), 360_000);
        assert_eq!(world.offered("s"), ["f"], "still a question");
        let mut joined = world.clone();
        assert!(joined.answer("s", &["f"], true));
        assert_eq!(joined.total("s"), 367_200);
        assert!(world.answer("s", &["f"], false));
        assert_eq!(world.total("s"), 360_000);

        // Two records of one app, and two Steam apps: nothing to ask.
        let mut twice = World::default();
        twice.copy("a", "Hades", STEAM, Some(HADES)).copy("b", "My Hades", STEAM, Some(HADES)).copy("c", "Celeste", STEAM, Some(7));
        twice.played("a", 10, H).drive_has("b", 10, H, None).drive_has("c", 10, H, None);
        assert_eq!((twice.offered("a"), twice.offered("c")), (vec![], vec![]));
        assert_eq!(twice.total("b"), H);
    }

    #[test]
    fn a_running_session_waits_for_its_end() {
        let mut world = World::pair();
        world.session("s", Session { started_at: 10, secs: 500, open: true, cloud: false, mark: None });
        assert_eq!(world.total("s"), 0);
    }

    #[test]
    fn titles_match_with_and_without_an_edition() {
        let same = |a: &str, b: &str| key(a) == key(b);
        assert!(same("The Witcher 3: Wild Hunt", "The Witcher 3 Wild Hunt - Complete Edition"));
        assert!(same("Fallout: New Vegas", "Fallout New Vegas Ultimate Edition GOTY"));
        assert!(same("Death Stranding", "Death Stranding Director’s Cut"));
        assert!(same("Batman", "Batman: Game of the Year Edition"));
        assert!(same("Oxygen Not Included", "OxygenNotIncluded"));
        for (a, b) in [("Hades", "Hades II"), ("Dark Souls", "Dark Souls Remastered"), ("Hades", "Hades Demo"), ("Doom", "Doom 2016")] {
            assert!(!same(a, b), "{a} / {b}");
        }
        assert_eq!(key("GOTY Edition"), "gotyedition", "a title is never cut to nothing");
        assert_eq!(key("™"), "");
    }

    #[test]
    fn what_is_offered_joined_and_kept_apart() {
        let mut world = World::pair();
        world.copy("other", "Celeste", FITGIRL, None).played("f", 10, 2 * H).played("s", 100_000, H);
        assert_eq!(world.copies("other"), None, "an ordinary game says nothing");
        let copies = world.copies("f");
        assert_eq!(
            copies,
            Some(GameCopies {
                group: "f".into(),
                twin: true,
                parts: vec![],
                joined: vec![],
                offered: vec![OtherCopy { node: "steam:1145360".into(), title: "Hades".into(), source: STEAM, removed: false, secs: H }],
                apart: vec![],
            })
        );

        let mut joined = world.clone();
        assert!(joined.answer("s", &["f"], true));
        for (id, others) in [("f", "steam:1145360"), ("s", "f")] {
            let parts = vec![PlaytimePart { source: FITGIRL, removed: false, secs: 2 * H }, PlaytimePart { source: STEAM, removed: false, secs: H }];
            let expected = GameCopies { group: "f".into(), twin: true, parts, joined: vec![others.into()], offered: vec![], apart: vec![] };
            assert_eq!(joined.copies(id), Some(expected));
        }

        assert!(world.answer("f", &["steam:1145360"], false));
        let apart = world.copies("s").map(|c| (c.twin, c.offered, c.apart));
        assert_eq!(apart, Some((true, vec![], vec!["f".into()])), "still said, so a wrong click is never final");
        assert!(world.answer("s", &["f"], true), "and taken back from the other page");
        assert_eq!(world.joined("f"), ["steam:1145360"]);
    }

    #[test]
    fn the_parts_add_up_to_the_time_shown() {
        let mut world = steam_with_100_h();
        // Played in Steam's record, though Steam did not count it.
        world.drive_has("s", 500_000, H, Some(0)).standing("f", Standing::Kept);
        assert!(world.answer("s", &["f"], true));
        let parts = world.copies("s").map(|c| c.parts).unwrap_or_default();
        let part = |source, removed, secs| PlaytimePart { source, removed, secs };
        assert_eq!(parts, [part(STEAM, false, 100 * H), part(FITGIRL, true, 2 * H), part(Source::Other, false, H)]);
        assert_eq!(parts.iter().map(|p| p.secs).sum::<i64>(), world.total("s"));
    }

    #[test]
    fn two_steam_apps_never_share_a_group() {
        let mut world = World::pair();
        world.copy("complete", "Hades Complete Edition", STEAM, Some(7)).played("f", 10, H);
        assert_eq!(world.offered("f"), ["steam:1145360"], "the one with exactly its title");
        assert_eq!((world.offered("s"), world.offered("complete")), (vec!["f".to_owned()], vec![]));
        assert!(!world.answer("f", &["steam:1145360", "steam:7"], true), "only what the page listed");
        assert!(world.answer("f", &["steam:1145360"], true));
        assert_eq!((world.offered("f"), world.copies("complete")), (vec![], None));

        // Rows nobody could have written here.
        world.answers = vec![Answer::new("f", "steam:1145360", true), Answer::new("f", "steam:7", true)];
        assert_eq!((world.joined("f"), world.joined("complete")), (vec!["steam:1145360".to_owned()], vec![]));

        // After a no, the next one may still be it.
        world.answers.clear();
        assert!(world.answer("f", &["steam:1145360"], false));
        assert_eq!(world.offered("f"), ["steam:7"]);
        assert!(world.answer("f", &["steam:7"], false));
        assert_eq!(world.copies("f").map(|c| c.apart), Some(vec!["steam:1145360".into()]), "one button never joins two");
        assert_eq!(world.copies("complete").map(|c| c.apart), Some(vec!["f".into()]));
    }

    #[test]
    fn one_steam_app_is_one_copy() {
        let mut world = World::default();
        world.copy("a", "Hades", STEAM, Some(HADES)).copy("b", "My Hades", STEAM, Some(HADES)).played("a", 10, H).played("b", 100_000, H);
        assert_eq!((world.total("a"), world.total("b")), (2 * H, 2 * H));
        let copies = world.copies("a").map(|c| (c.group, c.twin, c.joined, c.offered));
        assert_eq!(copies, Some(("steam:1145360".into(), true, vec![], vec![])), "no question");

        // Until its id is known a Steam copy is nobody's twin.
        let mut unknown = World::default();
        unknown.copy("f", "Hades", FITGIRL, None).copy("s", "Hades", STEAM, None);
        assert_eq!((unknown.copies("f"), unknown.copies("s")), (None, None));
    }

    #[test]
    fn a_removed_copy_steam_never_named_can_be_got_back() {
        let mut world = World::default();
        world.copy("old", "Hades", STEAM, None).played("old", 10, 20 * H).standing("old", Standing::Kept);
        world.copy("again", "Hades", STEAM, None).copy("f", "Hades", FITGIRL, None);
        assert_eq!((world.offered("again"), world.offered("f")), (vec!["old".to_owned()], vec!["old".to_owned()]));
        assert!(world.answer("again", &["old"], true));
        assert_eq!((world.total("again"), world.total("f")), (20 * H, 0));

        // Beside a copy whose time Steam does count.
        let mut known = World::pair();
        known.copy("old", "Hades", STEAM, None).played("old", 10, 20 * H).standing("old", Standing::Kept);
        assert_eq!(known.offered("s"), ["f", "old"]);
        let mut counted = known.clone();
        counted.steam_says(100 * H);
        assert_eq!(counted.offered("s"), ["f"], "they may be in Steam's number");
        assert!(known.answer("s", &["old"], true));
        assert_eq!(known.total("s"), 20 * H);
        assert_eq!(known.steam_says(100 * H).total("s"), 100 * H, "never twice");
    }

    #[test]
    fn steams_patch_notes_name_the_same_game() {
        let mut world = World::default();
        world.copy("f", "Dishonored DE", FITGIRL, None).copy("s", "Dishonored - Definitive Edition", STEAM, Some(217_980));
        assert_eq!(world.copies("f"), None);
        assert_eq!(world.hint("f", 217_980).offered("s"), ["f"]);
    }

    #[test]
    fn joining_from_one_page_connects_every_pair() {
        let mut world = World::pair();
        world.copy("d", "Hades", Source::Origin(Origin::Dodi), None);
        assert!(world.answer("s", &["f", "d"], true));
        assert_eq!(world.answers.len(), 3);
        assert_eq!((world.joined("f"), world.joined("d")), (vec!["d".into(), "steam:1145360".into()], vec!["f".to_owned(), "steam:1145360".into()]));
    }

    #[test]
    fn separating_one_copy_leaves_the_others_joined() {
        let mut world = World::pair();
        world.copy("d", "Hades", Source::Origin(Origin::Dodi), None);
        assert!(world.answer("s", &["f", "d"], true));
        assert!(world.answer("s", &["f"], false), "one of them named is enough");
        assert_eq!((world.joined("f"), world.joined("d"), world.joined("s")), (vec!["d".to_owned()], vec!["f".to_owned()], vec![]));
        let copies = world.copies("s").map(|c| (c.offered, c.apart));
        assert_eq!(copies, Some((vec![], vec!["f".into(), "d".into()])));
    }

    #[test]
    fn a_removed_copy_is_offered_only_when_it_adds_time() {
        let mut world = World::pair();
        world.played("f", 10, 59).standing("f", Standing::Kept);
        assert_eq!(world.copies("s"), None);
        world.played("f", 1_000, 1);
        let offered = world.copies("s").map(|c| (c.twin, c.offered));
        let removed = OtherCopy { node: "f".into(), title: "Hades".into(), source: FITGIRL, removed: true, secs: 60 };
        assert_eq!(offered, Some((false, vec![removed])));

        // Its hours are in Steam's number already.
        let mut counted = World::pair();
        counted.drive_has("f", 10, 4 * H, Some(HADES)).standing("f", Standing::Kept).steam_says(100 * H);
        assert_eq!(counted.copies("s"), None);
        assert_eq!(counted.standing("f", Standing::Listed).offered("s"), ["f"], "one that can be played counts from then on");
    }

    #[test]
    fn only_listed_copies_can_be_answered_about() {
        let mut world = World::pair();
        world.copy("other", "Celeste", FITGIRL, None);
        assert!(!world.answer("f", &["other"], true));
        assert!(!world.answer("f", &["steam:1145360", "other"], false));
        assert!(!world.answer("f", &[], true));
        assert!(!world.answer("f", &["f"], false));
        assert!(!world.answer("gone", &["f"], true));
        assert!(world.answers.is_empty());
    }

    #[test]
    fn a_page_reads_the_sessions_of_its_own_game_only() {
        let mut world = steam_with_100_h();
        world.copy("other", "Celeste", FITGIRL, None).copy("solo", "Portal 2", STEAM, Some(620));
        let shelf = world.shelf();
        let ids = |only| shelf.wanted(only).into_iter().map(|(id, _)| id).collect::<Vec<_>>();
        assert_eq!(ids(None), ["f", "s"], "a game with one copy that Steam said nothing about needs none");
        assert_eq!(ids(Some("s")), ["f", "s"]);
        assert_eq!((ids(Some("solo")), ids(Some("gone"))), (vec![], vec![]));
    }
}
