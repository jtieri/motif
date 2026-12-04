//! The small part of YAML a scheme file uses.
//!
//! A scheme is a mapping of text fields with one nested mapping, `palette`,
//! of text values. [`parse`] reads a file through the event stream of
//! [`saphyr_parser`] and keeps only that shape: the top-level mapping's
//! scalar values and any mapping of scalars one level down. Other values
//! are skipped. Nothing is built from the events that is not kept, so the
//! work done is bounded by the input's size and by these rules:
//!
//! - the file holds one document, whose top level is a mapping;
//! - keys are scalars and are unique within their mapping;
//! - aliases are refused, so nothing is expanded;
//! - collections nest at most [`MAX_DEPTH`] deep and the file has at most
//!   [`MAX_NODES`] nodes.

use saphyr_parser::{Event, Parser, ScalarStyle, ScanError, Span};

use super::{SchemeError, SchemeErrorKind};

/// The deepest nesting of collections accepted. A scheme needs two.
pub const MAX_DEPTH: usize = 8;

/// The most nodes (scalars and collections) accepted. A Base24 scheme with
/// every optional field has about 70.
pub const MAX_NODES: usize = 4096;

/// A scalar and the 1-based line it starts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Scalar {
    pub(crate) text: String,
    pub(crate) line: usize,
    /// Whether the scalar is plain, neither quoted nor a block.
    pub(crate) plain: bool,
}

impl Scalar {
    /// Reports whether the scalar is YAML's null: empty, `~` or `null` when
    /// plain.
    pub(crate) fn is_null(&self) -> bool {
        self.plain && matches!(self.text.as_str(), "" | "~" | "null" | "Null" | "NULL")
    }
}

/// A value of the top-level mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Value {
    /// A scalar.
    Scalar(Scalar),
    /// A mapping whose keys and values are all scalars.
    Mapping(Vec<(Scalar, Scalar)>),
    /// A sequence, or a mapping holding a collection, starting on a line.
    Other(usize),
}

/// The top-level mapping of a document, in file order.
pub(crate) type Document = Vec<(Scalar, Value)>;

/// Parses `text` as a YAML document whose top level is a mapping.
pub(crate) fn parse(text: &str) -> Result<Document, SchemeError> {
    let mut events = Events {
        parser: Parser::new_from_str(text),
        nodes: 0,
    };
    let (event, line) = events.next()?;
    if event != Event::StreamStart {
        return Err(unexpected(line));
    }
    let (event, line) = events.next()?;
    if !matches!(event, Event::DocumentStart(_)) {
        return Err(SchemeError::at(line, SchemeErrorKind::NotAMapping));
    }
    let (event, line) = events.next()?;
    if !matches!(event, Event::MappingStart(..)) {
        return Err(SchemeError::at(line, SchemeErrorKind::NotAMapping));
    }

    let mut document = Document::new();
    loop {
        let (event, line) = events.next()?;
        let key = match event {
            Event::MappingEnd => break,
            event => key(event, line)?,
        };
        if document.iter().any(|(k, _)| k.text == key.text) {
            return Err(SchemeError::at(
                line,
                SchemeErrorKind::DuplicateKey(key.text),
            ));
        }
        let value = events.value()?;
        document.push((key, value));
    }

    let (event, line) = events.next()?;
    if event != Event::DocumentEnd {
        return Err(unexpected(line));
    }
    match events.next()? {
        (Event::StreamEnd, _) => Ok(document),
        (_, line) => Err(SchemeError::at(line, SchemeErrorKind::SeveralDocuments)),
    }
}

/// The parser's events, counted and checked for aliases.
struct Events<'a> {
    parser: Parser<'a, saphyr_parser::StrInput<'a>>,
    nodes: usize,
}

impl<'a> Events<'a> {
    /// Returns the next event and its line.
    fn next(&mut self) -> Result<(Event<'a>, usize), SchemeError> {
        let (event, span): (Event<'a>, Span) = match self.parser.next_event() {
            Some(Ok(next)) => next,
            Some(Err(err)) => return Err(syntax(&err)),
            // The parser ends every stream with StreamEnd, after which
            // nothing is asked of it.
            None => return Err(unexpected(0)),
        };
        let line = span.start.line();
        match event {
            Event::Alias(_) => return Err(SchemeError::at(line, SchemeErrorKind::Alias)),
            Event::Scalar(..) | Event::MappingStart(..) | Event::SequenceStart(..) => {
                self.nodes += 1;
                if self.nodes > MAX_NODES {
                    return Err(SchemeError::at(line, SchemeErrorKind::TooManyNodes));
                }
            }
            _ => {}
        }
        Ok((event, line))
    }

    /// Reads a value of the top-level mapping.
    fn value(&mut self) -> Result<Value, SchemeError> {
        let (event, line) = self.next()?;
        match event {
            Event::Scalar(text, style, ..) => Ok(Value::Scalar(scalar(&text, style, line))),
            Event::SequenceStart(..) => {
                self.skip(2)?;
                Ok(Value::Other(line))
            }
            Event::MappingStart(..) => self.mapping(line),
            _ => Err(unexpected(line)),
        }
    }

    /// Reads a mapping one level down, after its start. A mapping holding a
    /// collection is skipped.
    fn mapping(&mut self, start: usize) -> Result<Value, SchemeError> {
        let mut entries: Vec<(Scalar, Scalar)> = Vec::new();
        let mut flat = true;
        loop {
            let (event, line) = self.next()?;
            let key = match event {
                Event::MappingEnd => break,
                event => key(event, line)?,
            };
            if entries.iter().any(|(k, _)| k.text == key.text) {
                return Err(SchemeError::at(
                    line,
                    SchemeErrorKind::DuplicateKey(key.text),
                ));
            }
            let (event, line) = self.next()?;
            match event {
                Event::Scalar(text, style, ..) => {
                    entries.push((key, scalar(&text, style, line)));
                }
                Event::SequenceStart(..) | Event::MappingStart(..) => {
                    self.skip(3)?;
                    flat = false;
                }
                _ => return Err(unexpected(line)),
            }
        }
        Ok(if flat {
            Value::Mapping(entries)
        } else {
            Value::Other(start)
        })
    }

    /// Skips the rest of a collection whose start, at nesting `depth`, has
    /// been read.
    fn skip(&mut self, depth: usize) -> Result<(), SchemeError> {
        let mut depth = depth;
        let mut open = 1_usize;
        while open > 0 {
            let (event, line) = self.next()?;
            match event {
                Event::SequenceStart(..) | Event::MappingStart(..) => {
                    open += 1;
                    depth += 1;
                    if depth > MAX_DEPTH {
                        return Err(SchemeError::at(line, SchemeErrorKind::TooDeep));
                    }
                }
                Event::SequenceEnd | Event::MappingEnd => {
                    open -= 1;
                    depth -= 1;
                }
                Event::Scalar(..) => {}
                _ => return Err(unexpected(line)),
            }
        }
        Ok(())
    }
}

/// Returns the key an event starts, which must be a scalar.
fn key(event: Event<'_>, line: usize) -> Result<Scalar, SchemeError> {
    match event {
        Event::Scalar(text, style, ..) => Ok(scalar(&text, style, line)),
        _ => Err(SchemeError::at(line, SchemeErrorKind::ComplexKey)),
    }
}

fn scalar(text: &str, style: ScalarStyle, line: usize) -> Scalar {
    Scalar {
        text: text.to_owned(),
        line,
        plain: style == ScalarStyle::Plain,
    }
}

fn syntax(err: &ScanError) -> SchemeError {
    SchemeError::at(
        err.marker().line(),
        SchemeErrorKind::Syntax(err.info().to_owned()),
    )
}

/// An event the parser does not produce in that place for valid YAML.
fn unexpected(line: usize) -> SchemeError {
    SchemeError::at(
        line,
        SchemeErrorKind::Syntax("unexpected YAML structure".to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(text: &str) -> SchemeErrorKind {
        parse(text).unwrap_err().kind().clone()
    }

    fn text(value: &Value) -> &str {
        match value {
            Value::Scalar(s) => &s.text,
            other => panic!("not a scalar: {other:?}"),
        }
    }

    #[test]
    fn reads_scalars_and_one_nested_mapping() {
        let doc = parse(
            "# comment\nname: \"A: B\"\nslug: 'a'\nplain: x # trailing\n\
             palette:\n  base00: \"#000000\"\n  base01: 111111\n",
        )
        .unwrap();
        let keys: Vec<&str> = doc.iter().map(|(k, _)| k.text.as_str()).collect();
        assert_eq!(keys, ["name", "slug", "plain", "palette"]);
        assert_eq!(text(&doc[0].1), "A: B");
        assert_eq!(text(&doc[2].1), "x");
        assert_eq!(doc[0].0.line, 2);
        let Value::Mapping(palette) = &doc[3].1 else {
            panic!("palette is not a mapping");
        };
        assert_eq!(palette[1].0.text, "base01");
        assert_eq!(palette[1].1.text, "111111");
        assert!(palette[1].1.plain);
        assert_eq!(palette[1].1.line, 7);
    }

    #[test]
    fn reads_flow_style_and_explicit_documents() {
        let doc = parse("---\n{name: x, palette: {base00: '#000000'}}\n...\n").unwrap();
        assert_eq!(doc.len(), 2);
        assert!(matches!(&doc[1].1, Value::Mapping(m) if m.len() == 1));
    }

    #[test]
    fn skips_values_of_other_shapes() {
        let doc = parse("tags: [a, b]\nmeta: {a: {b: c}}\nname: x\n").unwrap();
        assert_eq!(doc[0].1, Value::Other(1));
        assert_eq!(doc[1].1, Value::Other(2));
        assert_eq!(text(&doc[2].1), "x");
    }

    #[test]
    fn recognizes_null() {
        let doc = parse("a:\nb: ~\nc: null\nd: 'null'\ne: \"\"\n").unwrap();
        let nulls: Vec<bool> = doc
            .iter()
            .map(|(_, v)| matches!(v, Value::Scalar(s) if s.is_null()))
            .collect();
        assert_eq!(nulls, [true, true, true, false, false]);
    }

    #[test]
    fn refuses_other_documents() {
        assert_eq!(kind(""), SchemeErrorKind::NotAMapping);
        assert_eq!(kind("just text\n"), SchemeErrorKind::NotAMapping);
        assert_eq!(kind("- a\n- b\n"), SchemeErrorKind::NotAMapping);
        assert_eq!(kind("a: 1\n---\nb: 2\n"), SchemeErrorKind::SeveralDocuments);
    }

    #[test]
    fn refuses_aliases_and_complex_keys() {
        assert_eq!(kind("a: &x 1\nb: *x\n"), SchemeErrorKind::Alias);
        assert_eq!(kind("p:\n  a: &x 1\n  b: *x\n"), SchemeErrorKind::Alias);
        assert_eq!(kind("? [a]\n: b\n"), SchemeErrorKind::ComplexKey);
        assert_eq!(kind("p: {[a]: b}\n"), SchemeErrorKind::ComplexKey);
    }

    #[test]
    fn refuses_duplicate_keys() {
        let err = parse("a: 1\nb: 2\na: 3\n").unwrap_err();
        assert_eq!(err.kind(), &SchemeErrorKind::DuplicateKey("a".into()));
        assert_eq!(err.line(), Some(3));
        assert_eq!(
            kind("p:\n  base00: a\n  base00: b\n"),
            SchemeErrorKind::DuplicateKey("base00".into())
        );
    }

    #[test]
    fn limits_depth_and_size() {
        // The top-level mapping is the first level.
        let levels = MAX_DEPTH - 1;
        let deep = format!("a: {}{}\n", "[".repeat(levels), "]".repeat(levels));
        assert!(parse(&deep).is_ok());
        let deeper = format!("a: {}{}\n", "[".repeat(levels + 1), "]".repeat(levels + 1));
        assert_eq!(kind(&deeper), SchemeErrorKind::TooDeep);
        // The scanner has its own limit, which it may reach first.
        let very_deep = format!("a: {}\n", "[".repeat(10_000));
        assert!(matches!(
            kind(&very_deep),
            SchemeErrorKind::TooDeep | SchemeErrorKind::Syntax(_)
        ));

        let many = format!("a: [{}]\n", "x,".repeat(MAX_NODES));
        assert_eq!(kind(&many), SchemeErrorKind::TooManyNodes);
    }

    #[test]
    fn reports_syntax_errors_with_a_line() {
        let err = parse("name: x\npalette:\n  base00: \"#000000\n").unwrap_err();
        assert!(matches!(err.kind(), SchemeErrorKind::Syntax(_)));
        assert!(err.line().is_some());
        assert!(matches!(kind("a: b: c\n"), SchemeErrorKind::Syntax(_)));
        assert!(matches!(kind("a:\tb\n\t- c"), SchemeErrorKind::Syntax(_)));
    }
}
