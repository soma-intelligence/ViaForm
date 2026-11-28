//! Cables and bought parts: interfaces the user wrote by hand, not read from a file.

use crate::model::{Contract, Interface, Item, ManualInterface, Origin, Role};
use std::collections::BTreeMap;

/// What a cable is: its ends, each mating a connector on an item.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CableDoc {
    pub ends: Vec<CableEnd>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CableEnd {
    /// The item the end plugs into; empty when the mate is outside the project.
    pub item: String,
    pub connector: String,
    pub pins: BTreeMap<String, String>,
}

/// A cable's interfaces: it requires the connector each end plugs into (an end with no item
/// plugs into something outside the project and requires nothing) and provides each end's
/// pinout as `end.<i>`. `accepted` finds the connector the user accepted for a requirement
/// name; its footprint is copied so the cable compares against the real part.
pub fn cable_interfaces(
    item: &Item,
    doc: &CableDoc,
    accepted: &dyn Fn(&str) -> Option<Contract>,
) -> Vec<(Interface, Contract)> {
    let mut out = Vec::new();
    let mut taken: Vec<String> = Vec::new();
    for (i, end) in doc.ends.iter().enumerate() {
        if !end.item.is_empty() {
            let want = format!("connector.{}", end.connector);
            let footprint = match accepted(&want) {
                Some(Contract::Connector { footprint, .. }) => footprint,
                _ => String::new(),
            };
            let c = Contract::Connector {
                reference: end.connector.clone(),
                footprint,
                at: [0.0, 0.0],
                rot_deg: 0.0,
                pins: end.pins.clone(),
                tol_mm: None,
            };
            // Two ends on the same connector name need distinct requirement names.
            let (name, want_field) = if taken.contains(&want) {
                (format!("end.{i}.{want}"), Some(want.clone()))
            } else {
                (want.clone(), None)
            };
            taken.push(want);
            out.push((
                Interface {
                    item: item.id.clone(),
                    name,
                    role: Role::Requires,
                    contract: c.sha(),
                    from: Some(end.item.clone()),
                    want: want_field,
                    origin: Origin::Manual,
                },
                c,
            ));
        }
    }
    for (i, end) in doc.ends.iter().enumerate() {
        let c = Contract::Pinout { part: end.connector.clone(), pins: end.pins.clone() };
        out.push((
            Interface {
                item: item.id.clone(),
                name: format!("end.{i}"),
                role: Role::Provides,
                contract: c.sha(),
                from: None,
                want: None,
                origin: Origin::Manual,
            },
            c,
        ));
    }
    out
}

/// The interfaces the user wrote by hand on an item: bought parts, board height envelopes.
pub fn manual_interfaces(item: &Item) -> Vec<(Interface, Contract)> {
    item.manual
        .iter()
        .map(|m: &ManualInterface| {
            let i = Interface {
                item: item.id.clone(),
                name: m.name.clone(),
                role: m.role,
                contract: m.contract.sha(),
                from: None,
                want: None,
                origin: Origin::Manual,
            };
            (i, m.contract.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ItemKind;

    fn pins(list: &[(&str, &str)]) -> BTreeMap<String, String> {
        list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn item(id: &str, kind: ItemKind) -> Item {
        Item {
            id: id.into(),
            kind,
            name: id.into(),
            sources: vec![],
            uses: vec![],
            origin: None,
            accepted: BTreeMap::new(),
            manual: vec![],
        }
    }

    fn doc() -> CableDoc {
        CableDoc {
            ends: vec![
                CableEnd { item: "handkit.hk-md-l".into(), connector: "J1".into(), pins: pins(&[("1", "VCC"), ("2", "GND")]) },
                CableEnd { item: "handkit.hk-hub".into(), connector: "J4".into(), pins: pins(&[("1", "VCC"), ("2", "GND")]) },
            ],
        }
    }

    #[test]
    fn cable_requires_both_mating_connectors() {
        let cable = item("handkit.cable-a", ItemKind::Cable);
        let out = cable_interfaces(&cable, &doc(), &|_| None);
        let reqs: Vec<_> = out.iter().filter(|(i, _)| i.role == Role::Requires).collect();
        assert_eq!(reqs.len(), 2);
        assert_eq!((reqs[0].0.name.as_str(), reqs[0].0.from.as_deref()), ("connector.J1", Some("handkit.hk-md-l")));
        assert_eq!((reqs[1].0.name.as_str(), reqs[1].0.from.as_deref()), ("connector.J4", Some("handkit.hk-hub")));
        for (i, c) in &reqs {
            assert_eq!((i.origin, i.item.as_str(), i.contract.as_str()), (Origin::Manual, "handkit.cable-a", c.sha().as_str()));
            assert!(matches!(c, Contract::Connector { .. }));
        }
        let Contract::Connector { reference, footprint, pins: p, .. } = &reqs[0].1 else { panic!() };
        assert_eq!((reference.as_str(), footprint.as_str()), ("J1", ""));
        assert_eq!(p["2"], "GND");
        let provides: Vec<_> = out.iter().filter(|(i, _)| i.role == Role::Provides).collect();
        assert_eq!(provides.len(), 2);
        assert_eq!(provides[0].0.name, "end.0");
        assert_eq!(provides[1].0.name, "end.1");
        assert_eq!(provides[1].1, Contract::Pinout { part: "J4".into(), pins: pins(&[("1", "VCC"), ("2", "GND")]) });
    }

    #[test]
    fn an_end_with_no_item_requires_nothing() {
        let mut d = doc();
        d.ends[1].item = String::new();
        let out = cable_interfaces(&item("c", ItemKind::Cable), &d, &|_| None);
        assert_eq!(out.iter().filter(|(i, _)| i.role == Role::Requires).count(), 1);
        assert_eq!(out.iter().filter(|(i, _)| i.role == Role::Provides).count(), 2);
    }

    #[test]
    fn the_footprint_comes_from_the_accepted_connector() {
        let acc = Contract::Connector {
            reference: "J1".into(),
            footprint: "JST-PH-2".into(),
            at: [1.0, 2.0],
            rot_deg: 0.0,
            pins: BTreeMap::new(),
            tol_mm: None,
        };
        let out = cable_interfaces(&item("c", ItemKind::Cable), &doc(), &|n| (n == "connector.J1").then(|| acc.clone()));
        let fp = |k: usize| match &out.iter().filter(|(i, _)| i.role == Role::Requires).nth(k).unwrap().1 {
            Contract::Connector { footprint, .. } => footprint.clone(),
            c => panic!("{c:?}"),
        };
        assert_eq!(fp(0), "JST-PH-2");
        assert_eq!(fp(1), "");
    }

    #[test]
    fn two_ends_on_the_same_connector_name_get_distinct_requirement_names() {
        let mut d = doc();
        d.ends[1].connector = "J1".into();
        let out = cable_interfaces(&item("c", ItemKind::Cable), &d, &|_| None);
        let reqs: Vec<_> = out.iter().filter(|(i, _)| i.role == Role::Requires).map(|(i, _)| i).collect();
        assert_ne!(reqs[0].name, reqs[1].name);
        assert_eq!(reqs[1].want.as_deref(), Some("connector.J1"));
        assert_eq!(reqs[0].want, None);
    }

    #[test]
    fn manual_interfaces_carry_the_item_manual_list() {
        let mut it = item("lib.feetech-sts3215", ItemKind::Bought);
        let env = Contract::Envelope { min: [0.0; 3], max: [45.2, 24.7, 35.0], clearance_mm: None };
        it.manual = vec![ManualInterface { name: "envelope".into(), role: Role::Provides, contract: env.clone() }];
        let out = manual_interfaces(&it);
        assert_eq!(out.len(), 1);
        let (i, c) = &out[0];
        assert_eq!((i.name.as_str(), i.role, i.origin, i.item.as_str()), ("envelope", Role::Provides, Origin::Manual, "lib.feetech-sts3215"));
        assert_eq!((i.contract.as_str(), c), (env.sha().as_str(), &env));
        assert!(i.from.is_none());
    }
}
