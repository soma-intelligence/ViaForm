//! Generic assembly planning: a disassembly sequence found by ray casting (which parts can slide
//! out, and in which direction, without hitting the parts still in place), reversed into an
//! assembly order, grouped into steps with their fasteners and tools, plus exploded view
//! offsets. No project-specific knowledge: only geometry, links, joints and part classes.

use crate::checks::{geometry, part_samples, Geo};
use crate::math::{Aabb, M4, V3};
use crate::model::{PartClass, Project};
use rayon::prelude::*;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// Assembly order (part indices); hidden parts are left out.
    pub order: Vec<usize>,
    /// Per part: unit direction it slides out along (project frame); zero for hidden parts.
    pub removal_dir: Vec<V3>,
    pub steps: Vec<Step>,
    /// Per part: offset (mm) for the exploded view.
    pub explode: Vec<V3>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Step {
    /// 1-based step number.
    pub n: usize,
    pub parts: Vec<usize>,
    pub fasteners: Vec<usize>,
    /// Assembly direction of the step's largest part (opposite of its removal direction).
    pub direction: V3,
    pub tool: String,
    pub title: String,
}

/// Contact tolerance: hits closer than this along a ray are touching faces, not blockers.
const CONTACT_TOL_MM: f64 = 0.25;
const SAMPLES: usize = 160;

impl Plan {
    /// JSON form (part names resolved) for index files and the dossier.
    pub fn to_json(&self, p: &Project) -> Value {
        let name = |i: usize| p.parts[i].name.clone();
        let r = |x: f64| (x * 1000.0).round() / 1000.0;
        let a = |v: V3| [r(v.x), r(v.y), r(v.z)];
        json!({
            "order": self.order.iter().map(|&i| name(i)).collect::<Vec<_>>(),
            "steps": self.steps.iter().map(|s| json!({
                "n": s.n, "title": s.title, "tool": s.tool, "direction": a(s.direction),
                "parts": s.parts.iter().map(|&i| name(i)).collect::<Vec<_>>(),
                "fasteners": s.fasteners.iter().map(|&i| name(i)).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "removal_dir": self.order.iter().map(|&i| json!({"part": name(i), "dir": a(self.removal_dir[i])})).collect::<Vec<_>>(),
            "explode": self.order.iter().map(|&i| json!({"part": name(i), "offset_mm": a(self.explode[i])})).collect::<Vec<_>>(),
            "notes": self.notes,
        })
    }
}

/// Tool for a fastener from its name: hex key for metric screws (ISO 4762 socket heads), press for
/// pins and dowels, hand otherwise.
pub fn fastener_tool(name: &str) -> String {
    let n = name.to_lowercase();
    if n.contains("pin") || n.contains("dowel") {
        return "press".into();
    }
    let b = n.as_bytes();
    for i in 0..b.len() {
        let starts = b[i] == b'm' && (i == 0 || !b[i - 1].is_ascii_alphabetic());
        if !starts || i + 1 >= b.len() || !b[i + 1].is_ascii_digit() {
            continue;
        }
        let mut j = i + 1;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        let mut size: f64 = n[i + 1..j].parse().unwrap_or(0.0);
        if j + 1 < b.len() && (b[j] == b'.' || b[j] == b'_' || b[j] == b'p') && b[j + 1] == b'5' && (j + 2 >= b.len() || !b[j + 2].is_ascii_digit()) {
            size += 0.5;
        }
        let key = match size {
            s if s == 1.6 || s == 2.0 => "1.5",
            s if s == 2.5 => "2",
            s if s == 3.0 => "2.5",
            s if s == 4.0 => "3",
            s if s == 5.0 => "4",
            s if s == 6.0 => "5",
            s if s == 8.0 => "6",
            s if s == 10.0 => "8",
            _ => continue,
        };
        return format!("hex key {key} mm");
    }
    "hand".into()
}

fn ray_box(b: &Aabb, o: V3, d: V3, tmax: f64) -> bool {
    let (mut t0, mut t1) = (0.0f64, tmax);
    for k in 0..3 {
        if d[k].abs() < 1e-12 {
            if o[k] < b.lo[k] || o[k] > b.hi[k] {
                return false;
            }
            continue;
        }
        let (mut a, mut c) = ((b.lo[k] - o[k]) / d[k], (b.hi[k] - o[k]) / d[k]);
        if a > c {
            std::mem::swap(&mut a, &mut c);
        }
        t0 = t0.max(a);
        t1 = t1.min(c);
        if t0 > t1 {
            return false;
        }
    }
    true
}

/// First hit along a unit ray farther than the contact tolerance (nearer hits are skipped).
fn blocked(g: &Geo, part: usize, o: V3, d: V3, tmax: f64) -> bool {
    let b = g.bvh(part);
    let mut start = 0.0;
    for _ in 0..8 {
        match b.ray(o + d * start, d, tmax - start) {
            Some((t, _)) => {
                let tt = start + t;
                if tt >= CONTACT_TOL_MM {
                    return true;
                }
                start = tt + 1e-4;
            }
            None => return false,
        }
    }
    true
}

fn proj_range(b: &Aabb, d: V3) -> (f64, f64) {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for c in b.corners() {
        let x = c.dot(d);
        lo = lo.min(x);
        hi = hi.max(x);
    }
    (lo, hi)
}

fn dir_label(d: V3) -> String {
    for (v, s) in [(V3::X, "+X"), (-V3::X, "-X"), (V3::Y, "+Y"), (-V3::Y, "-Y"), (V3::Z, "+Z"), (-V3::Z, "-Z")] {
        if d.dot(v) > 0.999 {
            return s.into();
        }
    }
    format!("({:.2}, {:.2}, {:.2})", d.x, d.y, d.z)
}

/// Disassembly sequence planning, assembly steps and exploded view offsets for the parts placed
/// by `mats_home` (parts with `visible[i] == false` are left out).
pub fn plan(project: &Project, mats_home: &[M4], visible: &[bool]) -> Plan {
    let n = project.parts.len();
    let mut out = Plan { removal_dir: vec![V3::ZERO; n], explode: vec![V3::ZERO; n], ..Default::default() };
    if n == 0 {
        return out;
    }
    let g = geometry(project);
    let active: Vec<bool> = (0..n).map(|i| visible.get(i).copied().unwrap_or(true) && !g.bvh(i).is_empty()).collect();
    let ids: Vec<usize> = (0..n).filter(|&i| active[i]).collect();
    if ids.is_empty() {
        return out;
    }
    let rig = g.rigids(mats_home);
    let inv: Vec<M4> = rig.iter().map(|m| m.inverse()).collect();
    let wb: Vec<Aabb> = (0..n).map(|i| g.bvh(i).aabb().transformed(&rig[i])).collect();
    let mut all = Aabb::EMPTY;
    for &i in &ids {
        all = all.union(&wb[i]);
    }
    let diag = all.size().len().max(1e-6);
    let reach = diag * 1.5 + 1.0;
    let size: Vec<f64> = wb.iter().map(|b| b.size().len()).collect();
    let fastener: Vec<bool> = (0..n).map(|i| project.parts[i].class == PartClass::Fastener).collect();
    let samples: Vec<Vec<V3>> = (0..n)
        .into_par_iter()
        .map(|i| if active[i] { part_samples(&g, i, SAMPLES).into_iter().map(|p| rig[i].pt(p)).collect() } else { Vec::new() })
        .collect();

    // Candidate directions: the six axes, then the axes of the joint frame that moves the
    // part's link.
    let fk = project.fk(&BTreeMap::new());
    let dirs: Vec<Vec<V3>> = (0..n)
        .map(|i| {
            let mut d = vec![V3::Z, -V3::Z, V3::X, -V3::X, V3::Y, -V3::Y];
            if let Some(j) = project.joints.iter().find(|j| j.child == project.parts[i].link) {
                let f = fk.get(&j.parent).copied().unwrap_or(M4::IDENTITY).mul(&j.origin);
                for k in 0..3 {
                    let a = f.col(k).norm();
                    for c in [a, -a] {
                        if c.len() > 0.5 && !d.iter().any(|x| x.dot(c) > 0.999) {
                            d.push(c);
                        }
                    }
                }
            }
            d
        })
        .collect();

    // Blockers of every (part, direction): (other part, rays hit). Each obstacle is tested on its
    // own, so the set stays exact as parts come out.
    let blockers: Vec<Vec<Vec<(usize, usize)>>> = (0..n)
        .into_par_iter()
        .map(|p| {
            if !active[p] {
                return Vec::new();
            }
            dirs[p]
                .iter()
                .map(|&d| {
                    let moved = Aabb { lo: wb[p].lo + d * reach, hi: wb[p].hi + d * reach };
                    let sweep = wb[p].union(&moved);
                    let mut res = Vec::new();
                    for &o in &ids {
                        if o == p || !wb[o].overlaps(&sweep, 0.0) {
                            continue;
                        }
                        let mut hits = 0;
                        let ob = wb[o].inflate(CONTACT_TOL_MM);
                        let dl = inv[o].dir(d);
                        // A sample that already sits inside the other part is a press fit
                        // (reported by the interference check), not a blocker.
                        for &s in &samples[p] {
                            let l = inv[o].pt(s);
                            if ray_box(&ob, s, d, reach) && blocked(&g, o, l, dl, reach) && !g.bvh(o).inside(l) {
                                hits += 1;
                            }
                        }
                        let pb = wb[p].inflate(CONTACT_TOL_MM);
                        let dl = inv[p].dir(-d);
                        for &s in &samples[o] {
                            let l = inv[p].pt(s);
                            if ray_box(&pb, s, -d, reach) && blocked(&g, p, l, dl, reach) && !g.bvh(p).inside(l) {
                                hits += 1;
                            }
                        }
                        if hits > 0 {
                            res.push((o, hits));
                        }
                    }
                    res
                })
                .collect()
        })
        .collect();

    // Greedy disassembly.
    let mut remaining = active.clone();
    let mut removal: Vec<usize> = Vec::new();
    let mut prec: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut forced = Vec::new();
    let escape = |p: usize, d: V3, remaining: &[bool]| -> f64 {
        let moved = Aabb { lo: wb[p].lo + d * reach, hi: wb[p].hi + d * reach };
        let sweep = wb[p].union(&moved);
        let (plo, _) = proj_range(&wb[p], d);
        let mut s: f64 = 0.0;
        for &o in &ids {
            if o != p && remaining[o] && wb[o].overlaps(&sweep, 0.0) {
                s = s.max(proj_range(&wb[o], d).1 - plo);
            }
        }
        s
    };
    while ids.iter().any(|&i| remaining[i]) {
        let free_dirs = |p: usize, remaining: &[bool]| -> Vec<usize> {
            (0..dirs[p].len()).filter(|&k| blockers[p][k].iter().all(|&(o, _)| !remaining[o])).collect()
        };
        let mut cand: Vec<usize> = ids.iter().copied().filter(|&p| remaining[p] && !free_dirs(p, &remaining).is_empty()).collect();
        if cand.is_empty() {
            // Nothing slides out freely: take the part with the fewest blocking hits.
            let mut best: Option<(usize, usize, f64, usize, usize)> = None;
            for &p in ids.iter().filter(|&&p| remaining[p]) {
                for k in 0..dirs[p].len() {
                    let live: Vec<&(usize, usize)> = blockers[p][k].iter().filter(|&&(o, _)| remaining[o]).collect();
                    let hits: usize = live.iter().map(|x| x.1).sum();
                    let key = (hits, live.len(), size[p]);
                    if best.map(|b| key < (b.0, b.1, b.2)).unwrap_or(true) {
                        best = Some((hits, live.len(), size[p], p, k));
                    }
                }
            }
            let (hits, _, _, p, k) = best.unwrap();
            let d = dirs[p][k];
            let names: Vec<String> = blockers[p][k].iter().filter(|&&(o, _)| remaining[o]).map(|&(o, _)| project.parts[o].name.clone()).collect();
            forced.push(format!("{} taken out along {} through {} ray hits on {} (pin in a bore or press fit)", project.parts[p].name, dir_label(d), hits, names.join(", ")));
            prec[p] = blockers[p][k].iter().filter(|&&(o, _)| !remaining[o]).map(|x| x.0).collect();
            out.removal_dir[p] = d;
            remaining[p] = false;
            removal.push(p);
            continue;
        }
        cand.sort_by(|&a, &b| (!fastener[a], size[a], a).partial_cmp(&(!fastener[b], size[b], b)).unwrap());
        for p in cand {
            let fd = free_dirs(p, &remaining);
            let k = *fd
                .iter()
                .min_by(|&&a, &&b| {
                    let (ea, eb) = (escape(p, dirs[p][a], &remaining), escape(p, dirs[p][b], &remaining));
                    (ea, a).partial_cmp(&(eb, b)).unwrap()
                })
                .unwrap();
            prec[p] = blockers[p][k].iter().map(|x| x.0).collect();
            out.removal_dir[p] = dirs[p][k];
            remaining[p] = false;
            removal.push(p);
        }
    }

    // Assembly: reversed removal, re-ordered to keep a link (and then a tool) together where the
    // precedence allows. p before b for every b in prec[p].
    let mut rank = vec![usize::MAX; n];
    for (k, &p) in removal.iter().rev().enumerate() {
        rank[p] = k;
    }
    let near = |f: usize, o: usize| -> bool {
        if !wb[f].overlaps(&wb[o], 0.5) {
            return false;
        }
        let b = g.bvh(o);
        samples[f].iter().any(|&s| b.nearest(inv[o].pt(s), 0.5).is_some())
    };
    let fasteners: Vec<usize> = ids.iter().copied().filter(|&i| fastener[i]).collect();
    let solids: Vec<usize> = ids.iter().copied().filter(|&i| !fastener[i]).collect();
    let contacts: Vec<Vec<usize>> = fasteners.par_iter().map(|&f| solids.iter().copied().filter(|&o| near(f, o)).collect()).collect();
    let mut link_tools: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for (fi, &f) in fasteners.iter().enumerate() {
        let t = fastener_tool(&project.parts[f].name);
        for &o in &contacts[fi] {
            *link_tools.entry(project.parts[o].link.clone()).or_default().entry(t.clone()).or_default() += 1;
        }
    }
    let top = |m: Option<&BTreeMap<String, usize>>| -> String {
        m.and_then(|m| m.iter().max_by_key(|(k, c)| (**c, std::cmp::Reverse((*k).clone()))).map(|(k, _)| k.clone())).unwrap_or_else(|| "hand".into())
    };
    let link_tool = |l: &str| top(link_tools.get(l));
    // Precedence among solids, direct and through fasteners.
    let mut after: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    for &p in &solids {
        for &b in &prec[p] {
            if !fastener[b] {
                after[p].insert(b);
            }
        }
    }
    for &f in &fasteners {
        let before: Vec<usize> = solids.iter().copied().filter(|&p| prec[p].contains(&f)).collect();
        for &p in &before {
            for &b in &prec[f] {
                if !fastener[b] && b != p {
                    after[p].insert(b);
                }
            }
        }
    }
    let mut indeg = vec![0usize; n];
    for &p in &solids {
        for &b in &after[p] {
            indeg[b] += 1;
        }
    }
    // Links near the root go first where the precedence allows (build outward from the base).
    let depth = |l: &str| -> usize {
        let mut d = 0;
        let mut cur = l.to_string();
        while let Some(j) = project.joints.iter().find(|j| j.child == cur) {
            d += 1;
            cur = j.parent.clone();
            if d > 64 {
                break;
            }
        }
        d
    };
    let key = |p: usize| (depth(&project.parts[p].link), rank[p], p);
    let mut ready: BTreeSet<(usize, usize, usize)> = solids.iter().filter(|&&p| indeg[p] == 0).map(|&p| key(p)).collect();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut cur_link: Option<String> = None;
    let mut cur_tool = String::new();
    while !ready.is_empty() {
        let first_depth = ready.iter().next().unwrap().0;
        let pick = ready
            .iter()
            .find(|k| Some(&project.parts[k.2].link) == cur_link.as_ref())
            .or_else(|| ready.iter().take_while(|k| k.0 == first_depth).find(|k| link_tool(&project.parts[k.2].link) == cur_tool))
            .or_else(|| ready.iter().next())
            .copied()
            .unwrap();
        ready.remove(&pick);
        let p = pick.2;
        let l = project.parts[p].link.clone();
        if cur_link.as_ref() != Some(&l) {
            groups.push(Vec::new());
            cur_tool = link_tool(&l);
            cur_link = Some(l);
        }
        groups.last_mut().unwrap().push(p);
        for &b in &after[p] {
            indeg[b] -= 1;
            if indeg[b] == 0 {
                ready.insert(key(b));
            }
        }
    }
    let mut step_of = vec![usize::MAX; n];
    for (k, gr) in groups.iter().enumerate() {
        for &p in gr {
            step_of[p] = k;
        }
    }
    // Fasteners join the step that completes what they hold.
    let mut step_fast: Vec<Vec<usize>> = vec![Vec::new(); groups.len().max(1)];
    for (fi, &f) in fasteners.iter().enumerate() {
        // Prefer the parts of the fastener's own link when it touches some.
        let own: Vec<usize> = contacts[fi].iter().copied().filter(|&o| project.parts[o].link == project.parts[f].link).collect();
        let held = if own.is_empty() { &contacts[fi] } else { &own };
        let lo = held.iter().chain(solids.iter().filter(|&&p| prec[p].contains(&f))).map(|&p| step_of[p]).max();
        let hi = prec[f].iter().filter(|&&b| !fastener[b]).map(|&b| step_of[b]).min();
        let k = match (lo, hi) {
            (Some(a), Some(b)) if a > b => {
                out.notes.push(format!("{} holds parts of step {} but must go in before step {}; placed in step {}", project.parts[f].name, a + 1, b + 1, a + 1));
                a
            }
            (Some(a), _) => a,
            (None, Some(b)) => b,
            (None, None) => groups.iter().rposition(|gr| gr.iter().any(|&p| project.parts[p].link == project.parts[f].link)).unwrap_or(groups.len().saturating_sub(1)),
        };
        step_fast[k].push(f);
    }
    for v in step_fast.iter_mut() {
        v.sort_by_key(|&f| rank[f]);
    }
    if groups.is_empty() {
        groups.push(Vec::new());
    }
    for (k, gr) in groups.iter().enumerate() {
        let fs = step_fast[k].clone();
        let largest = gr.iter().copied().max_by(|&a, &b| (size[a], std::cmp::Reverse(a)).partial_cmp(&(size[b], std::cmp::Reverse(b))).unwrap()).or_else(|| fs.first().copied());
        let Some(lp) = largest else { continue };
        let mut tools: BTreeMap<String, usize> = BTreeMap::new();
        for &f in &fs {
            *tools.entry(fastener_tool(&project.parts[f].name)).or_default() += 1;
        }
        let tool = top(Some(&tools));
        // A part that is its link's body is fitted onto the parent link.
        let own = &project.parts[lp].link;
        let link = if project.parts[lp].name == *own || gr.iter().any(|&i| project.parts[i].name == *own) {
            project.joints.iter().find(|j| j.child == *own).map(|j| &j.parent).unwrap_or(own)
        } else {
            own
        };
        let others = gr.len().saturating_sub(1);
        let title = if others > 0 {
            format!("Fit {} and {} parts to {}", project.parts[lp].name, others, link)
        } else {
            format!("Fit {} to {}", project.parts[lp].name, link)
        };
        out.steps.push(Step { n: out.steps.len() + 1, parts: gr.clone(), fasteners: fs.clone(), direction: -out.removal_dir[lp], tool, title });
        out.order.extend(gr.iter().copied());
        out.order.extend(fs);
    }

    // Exploded view: links move along the kinematic tree (each with its parent's offset plus its
    // own), then each part along its removal direction, farther for parts that come out early.
    let mut link_parts: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for &i in &ids {
        link_parts.entry(project.parts[i].link.clone()).or_default().push(i);
    }
    let link_box = |l: &str| -> Aabb {
        let mut b = Aabb::EMPTY;
        for &i in link_parts.get(l).map(|v| v.as_slice()).unwrap_or(&[]) {
            b = b.union(&wb[i]);
        }
        b
    };
    let mut link_off: BTreeMap<String, V3> = BTreeMap::new();
    let root = project.root_link();
    fn link_offset(
        p: &Project, l: &str, root: &str, fk: &BTreeMap<String, M4>, link_box: &dyn Fn(&str) -> Aabb, memo: &mut BTreeMap<String, V3>,
        depth: usize, dirs_of: &dyn Fn(&str) -> V3,
    ) -> V3 {
        if let Some(v) = memo.get(l) {
            return *v;
        }
        let v = match p.joints.iter().find(|j| j.child == l) {
            Some(j) if l != root && depth < 64 => {
                let parent = link_offset(p, &j.parent, root, fk, link_box, memo, depth + 1, dirs_of);
                let b = link_box(l);
                let origin = fk.get(&j.parent).copied().unwrap_or(M4::IDENTITY).mul(&j.origin).trans();
                let mut d = if b.is_empty() { V3::ZERO } else { b.centre() - origin };
                if d.len() < 1e-3 * (1.0 + b.size().len()) {
                    d = dirs_of(l);
                }
                parent + d.norm() * (0.3 * b.size().len())
            }
            _ => V3::ZERO,
        };
        memo.insert(l.to_string(), v);
        v
    }
    let dirs_of = |l: &str| -> V3 {
        let s = link_parts.get(l).map(|v| v.iter().fold(V3::ZERO, |a, &i| a + out.removal_dir[i])).unwrap_or(V3::ZERO);
        if s.len() > 1e-9 { s.norm() } else { V3::Z }
    };
    for l in &project.links {
        link_offset(project, l, &root, &fk, &link_box, &mut link_off, 0, &dirs_of);
    }
    let mut removal_rank = vec![0usize; n];
    for (k, &p) in removal.iter().enumerate() {
        removal_rank[p] = k;
    }
    for (l, ps) in &link_parts {
        let mut sorted = ps.clone();
        sorted.sort_by_key(|&p| removal_rank[p]);
        let lsize = link_box(l).size().len();
        let base = link_off.get(l).copied().unwrap_or(V3::ZERO);
        let m = sorted.len().max(1) as f64;
        for (k, &p) in sorted.iter().enumerate() {
            let early = 1.0 - k as f64 / m;
            let own = out.removal_dir[p] * (0.5 * size[p] + 0.25 * lsize * early);
            out.explode[p] = base + own;
        }
    }
    let maxo = ids.iter().map(|&i| out.explode[i].len()).fold(0.0, f64::max);
    let cap = 0.75 * diag;
    if maxo > cap {
        let k = cap / maxo;
        for v in out.explode.iter_mut() {
            *v = *v * k;
        }
        out.notes.push(format!("exploded offsets scaled by {:.2} to stay within {:.0} mm", k, cap));
    }
    let nf = forced.len();
    if nf > 0 {
        out.notes.insert(0, format!("{nf} parts could not slide out freely and were taken out with the fewest blocking hits"));
    }
    out.notes.extend(forced);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::tests::project;
    use crate::math::v3;
    use crate::mesh::Mesh;

    #[test]
    fn tools_from_names() {
        assert_eq!(fastener_tool("screw_M3x8"), "hex key 2.5 mm");
        assert_eq!(fastener_tool("ISO4762 m2.5 x 6"), "hex key 2 mm");
        assert_eq!(fastener_tool("dowel_3x20"), "press");
        assert_eq!(fastener_tool("nut"), "hand");
    }

    #[test]
    fn pin_comes_out_first_along_its_axis() {
        // A block with a 6 x 6 mm square bore built from four boxes, a 2.9 mm radius pin through
        // it, along Z.
        let mut block = Mesh::default();
        for (lo, hi) in [
            (v3(-10.0, -10.0, 0.0), v3(-3.0, 10.0, 10.0)),
            (v3(3.0, -10.0, 0.0), v3(10.0, 10.0, 10.0)),
            (v3(-3.0, -10.0, 0.0), v3(3.0, -3.0, 10.0)),
            (v3(-3.0, 3.0, 0.0), v3(3.0, 10.0, 10.0)),
        ] {
            block.append(&Mesh::cuboid(lo, hi), &M4::IDENTITY);
        }
        let p = project(vec![
            (block, "block", "root", PartClass::Printed),
            (Mesh::cylinder(V3::ZERO, 2.9, 0.0, 12.0, 32), "pin_main", "root", PartClass::Fastener),
            (Mesh::cuboid(v3(-10.0, -10.0, -5.0), v3(10.0, 10.0, 0.0)), "base", "root", PartClass::Printed),
        ]);
        let mats = p.part_matrices(&BTreeMap::new(), &M4::IDENTITY);
        let pl = plan(&p, &mats, &[]);
        // The pin sits on nothing above: out first, upward along its axis.
        assert_eq!(*pl.order.last().unwrap(), 1, "{:?} {:?}", pl.order, pl.notes);
        assert!(pl.removal_dir[1].z > 0.999, "{:?}", pl.removal_dir[1]);
        assert_eq!(pl.order.len(), 3);
        assert!(pl.steps.iter().any(|s| s.fasteners.contains(&1) && s.tool == "press"));
        assert!(pl.explode[1].z > 0.0);
    }
}
