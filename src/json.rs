//! Compact zero-dependency JSON parser and deterministic serializer (for Spine 4.2 I/O,
//! diagnostics reports, and MCP JSON-RPC 2.0 transport).

use std::fmt::Write;

#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    /// Insertion-order-preserving object entries for clean deterministic JSON output.
    Object(Vec<(String, JsonValue)>),
}

/// Compact JSON object builder with `#[inline(never)]` field setters to minimize binary size.
#[derive(Default)]
pub struct JsonObj(pub Vec<(String, JsonValue)>);

impl JsonObj {
    #[inline(never)]
    pub fn new() -> Self {
        Self(Vec::new())
    }

    #[inline(never)]
    pub fn kv(&mut self, k: &str, v: JsonValue) -> &mut Self {
        self.0.push((k.to_string(), v));
        self
    }

    #[inline(never)]
    pub fn str(&mut self, k: &str, v: &str) -> &mut Self {
        self.kv(k, JsonValue::String(v.to_string()))
    }

    #[inline(never)]
    pub fn int(&mut self, k: &str, v: i64) -> &mut Self {
        self.kv(k, JsonValue::Number(v as f64))
    }

    #[inline(never)]
    pub fn usize(&mut self, k: &str, v: usize) -> &mut Self {
        self.kv(k, JsonValue::Number(v as f64))
    }

    #[inline(never)]
    pub fn num(&mut self, k: &str, v: f32) -> &mut Self {
        let jv = JsonValue::num(v);
        self.kv(k, jv)
    }

    #[inline(never)]
    pub fn bool(&mut self, k: &str, v: bool) -> &mut Self {
        self.kv(k, JsonValue::Bool(v))
    }

    #[inline(never)]
    pub fn str_arr(&mut self, k: &str, items: &[String]) -> &mut Self {
        let jv = JsonValue::str_arr(items);
        self.kv(k, jv)
    }

    #[inline(never)]
    pub fn finish(self) -> JsonValue {
        JsonValue::Object(self.0)
    }
}

impl JsonValue {
    #[inline(never)]
    pub fn obj(entries: Vec<(impl Into<String>, JsonValue)>) -> Self {
        Self::Object(entries.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    #[inline(never)]
    pub fn str_arr(items: &[String]) -> Self {
        Self::Array(items.iter().map(|s| Self::String(s.clone())).collect())
    }

    #[inline(never)]
    pub fn num(v: f32) -> Self {
        let clean = if v.abs() < 1e-6 { 0.0 } else { v as f64 };
        Self::Number((clean * 10_000.0).round() / 10_000.0)
    }

    pub fn int(v: i64) -> Self {
        Self::Number(v as f64)
    }

    #[inline(never)]
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        match self {
            Self::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    #[inline(never)]
    pub fn get_f32_or(&self, key: &str, default: f32) -> f32 {
        self.get(key).and_then(|v| v.as_f64()).map(|n| n as f32).unwrap_or(default)
    }

    #[inline(never)]
    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(|v| v.as_str())
    }

    #[inline(never)]
    pub fn get_arr(&self, key: &str) -> Option<&[JsonValue]> {
        self.get(key).and_then(|v| v.as_array())
    }

    #[inline(never)]
    pub fn get_obj(&self, key: &str) -> Option<&[(String, JsonValue)]> {
        self.get(key).and_then(|v| v.as_object())
    }

    #[inline(never)]
    pub fn get_bool_or(&self, key: &str, default: bool) -> bool {
        self.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        self.as_f64().map(|n| n.round() as i64)
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            Self::Array(v) => Some(v.as_slice()),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, JsonValue)]> {
        match self {
            Self::Object(v) => Some(v.as_slice()),
            _ => None,
        }
    }

    pub fn to_json_string(&self, pretty: bool) -> String {
        let mut out = String::with_capacity(256);
        self.write_to(&mut out, pretty, 0);
        out
    }

    fn write_to(&self, out: &mut String, pretty: bool, indent: usize) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Number(n) => {
                if !n.is_finite() {
                    out.push('0');
                } else if (n.fract()).abs() < 1e-9 && n.abs() < 9_007_199_254_740_992.0 {
                    let _ = write!(out, "{}", *n as i64);
                } else {
                    let s = format!("{n:.4}");
                    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
                    out.push_str(if trimmed == "-0" || trimmed.is_empty() {
                        "0"
                    } else {
                        trimmed
                    });
                }
            }
            Self::String(s) => write_escaped_str(out, s),
            Self::Array(items) => {
                out.push('[');
                let inline = !pretty
                    || items.is_empty()
                    || items.iter().all(|x| {
                        matches!(x, Self::Number(_) | Self::Bool(_) | Self::Null | Self::String(_))
                    });
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                        if inline && pretty {
                            out.push(' ');
                        }
                    }
                    if !inline {
                        out.push('\n');
                        push_indent(out, indent + 2);
                    }
                    item.write_to(out, pretty, indent + 2);
                }
                if !inline && !items.is_empty() {
                    out.push('\n');
                    push_indent(out, indent);
                }
                out.push(']');
            }
            Self::Object(entries) => {
                out.push('{');
                for (i, (k, v)) in entries.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    if pretty {
                        out.push('\n');
                        push_indent(out, indent + 2);
                    }
                    write_escaped_str(out, k);
                    out.push(':');
                    if pretty {
                        out.push(' ');
                    }
                    v.write_to(out, pretty, indent + 2);
                }
                if pretty && !entries.is_empty() {
                    out.push('\n');
                    push_indent(out, indent);
                }
                out.push('}');
            }
        }
    }
}

fn push_indent(out: &mut String, n: usize) {
    for _ in 0..n {
        out.push(' ');
    }
}

fn write_escaped_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Parse a UTF-8 JSON document into a `JsonValue`.
pub fn parse_json(src: &str) -> Result<JsonValue, String> {
    let mut p = Parser {
        bytes: src.as_bytes(),
        pos: 0,
    };
    p.skip_ws();
    let v = p.parse_value()?;
    p.skip_ws();
    if p.pos != p.bytes.len() {
        return Err(format!("trailing JSON tokens at byte {}", p.pos));
    }
    Ok(v)
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self) -> Result<JsonValue, String> {
        self.skip_ws();
        let b = self.peek().ok_or("unexpected EOF in JSON")?;
        match b {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => self.parse_string().map(JsonValue::String),
            b't' => self.expect_lit(b"true", JsonValue::Bool(true)),
            b'f' => self.expect_lit(b"false", JsonValue::Bool(false)),
            b'n' => self.expect_lit(b"null", JsonValue::Null),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(format!("unexpected JSON char '{}' at {}", b as char, self.pos)),
        }
    }

    fn expect_lit(&mut self, lit: &[u8], val: JsonValue) -> Result<JsonValue, String> {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(val)
        } else {
            Err(format!("invalid JSON literal at {}", self.pos))
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue, String> {
        self.pos += 1; // '{'
        self.skip_ws();
        let mut entries = Vec::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(entries));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(format!("expected JSON key string at {}", self.pos));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at {}", self.pos));
            }
            self.pos += 1;
            let val = self.parse_value()?;
            entries.push((key, val));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err(format!("expected ',' or '}}' at {}", self.pos)),
            }
        }
        Ok(JsonValue::Object(entries))
    }

    fn parse_array(&mut self) -> Result<JsonValue, String> {
        self.pos += 1; // '['
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err(format!("expected ',' or ']' at {}", self.pos)),
            }
        }
        Ok(JsonValue::Array(items))
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.pos += 1; // '"'
        let mut s = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            self.pos += 1;
            if b == b'"' {
                return Ok(s);
            }
            if b == b'\\' {
                if self.pos >= self.bytes.len() {
                    return Err("unterminated escape sequence".into());
                }
                let esc = self.bytes[self.pos];
                self.pos += 1;
                match esc {
                    b'"' => s.push('"'),
                    b'\\' => s.push('\\'),
                    b'/' => s.push('/'),
                    b'b' => s.push('\x08'),
                    b'f' => s.push('\x0c'),
                    b'n' => s.push('\n'),
                    b'r' => s.push('\r'),
                    b't' => s.push('\t'),
                    b'u' => {
                        if self.pos + 4 > self.bytes.len() {
                            return Err("truncated \\u escape".into());
                        }
                        let hex = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
                            .map_err(|_| "invalid utf8 in \\u")?;
                        let code = u32::from_str_radix(hex, 16)
                            .map_err(|_| "invalid hex in \\u")?;
                        self.pos += 4;
                        if let Some(ch) = char::from_u32(code) {
                            s.push(ch);
                        }
                    }
                    _ => return Err(format!("unknown escape \\{}", esc as char)),
                }
            } else {
                // Fast UTF-8 multi-byte decode
                let start = self.pos - 1;
                while self.pos < self.bytes.len()
                    && self.bytes[self.pos] != b'"'
                    && self.bytes[self.pos] != b'\\'
                {
                    self.pos += 1;
                }
                let chunk = std::str::from_utf8(&self.bytes[start..self.pos])
                    .map_err(|_| "invalid UTF-8 in JSON string")?;
                s.push_str(chunk);
            }
        }
        Err("unterminated JSON string".into())
    }

    fn parse_number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if self.peek().is_some_and(|b| b == b'e' || b == b'E') {
            self.pos += 1;
            if self.peek().is_some_and(|b| b == b'+' || b == b'-') {
                self.pos += 1;
            }
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "invalid utf8 in number")?;
        let n: f64 = s.parse().map_err(|_| format!("invalid JSON number '{s}'"))?;
        Ok(JsonValue::Number(n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_serialize_parse_roundtrip() {
        let v = JsonValue::obj(vec![
            ("name", JsonValue::String("tendo \"v1\"\nline2".into())),
            ("fps", JsonValue::int(60)),
            ("mix", JsonValue::num(0.75)),
            ("ok", JsonValue::Bool(true)),
            ("arr", JsonValue::Array(vec![JsonValue::int(1), JsonValue::Null])),
        ]);
        let s = v.to_json_string(true);
        let back = parse_json(&s).expect("parse json");
        assert_eq!(v, back);
    }
}
