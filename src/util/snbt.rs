use anyhow::{anyhow, Result};

/// A minimal SNBT value representation sufficient for FTBQuests files.
#[derive(Debug, Clone, PartialEq)]
pub enum SnbtValue {
    String(String),
    Bool(bool),
    Int(i64),
    Long(i64),
    Float(f64),
    Double(f64),
    Byte(i8),
    Compound(Vec<(String, SnbtValue)>),
    List(Vec<SnbtValue>),
}

impl SnbtValue {
    pub fn as_str(&self) -> Option<&str> {
        match self { SnbtValue::String(s) => Some(s), _ => None }
    }
    pub fn as_compound(&self) -> Option<&Vec<(String, SnbtValue)>> {
        match self { SnbtValue::Compound(m) => Some(m), _ => None }
    }
    pub fn as_list(&self) -> Option<&Vec<SnbtValue>> {
        match self { SnbtValue::List(v) => Some(v), _ => None }
    }
    pub fn as_list_mut(&mut self) -> Option<&mut Vec<SnbtValue>> {
        match self { SnbtValue::List(v) => Some(v), _ => None }
    }
    pub fn as_compound_mut(&mut self) -> Option<&mut Vec<(String, SnbtValue)>> {
        match self { SnbtValue::Compound(m) => Some(m), _ => None }
    }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut SnbtValue> {
        self.as_compound_mut()?.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    pub fn get(&self, key: &str) -> Option<&SnbtValue> {
        self.as_compound()?.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(|v| v.as_str())
    }
    pub fn get_i64(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            SnbtValue::Int(n) | SnbtValue::Long(n) => Some(*n),
            SnbtValue::Double(n) | SnbtValue::Float(n) => Some(*n as i64),
            _ => None,
        }
    }
    pub fn get_f64(&self, key: &str) -> Option<f64> {
        match self.get(key)? {
            SnbtValue::Double(n) | SnbtValue::Float(n) => Some(*n),
            SnbtValue::Int(n) | SnbtValue::Long(n) => Some(*n as f64),
            _ => None,
        }
    }
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        match self.get(key)? { SnbtValue::Bool(b) => Some(*b), _ => None }
    }
    pub fn set(&mut self, key: &str, value: SnbtValue) {
        if let SnbtValue::Compound(map) = self {
            if let Some(entry) = map.iter_mut().find(|(k, _)| k == key) {
                entry.1 = value;
            } else {
                map.push((key.to_string(), value));
            }
        }
    }
    pub fn remove(&mut self, key: &str) {
        if let SnbtValue::Compound(map) = self {
            map.retain(|(k, _)| k != key);
        }
    }
}

pub fn parse(input: &str) -> Result<SnbtValue> {
    let mut p = Parser::new(input);
    let v = p.parse_value()?;
    p.skip_ws();
    Ok(v)
}

struct Parser<'a> {
    bytes: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn new(s: &'a str) -> Self { Self { bytes: s.as_bytes(), i: 0 } }

    fn peek(&self) -> Option<u8> { self.bytes.get(self.i).copied() }
    fn next(&mut self) -> Option<u8> { let b = self.peek()?; self.i += 1; Some(b) }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if b.is_ascii_whitespace() { self.i += 1; } else { break; }
        }
    }

    fn parse_value(&mut self) -> Result<SnbtValue> {
        self.skip_ws();
        match self.peek().ok_or_else(|| anyhow!("unexpected EOF"))? {
            b'{' => self.parse_compound(),
            b'[' => self.parse_list_or_array(),
            b'"' => self.parse_string().map(SnbtValue::String),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => self.parse_ident_or_string(),
        }
    }

    fn parse_compound(&mut self) -> Result<SnbtValue> {
        self.expect(b'{')?;
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(b'}') { self.i += 1; break; }
            let key = self.parse_key()?;
            self.skip_ws();
            self.expect(b':')?;
            let val = self.parse_value()?;
            items.push((key, val));
            self.skip_ws();
            if self.peek() == Some(b',') { self.i += 1; continue; }
            if self.peek() == Some(b'}') { self.i += 1; break; }
        }
        Ok(SnbtValue::Compound(items))
    }

    fn parse_key(&mut self) -> Result<String> {
        self.skip_ws();
        if self.peek() == Some(b'"') {
            return self.parse_string();
        }
        let start = self.i;
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.' || b == b'+' || b >= 0x80 {
                // accept UTF-8 bytes in unquoted keys (some lang files contain accented chars)
                self.i += 1;
            } else {
                break;
            }
        }
        if self.i == start {
            return Err(anyhow!("expected key at {}", self.i));
        }
        Ok(String::from_utf8_lossy(&self.bytes[start..self.i]).to_string())
    }

    fn parse_list_or_array(&mut self) -> Result<SnbtValue> {
        self.expect(b'[')?;
        self.skip_ws();
        // typed arrays like [B; ...], [I; ...], [L; ...]
        if self.i + 1 < self.bytes.len() && (self.bytes[self.i] == b'B' || self.bytes[self.i] == b'I' || self.bytes[self.i] == b'L') && self.bytes[self.i+1] == b';' {
            self.i += 2;
        }
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(b']') { self.i += 1; break; }
            let val = self.parse_value()?;
            items.push(val);
            self.skip_ws();
            if self.peek() == Some(b',') { self.i += 1; continue; }
            if self.peek() == Some(b']') { self.i += 1; break; }
        }
        Ok(SnbtValue::List(items))
    }

    fn parse_string(&mut self) -> Result<String> {
        self.expect(b'"')?;
        let mut out = String::new();
        while let Some(b) = self.next() {
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = self.next().ok_or_else(|| anyhow!("unterminated escape"))?;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let mut code = String::new();
                            for _ in 0..4 {
                                if let Some(h) = self.next() { code.push(h as char); }
                            }
                            if let Ok(n) = u16::from_str_radix(&code, 16) {
                                if let Some(ch) = char::from_u32(n as u32) { out.push(ch); }
                            }
                        }
                        other => { out.push('\\'); out.push(other as char); }
                    }
                }
                b if b < 0x80 => out.push(b as char),
                _ => {
                    // UTF-8 multibyte sequence inside quoted string.
                    let mut buf = vec![b];
                    // determine expected length from lead byte
                    let expected = if b & 0xE0 == 0xC0 { 2 }
                        else if b & 0xF0 == 0xE0 { 3 }
                        else if b & 0xF8 == 0xF0 { 4 }
                        else { 1 };
                    for _ in 1..expected {
                        match self.peek() {
                            Some(nb) if nb & 0xC0 == 0x80 => { buf.push(nb); self.i += 1; }
                            _ => break,
                        }
                    }
                    match String::from_utf8(buf.clone()) {
                        Ok(s) => out.push_str(&s),
                        Err(_) => {
                            // fallback: keep bytes as latin1-ish chars to avoid hard fail
                            for bb in buf { out.push(bb as char); }
                        }
                    }
                }
            }
        }
        Err(anyhow!("unterminated string"))
    }

    fn parse_number(&mut self) -> Result<SnbtValue> {
        let start = self.i;
        if self.peek() == Some(b'-') { self.i += 1; }
        let mut has_dot = false;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() { self.i += 1; }
            else if b == b'.' { has_dot = true; self.i += 1; }
            else { break; }
        }
        let num_str = String::from_utf8_lossy(&self.bytes[start..self.i]).to_string();
        let suffix = self.peek().unwrap_or(b' ');
        match suffix {
            b'b' | b'B' => { self.i += 1; Ok(SnbtValue::Byte(num_str.parse().unwrap_or(0))) }
            b's' | b'S' => { self.i += 1; Ok(SnbtValue::Int(num_str.parse().unwrap_or(0))) }
            b'l' | b'L' => { self.i += 1; Ok(SnbtValue::Long(num_str.parse().unwrap_or(0))) }
            b'f' | b'F' => { self.i += 1; Ok(SnbtValue::Float(num_str.parse().unwrap_or(0.0))) }
            b'd' | b'D' => { self.i += 1; Ok(SnbtValue::Double(num_str.parse().unwrap_or(0.0))) }
            _ => {
                if has_dot { Ok(SnbtValue::Double(num_str.parse().unwrap_or(0.0))) }
                else { Ok(SnbtValue::Long(num_str.parse().unwrap_or(0))) }
            }
        }
    }

    fn parse_ident_or_string(&mut self) -> Result<SnbtValue> {
        let start = self.i;
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.' || b == b':' || b == b'/' || b >= 0x80 {
                self.i += 1;
            } else { break; }
        }
        if self.i == start {
            // Be tolerant: consume one byte so we don't infinite-loop on malformed files.
            let b = self.next().unwrap();
            let mut buf = vec![b];
            // try to consume a full UTF-8 sequence
            if b >= 0x80 {
                let expected = if b & 0xE0 == 0xC0 { 2 } else if b & 0xF0 == 0xE0 { 3 } else if b & 0xF8 == 0xF0 { 4 } else { 1 };
                for _ in 1..expected {
                    match self.peek() { Some(nb) if nb & 0xC0 == 0x80 => { buf.push(nb); self.i += 1; } _ => break }
                }
            }
            let token = String::from_utf8_lossy(&buf).to_string();
            return Ok(SnbtValue::String(token));
        }
        let token = String::from_utf8_lossy(&self.bytes[start..self.i]).to_string();
        match token.as_str() {
            "true" => Ok(SnbtValue::Bool(true)),
            "false" => Ok(SnbtValue::Bool(false)),
            _ => Ok(SnbtValue::String(token)),
        }
    }

    fn expect(&mut self, b: u8) -> Result<()> {
        self.skip_ws();
        match self.next() {
            Some(x) if x == b => Ok(()),
            Some(x) => Err(anyhow!("expected '{}' got '{}' at {}", b as char, x as char, self.i.saturating_sub(1))),
            None => Err(anyhow!("expected '{}' got EOF", b as char)),
        }
    }
}

/// Pretty-print SNBT in the FTBQuests multiline style.
pub fn to_pretty_snbt(v: &SnbtValue) -> String {
    let mut out = String::new();
    write_value(&mut out, v, 0, false);
    out.push('\n');
    out
}

fn indent(out: &mut String, n: usize) {
    for _ in 0..n { out.push('\t'); }
}

fn is_simple_key(k: &str) -> bool {
    !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' || c == '+')
}

fn write_key(out: &mut String, k: &str) {
    if is_simple_key(k) { out.push_str(k); }
    else { write_string(out, k); }
}

fn write_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_value(out: &mut String, v: &SnbtValue, level: usize, inline: bool) {
    match v {
        SnbtValue::String(s) => write_string(out, s),
        SnbtValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        SnbtValue::Int(n) => { out.push_str(&n.to_string()); }
        SnbtValue::Long(n) => {
            out.push_str(&n.to_string());
            // FTBQuests uses bare ints for many longs; keep suffix only when large or negative? safer to use L for longs
            out.push('L');
        }
        SnbtValue::Float(n) => { out.push_str(&format_float(*n as f64)); out.push('f'); }
        SnbtValue::Double(n) => { out.push_str(&format_float(*n)); out.push('d'); }
        SnbtValue::Byte(n) => { out.push_str(&n.to_string()); out.push('b'); }
        SnbtValue::Compound(items) => {
            if items.is_empty() { out.push_str("{ }"); return; }
            // inline small compounds
            let simple = !inline && items.len() <= 2 && items.iter().all(|(_, v)| matches!(v, SnbtValue::String(_) | SnbtValue::Int(_) | SnbtValue::Long(_) | SnbtValue::Double(_) | SnbtValue::Float(_) | SnbtValue::Bool(_)));
            if simple {
                out.push_str("{ ");
                for (i, (k, val)) in items.iter().enumerate() {
                    if i > 0 { out.push_str(", "); }
                    write_key(out, k);
                    out.push_str(": ");
                    write_value(out, val, level, true);
                }
                out.push_str(" }");
                return;
            }
            out.push_str("{\n");
            for (k, val) in items {
                indent(out, level + 1);
                write_key(out, k);
                out.push_str(": ");
                write_value(out, val, level + 1, false);
                out.push('\n');
            }
            indent(out, level);
            out.push('}');
        }
        SnbtValue::List(items) => {
            if items.is_empty() { out.push_str("[ ]"); return; }
            let all_primitive = items.iter().all(|v| matches!(v, SnbtValue::String(_) | SnbtValue::Int(_) | SnbtValue::Long(_) | SnbtValue::Double(_) | SnbtValue::Float(_) | SnbtValue::Bool(_)));
            if all_primitive && items.len() <= 6 {
                out.push_str("[");
                for (i, v) in items.iter().enumerate() {
                    if i > 0 { out.push_str(", "); } else { out.push(' '); }
                    write_value(out, v, level, true);
                }
                out.push_str(" ]");
                return;
            }
            out.push_str("[\n");
            for (i, v) in items.iter().enumerate() {
                indent(out, level + 1);
                write_value(out, v, level + 1, false);
                if i + 1 < items.len() { /* FTB style omits commas in many places but commas are safe; keep them */ }
                out.push('\n');
            }
            indent(out, level);
            out.push(']');
        }
    }
}

fn format_float(n: f64) -> String {
    if n.fract() == 0.0 { format!("{:.1}", n) } else { format!("{}", n) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utf8_string() {
        let v = parse("{ title: \"Mudas de Emergência\" }").unwrap();
        assert_eq!(v.get_str("title"), Some("Mudas de Emergência"));
    }

    #[test]
    fn round_trip_basic() {
        let input = "{\n\tid: \"test\"\n\tvalue: 1.5d\n\tflag: true\n}\n";
        let v = parse(input).unwrap();
        assert_eq!(v.get_str("id"), Some("test"));
        let out = to_pretty_snbt(&v);
        let v2 = parse(&out).unwrap();
        assert_eq!(v2.get_str("id"), Some("test"));
    }
}

#[cfg(test)]
mod tests2 {
    use super::*;
    #[test]
    fn parse_ae2_addons() {
        let p = r"C:\Users\Owner\AppData\Roaming\PrismLauncher\instances\Testing Modpack For Quest-KUBE Tool\minecraft\config\ftbquests\quests\chapters\ae2_addons.snbt";
        let text = std::fs::read_to_string(p).unwrap();
        let r = parse(&text);
        if let Err(e) = &r {
            panic!("parse error: {e:#}");
        }
    }
}
