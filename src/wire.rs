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
//! char    c<decimal>          the Unicode scalar value: c97 is 'a'
//! tuple   (v,v,...)           (1,t) is (1, true)
//! array   [v,...]             as a list, with the array's length
//! struct  {v,v,...}           the fields in their declared order
//! result  k<v> | e<v> | e     Ok, Err, and an error whose value the original can't name
//! enum    v<index>[{v,...}]   the variant's index in declaration order, then its fields if
//!                             it has any: v0, v2{5,t}
//!
//! request   <id> TAB <arg> TAB <arg> ...
//! response  <id> TAB ok TAB <value>
//!           <id> TAB err TAB <hex message>      the original raised or returned an error
//!           <id> TAB range TAB <hex message>    the original's value doesn't fit the Rattle type
//! ```
//!
//! A function with `&mut` parameters answers with a tuple: its return value, then the final
//! value of each `&mut` parameter, in order.
//!
//! In cases files (JSON), a char is a one-character string, tuples and arrays are arrays, a
//! struct is an object, and a result is `{"ok": v}`, `{"err": v}` or `{"err": null, "any": true}`.
//! An enum value is its variant's name (`"Empty"`) or an object of one key: `{"Circle": [5]}`
//! for a tuple variant, `{"Rect": {"w": 1, "h": 2}}` for a struct variant.
//!
//! A Rattle panic aborts the process, so a port reports a failure by dying: the runner sees
//! which case had no response and restarts after it.

use crate::sig::{Ty, Variant};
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
        Ty::Char => {
            let c = char_of(v)?;
            out.push('c');
            out.push_str(&(c as u32).to_string());
        }
        Ty::Tuple(ts) => {
            let items = array_of(v, ts.len())?;
            out.push('(');
            for (i, (t, item)) in ts.iter().zip(items).enumerate() {
                if i > 0 {
                    out.push(',');
                }
                enc(t, item, out)?;
            }
            out.push(')');
        }
        Ty::Array { elem, len } => {
            let items = array_of(v, *len)?;
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                enc(elem, item, out)?;
            }
            out.push(']');
        }
        Ty::Struct { name, fields } => {
            let Value::Object(map) = v else {
                bail!("expected a {name}, got {v}");
            };
            out.push('{');
            for (i, (f, t)) in fields.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let fv = map
                    .get(f)
                    .ok_or_else(|| anyhow!("{name} value {v} has no field `{f}`"))?;
                enc(t, fv, out)?;
            }
            out.push('}');
        }
        Ty::Result(ok, err) => match v {
            Value::Object(map) if map.contains_key("ok") => {
                out.push('k');
                enc(ok, &map["ok"], out)?;
            }
            Value::Object(map) if map.contains_key("err") => {
                out.push('e');
                if !is_any_err(v) {
                    enc(err, &map["err"], out)?;
                }
            }
            _ => bail!("expected {{\"ok\": v}} or {{\"err\": v}}, got {v}"),
        },
        Ty::Enum { name, variants } => {
            let (i, fields) = enum_parts(name, variants, v)?;
            out.push('v');
            out.push_str(&i.to_string());
            let var = &variants[i];
            if !var.fields.is_empty() {
                out.push('{');
                for (k, ((_, t), fv)) in var.fields.iter().zip(fields).enumerate() {
                    if k > 0 {
                        out.push(',');
                    }
                    enc(t, fv, out)?;
                }
                out.push('}');
            }
        }
        Ty::Ref(t) | Ty::Var { stands: t, .. } => enc(t, v, out)?,
    }
    Ok(())
}

/// An enum value's variant index and field values, from its JSON form.
pub fn enum_parts<'a>(
    name: &str,
    variants: &[Variant],
    v: &'a Value,
) -> Result<(usize, Vec<&'a Value>)> {
    let (vname, payload) = match v {
        Value::String(s) => (s.as_str(), None),
        Value::Object(map) if map.len() == 1 => {
            let (k, p) = map.iter().next().unwrap();
            (k.as_str(), Some(p))
        }
        _ => bail!("expected a {name} variant, got {v}"),
    };
    let i = variants
        .iter()
        .position(|x| x.name == vname)
        .ok_or_else(|| anyhow!("{name} has no variant `{vname}`"))?;
    let var = &variants[i];
    let fields: Vec<&Value> = match (payload, var.named) {
        (None, _) if var.fields.is_empty() => vec![],
        (Some(Value::Array(items)), false) if items.len() == var.fields.len() => {
            items.iter().collect()
        }
        (Some(Value::Object(map)), true) => {
            let mut out = Vec::new();
            for (f, _) in &var.fields {
                out.push(
                    map.get(f)
                        .ok_or_else(|| anyhow!("{name}::{vname} value {v} has no field `{f}`"))?,
                );
            }
            out
        }
        _ => bail!("{name}::{vname} takes {} fields, got {v}", var.fields.len()),
    };
    Ok((i, fields))
}

/// The JSON form of an enum value.
pub fn enum_value(var: &Variant, fields: Vec<Value>) -> Value {
    if var.fields.is_empty() {
        return Value::String(var.name.clone());
    }
    let payload = if var.named {
        Value::Object(
            var.fields
                .iter()
                .zip(fields)
                .map(|((f, _), x)| (f.clone(), x))
                .collect(),
        )
    } else {
        Value::Array(fields)
    };
    let mut map = serde_json::Map::new();
    map.insert(var.name.clone(), payload);
    Value::Object(map)
}

fn char_of(v: &Value) -> Result<char> {
    match v {
        Value::String(s) if s.chars().count() == 1 => Ok(s.chars().next().unwrap()),
        _ => bail!("expected a one-character string, got {v}"),
    }
}

fn array_of(v: &Value, len: usize) -> Result<&Vec<Value>> {
    match v {
        Value::Array(items) if items.len() == len => Ok(items),
        _ => bail!("expected an array of {len}, got {v}"),
    }
}

/// `{"err": null, "any": true}`: an error whose value the original couldn't name, such as an
/// exception in Python. It matches every `Err`.
pub fn is_any_err(v: &Value) -> bool {
    matches!(v, Value::Object(map) if map.get("any") == Some(&Value::Bool(true)))
}

pub fn any_err() -> Value {
    serde_json::json!({"err": null, "any": true})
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
            Ty::Char => {
                self.expect(b'c')?;
                let start = self.i;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.i += 1;
                }
                let n: u32 = std::str::from_utf8(&self.b[start..self.i])?.parse()?;
                let c = char::from_u32(n).ok_or_else(|| anyhow!("{n} is not a char"))?;
                Value::String(c.to_string())
            }
            Ty::Tuple(ts) => {
                self.expect(b'(')?;
                let mut items = Vec::new();
                for (i, t) in ts.iter().enumerate() {
                    if i > 0 {
                        self.expect(b',')?;
                    }
                    items.push(self.value(t)?);
                }
                self.expect(b')')?;
                Value::Array(items)
            }
            Ty::Array { elem, len } => {
                self.expect(b'[')?;
                let mut items = Vec::new();
                for i in 0..*len {
                    if i > 0 {
                        self.expect(b',')?;
                    }
                    items.push(self.value(elem)?);
                }
                self.expect(b']')?;
                Value::Array(items)
            }
            Ty::Struct { fields, .. } => {
                self.expect(b'{')?;
                let mut map = serde_json::Map::new();
                for (i, (f, t)) in fields.iter().enumerate() {
                    if i > 0 {
                        self.expect(b',')?;
                    }
                    map.insert(f.clone(), self.value(t)?);
                }
                self.expect(b'}')?;
                Value::Object(map)
            }
            Ty::Result(ok, err) => match self.peek() {
                Some(b'k') => {
                    self.i += 1;
                    serde_json::json!({"ok": self.value(ok)?})
                }
                Some(b'e') => {
                    self.i += 1;
                    if matches!(self.peek(), None | Some(b',' | b']' | b')' | b'}')) {
                        any_err()
                    } else {
                        serde_json::json!({"err": self.value(err)?})
                    }
                }
                _ => bail!("expected k or e at byte {}", self.i),
            },
            Ty::Enum { name, variants } => {
                self.expect(b'v')?;
                let start = self.i;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.i += 1;
                }
                let i: usize = std::str::from_utf8(&self.b[start..self.i])?
                    .parse()
                    .map_err(|_| anyhow!("expected a variant index at byte {start}"))?;
                let var = variants
                    .get(i)
                    .ok_or_else(|| anyhow!("{name} has no variant {i}"))?;
                let mut fields = Vec::new();
                if !var.fields.is_empty() {
                    self.expect(b'{')?;
                    for (k, (_, t)) in var.fields.iter().enumerate() {
                        if k > 0 {
                            self.expect(b',')?;
                        }
                        fields.push(self.value(t)?);
                    }
                    self.expect(b'}')?;
                }
                enum_value(var, fields)
            }
            Ty::Ref(t) | Ty::Var { stands: t, .. } => self.value(t)?,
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
    if !s.len().is_multiple_of(2) {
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
        Ty::Array { elem, .. } => same(
            &Ty::List {
                elem: elem.clone(),
                borrowed: false,
                vec_ref: false,
            },
            a,
            b,
        ),
        Ty::Tuple(ts) => match (a, b) {
            (Value::Array(x), Value::Array(y)) => {
                x.len() == ts.len()
                    && y.len() == ts.len()
                    && ts
                        .iter()
                        .zip(x.iter().zip(y))
                        .all(|(t, (p, q))| same(t, p, q))
            }
            _ => false,
        },
        Ty::Struct { fields, .. } => match (a, b) {
            (Value::Object(x), Value::Object(y)) => {
                fields.iter().all(|(f, t)| match (x.get(f), y.get(f)) {
                    (Some(p), Some(q)) => same(t, p, q),
                    _ => false,
                })
            }
            _ => false,
        },
        Ty::Result(ok, err) => match (a, b) {
            (Value::Object(x), Value::Object(y)) => match (x.get("ok"), y.get("ok")) {
                (Some(p), Some(q)) => same(ok, p, q),
                (None, None) => {
                    is_any_err(a)
                        || is_any_err(b)
                        || match (x.get("err"), y.get("err")) {
                            (Some(p), Some(q)) => same(err, p, q),
                            _ => false,
                        }
                }
                _ => false,
            },
            _ => false,
        },
        Ty::Enum { name, variants } => {
            match (enum_parts(name, variants, a), enum_parts(name, variants, b)) {
                (Ok((i, x)), Ok((j, y))) => {
                    i == j
                        && variants[i]
                            .fields
                            .iter()
                            .zip(x.iter().zip(y))
                            .all(|((_, t), (p, q))| same(t, p, q))
                }
                _ => false,
            }
        }
        Ty::Ref(t) => same(t, a, b),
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
        Ty::Str { .. } => match v.as_str() {
            Some(s) => format!("{s:?}"),
            None => v.to_string(),
        },
        Ty::Unit => "()".into(),
        Ty::Char => match v {
            Value::String(c) => format!("{:?}", c.chars().next().unwrap_or('?')),
            other => other.to_string(),
        },
        Ty::Array { elem, .. } => render(
            &Ty::List {
                elem: elem.clone(),
                borrowed: false,
                vec_ref: false,
            },
            v,
        ),
        Ty::Tuple(ts) => match v {
            Value::Array(items) => format!(
                "({})",
                ts.iter()
                    .zip(items)
                    .map(|(t, i)| render(t, i))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            other => other.to_string(),
        },
        Ty::Struct { name, fields } => match v {
            Value::Object(map) => format!(
                "{name} {{ {} }}",
                fields
                    .iter()
                    .map(|(f, t)| format!(
                        "{f}: {}",
                        map.get(f)
                            .map(|x| render(t, x))
                            .unwrap_or_else(|| "?".into())
                    ))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            other => other.to_string(),
        },
        Ty::Result(ok, err) => match v {
            Value::Object(map) if map.contains_key("ok") => {
                format!("Ok({})", render(ok, &map["ok"]))
            }
            _ if is_any_err(v) => "Err(_)".into(),
            Value::Object(map) if map.contains_key("err") => {
                format!("Err({})", render(err, &map["err"]))
            }
            other => other.to_string(),
        },
        Ty::Enum { name, variants } => match enum_parts(name, variants, v) {
            Ok((i, fields)) => {
                let var = &variants[i];
                let parts: Vec<String> = var
                    .fields
                    .iter()
                    .zip(fields)
                    .map(|((f, t), x)| {
                        if var.named {
                            format!("{f}: {}", render(t, x))
                        } else {
                            render(t, x)
                        }
                    })
                    .collect();
                match (parts.is_empty(), var.named) {
                    (true, _) => format!("{name}::{}", var.name),
                    (false, true) => format!("{name}::{} {{ {} }}", var.name, parts.join(", ")),
                    (false, false) => format!("{name}::{}({})", var.name, parts.join(", ")),
                }
            }
            Err(_) => v.to_string(),
        },
        Ty::Ref(t) => render(t, v),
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
            ("char", json!("🦀")),
            ("(u8, char, Vec<bool>)", json!([7, "a", [true]])),
            ("[i8; 3]", json!([-1, 0, 1])),
            ("Result<u8, String>", json!({"ok": 3})),
            ("Result<u8, String>", json!({"err": "no"})),
            ("Result<u8, String>", json!({"err": null, "any": true})),
            (
                "Vec<Result<(), u8>>",
                json!([{"err": null, "any": true}, {"ok": null}]),
            ),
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
    fn structs_and_results() {
        let env = crate::sig::parse_structs("struct P { x: i32, name: String }");
        let ty = crate::sig::parse_ty_in("Vec<P>", &env).unwrap();
        let v = json!([{"x": -1, "name": "a"}]);
        let w = encode(&ty, &v).unwrap();
        assert_eq!(w, "[{-1,x61}]");
        assert_eq!(decode(&ty, &w).unwrap(), v);
        assert_eq!(render(&ty, &v), "[P { x: -1, name: \"a\" }]");
        let ty = parse_ty("Result<u8, String>").unwrap();
        assert_eq!(encode(&ty, &any_err()).unwrap(), "e");
        assert!(same(&ty, &any_err(), &json!({"err": "anything"})));
        assert!(!same(&ty, &any_err(), &json!({"ok": 1})));
        assert!(!same(&ty, &json!({"err": "a"}), &json!({"err": "b"})));
    }

    #[test]
    fn enums() {
        let env = crate::sig::parse_structs(
            "enum Shape { Empty, Circle(u32), #[wire(\"r\")] Rect { w: u32, h: u32 } }",
        );
        let ty = crate::sig::parse_ty_in("Vec<Shape>", &env).unwrap();
        let v = json!(["Empty", {"Circle": [5]}, {"Rect": {"w": 1, "h": 2}}]);
        let w = encode(&ty, &v).unwrap();
        assert_eq!(w, "[v0,v1{5},v2{1,2}]");
        assert_eq!(decode(&ty, &w).unwrap(), v);
        assert_eq!(
            render(&ty, &v),
            "[Shape::Empty, Shape::Circle(5), Shape::Rect { w: 1, h: 2 }]"
        );
        assert!(!same(
            &ty,
            &v,
            &json!(["Empty", {"Circle": [6]}, {"Rect": {"w": 1, "h": 2}}])
        ));
        assert!(encode(&ty, &json!(["Square"])).is_err());
        let Ty::List { elem, .. } = &ty else { panic!() };
        assert_eq!(
            elem.decl_text().unwrap(),
            "enum Shape { Empty, Circle(u32), #[wire(\"r\")] Rect { w: u32, h: u32 } }"
        );
        assert_eq!(elem.cardinality(), None);
        let env = crate::sig::parse_structs("enum D { A, B, C }");
        let ty = crate::sig::parse_ty_in("(Option<D>, bool)", &env).unwrap();
        assert_eq!(ty.cardinality(), Some(8));
    }

    #[test]
    fn negative_zero_differs() {
        let ty = parse_ty("f64").unwrap();
        assert!(!same(&ty, &json!("0.0"), &json!("-0.0")));
    }
}
