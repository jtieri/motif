//! Just enough Rust highlighting for the editor's sample code.

/// The syntax groups the sample uses, named as in Neovim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    Normal,
    Comment,
    Keyword,
    Function,
    Macro,
    Type,
    String,
    Number,
    Delimiter,
}

const KEYWORDS: &[&str] = &[
    "as", "else", "fn", "for", "if", "in", "let", "mut", "pub", "return", "use", "while",
];

const TYPES: &[&str] = &["str", "usize", "f64", "bool", "Self", "Some", "None"];

/// Splits a line of Rust into runs of one syntax group.
pub(crate) fn line(text: &str) -> Vec<(Group, &str)> {
    let mut runs: Vec<(Group, usize, usize)> = Vec::new();
    let mut pos = 0;
    while let Some(c) = text[pos..].chars().next() {
        let rest = &text[pos..];
        let (group, len) = if rest.starts_with("//") {
            (Group::Comment, rest.len())
        } else if c == '"' {
            (Group::String, string_len(rest))
        } else if c.is_ascii_digit() {
            let len = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
                .unwrap_or(rest.len());
            (Group::Number, len)
        } else if c.is_alphabetic() || c == '_' {
            word(rest)
        } else if matches!(c, ';' | ',' | ':' | '.') {
            (Group::Delimiter, c.len_utf8())
        } else {
            (Group::Normal, c.len_utf8())
        };
        let end = pos + len;
        match runs.last_mut() {
            // Merge plain runs so the scene has fewer text elements.
            Some((Group::Normal, _, last_end)) if group == Group::Normal => *last_end = end,
            _ => runs.push((group, pos, end)),
        }
        pos = end;
    }
    runs.into_iter()
        .map(|(group, start, end)| (group, &text[start..end]))
        .collect()
}

fn string_len(s: &str) -> usize {
    let mut escaped = false;
    for (i, c) in s.char_indices().skip(1) {
        match c {
            '\\' if !escaped => escaped = true,
            '"' if !escaped => return i + 1,
            _ => escaped = false,
        }
    }
    s.len()
}

fn word(s: &str) -> (Group, usize) {
    let len = s
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(s.len());
    let w = &s[..len];
    let next = s[len..].chars().next();
    let group = if KEYWORDS.contains(&w) {
        Group::Keyword
    } else if next == Some('!') {
        return (Group::Macro, len + 1);
    } else if next == Some('(') {
        Group::Function
    } else if TYPES.contains(&w) || w.starts_with(|c: char| c.is_ascii_uppercase()) {
        Group::Type
    } else {
        Group::Normal
    };
    (group, len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_a_line() {
        let runs = line(r#"    let n = f("a\"b", 3); // done"#);
        assert_eq!(
            runs,
            vec![
                (Group::Normal, "    "),
                (Group::Keyword, "let"),
                (Group::Normal, " n = "),
                (Group::Function, "f"),
                (Group::Normal, "("),
                (Group::String, r#""a\"b""#),
                (Group::Delimiter, ","),
                (Group::Normal, " "),
                (Group::Number, "3"),
                (Group::Normal, ")"),
                (Group::Delimiter, ";"),
                (Group::Normal, " "),
                (Group::Comment, "// done"),
            ]
        );
    }

    #[test]
    fn knows_macros_and_types() {
        let runs = line("println!(HashMap)");
        assert_eq!(runs[0], (Group::Macro, "println!"));
        assert_eq!(runs[2], (Group::Type, "HashMap"));
    }
}
