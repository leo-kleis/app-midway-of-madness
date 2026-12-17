use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub enum Kv3Value {
    Null,
    Bool(bool),
    Number(f64),
    Str(String),
    Array(Vec<Kv3Value>),
    Object(BTreeMap<String, Kv3Value>),
}

impl Kv3Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Kv3Value]> {
        match self {
            Self::Array(arr) => Some(arr.as_slice()),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&BTreeMap<String, Kv3Value>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Kv3Value> {
        self.as_object()?.get(key)
    }
}

pub fn parse_kv3(input: &str) -> Result<Kv3Value, String> {
    let cleaned = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut parser = Parser::new(cleaned);
    parser.skip_ws_and_comments();
    parser.parse_value()
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn skip_ws_and_comments(&mut self) {
        loop {
            while let Some(ch) = self.peek() {
                if ch.is_whitespace() {
                    self.bump();
                } else {
                    break;
                }
            }

            if self.rest().starts_with("<!--") {
                if let Some(end) = self.rest().find("-->") {
                    self.pos += end + 3;
                    continue;
                }
                self.pos = self.src.len();
                return;
            }
            if self.rest().starts_with("//") {
                if let Some(end) = self.rest().find('\n') {
                    self.pos += end + 1;
                    continue;
                }
                self.pos = self.src.len();
                return;
            }
            if self.rest().starts_with("/*") {
                if let Some(end) = self.rest().find("*/") {
                    self.pos += end + 2;
                    continue;
                }
                self.pos = self.src.len();
                return;
            }
            break;
        }
    }

    fn parse_value(&mut self) -> Result<Kv3Value, String> {
        self.skip_ws_and_comments();
        let Some(ch) = self.peek() else {
            return Err("Unexpected EOF in KV3".to_string());
        };

        match ch {
            '{' => self.parse_object(),
            '[' => self.parse_array(),
            '"' => self.parse_string().map(Kv3Value::Str),
            '#' if self.rest().starts_with("#[") => self.parse_byte_array(),
            '-' | '0'..='9' => self.parse_number(),
            _ => self.parse_ident_or_tagged(),
        }
    }

    fn parse_object(&mut self) -> Result<Kv3Value, String> {
        self.bump(); // '{'
        let mut map = BTreeMap::new();
        loop {
            self.skip_ws_and_comments();
            match self.peek() {
                Some('}') => {
                    self.bump();
                    return Ok(Kv3Value::Object(map));
                }
                None => return Err("Unterminated KV3 object".to_string()),
                _ => {}
            }

            let key = if self.peek() == Some('"') {
                self.parse_string()?
            } else {
                self.parse_bare_key()?
            };

            self.skip_ws_and_comments();
            if self.peek() != Some('=') {
                return Err(format!("Expected '=' after key '{key}' at byte {}", self.pos));
            }
            self.bump();

            let val = self.parse_value()?;
            map.insert(key, val);

            self.skip_ws_and_comments();
            if self.peek() == Some(',') {
                self.bump();
            }
        }
    }

    fn parse_array(&mut self) -> Result<Kv3Value, String> {
        self.bump(); // '['
        let mut items = Vec::new();
        loop {
            self.skip_ws_and_comments();
            match self.peek() {
                Some(']') => {
                    self.bump();
                    return Ok(Kv3Value::Array(items));
                }
                None => return Err("Unterminated KV3 array".to_string()),
                _ => {}
            }

            items.push(self.parse_value()?);
            self.skip_ws_and_comments();
            if self.peek() == Some(',') {
                self.bump();
            }
        }
    }

    fn parse_byte_array(&mut self) -> Result<Kv3Value, String> {
        // #[ AA BB CC ]
        self.pos += 2;
        let start = self.pos;
        if let Some(end) = self.rest().find(']') {
            let content = self.rest()[..end].trim().to_string();
            self.pos = start + end + 1;
            Ok(Kv3Value::Str(content))
        } else {
            Err("Unterminated KV3 byte array".to_string())
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.rest().starts_with("\"\"\"") {
            self.pos += 3;
            if let Some(end) = self.rest().find("\"\"\"") {
                let s = self.rest()[..end].to_string();
                self.pos += end + 3;
                return Ok(s);
            }
            return Err("Unterminated multiline KV3 string".to_string());
        }

        self.bump(); // '"'
        let mut out = String::new();
        while let Some(c) = self.bump() {
            if c == '\\' {
                if let Some(esc) = self.bump() {
                    match esc {
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        other => {
                            out.push('\\');
                            out.push(other);
                        }
                    }
                }
                continue;
            }
            if c == '"' {
                return Ok(out);
            }
            out.push(c);
        }
        Err("Unterminated KV3 string".to_string())
    }

    fn parse_bare_key(&mut self) -> Result<String, String> {
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if ch.is_alphanumeric() || ch == '_' || ch == '-' || ch == '.' || ch == ':' {
                self.bump();
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(format!("Expected key at byte {}", self.pos));
        }
        Ok(self.src[start..self.pos].to_string())
    }

    fn parse_number(&mut self) -> Result<Kv3Value, String> {
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if ch.is_ascii_digit() || matches!(ch, '-' | '+' | '.' | 'e' | 'E') {
                self.bump();
            } else {
                break;
            }
        }
        let slice = &self.src[start..self.pos];
        slice
            .parse::<f64>()
            .map(Kv3Value::Number)
            .map_err(|e| format!("Invalid number '{slice}': {e}"))
    }

    fn parse_ident_or_tagged(&mut self) -> Result<Kv3Value, String> {
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if ch.is_alphanumeric() || ch == '_' {
                self.bump();
            } else {
                break;
            }
        }
        let ident = &self.src[start..self.pos];

        // Valores etiquetados en KV3, p. ej. resource:"..." o subclass:{...}
        if self.peek() == Some(':') {
            self.bump();
            return self.parse_value();
        }

        match ident {
            "true" => Ok(Kv3Value::Bool(true)),
            "false" => Ok(Kv3Value::Bool(false)),
            "null" => Ok(Kv3Value::Null),
            "" => Err(format!("Unexpected token at byte {}", self.pos)),
            other => Ok(Kv3Value::Str(other.to_string())),
        }
    }
}
