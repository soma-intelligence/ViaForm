//! Netlist reading, first pass: logical lines (comments, `+` continuations), tokens with
//! their line and column, `.include` expansion and `.subckt` grouping. Meaning (values,
//! models, analyses) is given by `elaborate`.
//!
//! Format: the first line of the top file is the title. `*` starts a comment line, `;` and
//! ` $` start an end-of-line comment. Tokens are separated by spaces, tabs and commas;
//! `(`, `)` and `=` are tokens of their own; `{...}` and `'...'` stay one token (an
//! expression). Names are case-insensitive and kept in lower case.

use std::path::{Path, PathBuf};

use crate::error::{ErrorKind, Loc, Result, SpiceError};

#[derive(Debug, Clone, PartialEq)]
pub struct Tok {
    /// Lower-cased text, except inside expressions and quoted strings.
    pub text: String,
    pub loc: Loc,
}

impl Tok {
    pub fn is(&self, s: &str) -> bool {
        self.text == s
    }
}

/// One logical line: element or directive.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub toks: Vec<Tok>,
}

impl Card {
    pub fn loc(&self) -> &Loc {
        &self.toks[0].loc
    }
    pub fn name(&self) -> &str {
        &self.toks[0].text
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SubcktDef {
    pub name: String,
    pub ports: Vec<String>,
    /// Default parameters (`params: a=1 b=2` or trailing `a=1`), raw expressions.
    pub params: Vec<(String, String)>,
    pub body: Vec<Card>,
    pub subckts: Vec<SubcktDef>,
    pub loc: Loc,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Deck {
    pub title: String,
    pub cards: Vec<Card>,
    pub subckts: Vec<SubcktDef>,
    /// Files read through `.include`, in order.
    pub includes: Vec<String>,
}

/// Reads include files. Default: the file system, relative to the including file.
pub trait Resolver {
    /// Returns (text, display name) of `path` included from `from` (None = top level).
    fn read(&self, path: &str, from: Option<&str>) -> std::result::Result<(String, String), String>;
}

/// File system resolver, `base` for includes of the top netlist.
pub struct FsResolver {
    pub base: Option<PathBuf>,
}

impl Resolver for FsResolver {
    fn read(&self, path: &str, from: Option<&str>) -> std::result::Result<(String, String), String> {
        let p = Path::new(path);
        let full = if p.is_absolute() {
            p.to_path_buf()
        } else if let Some(dir) = from.and_then(|f| Path::new(f).parent()) {
            dir.join(p)
        } else if let Some(b) = &self.base {
            b.join(p)
        } else {
            p.to_path_buf()
        };
        let text = std::fs::read_to_string(&full).map_err(|e| format!("cannot read `{}`: {e}", full.display()))?;
        Ok((text, full.display().to_string()))
    }
}

/// A resolver that refuses every include (pure text input).
pub struct NoInclude;

impl Resolver for NoInclude {
    fn read(&self, path: &str, _: Option<&str>) -> std::result::Result<(String, String), String> {
        Err(format!("`.include {path}`: includes are disabled here"))
    }
}

/// Parses a netlist; `file` names the source in error messages.
pub fn parse(text: &str, file: Option<&str>, resolver: &dyn Resolver) -> Result<Deck> {
    let mut lines = logical_lines(text, file)?;
    let mut deck = Deck::default();
    if !lines.is_empty() {
        let first = lines.remove(0);
        deck.title = first.raw.trim().to_string();
    }
    let mut cards = Vec::new();
    expand(lines, file, resolver, &mut cards, &mut deck.includes, 0)?;
    // Group subcircuits.
    let mut it = cards.into_iter();
    let (top, subs) = group(&mut it, None)?;
    deck.cards = top;
    deck.subckts = subs;
    Ok(deck)
}

struct Line {
    raw: String,
    toks: Vec<Tok>,
}

fn logical_lines(text: &str, file: Option<&str>) -> Result<Vec<Line>> {
    let mut out: Vec<Line> = Vec::new();
    let mut first = true;
    for (i, raw) in text.lines().enumerate() {
        let ln = i + 1;
        if first {
            first = false;
            out.push(Line { raw: raw.to_string(), toks: Vec::new() });
            continue;
        }
        let trimmed = raw.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('*') {
            continue;
        }
        let offset = raw.len() - trimmed.len();
        if let Some(rest) = trimmed.strip_prefix('+') {
            let toks = tokenize(rest, file, ln, offset + 2)?;
            match out.last_mut() {
                Some(prev) if !prev.toks.is_empty() => prev.toks.extend(toks),
                _ => {
                    return Err(SpiceError::at(
                        ErrorKind::Parse,
                        "continuation line `+` with nothing to continue",
                        &Loc { file: file.map(str::to_string), line: ln, col: offset + 1 },
                    ));
                }
            }
            continue;
        }
        let toks = tokenize(trimmed, file, ln, offset + 1)?;
        if !toks.is_empty() {
            out.push(Line { raw: raw.to_string(), toks });
        }
    }
    Ok(out)
}

/// Tokens of one physical line; `col0` is the 1-based column of `s[0]`.
fn tokenize(s: &str, file: Option<&str>, line: usize, col0: usize) -> Result<Vec<Tok>> {
    let b = s.as_bytes();
    let mut toks = Vec::new();
    let mut i = 0;
    let loc = |i: usize| Loc { file: file.map(str::to_string), line, col: col0 + i };
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() || c == b',' {
            i += 1;
            continue;
        }
        if c == b';' || (c == b'$' && (i == 0 || b[i - 1].is_ascii_whitespace())) {
            break;
        }
        if c == b'(' || c == b')' || c == b'=' {
            toks.push(Tok { text: (c as char).to_string(), loc: loc(i) });
            i += 1;
            continue;
        }
        if c == b'{' || c == b'\'' || c == b'"' {
            let close = match c {
                b'{' => b'}',
                q => q,
            };
            let st = i;
            let mut depth = 0usize;
            let mut j = i;
            loop {
                if j >= b.len() {
                    return Err(SpiceError::at(
                        ErrorKind::Parse,
                        format!("unclosed `{}`", c as char),
                        &loc(st),
                    ));
                }
                if c == b'{' && b[j] == b'{' {
                    depth += 1;
                } else if b[j] == close && j > st {
                    if c == b'{' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        break;
                    }
                }
                j += 1;
            }
            let text = if c == b'"' { s[st + 1..j].to_string() } else { s[st..=j].to_string() };
            toks.push(Tok { text, loc: loc(st) });
            i = j + 1;
            continue;
        }
        let st = i;
        while i < b.len() {
            let d = b[i];
            if d.is_ascii_whitespace() || matches!(d, b',' | b'(' | b')' | b'=' | b';' | b'{') {
                break;
            }
            i += 1;
        }
        toks.push(Tok { text: s[st..i].to_ascii_lowercase(), loc: loc(st) });
    }
    Ok(toks)
}

fn expand(
    lines: Vec<Line>,
    file: Option<&str>,
    resolver: &dyn Resolver,
    out: &mut Vec<Card>,
    includes: &mut Vec<String>,
    depth: usize,
) -> Result<()> {
    for l in lines {
        let head = &l.toks[0];
        if head.is(".include") || head.is(".inc") || head.is(".lib") {
            let Some(arg) = l.toks.get(1) else {
                return Err(SpiceError::at(ErrorKind::Parse, format!("`{}` needs a file name", head.text), &head.loc));
            };
            if head.is(".lib") && l.toks.len() > 2 {
                return Err(SpiceError::at(
                    ErrorKind::Parse,
                    "`.lib FILE SECTION` is not supported, use `.include FILE`",
                    &head.loc,
                ));
            }
            if depth > 16 {
                return Err(SpiceError::at(ErrorKind::Parse, "includes nested more than 16 deep", &head.loc));
            }
            let path = arg.text.trim_matches('\'');
            let (text, name) =
                resolver.read(path, file).map_err(|m| SpiceError::at(ErrorKind::Io, m, &arg.loc))?;
            includes.push(name.clone());
            // Included files have no title line: prepend an empty one.
            let mut sub = logical_lines(&format!("\n{text}"), Some(&name))?;
            sub.remove(0);
            // Line numbers are shifted by the prepended line.
            for s in &mut sub {
                for t in &mut s.toks {
                    t.loc.line -= 1;
                }
            }
            expand(sub, Some(&name), resolver, out, includes, depth + 1)?;
            continue;
        }
        out.push(Card { toks: l.toks });
    }
    Ok(())
}

fn group(it: &mut std::vec::IntoIter<Card>, inside: Option<&Loc>) -> Result<(Vec<Card>, Vec<SubcktDef>)> {
    let mut cards = Vec::new();
    let mut subs = Vec::new();
    while let Some(c) = it.next() {
        match c.name() {
            ".subckt" => {
                let loc = c.loc().clone();
                let Some(name) = c.toks.get(1) else {
                    return Err(SpiceError::at(ErrorKind::Parse, "`.subckt` needs a name", &loc));
                };
                let mut ports = Vec::new();
                let mut params = Vec::new();
                let rest = &c.toks[2..];
                let mut k = 0;
                while k < rest.len() {
                    let t = &rest[k];
                    if t.is("params:") {
                        k += 1;
                        continue;
                    }
                    if rest.get(k + 1).is_some_and(|n| n.is("=")) {
                        let (v, next) = value_after_eq(rest, k + 2, &t.loc)?;
                        params.push((t.text.clone(), v));
                        k = next;
                        continue;
                    }
                    if !params.is_empty() {
                        return Err(SpiceError::at(ErrorKind::Parse, "port after parameters in `.subckt`", &t.loc));
                    }
                    ports.push(t.text.clone());
                    k += 1;
                }
                let (body, nested) = group(it, Some(&loc))?;
                subs.push(SubcktDef { name: name.text.clone(), ports, params, body, subckts: nested, loc });
            }
            ".ends" => {
                if inside.is_none() {
                    return Err(SpiceError::at(ErrorKind::Parse, "`.ends` without `.subckt`", c.loc()));
                }
                return Ok((cards, subs));
            }
            ".end" => {
                if let Some(l) = inside {
                    return Err(SpiceError::at(ErrorKind::Parse, "`.subckt` is not closed by `.ends`", l));
                }
                break;
            }
            _ => cards.push(c),
        }
    }
    if let Some(l) = inside {
        return Err(SpiceError::at(ErrorKind::Parse, "`.subckt` is not closed by `.ends`", l));
    }
    Ok((cards, subs))
}

/// The expression after `=` starting at `k`: tokens up to the next `name =` pair, joined.
/// Returns the text and the index after it.
pub fn value_after_eq(toks: &[Tok], k: usize, loc: &Loc) -> Result<(String, usize)> {
    let mut j = k;
    let mut parts: Vec<&str> = Vec::new();
    let mut depth = 0i32;
    while j < toks.len() {
        let t = &toks[j];
        if depth == 0 && !parts.is_empty() && toks.get(j + 1).is_some_and(|n| n.is("=")) {
            break;
        }
        if t.is("(") {
            depth += 1;
        } else if t.is(")") {
            if depth == 0 {
                break;
            }
            depth -= 1;
        }
        parts.push(&t.text);
        j += 1;
    }
    if parts.is_empty() {
        return Err(SpiceError::at(ErrorKind::Parse, "missing value after `=`", loc));
    }
    Ok((parts.join(" "), j))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_and_tokens() {
        let d = parse(
            "title here\n* comment\nR1 a b 1k ; tail\nV1 in 0 PULSE(0 1\n+ 1n 1n)\n.end\nR9 ignored 0 1",
            Some("t.cir"),
            &NoInclude,
        )
        .unwrap();
        assert_eq!(d.title, "title here");
        assert_eq!(d.cards.len(), 2);
        let v: Vec<&str> = d.cards[1].toks.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(v, ["v1", "in", "0", "pulse", "(", "0", "1", "1n", "1n", ")"]);
        assert_eq!(d.cards[1].toks[8].loc.line, 5);
        assert_eq!(d.cards[1].toks[8].loc.col, 6);
    }

    #[test]
    fn subckt_grouping() {
        let d = parse(
            "t\n.subckt amp in out params: g=2\nE1 out 0 in 0 {g}\n.ends\nX1 a b amp g=3\n",
            None,
            &NoInclude,
        )
        .unwrap();
        assert_eq!(d.subckts.len(), 1);
        assert_eq!(d.subckts[0].ports, ["in", "out"]);
        assert_eq!(d.subckts[0].params, [("g".to_string(), "2".to_string())]);
        assert!(parse("t\n.subckt a x\nR1 x 0 1\n", None, &NoInclude).is_err());
    }

    #[test]
    fn unclosed_brace_has_column() {
        let e = parse("t\nR1 a b {1+2\n", None, &NoInclude).unwrap_err();
        assert_eq!((e.line, e.column), (Some(2), Some(8)));
    }
}
