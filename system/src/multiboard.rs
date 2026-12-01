//! Multi-board projects: boards with connectors, joined by links (ribbon cables, wire
//! harnesses, board to board mates). Builds the system netlist (nets that cross connectors,
//! pin to pin correspondence, per-board renaming), checks it and exports the netlist and the
//! wire list.
//!
//! A link joins connector `a` of one board to connector `b` of another. Its wires are either
//! listed (`wires`, a harness) or generated pin for pin by position in the connectors' pin
//! lists (ribbon and direct mates, when `wires` is empty). An end marked `flipped` is plugged
//! turned 180 degrees: the pin at position `k` of `n` acts as position `n - 1 - k`.
//!
//! Per-board `aliases` rename a local net into its system name (`VDD` on the sensor board is
//! the system `3V3`). Members of one system net whose system names differ are a conflict.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::{Issue, csv_field, fmt_num};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SystemProject {
    pub name: String,
    pub boards: Vec<Board>,
    #[serde(default)]
    pub links: Vec<Link>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Board {
    pub name: String,
    /// Declared nets; nets named only on connector pins are added as signal nets.
    #[serde(default)]
    pub nets: Vec<BoardNet>,
    #[serde(default)]
    pub connectors: Vec<Connector>,
    /// Local net name to system net name.
    #[serde(default)]
    pub aliases: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum NetKind {
    #[default]
    Signal,
    Power,
    Ground,
}

impl NetKind {
    pub fn is_supply(self) -> bool {
        matches!(self, NetKind::Power | NetKind::Ground)
    }
    fn name(self) -> &'static str {
        match self {
            NetKind::Signal => "signal",
            NetKind::Power => "power",
            NetKind::Ground => "ground",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BoardNet {
    pub name: String,
    #[serde(default)]
    pub kind: NetKind,
    /// Volts, for power nets.
    #[serde(default)]
    pub voltage: Option<f64>,
    /// Amperes this board draws from the net (or, on the source board, its own load).
    #[serde(default)]
    pub current_a: Option<f64>,
    /// This board supplies the net (regulator, battery, input jack).
    #[serde(default)]
    pub source: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Connector {
    pub refdes: String,
    /// Part (`JST-SH-6`, `IDC-2x5`...), informative.
    #[serde(default)]
    pub part: String,
    /// In physical order: position `k` mates with position `k` of a straight ribbon.
    pub pins: Vec<ConnPin>,
    /// Rated current of one contact, amperes.
    #[serde(default)]
    pub current_per_pin_a: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ConnPin {
    pub number: String,
    /// Local net on this board, `None` for an unused pin.
    #[serde(default)]
    pub net: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    /// Flat cable, pin `k` to pin `k`.
    Ribbon,
    /// Discrete wires, listed one by one.
    Harness,
    /// Board to board mating connectors (mezzanine, edge), pin `k` to pin `k`.
    Direct,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct End {
    pub board: String,
    pub connector: String,
    #[serde(default)]
    pub flipped: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Link {
    pub name: String,
    pub kind: LinkKind,
    pub a: End,
    pub b: End,
    /// Explicit wires (pin numbers); empty means pin for pin by position.
    #[serde(default)]
    pub wires: Vec<Wire>,
    /// Rated current of one conductor, amperes (ribbon conductor, harness default).
    #[serde(default)]
    pub current_per_wire_a: Option<f64>,
    #[serde(default)]
    pub length_mm: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Wire {
    pub a_pin: String,
    pub b_pin: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub gauge_awg: Option<u32>,
    /// Rated current of this wire, amperes (overrides the link's).
    #[serde(default)]
    pub current_a: Option<f64>,
}

// ---------------------------------------------------------------- resolved wiring

/// One conductor after resolution: pin numbers at both ends.
#[derive(Clone, Debug, PartialEq)]
pub struct Conductor {
    pub index: usize,
    pub a_pin: String,
    pub b_pin: String,
    pub color: Option<String>,
    pub gauge_awg: Option<u32>,
    pub rating_a: Option<f64>,
}

impl SystemProject {
    pub fn board(&self, name: &str) -> Option<&Board> {
        self.boards.iter().find(|b| b.name == name)
    }

    pub fn connector(&self, end: &End) -> Option<&Connector> {
        self.board(&end.board)?.connectors.iter().find(|c| c.refdes == end.connector)
    }

    /// The conductors of a link with `flipped` applied, plus problems found resolving them.
    pub fn conductors(&self, link: &Link) -> (Vec<Conductor>, Vec<Issue>) {
        let mut issues = Vec::new();
        let (Some(ca), Some(cb)) = (self.connector(&link.a), self.connector(&link.b)) else {
            for end in [&link.a, &link.b] {
                if self.connector(end).is_none() {
                    issues.push(
                        Issue::error(
                            "unknown_reference",
                            format!("link {}: no connector {} on board {}", link.name, end.connector, end.board),
                        )
                        .at("link", &link.name),
                    );
                }
            }
            return (Vec::new(), issues);
        };
        // Position of a pin number after flipping.
        let pos = |c: &Connector, flipped: bool, number: &str| -> Option<usize> {
            let k = c.pins.iter().position(|p| p.number == number)?;
            Some(if flipped { c.pins.len() - 1 - k } else { k })
        };
        let at = |c: &Connector, flipped: bool, k: usize| -> String {
            let k = if flipped { c.pins.len() - 1 - k } else { k };
            c.pins[k].number.clone()
        };
        let mut out = Vec::new();
        if link.wires.is_empty() {
            if ca.pins.len() != cb.pins.len() {
                issues.push(
                    Issue::error(
                        "pin_count_mismatch",
                        format!(
                            "link {}: {}.{} has {} pins, {}.{} has {}",
                            link.name,
                            link.a.board,
                            ca.refdes,
                            ca.pins.len(),
                            link.b.board,
                            cb.refdes,
                            cb.pins.len()
                        ),
                    )
                    .at("link", &link.name),
                );
            }
            for k in 0..ca.pins.len().min(cb.pins.len()) {
                out.push(Conductor {
                    index: k + 1,
                    a_pin: at(ca, link.a.flipped, k),
                    b_pin: at(cb, link.b.flipped, k),
                    color: None,
                    gauge_awg: None,
                    rating_a: link.current_per_wire_a,
                });
            }
        } else {
            for (i, w) in link.wires.iter().enumerate() {
                let (pa, pb) = (pos(ca, false, &w.a_pin), pos(cb, false, &w.b_pin));
                if pa.is_none() || pb.is_none() {
                    issues.push(
                        Issue::error(
                            "unknown_pin",
                            format!("link {} wire {}: pin {} or {} does not exist", link.name, i + 1, w.a_pin, w.b_pin),
                        )
                        .at("link", &link.name),
                    );
                    continue;
                }
                // A flipped end of a harness: the wire lands on the mirrored position.
                let a_pin = if link.a.flipped { at(ca, true, pa.unwrap_or(0)) } else { w.a_pin.clone() };
                let b_pin = if link.b.flipped { at(cb, true, pb.unwrap_or(0)) } else { w.b_pin.clone() };
                out.push(Conductor {
                    index: i + 1,
                    a_pin,
                    b_pin,
                    color: w.color.clone(),
                    gauge_awg: w.gauge_awg,
                    rating_a: w.current_a.or(link.current_per_wire_a),
                });
            }
        }
        (out, issues)
    }
}

// ---------------------------------------------------------------- netlist

/// A board net inside a system net.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Member {
    pub board: String,
    pub net: String,
    /// The local name after the board's aliases.
    pub system_name: String,
    pub kind: NetKind,
}

/// A connector pin on a system net.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PinRef {
    pub board: String,
    pub connector: String,
    pub pin: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SystemNet {
    pub name: String,
    pub kind: NetKind,
    pub members: Vec<Member>,
    pub pins: Vec<PinRef>,
    /// Links that carry this net, with the conductor numbers.
    pub crossings: BTreeMap<String, Vec<usize>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SystemNetlist {
    pub project: String,
    pub nets: Vec<SystemNet>,
    /// Per board, local net name to the system net it ended up in, where they differ.
    pub renames: BTreeMap<String, BTreeMap<String, String>>,
}

struct Dsu(Vec<usize>);
impl Dsu {
    fn find(&mut self, x: usize) -> usize {
        let mut r = x;
        while self.0[r] != r {
            r = self.0[r];
        }
        let mut y = x;
        while self.0[y] != r {
            let n = self.0[y];
            self.0[y] = r;
            y = n;
        }
        r
    }
    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[a.max(b)] = a.min(b);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Node {
    Net(String, String),
    Pin(String, String, String),
}

/// Everything the checks need: the connectivity graph and the netlist built from it.
struct Analysis {
    netlist: SystemNetlist,
    /// System net index of each pin (board, connector, pin) on a net.
    pin_net: BTreeMap<(String, String, String), usize>,
    conductors: Vec<(usize, Vec<Conductor>)>,
    issues: Vec<Issue>,
    declared: BTreeMap<(String, String), BoardNet>,
}

fn alias(board: &Board, net: &str) -> String {
    board.aliases.get(net).cloned().unwrap_or_else(|| net.to_string())
}

fn analyse(p: &SystemProject) -> Analysis {
    let mut ids: BTreeMap<Node, usize> = BTreeMap::new();
    let mut nodes: Vec<Node> = Vec::new();
    let mut id = |n: Node, ids: &mut BTreeMap<Node, usize>| -> usize {
        *ids.entry(n.clone()).or_insert_with(|| {
            nodes.push(n);
            nodes.len() - 1
        })
    };
    let mut declared: BTreeMap<(String, String), BoardNet> = BTreeMap::new();
    let mut edges: Vec<(usize, usize)> = Vec::new();
    for b in &p.boards {
        for n in &b.nets {
            declared.insert((b.name.clone(), n.name.clone()), n.clone());
            id(Node::Net(b.name.clone(), n.name.clone()), &mut ids);
        }
        for c in &b.connectors {
            for pin in &c.pins {
                let pi = id(Node::Pin(b.name.clone(), c.refdes.clone(), pin.number.clone()), &mut ids);
                if let Some(net) = &pin.net {
                    declared.entry((b.name.clone(), net.clone())).or_insert_with(|| BoardNet {
                        name: net.clone(),
                        kind: NetKind::Signal,
                        voltage: None,
                        current_a: None,
                        source: false,
                    });
                    let ni = id(Node::Net(b.name.clone(), net.clone()), &mut ids);
                    edges.push((pi, ni));
                }
            }
        }
    }
    let mut issues = Vec::new();
    let mut conductors = Vec::new();
    for (li, link) in p.links.iter().enumerate() {
        let (cs, iss) = p.conductors(link);
        issues.extend(iss);
        for c in &cs {
            let a = id(Node::Pin(link.a.board.clone(), link.a.connector.clone(), c.a_pin.clone()), &mut ids);
            let b = id(Node::Pin(link.b.board.clone(), link.b.connector.clone(), c.b_pin.clone()), &mut ids);
            edges.push((a, b));
        }
        conductors.push((li, cs));
    }
    let mut dsu = Dsu((0..nodes.len()).collect());
    for (a, b) in edges {
        dsu.union(a, b);
    }
    // Group board nets by root.
    let mut groups: BTreeMap<usize, Vec<(String, String)>> = BTreeMap::new();
    for (i, n) in nodes.iter().enumerate() {
        if let Node::Net(b, net) = n {
            groups.entry(dsu.find(i)).or_default().push((b.clone(), net.clone()));
        }
    }
    let board_of = |name: &str| p.board(name);
    let mut nets: Vec<SystemNet> = Vec::new();
    let mut root_index: BTreeMap<usize, usize> = BTreeMap::new();
    for (root, mem) in &groups {
        let members: Vec<Member> = mem
            .iter()
            .map(|(b, n)| {
                let d = &declared[&(b.clone(), n.clone())];
                Member {
                    board: b.clone(),
                    net: n.clone(),
                    system_name: board_of(b).map(|bd| alias(bd, n)).unwrap_or_else(|| n.clone()),
                    kind: d.kind,
                }
            })
            .collect();
        let kind = members.iter().map(|m| m.kind).max().unwrap_or_default();
        // Name: supply names first, then the most common, then alphabetical.
        let mut count: BTreeMap<&str, (bool, usize)> = BTreeMap::new();
        for m in &members {
            let e = count.entry(&m.system_name).or_insert((false, 0));
            e.0 |= m.kind.is_supply();
            e.1 += 1;
        }
        let name = count
            .iter()
            .max_by(|x, y| (x.1.0, x.1.1, std::cmp::Reverse(*x.0)).cmp(&(y.1.0, y.1.1, std::cmp::Reverse(*y.0))))
            .map(|(n, _)| n.to_string())
            .unwrap_or_default();
        let pins: Vec<PinRef> = nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| match n {
                Node::Pin(b, c, pin) if dsu.find(i) == *root => {
                    Some(PinRef { board: b.clone(), connector: c.clone(), pin: pin.clone() })
                }
                _ => None,
            })
            .collect();
        root_index.insert(*root, nets.len());
        nets.push(SystemNet { name, kind, members, pins, crossings: BTreeMap::new() });
    }
    // Same name on unconnected groups: prefix the board of the first member.
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for n in &nets {
        *seen.entry(n.name.clone()).or_default() += 1;
    }
    for n in nets.iter_mut() {
        if seen[&n.name] > 1 {
            let boards: BTreeSet<&str> = n.members.iter().map(|m| m.board.as_str()).collect();
            n.name = format!("{}/{}", boards.into_iter().collect::<Vec<_>>().join("+"), n.name);
        }
    }
    // Sort by name, then index pins by their system net.
    let mut keyed: Vec<(usize, SystemNet)> = root_index.iter().map(|(r, i)| (*r, nets[*i].clone())).collect();
    keyed.sort_by(|a, b| a.1.name.cmp(&b.1.name));
    let root_index: BTreeMap<usize, usize> = keyed.iter().enumerate().map(|(i, (r, _))| (*r, i)).collect();
    let mut nets: Vec<SystemNet> = keyed.into_iter().map(|(_, n)| n).collect();
    let mut pin_net = BTreeMap::new();
    for (i, node) in nodes.iter().enumerate() {
        if let (Some(&ni), Node::Pin(b, c, pin)) = (root_index.get(&dsu.find(i)), node) {
            pin_net.insert((b.clone(), c.clone(), pin.clone()), ni);
        }
    }
    for (li, cs) in &conductors {
        let link = &p.links[*li];
        for c in cs {
            if let Some(&ni) = pin_net.get(&(link.a.board.clone(), link.a.connector.clone(), c.a_pin.clone())) {
                nets[ni].crossings.entry(link.name.clone()).or_default().push(c.index);
            }
        }
    }
    let mut renames: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for n in &nets {
        for m in &n.members {
            if m.net != n.name {
                renames.entry(m.board.clone()).or_default().insert(m.net.clone(), n.name.clone());
            }
        }
    }
    Analysis {
        netlist: SystemNetlist { project: p.name.clone(), nets, renames },
        pin_net,
        conductors,
        issues,
        declared,
    }
}

/// The system netlist.
pub fn netlist(p: &SystemProject) -> SystemNetlist {
    analyse(p).netlist
}

// ---------------------------------------------------------------- checks

/// All system checks: references, unconnected pins, conflicting nets, over-current through a
/// connector, reversed connectors.
pub fn check(p: &SystemProject) -> Vec<Issue> {
    let a = analyse(p);
    let mut out = a.issues.clone();
    check_unconnected(p, &a, &mut out);
    check_conflicts(&a, &mut out);
    check_current(p, &a, &mut out);
    check_reversed(p, &mut out);
    out.sort_by_key(|x| x.severity);
    out
}

fn pin_net_name<'a>(p: &'a SystemProject, board: &str, conn: &str, pin: &str) -> Option<&'a str> {
    p.board(board)?
        .connectors
        .iter()
        .find(|c| c.refdes == conn)?
        .pins
        .iter()
        .find(|x| x.number == pin)?
        .net
        .as_deref()
}

fn check_unconnected(p: &SystemProject, a: &Analysis, out: &mut Vec<Issue>) {
    let mut wired: BTreeSet<(String, String, String)> = BTreeSet::new();
    let mut linked: BTreeSet<(String, String)> = BTreeSet::new();
    for (li, cs) in &a.conductors {
        let l = &p.links[*li];
        linked.insert((l.a.board.clone(), l.a.connector.clone()));
        linked.insert((l.b.board.clone(), l.b.connector.clone()));
        for c in cs {
            wired.insert((l.a.board.clone(), l.a.connector.clone(), c.a_pin.clone()));
            wired.insert((l.b.board.clone(), l.b.connector.clone(), c.b_pin.clone()));
            let na = pin_net_name(p, &l.a.board, &l.a.connector, &c.a_pin);
            let nb = pin_net_name(p, &l.b.board, &l.b.connector, &c.b_pin);
            let open = match (na, nb) {
                (Some(n), None) => Some((n, &l.a, &c.a_pin, &l.b, &c.b_pin)),
                (None, Some(n)) => Some((n, &l.b, &c.b_pin, &l.a, &c.a_pin)),
                _ => None,
            };
            if let Some((net, from, fpin, to, tpin)) = open {
                out.push(
                    Issue::error(
                        "unconnected_pin",
                        format!(
                            "link {} conductor {}: net {net} of {}.{}.{fpin} lands on unused pin {}.{}.{tpin}",
                            l.name, c.index, from.board, from.connector, to.board, to.connector
                        ),
                    )
                    .at("link", &l.name)
                    .at("board", &to.board)
                    .at("connector", &to.connector)
                    .at("pin", tpin.as_str()),
                );
            }
        }
    }
    for b in &p.boards {
        for c in &b.connectors {
            if !linked.contains(&(b.name.clone(), c.refdes.clone())) {
                if c.pins.iter().any(|x| x.net.is_some()) {
                    out.push(
                        Issue::warning("unmated_connector", format!("{}.{} is not linked to any board", b.name, c.refdes))
                            .at("board", &b.name)
                            .at("connector", &c.refdes),
                    );
                }
                continue;
            }
            for pin in &c.pins {
                if let Some(net) = &pin.net
                    && !wired.contains(&(b.name.clone(), c.refdes.clone(), pin.number.clone()))
                {
                    out.push(
                        Issue::warning(
                            "unconnected_pin",
                            format!("{}.{}.{} carries {net} but no conductor lands on it", b.name, c.refdes, pin.number),
                        )
                        .at("board", &b.name)
                        .at("connector", &c.refdes)
                        .at("pin", &pin.number),
                    );
                }
            }
        }
    }
}

fn check_conflicts(a: &Analysis, out: &mut Vec<Issue>) {
    for n in &a.netlist.nets {
        let names: BTreeSet<&str> = n.members.iter().map(|m| m.system_name.as_str()).collect();
        let volts: BTreeSet<String> = n
            .members
            .iter()
            .filter_map(|m| a.declared[&(m.board.clone(), m.net.clone())].voltage.map(fmt_num))
            .collect();
        let supply = n.members.iter().any(|m| m.kind.is_supply());
        let kinds: BTreeSet<NetKind> = n.members.iter().map(|m| m.kind).collect();
        let short = (kinds.contains(&NetKind::Ground) && kinds.contains(&NetKind::Power)) || volts.len() > 1;
        if names.len() > 1 || short {
            let list: Vec<String> = n.members.iter().map(|m| format!("{}.{}", m.board, m.net)).collect();
            let sev = supply || short;
            let mut msg = format!("system net {} joins {}", n.name, list.join(", "));
            if volts.len() > 1 {
                msg.push_str(&format!(" at different voltages ({} V)", volts.into_iter().collect::<Vec<_>>().join(" V, ")));
            } else if !sev {
                msg.push_str(" (names differ: add an alias if intended)");
            }
            let issue = if sev { Issue::error("net_conflict", msg) } else { Issue::warning("net_conflict", msg) };
            out.push(issue.at("net", &n.name));
        }
    }
}

/// Current each link carries for one supply net, from the sources down a breadth-first tree
/// over the boards (loads beyond a link pass through it). Without a declared source, a link
/// carries the larger of the two boards' own currents.
fn check_current(p: &SystemProject, a: &Analysis, out: &mut Vec<Issue>) {
    for (ni, n) in a.netlist.nets.iter().enumerate() {
        if !n.kind.is_supply() {
            continue;
        }
        let board_current = |b: &str| -> f64 {
            n.members
                .iter()
                .filter(|m| m.board == b)
                .filter_map(|m| a.declared[&(m.board.clone(), m.net.clone())].current_a)
                .sum()
        };
        let is_source = |b: &str| {
            n.members.iter().any(|m| m.board == b && a.declared[&(m.board.clone(), m.net.clone())].source)
        };
        // Links carrying this net and their conductors.
        let mut carry: Vec<(usize, Vec<&Conductor>)> = Vec::new();
        for (li, cs) in &a.conductors {
            let l = &p.links[*li];
            let on: Vec<&Conductor> = cs
                .iter()
                .filter(|c| a.pin_net.get(&(l.a.board.clone(), l.a.connector.clone(), c.a_pin.clone())) == Some(&ni))
                .collect();
            if !on.is_empty() {
                carry.push((*li, on));
            }
        }
        if carry.is_empty() {
            continue;
        }
        let boards: BTreeSet<String> = n.members.iter().map(|m| m.board.clone()).collect();
        let sources: Vec<String> = boards.iter().filter(|b| is_source(b)).cloned().collect();
        // Through-current per link.
        let mut through: BTreeMap<usize, f64> = BTreeMap::new();
        if sources.is_empty() {
            for (li, _) in &carry {
                let l = &p.links[*li];
                through.insert(*li, board_current(&l.a.board).max(board_current(&l.b.board)));
            }
        } else {
            let mut parent: BTreeMap<String, Option<(String, usize)>> = BTreeMap::new();
            let mut order = Vec::new();
            let mut q: VecDeque<String> = sources.iter().cloned().collect();
            for s in &sources {
                parent.insert(s.clone(), None);
            }
            while let Some(b) = q.pop_front() {
                order.push(b.clone());
                for (li, _) in &carry {
                    let l = &p.links[*li];
                    let other = if l.a.board == b {
                        &l.b.board
                    } else if l.b.board == b {
                        &l.a.board
                    } else {
                        continue;
                    };
                    if !parent.contains_key(other) {
                        parent.insert(other.clone(), Some((b.clone(), *li)));
                        q.push_back(other.clone());
                    }
                }
            }
            let mut sub: BTreeMap<String, f64> = BTreeMap::new();
            for b in order.iter().rev() {
                let own = if is_source(b) { 0.0 } else { board_current(b) };
                let total = own + sub.get(b).copied().unwrap_or(0.0);
                if let Some(Some((par, li))) = parent.get(b) {
                    *sub.entry(par.clone()).or_default() += total;
                    through.insert(*li, total);
                }
            }
        }
        for (li, on) in &carry {
            let l = &p.links[*li];
            let need = through.get(li).copied().unwrap_or(0.0);
            if need <= 0.0 {
                continue;
            }
            let mut per: Vec<(f64, String)> = Vec::new();
            for end in [&l.a, &l.b] {
                if let Some(r) = p.connector(end).and_then(|c| c.current_per_pin_a) {
                    per.push((r, format!("{}.{} contacts", end.board, end.connector)));
                }
            }
            if let Some(r) = on.iter().filter_map(|c| c.rating_a).min_by(f64::total_cmp) {
                per.push((r, format!("{} conductors", l.name)));
            }
            let Some((r, what)) = per.into_iter().min_by(|x, y| x.0.total_cmp(&y.0)) else { continue };
            let cap = r * on.len() as f64;
            if need > cap + 1e-12 {
                out.push(
                    Issue::error(
                        "connector_overcurrent",
                        format!(
                            "{} carries {} A of {} over {} conductor(s); {} are rated {} A each ({} A total)",
                            l.name,
                            fmt_num(need),
                            n.name,
                            on.len(),
                            what,
                            fmt_num(r),
                            fmt_num(cap)
                        ),
                    )
                    .at("link", &l.name)
                    .at("net", &n.name),
                );
            }
        }
    }
}

/// A link whose conductors join differently named nets, where turning end `b` round would
/// make every named pair agree, is reported as plugged reversed.
fn check_reversed(p: &SystemProject, out: &mut Vec<Issue>) {
    for link in &p.links {
        let (Some(ba), Some(bb)) = (p.board(&link.a.board), p.board(&link.b.board)) else { continue };
        let score = |l: &Link| -> (usize, usize) {
            let (cs, _) = p.conductors(l);
            let (mut same, mut diff) = (0, 0);
            for c in cs {
                let na = pin_net_name(p, &l.a.board, &l.a.connector, &c.a_pin).map(|n| alias(ba, n));
                let nb = pin_net_name(p, &l.b.board, &l.b.connector, &c.b_pin).map(|n| alias(bb, n));
                if let (Some(x), Some(y)) = (na, nb) {
                    if x == y { same += 1 } else { diff += 1 }
                }
            }
            (same, diff)
        };
        let (s0, d0) = score(link);
        if d0 == 0 {
            continue;
        }
        let mut turned = link.clone();
        turned.b.flipped = !turned.b.flipped;
        let (s1, d1) = score(&turned);
        if d1 == 0 && s1 > s0 {
            out.push(
                Issue::error(
                    "connector_reversed",
                    format!(
                        "{}: end {}.{} looks plugged reversed ({d0} conductor(s) join different nets; turned round, all {s1} agree)",
                        link.name, link.b.board, link.b.connector
                    ),
                )
                .at("link", &link.name)
                .at("board", &link.b.board)
                .at("connector", &link.b.connector),
            );
        }
    }
}

// ---------------------------------------------------------------- exports

/// The netlist as text: one block per system net, its board nets and the links it crosses.
pub fn netlist_text(n: &SystemNetlist) -> String {
    let mut s = format!("# system netlist: {}\n", n.project);
    for net in &n.nets {
        s.push_str(&format!("NET {} ({})\n", net.name, net.kind.name()));
        for m in &net.members {
            if m.net == net.name {
                s.push_str(&format!("  {}:{}\n", m.board, m.net));
            } else {
                s.push_str(&format!("  {}:{} (renamed)\n", m.board, m.net));
            }
        }
        for pin in &net.pins {
            s.push_str(&format!("  pin {}.{}.{}\n", pin.board, pin.connector, pin.pin));
        }
        for (link, idx) in &net.crossings {
            let list: Vec<String> = idx.iter().map(|i| i.to_string()).collect();
            s.push_str(&format!("  via {link} conductor {}\n", list.join(",")));
        }
    }
    s
}

/// One row of the wire list.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct WireRow {
    pub link: String,
    pub kind: LinkKind,
    pub conductor: usize,
    pub from_board: String,
    pub from_connector: String,
    pub from_pin: String,
    pub to_board: String,
    pub to_connector: String,
    pub to_pin: String,
    /// System net, empty for a spare conductor.
    pub net: String,
    pub color: Option<String>,
    pub gauge_awg: Option<u32>,
    pub length_mm: Option<f64>,
}

/// The wire list, conductor by conductor, link by link.
pub fn wiring(p: &SystemProject) -> Vec<WireRow> {
    let a = analyse(p);
    let mut rows = Vec::new();
    for (li, cs) in &a.conductors {
        let l = &p.links[*li];
        for c in cs {
            let net = a
                .pin_net
                .get(&(l.a.board.clone(), l.a.connector.clone(), c.a_pin.clone()))
                .or_else(|| a.pin_net.get(&(l.b.board.clone(), l.b.connector.clone(), c.b_pin.clone())))
                .map(|&i| a.netlist.nets[i].name.clone())
                .unwrap_or_default();
            rows.push(WireRow {
                link: l.name.clone(),
                kind: l.kind,
                conductor: c.index,
                from_board: l.a.board.clone(),
                from_connector: l.a.connector.clone(),
                from_pin: c.a_pin.clone(),
                to_board: l.b.board.clone(),
                to_connector: l.b.connector.clone(),
                to_pin: c.b_pin.clone(),
                net,
                color: c.color.clone(),
                gauge_awg: c.gauge_awg,
                length_mm: l.length_mm,
            });
        }
    }
    rows
}

pub fn wiring_csv(rows: &[WireRow]) -> String {
    let mut s = String::from("link,conductor,from_board,from_connector,from_pin,to_board,to_connector,to_pin,net,color,gauge_awg,length_mm\n");
    for r in rows {
        let f = [
            r.link.clone(),
            r.conductor.to_string(),
            r.from_board.clone(),
            r.from_connector.clone(),
            r.from_pin.clone(),
            r.to_board.clone(),
            r.to_connector.clone(),
            r.to_pin.clone(),
            r.net.clone(),
            r.color.clone().unwrap_or_default(),
            r.gauge_awg.map(|g| g.to_string()).unwrap_or_default(),
            r.length_mm.map(fmt_num).unwrap_or_default(),
        ];
        let line: Vec<String> = f.iter().map(|x| csv_field(x)).collect();
        s.push_str(&line.join(","));
        s.push('\n');
    }
    s
}

/// Looks a system net up by name.
pub fn find_net<'a>(n: &'a SystemNetlist, name: &str) -> Option<&'a SystemNet> {
    n.nets.iter().find(|x| x.name == name)
}
