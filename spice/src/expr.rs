//! Numbers with SPICE scale suffixes and the small expression language of `.param` and
//! `{...}` values: `+ - * / ^ **`, parentheses, parameters and a few functions.
//!
//! Suffixes (case-insensitive, letters after the suffix are ignored, so `10uF` and `1kOhm`
//! read as expected): `T`=1e12, `G`=1e9, `MEG`=1e6, `K`=1e3, `M`=1e-3, `MIL`=25.4e-6,
//! `U`=1e-6, `N`=1e-9, `P`=1e-12, `F`=1e-15.

/// Parses a SPICE number: `1k`, `4.7u`, `1e-3`, `2.2MEG`, `10uF`. `None` if it is not one.
pub fn parse_number(s: &str) -> Option<f64> {
    let (v, used) = scan_number(s.as_bytes(), 0)?;
    // Everything after the mantissa must be letters (a suffix and unit).
    if s[used..].bytes().all(|b| b.is_ascii_alphabetic()) { Some(v) } else { None }
}

/// Scans a number at `i`, returns its value and the end index (suffix letters consumed).
fn scan_number(b: &[u8], mut i: usize) -> Option<(f64, usize)> {
    let start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i == start || (i == start + 1 && b[start] == b'.') {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        if j < b.len() && b[j].is_ascii_digit() {
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            i = j;
        }
    }
    let mantissa: f64 = std::str::from_utf8(&b[start..i]).ok()?.parse().ok()?;
    let ls = i;
    while i < b.len() && b[i].is_ascii_alphabetic() {
        i += 1;
    }
    let letters = std::str::from_utf8(&b[ls..i]).ok()?.to_ascii_lowercase();
    let scale = if letters.starts_with("meg") {
        1e6
    } else if letters.starts_with("mil") {
        25.4e-6
    } else {
        match letters.bytes().next() {
            Some(b't') => 1e12,
            Some(b'g') => 1e9,
            Some(b'k') => 1e3,
            Some(b'm') => 1e-3,
            Some(b'u') => 1e-6,
            Some(b'n') => 1e-9,
            Some(b'p') => 1e-12,
            Some(b'f') => 1e-15,
            _ => 1.0,
        }
    };
    Some((mantissa * scale, i))
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(f64),
    Var(String),
    Neg(Box<Expr>),
    Bin(char, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

/// Parses an expression. Braces and quotes around it are removed first.
pub fn parse_expr(src: &str) -> Result<Expr, String> {
    let s = src.trim();
    let s = s.strip_prefix('{').and_then(|x| x.strip_suffix('}')).unwrap_or(s);
    let s = s.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')).unwrap_or(s);
    let mut p = P { b: s.as_bytes(), i: 0 };
    let e = p.sum()?;
    p.ws();
    if p.i < p.b.len() {
        return Err(format!("unexpected `{}` in expression `{s}`", &s[p.i..]));
    }
    Ok(e)
}

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.b.get(self.i).copied()
    }
    fn sum(&mut self) -> Result<Expr, String> {
        let mut l = self.product()?;
        while let Some(c @ (b'+' | b'-')) = self.peek() {
            self.i += 1;
            let r = self.product()?;
            l = Expr::Bin(c as char, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn product(&mut self) -> Result<Expr, String> {
        let mut l = self.unary()?;
        loop {
            match self.peek() {
                Some(b'*') if self.b.get(self.i + 1) != Some(&b'*') => {
                    self.i += 1;
                    let r = self.unary()?;
                    l = Expr::Bin('*', Box::new(l), Box::new(r));
                }
                Some(b'/') => {
                    self.i += 1;
                    let r = self.unary()?;
                    l = Expr::Bin('/', Box::new(l), Box::new(r));
                }
                _ => return Ok(l),
            }
        }
    }
    fn unary(&mut self) -> Result<Expr, String> {
        match self.peek() {
            Some(b'-') => {
                self.i += 1;
                Ok(Expr::Neg(Box::new(self.unary()?)))
            }
            Some(b'+') => {
                self.i += 1;
                self.unary()
            }
            _ => self.power(),
        }
    }
    fn power(&mut self) -> Result<Expr, String> {
        let base = self.atom()?;
        let is_pow = match self.peek() {
            Some(b'^') => {
                self.i += 1;
                true
            }
            Some(b'*') if self.b.get(self.i + 1) == Some(&b'*') => {
                self.i += 2;
                true
            }
            _ => false,
        };
        if is_pow {
            let exp = self.unary()?;
            return Ok(Expr::Bin('^', Box::new(base), Box::new(exp)));
        }
        Ok(base)
    }
    fn atom(&mut self) -> Result<Expr, String> {
        match self.peek() {
            Some(b'(') => {
                self.i += 1;
                let e = self.sum()?;
                if self.peek() != Some(b')') {
                    return Err("missing `)` in expression".into());
                }
                self.i += 1;
                Ok(e)
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => {
                let (v, end) = scan_number(self.b, self.i).ok_or("bad number in expression")?;
                self.i = end;
                Ok(Expr::Num(v))
            }
            Some(c) if c.is_ascii_alphabetic() || c == b'_' => {
                let st = self.i;
                while self.i < self.b.len()
                    && (self.b[self.i].is_ascii_alphanumeric() || matches!(self.b[self.i], b'_' | b'.'))
                {
                    self.i += 1;
                }
                let name = String::from_utf8_lossy(&self.b[st..self.i]).to_ascii_lowercase();
                if self.peek() == Some(b'(') {
                    self.i += 1;
                    let mut args = Vec::new();
                    if self.peek() == Some(b')') {
                        self.i += 1;
                    } else {
                        loop {
                            args.push(self.sum()?);
                            match self.peek() {
                                Some(b',') => self.i += 1,
                                Some(b')') => {
                                    self.i += 1;
                                    break;
                                }
                                _ => return Err(format!("missing `)` after arguments of `{name}`")),
                            }
                        }
                    }
                    Ok(Expr::Call(name, args))
                } else {
                    Ok(Expr::Var(name))
                }
            }
            Some(c) => Err(format!("unexpected `{}` in expression", c as char)),
            None => Err("expression ends early".into()),
        }
    }
}

/// Evaluates with `lookup` for parameters (names are lower case).
pub fn eval(e: &Expr, lookup: &dyn Fn(&str) -> Option<f64>) -> Result<f64, String> {
    Ok(match e {
        Expr::Num(v) => *v,
        Expr::Var(n) => match n.as_str() {
            "pi" => std::f64::consts::PI,
            "e" => std::f64::consts::E,
            _ => lookup(n).ok_or_else(|| format!("undefined parameter `{n}`"))?,
        },
        Expr::Neg(a) => -eval(a, lookup)?,
        Expr::Bin(op, a, b) => {
            let (x, y) = (eval(a, lookup)?, eval(b, lookup)?);
            match op {
                '+' => x + y,
                '-' => x - y,
                '*' => x * y,
                '/' => {
                    if y == 0.0 {
                        return Err("division by zero in expression".into());
                    }
                    x / y
                }
                _ => x.powf(y),
            }
        }
        Expr::Call(f, args) => {
            let v: Vec<f64> = args.iter().map(|a| eval(a, lookup)).collect::<Result<_, _>>()?;
            let one = |name: &str| -> Result<f64, String> {
                if v.len() == 1 { Ok(v[0]) } else { Err(format!("`{name}` takes one argument")) }
            };
            let two = |name: &str| -> Result<(f64, f64), String> {
                if v.len() == 2 { Ok((v[0], v[1])) } else { Err(format!("`{name}` takes two arguments")) }
            };
            match f.as_str() {
                "sqrt" => one(f)?.sqrt(),
                "exp" => one(f)?.exp(),
                "ln" | "log" => one(f)?.ln(),
                "log10" => one(f)?.log10(),
                "abs" => one(f)?.abs(),
                "sin" => one(f)?.sin(),
                "cos" => one(f)?.cos(),
                "tan" => one(f)?.tan(),
                "atan" => one(f)?.atan(),
                "floor" => one(f)?.floor(),
                "ceil" => one(f)?.ceil(),
                "pow" | "pwr" => {
                    let (a, b) = two(f)?;
                    a.powf(b)
                }
                "min" => {
                    let (a, b) = two(f)?;
                    a.min(b)
                }
                "max" => {
                    let (a, b) = two(f)?;
                    a.max(b)
                }
                _ => return Err(format!("unknown function `{f}`")),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffixes() {
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-12 * b.abs();
        assert!(close(parse_number("1k").unwrap(), 1e3));
        assert!(close(parse_number("4.7u").unwrap(), 4.7e-6));
        assert!(close(parse_number("2.2MEG").unwrap(), 2.2e6));
        assert!(close(parse_number("10uF").unwrap(), 10e-6));
        assert!(close(parse_number("1e-3").unwrap(), 1e-3));
        assert!(close(parse_number("3m").unwrap(), 3e-3));
        assert!(close(parse_number("1kOhm").unwrap(), 1e3));
        assert!(close(parse_number(".5").unwrap(), 0.5));
        assert!(parse_number("abc").is_none());
        assert!(parse_number("1k2").is_none());
    }

    #[test]
    fn expressions() {
        let e = parse_expr("{2*r + 1k/(2^2)}").unwrap();
        let v = eval(&e, &|n| (n == "r").then_some(10.0)).unwrap();
        assert!((v - 270.0).abs() < 1e-12);
        let e = parse_expr("sqrt(16) - -2**3").unwrap();
        assert!((eval(&e, &|_| None).unwrap() - 12.0).abs() < 1e-12);
        assert!(eval(&parse_expr("q+1").unwrap(), &|_| None).unwrap_err().contains("`q`"));
    }
}
