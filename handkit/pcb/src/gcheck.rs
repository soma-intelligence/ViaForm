//! Structural reader for the fabrication files: Gerber (RS-274X) and Excellon. It does not
//! render; it checks the header, that every aperture is defined before use, that regions are
//! closed, that coordinates parse, and the end of file, and counts operations.

use serde_json::{json, Value};
use std::collections::BTreeSet;

pub fn check(name: &str, body: &str) -> Value {
    if name.ends_with(".drl") { excellon(body) } else { gerber(body) }
}

pub fn gerber(body: &str) -> Value {
    let mut errors: Vec<String> = vec![];
    let mut defined: BTreeSet<u32> = BTreeSet::new();
    let (mut ops, mut flashes, mut regions, mut in_region) = (0usize, 0usize, 0usize, false);
    let (mut fs, mut mo, mut end) = (false, false, false);
    let mut current: Option<u32> = None;
    for raw in body.lines() {
        let l = raw.trim();
        if l.is_empty() || l.starts_with("G04") {
            continue;
        }
        if end {
            errors.push(format!("content after M02: {l}"));
        }
        if l.starts_with("%FSLA") {
            fs = true;
        } else if l == "%MOMM*%" {
            mo = true;
        } else if let Some(rest) = l.strip_prefix("%ADD") {
            let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            match n.parse::<u32>() {
                Ok(d) if d >= 10 => {
                    defined.insert(d);
                }
                _ => errors.push(format!("bad aperture definition {l}")),
            }
        } else if l.starts_with('%') {
            if !l.ends_with("*%") {
                errors.push(format!("unterminated extended command {l}"));
            }
        } else if l == "G36*" {
            if in_region {
                errors.push("G36 inside a region".into());
            }
            in_region = true;
        } else if l == "G37*" {
            if !in_region {
                errors.push("G37 without G36".into());
            }
            in_region = false;
            regions += 1;
        } else if l == "M02*" {
            end = true;
        } else if !l.ends_with('*') {
            errors.push(format!("missing *: {l}"));
        } else {
            let s = &l[..l.len() - 1];
            // Aperture selection: Dnn alone (optionally after G54).
            let sel = s.strip_prefix("G54").unwrap_or(s);
            if let Some(d) = sel.strip_prefix('D') {
                if let Ok(d) = d.parse::<u32>() {
                    if d >= 10 {
                        if !defined.contains(&d) {
                            errors.push(format!("aperture D{d} used before it is defined"));
                        }
                        current = Some(d);
                        continue;
                    }
                }
            }
            if s.ends_with("D01") || s.ends_with("D02") || s.ends_with("D03") {
                for (axis, next) in [('X', 'Y'), ('Y', 'D'), ('I', 'J'), ('J', 'D')] {
                    if let Some(i) = s.find(axis) {
                        let tail = &s[i + 1..];
                        let num: String = tail.chars().take_while(|c| *c == '-' || c.is_ascii_digit()).collect();
                        if num.is_empty() || num.parse::<i64>().is_err() {
                            errors.push(format!("bad {axis} coordinate in {l}"));
                        }
                        let _ = next;
                    }
                }
                if s.ends_with("D03") {
                    flashes += 1;
                    if current.is_none() {
                        errors.push("flash with no aperture selected".into());
                    }
                } else if s.ends_with("D01") && !in_region && current.is_none() {
                    errors.push("draw with no aperture selected".into());
                }
                ops += 1;
            } else if !matches!(s, "G01" | "G02" | "G03" | "G75" | "G74") {
                errors.push(format!("unknown statement {l}"));
            }
        }
    }
    if !fs {
        errors.push("no %FSLA format statement".into());
    }
    if !mo {
        errors.push("no %MOMM unit statement".into());
    }
    if !end {
        errors.push("no M02 end".into());
    }
    if in_region {
        errors.push("region left open".into());
    }
    errors.truncate(20);
    json!({"ok": errors.is_empty(), "apertures": defined.len(), "operations": ops, "flashes": flashes, "regions": regions, "errors": errors})
}

pub fn excellon(body: &str) -> Value {
    let mut errors: Vec<String> = vec![];
    let lines: Vec<&str> = body.lines().map(str::trim).collect();
    if lines.first() != Some(&"M48") {
        errors.push("does not start with M48".into());
    }
    if !lines.contains(&"METRIC") {
        errors.push("no METRIC".into());
    }
    if lines.last() != Some(&"M30") {
        errors.push("does not end with M30".into());
    }
    let mut tools: BTreeSet<String> = BTreeSet::new();
    let mut hits = 0;
    let mut header = true;
    for l in &lines {
        if *l == "%" {
            header = false;
            continue;
        }
        if header {
            if l.starts_with('T') && l.contains('C') {
                tools.insert(l.split('C').next().unwrap().to_string());
            }
            continue;
        }
        if l.starts_with('T') && *l != "T0" && !tools.contains(*l) {
            errors.push(format!("tool {l} not defined"));
        }
        if l.starts_with('X') {
            let ok = l[1..].split('Y').all(|v| v.parse::<f64>().is_ok()) && l.contains('Y');
            if !ok {
                errors.push(format!("bad hit {l}"));
            }
            hits += 1;
        }
    }
    json!({"ok": errors.is_empty(), "tools": tools.len(), "hits": hits, "errors": errors})
}
