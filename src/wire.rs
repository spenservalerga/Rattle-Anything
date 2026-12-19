//! The wire format between rattle-anything and every harness, one case per line.
//!
//! It is built to be parsed by a few lines of code in any language, including the Rust dialect
//! of Rattle, whose standard library has no JSON parser.
//!
//! ```text
//! int     -?[0-9]+            42, -7
//! bool    t | f
//! f64     d<16 hex digits>    the IEEE 754 bits, so values round-trip exactly
//! string  x<hex of UTF-8>     x68656c6c6f is "hello"; x alone is ""
//! list    [v,v,...]           [] is empty
//! option  n | s<v>            s42 is Some(42)
//! unit    u
//!
//! request   <id> TAB <arg> TAB <arg> ...
//! response  <id> TAB ok TAB <value>
//!           <id> TAB err TAB <hex message>      the original raised or returned an error
//!           <id> TAB range TAB <hex message>    the original's value doesn't fit the Rattle type
//! ```
//!
//! A Rattle panic aborts the process, so a port reports a failure by dying: the runner sees
//! which case had no response and restarts after it.

use crate::sig::Ty;
use anyhow::{Result, anyhow, bail};
use serde_json::{Number, Value};

pub fn encode(ty: &Ty, v: &Value) -> Result<String> {
    let mut out = String::new();
    enc(ty, v, &mut out)?;
    Ok(out)
}

fn enc(ty: &Ty, v: &Value, out: &mut String) -> Result<()> {
    match ty {
        Ty::Int(_) => match v {
            Value::Number(n) if n.is_i64() || n.is_u64() => out.push_str(&n.to_string()),
            _ => bail!("expected an integer, got {v}"),
        },
        Ty::Bool => match v {
            Value::Bool(b) => out.push(if *b { 't' } else { 'f' }),
            _ => bail!("expected a bool, got {v}"),
        },
        Ty::F64 => {
            let f = f64_of(v)?;
            out.push('d');
            out.push_str(&format!("{:016x}", f.to_bits()));
        }
        Ty::Str { .. } => match v {
            Value::String(s) => {
                out.push('x');
                out.push_str(&hex(s.as_bytes()));
            }
            _ => bail!("expected a string, got {v}"),
        },
        Ty::List { elem, .. } => match v {
            Value::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    enc(elem, item, out)?;
                }
                out.push(']');
            }
            _ => bail!("expected a list, got {v}"),
        },
        Ty::Option(inner) => match v {
            Value::Null => out.push('n'),
            other => {
                out.push('s');
                enc(inner, other, out)?;
            }
        },
        Ty::Unit => out.push('u'),
    }
    Ok(())
}

/// An f64 is kept in JSON as its shortest round-trip text, since JSON has no NaN or infinity.
pub fn f64_of(v: &Value) -> Result<f64> {
    match v {
        Value::String(s) => s.parse::<f64>().map_err(|_| anyhow!("bad f64 `{s}`")),
        Value::Number(n) => n.as_f64().ok_or_else(|| anyhow!("bad f64 {n}")),
        _ => bail!("expected an f64, got {v}"),
    }
}

pub fn f64_value(f: f64) -> Value {
    Value::String(format!("{f:?}"))
}

pub fn decode(ty: &Ty, text: &str) -> Result<Value> {
    let mut p = Parser {
        b: text.as_bytes(),
        i: 0,
    };
    let v = p.value(ty)?;
    if p.i != p.b.len() {
        bail!("trailing text after a {ty} value: `{}`", &text[p.i..]);
    }
    Ok(v)
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn expect(&mut self, c: u8) -> Result<()> {
        if self.peek() == Some(c) {
            self.i += 1;
            Ok(())
        } else {
            bail!("expected `{}` at byte {}", c as char, self.i)
        }
    }

    fn value(&mut self, ty: &Ty) -> Result<Value> {
        Ok(match ty {
            Ty::Int(_) => {
                let start = self.i;
                if self.peek() == Some(b'-') {
                    self.i += 1;
                }
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.i += 1;
                }
                let s = std::str::from_utf8(&self.b[start..self.i])?;
                if let Ok(n) = s.parse::<i64>() {
                    Value::Number(n.into())
                } else if let Ok(n) = s.parse::<u64>() {
                    Value::Number(Number::from(n))
                } else {
                    bail!("bad integer `{s}`")
                }
            }
            Ty::Bool => match self.peek() {
                Some(b't') => {
                    self.i += 1;
                    Value::Bool(true)
                }
                Some(b'f') => {
                    self.i += 1;
                    Value::Bool(false)
                }
                _ => bail!("expected t or f at byte {}", self.i),
            },
            Ty::F64 => {
                self.expect(b'd')?;
                let end = self.i + 16;
                if end > self.b.len() {
                    bail!("short f64");
                }
                let bits = u64::from_str_radix(std::str::from_utf8(&self.b[self.i..end])?, 16)?;
                self.i = end;
                f64_value(f64::from_bits(bits))
            }
            Ty::Str { .. } => {
                self.expect(b'x')?;
                let start = self.i;
                while matches!(self.peek(), Some(b'0'..=b'9' | b'a'..=b'f' | b'A'..=b'F')) {
                    self.i += 1;
                }
                let bytes = unhex(std::str::from_utf8(&self.b[start..self.i])?)?;
                Value::String(String::from_utf8_lossy(&bytes).into_owned())
            }
            Ty::List { elem, .. } => {
                self.expect(b'[')?;
                let mut items = Vec::new();
                if self.peek() == Some(b']') {
                    self.i += 1;
                    return Ok(Value::Array(items));
                }
                loop {
                    items.push(self.value(elem)?);
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            break;
                        }
                        _ => bail!("expected , or ] at byte {}", self.i),
                    }
                }
                Value::Array(items)
            }
            Ty::Option(inner) => match self.peek() {
                Some(b'n') => {
                    self.i += 1;
                    Value::Null
                }
                Some(b's') => {
                    self.i += 1;
                    self.value(inner)?
                }
                _ => bail!("expected n or s at byte {}", self.i),
            },
            Ty::Unit => {
                self.expect(b'u')?;
                Value::Null
            }
        })
    }
}

pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub fn unhex(s: &str) -> Result<Vec<u8>> {
    if s.len() % 2 != 0 {
        bail!("odd hex length");
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|e| anyhow!(e)))
        .collect()
}

/// Two results are the same if they are equal, with f64 compared by bits (any NaN matches any NaN).
pub fn same(ty: &Ty, a: &Value, b: &Value) -> bool {
    match ty {
        Ty::F64 => match (f64_of(a), f64_of(b)) {
            (Ok(x), Ok(y)) => (x.is_nan() && y.is_nan()) || x.to_bits() == y.to_bits(),
            _ => false,
        },
        Ty::List { elem, .. } => match (a, b) {
            (Value::Array(x), Value::Array(y)) => {
                x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(elem, p, q))
            }
            _ => false,
        },
        Ty::Option(inner) => match (a, b) {
            (Value::Null, Value::Null) => true,
            (Value::Null, _) | (_, Value::Null) => false,
            (x, y) => same(inner, x, y),
        },
        _ => a == b,
    }
}

/// A value as a person reads it: `"a@b"`, `[1, 2]`, `None`, `Some(3)`.
pub fn render(ty: &Ty, v: &Value) -> String {
    match ty {
        Ty::Option(inner) => match v {
            Value::Null => "None".into(),
            other => format!("Some({})", render(inner, other)),
        },
        Ty::List { elem, .. } => match v {
            Value::Array(items) => format!(
                "[{}]",
                items
                    .iter()
                    .map(|i| render(elem, i))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            other => other.to_string(),
        },
        Ty::F64 => match f64_of(v) {
            Ok(f) => format!("{f:?}"),
            Err(_) => v.to_string(),
        },
        Ty::Unit => "()".into(),
        _ => v.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sig::parse_ty;
    use serde_json::json;

    #[test]
    fn round_trips() {
        let cases = [
            ("u32", json!(42)),
            ("i64", json!(-9223372036854775808i64)),
            ("u64", json!(18446744073709551615u64)),
            ("bool", json!(true)),
            ("&str", json!("héllo\t🦀")),
            ("&str", json!("")),
            ("Vec<Vec<u8>>", json!([[1, 2], [], [3]])),
            ("Option<String>", json!(null)),
            ("Option<String>", json!("x")),
            ("f64", json!("-0.0")),
            ("f64", json!("NaN")),
        ];
        for (t, v) in cases {
            let ty = parse_ty(t).unwrap();
            let w = encode(&ty, &v).unwrap();
            let back = decode(&ty, &w).unwrap();
            assert!(same(&ty, &v, &back), "{t}: {v} -> {w} -> {back}");
        }
    }

    #[test]
    fn wire_shapes() {
        let ty = parse_ty("Vec<String>").unwrap();
        assert_eq!(encode(&ty, &json!(["hi", ""])).unwrap(), "[x6869,x]");
        let ty = parse_ty("Option<i32>").unwrap();
        assert_eq!(encode(&ty, &json!(-3)).unwrap(), "s-3");
    }

    #[test]
    fn negative_zero_differs() {
        let ty = parse_ty("f64").unwrap();
        assert!(!same(&ty, &json!("0.0"), &json!("-0.0")));
    }
}
