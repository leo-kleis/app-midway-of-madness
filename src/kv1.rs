use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub enum Kv1Value {
    Str(String),
    Map(Vec<(String, Kv1Value)>),
}

impl Kv1Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            Self::Map(_) => None,
        }
    }

    pub fn as_map(&self) -> Option<&[(String, Kv1Value)]> {
        match self {
            Self::Map(entries) => Some(entries.as_slice()),
            Self::Str(_) => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Kv1Value> {
        self.as_map()?.iter().find_map(|(k, v)| {
            if k.eq_ignore_ascii_case(key) {
                Some(v)
            } else {
                None
            }
        })
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key)?.as_str()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Str(String),
    LBrace,
    RBrace,
}

pub fn parse_kv1(input: &str) -> Result<Kv1Value, String> {
    let tokens = tokenize(input)?;
    let mut idx = 0;
    let entries = parse_entries(&tokens, &mut idx, false)?;
    Ok(Kv1Value::Map(entries))
}

pub fn parse_localization_tokens(input: &str) -> Result<BTreeMap<String, String>, String> {
    let root = parse_kv1(input)?;
    let mut map = BTreeMap::new();

    let lang = root
        .get("lang")
        .ok_or_else(|| "Missing 'lang' root block in localization file".to_string())?;
    let tokens = lang
        .get("Tokens")
        .and_then(Kv1Value::as_map)
        .ok_or_else(|| "Missing 'Tokens' block in localization file".to_string())?;

    for (key, value) in tokens {
        if let Some(text) = value.as_str() {
            map.insert(key.to_ascii_lowercase(), text.to_string());
        }
    }
    Ok(map)
}

fn parse_entries(
    tokens: &[Token],
    idx: &mut usize,
    stop_on_rbrace: bool,
) -> Result<Vec<(String, Kv1Value)>, String> {
    let mut entries = Vec::new();
    while *idx < tokens.len() {
        match &tokens[*idx] {
            Token::RBrace => {
                if stop_on_rbrace {
                    *idx += 1;
                    return Ok(entries);
                }
                return Err("Unexpected '}' at top level".to_string());
            }
            Token::Str(key) => {
                let key = key.clone();
                *idx += 1;

                // Directivas como #base "archivo.txt" se consumen y omiten
                if key.starts_with('#') {
                    if matches!(tokens.get(*idx), Some(Token::Str(_))) {
                        *idx += 1;
                    }
                    continue;
                }

                let Some(next) = tokens.get(*idx) else {
                    break;
                };

                match next {
                    Token::LBrace => {
                        *idx += 1;
                        let nested = parse_entries(tokens, idx, true)?;
                        entries.push((key, Kv1Value::Map(nested)));
                    }
                    Token::Str(val) => {
                        let val = val.clone();
                        *idx += 1;
                        // Consumir condicional opcional de Valve tipo [$WIN32] o [!$OSX]
                        if let Some(Token::Str(cond)) = tokens.get(*idx)
                            && cond.starts_with('[')
                            && cond.ends_with(']')
                        {
                            *idx += 1;
                        }
                        entries.push((key, Kv1Value::Str(val)));
                    }
                    Token::RBrace => {
                        return Err(format!("Unexpected '}}' after key '{key}'"));
                    }
                }
            }
            Token::LBrace => {
                return Err("Unexpected '{' without key".to_string());
            }
        }
    }

    Ok(entries)
}

fn tokenize(input: &str) -> Result<Vec<Token>, String> {
    let cleaned = input.strip_prefix('\u{feff}').unwrap_or(input);
    let chars: Vec<char> = cleaned.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '/' && chars.get(i + 1) == Some(&'/') {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if ch == '{' {
            tokens.push(Token::LBrace);
            i += 1;
            continue;
        }
        if ch == '}' {
            tokens.push(Token::RBrace);
            i += 1;
            continue;
        }
        if ch == '"' {
            i += 1;
            let mut s = String::new();
            while i < chars.len() {
                let c = chars[i];
                if c == '\\' && i + 1 < chars.len() {
                    let next = chars[i + 1];
                    match next {
                        'n' => s.push('\n'),
                        'r' => s.push('\r'),
                        't' => s.push('\t'),
                        '"' => s.push('"'),
                        '\\' => s.push('\\'),
                        other => {
                            s.push('\\');
                            s.push(other);
                        }
                    }
                    i += 2;
                    continue;
                }
                if c == '"' {
                    i += 1;
                    break;
                }
                s.push(c);
                i += 1;
            }
            tokens.push(Token::Str(s));
            continue;
        }

        let start = i;
        while i < chars.len()
            && !chars[i].is_whitespace()
            && chars[i] != '{'
            && chars[i] != '}'
            && chars[i] != '"'
        {
            if chars[i] == '/' && chars.get(i + 1) == Some(&'/') {
                break;
            }
            i += 1;
        }
        let word: String = chars[start..i].iter().collect();
        if !word.is_empty() {
            tokens.push(Token::Str(word));
        }
    }

    Ok(tokens)
}
