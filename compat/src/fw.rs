//! Firmware reader: constants and pin bindings read from Rust source with a token scan
//! (no regex, no new dependency), and the interfaces a firmware item provides and requires.

use crate::model::{Contract, Interface, Item, Origin, Role};
use std::collections::BTreeMap;

/// What the scan found in a firmware folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FirmwareFacts {
    /// `FW_VERSION`, the firmware's own build number.
    pub fw_version: Option<u32>,
    /// Protocol name to (`VERSION`, `MAX_PAYLOAD`).
    pub protocols: BTreeMap<String, (u32, Option<u32>)>,
    /// `N_UNITS`.
    pub units: Option<u32>,
    /// `GPIO<n>` to what the source names it.
    pub pins: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Id(String),
    Num(String),
    /// `::`
    Path,
    P(char),
}

/// Split Rust source into identifiers, numbers and punctuation. Comments, string and char
/// literals are dropped; lifetimes lose their tick.
fn tokenize(src: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == '/' && c.get(i + 1) == Some(&'/') {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if ch == '/' && c.get(i + 1) == Some(&'*') {
            let mut depth = 1;
            i += 2;
            while depth > 0 {
                match (c.get(i), c.get(i + 1)) {
                    (None, _) => return Err("unterminated block comment".into()),
                    (Some('/'), Some('*')) => {
                        depth += 1;
                        i += 2;
                    }
                    (Some('*'), Some('/')) => {
                        depth -= 1;
                        i += 2;
                    }
                    _ => i += 1,
                }
            }
        } else if ch == '"' {
            i = skip_string(&c, i + 1)?;
        } else if ch == 'r' && raw_string_start(&c, i).is_some() {
            let hashes = raw_string_start(&c, i).unwrap_or(0);
            i = skip_raw_string(&c, i + 2 + hashes, hashes)?;
        } else if ch == '\'' {
            // A char literal is `'x'` or `'\..'`; anything else is a lifetime.
            if c.get(i + 1) == Some(&'\\') {
                i += 2;
                while i < c.len() && c[i] != '\'' {
                    i += 1;
                }
                if i >= c.len() {
                    return Err("unterminated char literal".into());
                }
                i += 1;
            } else if c.get(i + 2) == Some(&'\'') {
                i += 3;
            } else {
                i += 1;
            }
        } else if ch.is_alphabetic() || ch == '_' {
            let st = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            out.push(Tok::Id(c[st..i].iter().collect()));
        } else if ch.is_ascii_digit() {
            let st = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            out.push(Tok::Num(c[st..i].iter().collect()));
        } else if ch == ':' && c.get(i + 1) == Some(&':') {
            out.push(Tok::Path);
            i += 2;
        } else {
            out.push(Tok::P(ch));
            i += 1;
        }
    }
    Ok(out)
}

/// `r"`, `r#"`, `r##"` and so on: the number of hashes, when a raw string starts at `i`.
fn raw_string_start(c: &[char], i: usize) -> Option<usize> {
    if i > 0 && (c[i - 1].is_alphanumeric() || c[i - 1] == '_') {
        return None;
    }
    let mut n = 0;
    while c.get(i + 1 + n) == Some(&'#') {
        n += 1;
    }
    (c.get(i + 1 + n) == Some(&'"')).then_some(n)
}

fn skip_string(c: &[char], mut i: usize) -> Result<usize, String> {
    while i < c.len() {
        match c[i] {
            '\\' => i += 2,
            '"' => return Ok(i + 1),
            _ => i += 1,
        }
    }
    Err("unterminated string literal".into())
}

/// `i` is the first char after the opening quote.
fn skip_raw_string(c: &[char], mut i: usize, hashes: usize) -> Result<usize, String> {
    while i < c.len() {
        if c[i] == '"' && (0..hashes).all(|k| c.get(i + 1 + k) == Some(&'#')) {
            return Ok(i + 1 + hashes);
        }
        i += 1;
    }
    Err("unterminated raw string literal".into())
}

/// The value of an integer literal such as `5`, `192usize`, `1_000` or `0x0500`.
fn int_literal(lit: &str) -> Option<u32> {
    let l: String = lit.chars().filter(|c| *c != '_').collect();
    let (radix, body) = match l.get(..2) {
        Some("0x") => (16, &l[2..]),
        Some("0b") => (2, &l[2..]),
        Some("0o") => (8, &l[2..]),
        _ => (10, &l[..]),
    };
    let digits: String = body.chars().take_while(|c| c.is_digit(radix)).collect();
    let rest = &body[digits.len()..];
    // Only a type suffix may follow the digits.
    let suffix_ok = rest.is_empty()
        || ["u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "isize"].contains(&rest);
    if digits.is_empty() || !suffix_ok {
        return None;
    }
    u32::from_str_radix(&digits, radix).ok()
}

/// `pub const NAME: <type> = <integer literal>;` at token `i`: the name and the value. A
/// constant defined from other constants or an expression gives `None`.
fn const_at(t: &[Tok], i: usize) -> Option<(&str, u32)> {
    match t.get(i..i + 8)? {
        [Tok::Id(p), Tok::Id(c), Tok::Id(name), Tok::P(':'), Tok::Id(_), Tok::P('='), Tok::Num(v), Tok::P(';')]
            if p == "pub" && c == "const" =>
        {
            int_literal(v).map(|n| (name.as_str(), n))
        }
        _ => None,
    }
}

/// The number of unmatched `(` and `[` between the start of the statement and token `i`.
fn enclosing_groups(t: &[Tok], i: usize) -> usize {
    let (mut j, mut open) = (i, 0usize);
    while j > 0 {
        j -= 1;
        match &t[j] {
            Tok::P(')') | Tok::P(']') => {
                let mut depth = 1;
                while depth > 0 && j > 0 {
                    j -= 1;
                    match &t[j] {
                        Tok::P(')') | Tok::P(']') => depth += 1,
                        Tok::P('(') | Tok::P('[') => depth -= 1,
                        _ => {}
                    }
                }
            }
            Tok::P('(') | Tok::P('[') => open += 1,
            Tok::P(';') | Tok::P('{') | Tok::P('}') => break,
            _ => {}
        }
    }
    open
}

/// The name for the pin at token `i` (the `PIN_<n>` token): the nearest `<field>:` or
/// `let [mut] <name>` before it in the same statement.
fn pin_name(t: &[Tok], i: usize, n: &str) -> String {
    // How many calls or arrays the pin sits inside, within its statement. A comma only ends
    // the search at the statement's own level (struct fields), never inside call arguments.
    let depth = enclosing_groups(t, i);
    let mut j = i;
    let mut open = 0usize; // unmatched `(` and `[` passed while walking back
    while j > 0 {
        j -= 1;
        match &t[j] {
            Tok::P(')') | Tok::P(']') => {
                // Skip a balanced group that closed before the pin.
                let mut depth = 1;
                while depth > 0 && j > 0 {
                    j -= 1;
                    match &t[j] {
                        Tok::P(')') | Tok::P(']') => depth += 1,
                        Tok::P('(') | Tok::P('[') => depth -= 1,
                        _ => {}
                    }
                }
            }
            Tok::P('(') | Tok::P('[') => open += 1,
            Tok::P(';') | Tok::P('{') | Tok::P('}') => break,
            Tok::P(',') if open == depth => break,
            Tok::Id(name) if matches!(t.get(j + 1), Some(Tok::P(':'))) && name != "let" => {
                return name.clone();
            }
            Tok::Id(l) if l == "let" => {
                let k = match t.get(j + 1) {
                    Some(Tok::Id(m)) if m == "mut" => j + 2,
                    _ => j + 1,
                };
                if let Some(Tok::Id(name)) = t.get(k) {
                    return name.clone();
                }
                break;
            }
            _ => {}
        }
    }
    format!("pin{n}")
}

/// The protocol name for a source path: the components after `src`, `.rs` and `mod` dropped,
/// joined with dots (`src/r5/link.rs` gives `r5.link`, `src/host.rs` gives `host`).
fn protocol_name(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let rest = match parts.iter().position(|p| *p == "src") {
        Some(k) => &parts[k + 1..],
        None => &parts[..],
    };
    let mut names: Vec<&str> = rest.to_vec();
    if let Some(last) = names.pop() {
        let stem = last.strip_suffix(".rs").unwrap_or(last);
        if stem != "mod" || names.is_empty() {
            names.push(stem);
        }
    }
    names.join(".")
}

/// Read the protocol versions, unit count, firmware version and pin bindings out of a
/// firmware folder (relative path to source text). Only `.rs` files are read. When two files
/// bind the same pin differently the first in path order wins.
pub fn read_firmware(files: &BTreeMap<String, String>) -> Result<FirmwareFacts, String> {
    let mut facts = FirmwareFacts::default();
    for (path, src) in files.iter().filter(|(p, _)| p.ends_with(".rs")) {
        let t = tokenize(src).map_err(|e| format!("{path}: {e}"))?;
        let (mut version, mut payload) = (None, None);
        for i in 0..t.len() {
            if let Some((name, n)) = const_at(&t, i) {
                match name {
                    "VERSION" => version = version.or(Some(n)),
                    "MAX_PAYLOAD" => payload = payload.or(Some(n)),
                    "N_UNITS" => facts.units = facts.units.or(Some(n)),
                    "FW_VERSION" => facts.fw_version = facts.fw_version.or(Some(n)),
                    _ => {}
                }
            }
            if let [Tok::Id(p), Tok::P('.'), Tok::Id(pin)] = &t[i..(i + 3).min(t.len())] {
                let n = pin.strip_prefix("PIN_").filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
                if let (true, Some(n)) = (p == "p", n) {
                    facts.pins.entry(format!("GPIO{n}")).or_insert_with(|| pin_name(&t, i, n));
                }
            }
        }
        if let Some(v) = version {
            facts.protocols.entry(protocol_name(path)).or_insert((v, payload));
        }
    }
    Ok(facts)
}

fn interface(item: &Item, name: String, role: Role, c: &Contract, from: Option<String>, origin: Origin) -> Interface {
    Interface { item: item.id.clone(), name, role, contract: c.sha(), from, want: None, origin }
}

/// What a firmware item provides (each protocol, the unit count) and requires (the pins it
/// drives, from every board it uses). `accepted` finds the pinout the user accepted for a
/// requirement name.
pub fn firmware_interfaces(
    item: &Item,
    facts: &FirmwareFacts,
    accepted: &dyn Fn(&str) -> Option<Contract>,
) -> Vec<(Interface, Contract)> {
    let mut out = Vec::new();
    for (name, (version, max_payload)) in &facts.protocols {
        let c = Contract::Protocol {
            name: name.clone(),
            version: *version,
            max_payload: *max_payload,
            accepts: None,
            payload_needed: None,
        };
        out.push((interface(item, format!("protocol.{name}"), Role::Provides, &c, None, Origin::Extracted), c));
    }
    if let Some(n) = facts.units {
        let c = Contract::Count { what: "units".into(), n, at_least: None };
        out.push((interface(item, "count.units".into(), Role::Provides, &c, None, Origin::Extracted), c));
    }
    for u in item.uses.iter().filter(|u| u.interface.starts_with("pinout.")) {
        let (c, origin) = match accepted(&u.interface) {
            Some(Contract::Pinout { part, pins }) => {
                let used = pins.into_iter().filter(|(k, _)| facts.pins.contains_key(k)).collect();
                (Contract::Pinout { part, pins: used }, Origin::Accepted)
            }
            _ => (Contract::Pinout { part: String::new(), pins: BTreeMap::new() }, Origin::Extracted),
        };
        out.push((interface(item, u.interface.clone(), Role::Requires, &c, Some(u.item.clone()), origin), c));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ItemKind, Origin, Role, Use};

    const LINK: &str = include_str!("../tests/fixtures/fw/fw-core/src/r5/link.rs");
    const MOD: &str = include_str!("../tests/fixtures/fw/fw-core/src/r5/mod.rs");
    const HK_MD: &str = include_str!("../tests/fixtures/fw/fw-pico/src/bin/hk_md.rs");
    const HK_HUB: &str = include_str!("../tests/fixtures/fw/fw-pico/src/bin/hk_hub.rs");

    fn files(list: &[(&str, &str)]) -> BTreeMap<String, String> {
        list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn core_files() -> BTreeMap<String, String> {
        files(&[("src/r5/link.rs", LINK), ("src/r5/mod.rs", MOD)])
    }

    fn fw_item(uses: Vec<Use>) -> Item {
        Item {
            id: "handkit.hk-md".into(),
            kind: ItemKind::Firmware,
            name: "hk-md".into(),
            sources: vec![],
            uses,
            origin: None,
            accepted: BTreeMap::new(),
            manual: vec![],
        }
    }

    #[test]
    fn r5_link_gives_protocol_5_with_192_bytes_and_12_units() {
        let f = read_firmware(&core_files()).unwrap();
        assert_eq!(f.protocols["r5.link"], (5, Some(192)));
        assert_eq!(f.units, Some(12));
        assert_eq!(f.fw_version, Some(0x0500));
        assert_eq!(f.protocols.len(), 1, "{:?}", f.protocols);
    }

    #[test]
    fn hk_md_pins_are_read_from_the_binary() {
        let f = read_firmware(&files(&[("src/bin/hk_md.rs", HK_MD)])).unwrap();
        let p = |k: &str| f.pins.get(k).map(String::as_str);
        assert_eq!(p("GPIO6"), Some("enc_do"));
        assert_eq!(p("GPIO4"), Some("enc_cs"));
        assert_eq!(p("GPIO5"), Some("enc_clk"));
        assert_eq!(p("GPIO12"), Some("de"));
        assert!(p("GPIO0").is_some() && p("GPIO1").is_some());
        assert_eq!(p("GPIO0"), Some("uart0"));
        assert_eq!(p("GPIO26"), Some("ch_a"));
        assert_eq!(f.pins.len(), 17, "{:?}", f.pins);
    }

    #[test]
    fn hk_hub_struct_field_pins() {
        let f = read_firmware(&files(&[("src/bin/hk_hub.rs", HK_HUB)])).unwrap();
        assert_eq!(f.pins["GPIO2"], "de");
        assert_eq!(f.pins["GPIO6"], "estop");
        assert_eq!(f.pins["GPIO3"], "run");
        assert_eq!(f.pins["GPIO0"], "uart0");
    }

    #[test]
    fn constants_from_other_constants_are_skipped_and_comments_ignored() {
        let src = "// pub const VERSION: u8 = 9;\n/* pub const N_UNITS: usize = 3; */\n\
                   pub const VERSION: u8 = BASE + 1;\npub const MAX_PAYLOAD: usize = 64;\n\
                   pub const N_UNITS: usize = 2 * 6;\nconst S: &str = \"pub const N_UNITS: usize = 7;\";\n\
                   pub const FW_VERSION: u16 = 0x0102;\n";
        let f = read_firmware(&files(&[("src/host.rs", src)])).unwrap();
        assert!(f.protocols.is_empty(), "{:?}", f.protocols);
        assert_eq!(f.units, None);
        assert_eq!(f.fw_version, Some(0x0102));
    }

    #[test]
    fn protocol_name_comes_from_the_path() {
        let src = "pub const VERSION: u8 = 2;\n";
        let f = read_firmware(&files(&[("src/host.rs", src), ("src/r5/mod.rs", src), ("fw/src/a/b.rs", src)])).unwrap();
        let names: Vec<_> = f.protocols.keys().cloned().collect();
        assert_eq!(names, ["a.b", "host", "r5"]);
        assert_eq!(f.protocols["host"], (2, None));
    }

    #[test]
    fn a_pin_without_a_name_is_called_pin_n() {
        let f = read_firmware(&files(&[("src/main.rs", "fn main() { init(p.PIN_9); }")])).unwrap();
        assert_eq!(f.pins["GPIO9"], "pin9");
    }

    #[test]
    fn unterminated_string_is_an_error() {
        assert!(read_firmware(&files(&[("src/main.rs", "const A: &str = \"abc;")])).is_err());
    }

    fn sha_of(item: &Item, f: &FirmwareFacts, name: &str) -> String {
        firmware_interfaces(item, f, &|_| None)
            .into_iter()
            .find(|(i, _)| i.name == name)
            .map(|(i, _)| i.contract)
            .unwrap()
    }

    #[test]
    fn same_source_same_fingerprints_and_a_changed_const_moves_them() {
        let item = fw_item(vec![]);
        let a = read_firmware(&core_files()).unwrap();
        let b = read_firmware(&core_files()).unwrap();
        assert_eq!(sha_of(&item, &a, "protocol.r5.link"), sha_of(&item, &b, "protocol.r5.link"));
        let edited = LINK.replace("pub const MAX_PAYLOAD: usize = 192;", "pub const MAX_PAYLOAD: usize = 128;");
        assert_ne!(edited, LINK);
        let c = read_firmware(&files(&[("src/r5/link.rs", &edited), ("src/r5/mod.rs", MOD)])).unwrap();
        assert_eq!(c.protocols["r5.link"], (5, Some(128)));
        assert_ne!(sha_of(&item, &a, "protocol.r5.link"), sha_of(&item, &c, "protocol.r5.link"));
        assert_eq!(sha_of(&item, &a, "count.units"), sha_of(&item, &c, "count.units"));
    }

    #[test]
    fn firmware_provides_protocol_and_unit_count() {
        let f = read_firmware(&core_files()).unwrap();
        let out = firmware_interfaces(&fw_item(vec![]), &f, &|_| None);
        assert_eq!(out.len(), 2);
        let (pi, pc) = &out[0];
        assert_eq!((pi.name.as_str(), pi.role, pi.origin), ("protocol.r5.link", Role::Provides, Origin::Extracted));
        assert_eq!(pi.item, "handkit.hk-md");
        assert_eq!(pi.contract, pc.sha());
        assert_eq!(
            *pc,
            Contract::Protocol { name: "r5.link".into(), version: 5, max_payload: Some(192), accepts: None, payload_needed: None }
        );
        assert_eq!(out[1].0.name, "count.units");
        assert_eq!(out[1].1, Contract::Count { what: "units".into(), n: 12, at_least: None });
    }

    fn pinout(pins: &[&str]) -> Contract {
        Contract::Pinout { part: "U1".into(), pins: pins.iter().map(|p| (p.to_string(), format!("net_{p}"))).collect() }
    }

    #[test]
    fn firmware_requires_the_accepted_pinout_on_used_pins_only() {
        let f = read_firmware(&files(&[("src/bin/hk_md.rs", HK_MD)])).unwrap();
        let all: Vec<String> = (0..30).map(|n| format!("GPIO{n}")).collect();
        let all_refs: Vec<&str> = all.iter().map(String::as_str).collect();
        let accepted = pinout(&all_refs);
        let item = fw_item(vec![Use { item: "handkit.board".into(), interface: "pinout.U1".into() }]);
        let out = firmware_interfaces(&item, &f, &|n| (n == "pinout.U1").then(|| accepted.clone()));
        let (i, c) = out.iter().find(|(i, _)| i.role == Role::Requires).unwrap();
        assert_eq!((i.name.as_str(), i.from.as_deref(), i.origin), ("pinout.U1", Some("handkit.board"), Origin::Accepted));
        assert_eq!(i.contract, c.sha());
        let Contract::Pinout { part, pins } = c else { panic!("{c:?}") };
        assert_eq!(part, "U1");
        let got: Vec<&str> = pins.keys().map(String::as_str).collect();
        let want: Vec<&str> = f.pins.keys().map(String::as_str).collect();
        assert_eq!(got, want);
        assert_eq!(pins.len(), 17);
        assert_eq!(pins["GPIO6"], "net_GPIO6");
        assert!(!pins.contains_key("GPIO7"));
    }

    #[test]
    fn with_nothing_accepted_the_requirement_is_empty_and_extracted() {
        let f = read_firmware(&files(&[("src/bin/hk_md.rs", HK_MD)])).unwrap();
        let item = fw_item(vec![
            Use { item: "handkit.board".into(), interface: "pinout.U1".into() },
            Use { item: "handkit.board".into(), interface: "mount".into() },
        ]);
        let out = firmware_interfaces(&item, &f, &|_| None);
        let reqs: Vec<_> = out.iter().filter(|(i, _)| i.role == Role::Requires).collect();
        assert_eq!(reqs.len(), 1, "only pinout uses become requirements");
        assert_eq!(reqs[0].0.origin, Origin::Extracted);
        assert_eq!(reqs[0].1, Contract::Pinout { part: String::new(), pins: BTreeMap::new() });
    }
}
