//! Valve's text format: `"key" "value"` and `"key" { ... }`, as in `libraryfolders.vdf`.

const MAX_DEPTH: usize = 32;

#[derive(Debug, Default)]
pub struct Table(Vec<(String, Value)>);

#[derive(Debug)]
enum Value {
    Text(String),
    Table(Table),
}

/// Valve's own reader ignores upper and lower case in keys.
impl Table {
    pub fn text(&self, key: &str) -> Option<&str> {
        self.0.iter().find_map(|(name, value)| match value {
            Value::Text(text) if name.eq_ignore_ascii_case(key) => Some(text.as_str()),
            _ => None,
        })
    }

    pub fn table(&self, key: &str) -> Option<&Table> {
        self.tables()
            .find(|(name, _)| name.eq_ignore_ascii_case(key))
            .map(|(_, table)| table)
    }

    pub fn tables(&self) -> impl Iterator<Item = (&str, &Table)> {
        self.0.iter().filter_map(|(name, value)| match value {
            Value::Table(table) => Some((name.as_str(), table)),
            Value::Text(_) => None,
        })
    }
}

#[derive(Debug, PartialEq)]
enum Token {
    Text(String),
    Open,
    Close,
}

pub fn parse(text: &str) -> Result<Table, String> {
    let mut tokens = Tokens(text.trim_start_matches('\u{feff}'));
    let table = parse_table(&mut tokens, 0)?;
    Ok(table)
}

fn parse_table(tokens: &mut Tokens, depth: usize) -> Result<Table, String> {
    if depth > MAX_DEPTH {
        return Err("it is nested too deeply".to_owned());
    }
    let mut table = Table::default();
    loop {
        let key = match tokens.next()? {
            Some(Token::Text(key)) => key,
            Some(Token::Close) if depth > 0 => return Ok(table),
            None if depth == 0 => return Ok(table),
            None => return Err("it ends too early".to_owned()),
            Some(_) => return Err("a bracket is in the wrong place".to_owned()),
        };
        let value = match tokens.next()? {
            Some(Token::Text(value)) => Value::Text(value),
            Some(Token::Open) => Value::Table(parse_table(tokens, depth + 1)?),
            _ => return Err(format!("`{key}` has no value")),
        };
        table.0.push((key, value));
    }
}

/// The part of the text that was not read yet.
struct Tokens<'t>(&'t str);

impl Tokens<'_> {
    fn next(&mut self) -> Result<Option<Token>, String> {
        loop {
            self.0 = self.0.trim_start();
            let Some(comment) = self.0.strip_prefix("//") else {
                break;
            };
            self.0 = comment.split_once('\n').map_or("", |(_, rest)| rest);
        }
        let Some(first) = self.0.chars().next() else {
            return Ok(None);
        };
        match first {
            '{' | '}' => {
                self.0 = &self.0[1..];
                Ok(Some(if first == '{' {
                    Token::Open
                } else {
                    Token::Close
                }))
            }
            '"' => self.quoted().map(Some),
            _ => {
                let end = self
                    .0
                    .find(|c: char| c.is_whitespace() || matches!(c, '{' | '}' | '"'));
                let (word, rest) = self.0.split_at(end.unwrap_or(self.0.len()));
                self.0 = rest;
                Ok(Some(Token::Text(word.to_owned())))
            }
        }
    }

    fn quoted(&mut self) -> Result<Token, String> {
        let mut text = String::new();
        let mut characters = self.0.char_indices().skip(1);
        while let Some((at, character)) = characters.next() {
            match character {
                '"' => {
                    self.0 = &self.0[at + 1..];
                    return Ok(Token::Text(text));
                }
                '\\' => match characters.next() {
                    Some((_, 'n')) => text.push('\n'),
                    Some((_, 't')) => text.push('\t'),
                    Some((_, other)) => text.push(other),
                    None => break,
                },
                other => text.push(other),
            }
        }
        Err("a quotation mark is missing".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_nesting_escapes_and_comments() {
        let table = parse(
            "// made by hand\n\"Root\"\n{\n\t\"path\"\t\t\"D:\\\\Steam \\\"x\\\"\"\n plain word\n\
             \t\"inner\" { \"A\" \"1\" }\n}\n",
        )
        .unwrap();
        let root = table.table("root").unwrap();
        assert_eq!(root.text("PATH"), Some("D:\\Steam \"x\""));
        assert_eq!(root.text("plain"), Some("word"));
        assert_eq!(root.table("inner").unwrap().text("a"), Some("1"));
        assert_eq!(root.text("inner"), None);
    }

    #[test]
    fn damaged_files_are_errors_and_not_panics() {
        let deep = "a {".repeat(100_000);
        for bad in ["\"a", "a {", "}", "a }", "a", "{", "\"a\\", &deep] {
            assert!(parse(bad).is_err(), "{}", &bad[..bad.len().min(20)]);
        }
        assert!(parse("").unwrap().0.is_empty());
    }
}
