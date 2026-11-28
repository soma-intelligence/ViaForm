//! Compatibility edges: one per requirement, with a state, a reason and the evidence used.

use crate::compare::{kind_word, match_required, Verdict};
use crate::model::{version_ref, Contract, Evidence, Item, ItemKind, ItemState, Origin, Outcome, Role};
use crate::Entries;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EdgeState {
    Verified,
    Compatible,
    Broken,
    Unknown,
}

/// One requirement of one item version, checked against the provider it points at.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Edge {
    /// Version ref of the requirer.
    pub requirer: String,
    /// Version ref of the provider; none when the provider item is gone.
    pub provider: Option<String>,
    pub requirer_item: String,
    pub provider_item: Option<String>,
    pub interface: String,
    pub state: EdgeState,
    pub reason: Option<String>,
    /// Sha of the evidence the state rests on.
    pub evidence: Option<String>,
    /// Why a broken edge is broken: `contract` (the contracts differ), `evidence` (the latest
    /// check of these versions failed) or `missing` (the provider or its interface is gone).
    /// None when the edge is not broken.
    pub cause: Option<&'static str>,
    /// True when `compat.accept` can fix the edge: it is broken by its contract, the requirement
    /// is the contract a part or an assembly accepted, and the provider still offers what it wants.
    pub acceptable: bool,
}

/// Everything the edges of one moment need: one commit, or the working copy.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub items: BTreeMap<String, Item>,
    pub states: BTreeMap<String, ItemState>,
    pub contracts: BTreeMap<String, Contract>,
    pub evidence: Vec<Evidence>,
}

impl View {
    /// The entries of one commit plus every evidence record known project wide. Evidence
    /// that is in both is counted once.
    pub fn from_entries(e: &Entries, all_evidence: &[Evidence]) -> View {
        let mut seen = BTreeSet::new();
        let mut evidence = Vec::new();
        for x in e.evidence.values().chain(all_evidence) {
            if seen.insert(x.sha()) {
                evidence.push(x.clone());
            }
        }
        View { items: e.items.clone(), states: e.states.clone(), contracts: e.contracts.clone(), evidence }
    }

    /// The version ref of an item in this view.
    pub fn vref(&self, item: &str) -> Option<String> {
        self.states.get(item).map(|s| version_ref(item, &s.source_hash))
    }
}

/// The newest evidence (by date; a failure wins a tie) whose inputs hold both refs.
fn newest_evidence<'a>(v: &'a View, a: &str, b: &str) -> Option<&'a Evidence> {
    v.evidence
        .iter()
        .filter(|x| x.inputs.iter().any(|i| i == a) && x.inputs.iter().any(|i| i == b))
        .max_by_key(|x| (x.date, x.result == Outcome::Fail))
}

/// One edge per requirement of every item in the view.
pub fn edges_of(v: &View) -> Vec<Edge> {
    let lookup = |sha: &str| v.contracts.get(sha).cloned();
    let mut out = Vec::new();
    for (id, state) in &v.states {
        let Some(item) = v.items.get(id) else { continue };
        let requirer = version_ref(id, &state.source_hash);
        for req in state.interfaces.iter().filter(|i| i.role == Role::Requires) {
            let provider_item = req.from.clone();
            let provider = provider_item.as_deref().and_then(|p| v.items.get(p).zip(v.states.get(p)));
            let provider_ref = provider_item.as_deref().and_then(|p| v.vref(p)).filter(|_| provider.is_some());
            let verdict = match (&provider_item, provider) {
                (None, _) => Verdict::Unknown(format!("{} names no provider item", req.name)),
                (Some(p), prov) => match_required(req, kind_word(item.kind), prov, p, &lookup),
            };
            let evidence = provider_ref.as_deref().and_then(|p| newest_evidence(v, &requirer, p));
            let want = req.want.as_deref().unwrap_or(&req.name);
            let offered = provider.is_some_and(|(_, s)| s.interfaces.iter().any(|i| i.role == Role::Provides && i.name == want));
            let mut cause = None;
            let (state, reason) = match verdict {
                Verdict::Incompatible(r) => {
                    cause = Some(if offered { "contract" } else { "missing" });
                    (EdgeState::Broken, Some(r))
                }
                Verdict::Compatible | Verdict::Unknown(_) => {
                    let unknown = match &verdict {
                        Verdict::Unknown(r) => Some(r.clone()),
                        _ => None,
                    };
                    match (evidence.map(|x| x.result), unknown) {
                        (Some(Outcome::Fail), _) => {
                            cause = Some("evidence");
                            let check = evidence.map(|x| x.check.as_str()).unwrap_or("");
                            (EdgeState::Broken, Some(format!("{check} failed for these versions")))
                        }
                        (Some(Outcome::Pass), _) => (EdgeState::Verified, None),
                        (None, None) => (EdgeState::Compatible, None),
                        (None, Some(r)) => (EdgeState::Unknown, Some(r)),
                    }
                }
            };
            out.push(Edge {
                requirer: requirer.clone(),
                provider: provider_ref,
                requirer_item: id.clone(),
                provider_item,
                interface: req.name.clone(),
                state,
                reason,
                evidence: evidence.map(|x| x.sha()),
                // A firmware's pins come from its source and a cable's from its ends: accepting
                // changes neither, so only parts and assemblies can accept.
                acceptable: cause == Some("contract") && req.origin == Origin::Accepted && matches!(item.kind, ItemKind::Part | ItemKind::Assembly),
                cause,
            });
        }
    }
    out
}
