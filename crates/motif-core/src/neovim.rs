//! Reading an Omarchy theme's `neovim.lua` as data.
//!
//! The file is a [lazy.nvim](https://lazy.folke.io) plugin spec, usually
//! `LazyVim`'s:
//!
//! ```lua
//! return {
//!   { "folke/tokyonight.nvim", priority = 1000 },
//!   { "LazyVim/LazyVim", opts = { colorscheme = "tokyonight-night" } },
//! }
//! ```
//!
//! It is Lua, so it is parsed with [`full_moon`] and never run. Only string
//! literals in known places are read: the first plugin's `owner/repo` (or
//! its `https://` URL), and
//! the colorscheme from `LazyVim`'s `opts.colorscheme` or, failing that, from a
//! `vim.cmd.colorscheme("name")` or `vim.cmd("colorscheme name")` call with a
//! literal argument. A colorscheme chosen by a function or a variable is
//! ignored with a warning.
//!
//! `full_moon` parses recursively, so deeply nested input could overflow the
//! stack. [`extract`] therefore refuses a file larger than [`MAX_SIZE`] or
//! nested deeper than [`MAX_NESTING`] before parsing it, and parses it on a
//! thread with a stack large enough for anything that passes.

use full_moon::ast::{
    Call, Expression, Field, FunctionArgs, FunctionCall, LastStmt, Prefix, Stmt, Suffix, Var,
};
use full_moon::tokenizer::{TokenReference, TokenType};
use full_moon::visitors::Visitor;

use crate::fetch::Remote;
use crate::theme::NeovimSpec;

/// The largest `neovim.lua` read, in bytes. The largest in the Omarchy
/// catalog is about 15 KB.
pub const MAX_SIZE: u64 = 64 * 1024;

/// The deepest nesting of brackets, blocks and operator chains parsed.
pub const MAX_NESTING: usize = 64;

/// The stack of the parsing thread, in bytes: measured at under 32 KB per
/// level of nesting, so [`MAX_NESTING`] on each of the three measures needs
/// about 6 MB.
const STACK_SIZE: usize = 16 * 1024 * 1024;

/// The plugin spec `LazyVim`'s options live in.
const LAZYVIM: &str = "LazyVim/LazyVim";

/// What [`extract`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extracted {
    /// The plugin and colorscheme, if either was found.
    pub spec: Option<NeovimSpec>,
    /// Why something was not read.
    pub warnings: Vec<String>,
}

/// Reads the plugin and colorscheme from the source of a `neovim.lua`.
///
/// This never fails: anything it cannot read as literal data is reported in
/// [`Extracted::warnings`].
#[must_use]
pub fn extract(source: &str) -> Extracted {
    if source.len() as u64 > MAX_SIZE {
        return warning(format!("is larger than {MAX_SIZE} bytes"));
    }
    if nesting(source) > MAX_NESTING {
        return warning(format!("is nested more than {MAX_NESTING} levels deep"));
    }
    // full_moon 3.0 panics on a backtick outside a string or comment, where
    // Lua 5.1 allows none. Any other character it does not expect is a
    // parse error, so backticks become dollar signs. Inside a string or
    // comment that changes nothing read: no name read may hold either.
    let owned = source.replace('`', "$");
    let parsed = std::thread::Builder::new()
        .name("neovim.lua".to_owned())
        .stack_size(STACK_SIZE)
        .spawn(move || parse(&owned))
        .map(std::thread::JoinHandle::join);
    match parsed {
        Ok(Ok(extracted)) => extracted,
        // A parser bug on input it should refuse is reported, not passed on.
        Ok(Err(_)) => warning("could not be parsed".to_owned()),
        Err(err) => warning(format!("cannot be parsed: {err}")),
    }
}

fn warning(message: String) -> Extracted {
    Extracted {
        spec: None,
        warnings: vec![message],
    }
}

/// Parses the source and reads the spec it returns.
fn parse(source: &str) -> Extracted {
    let Ok(ast) = full_moon::parse(source) else {
        return warning("is not valid Lua 5.1".to_owned());
    };
    let block = ast.nodes();
    let Some(LastStmt::Return(ret)) = block.last_stmt() else {
        return warning("returns no plugin spec".to_owned());
    };
    let Some(mut returned) = ret.returns().iter().next() else {
        return warning("returns no plugin spec".to_owned());
    };
    // `local M = { ... } return M` names the table before returning it.
    if let Some(name) = var_name(returned) {
        let assigned = block.stmts().find_map(|stmt| match stmt {
            Stmt::LocalAssignment(local) => local
                .names()
                .iter()
                .zip(local.expressions().iter())
                .find(|(n, _)| identifier(n) == Some(name))
                .map(|(_, e)| e),
            _ => None,
        });
        match assigned {
            Some(expression) => returned = expression,
            None => return warning(format!("returns {name}, which is not a local table")),
        }
    }
    if !matches!(returned, Expression::TableConstructor(_)) {
        return warning("does not return a table".to_owned());
    }

    let mut reader = Reader::default();
    reader.spec(returned);
    if reader.colorscheme.is_none() {
        let mut calls = ColorschemeCalls::default();
        calls.visit_ast(&ast);
        reader.colorscheme = calls.found;
    }

    let mut warnings = reader.warnings;
    if reader.plugin.is_none() && reader.colorscheme.is_none() && warnings.is_empty() {
        warnings.push("names no plugin or colorscheme".to_owned());
    }
    Extracted {
        spec: (reader.plugin.is_some() || reader.colorscheme.is_some()).then_some(NeovimSpec {
            plugin: reader.plugin,
            colorscheme: reader.colorscheme,
        }),
        warnings,
    }
}

/// Collects what the specs say.
#[derive(Debug, Default)]
struct Reader {
    plugin: Option<String>,
    colorscheme: Option<String>,
    warnings: Vec<String>,
}

impl Reader {
    /// Reads a spec, `{ "owner/repo", key = value, ... }`, or a list of
    /// specs, `{ { ... }, { ... } }`, in the order lazy.nvim reads them.
    fn spec(&mut self, spec: &Expression) {
        let Expression::TableConstructor(table) = spec else {
            return;
        };
        for (i, item) in positional(table.fields()).enumerate() {
            match string(item) {
                Some(repo) if i == 0 => self.plugin(repo, table.fields()),
                _ => self.spec(item),
            }
        }
    }

    /// Reads the plugin a spec names.
    fn plugin<'a>(&mut self, repo: &str, fields: impl IntoIterator<Item = &'a Field>) {
        if repo == LAZYVIM {
            self.lazyvim_opts(fields);
        } else if self.plugin.is_none() {
            if Remote::is_shorthand(repo) {
                self.plugin = Some(repo.to_owned());
            } else if let Ok(remote) = Remote::parse(repo) {
                self.plugin = Some(remote.as_str().to_owned());
            } else {
                self.warnings.push(format!(
                    "ignores the plugin {repo:?}, which is neither owner/repo nor an https:// URL"
                ));
            }
        }
    }

    /// Reads `colorscheme` from `LazyVim`'s `opts`.
    fn lazyvim_opts<'a>(&mut self, fields: impl IntoIterator<Item = &'a Field>) {
        let Some(Expression::TableConstructor(opts)) = named(fields, "opts") else {
            return;
        };
        match named(opts.fields(), "colorscheme") {
            None => {}
            Some(value) => match string(value) {
                Some(name) if is_colorscheme(name) => self.colorscheme = Some(name.to_owned()),
                Some(name) => self
                    .warnings
                    .push(format!("ignores the colorscheme {name:?}, which is not a plain name")),
                None => self.warnings.push(
                    "sets the colorscheme with code rather than a name; motif reads only literal values"
                        .to_owned(),
                ),
            },
        }
    }
}

/// Finds the first literal `vim.cmd.colorscheme("name")`,
/// `vim.cmd("colorscheme name")` or `vim.cmd[[colorscheme name]]`.
#[derive(Debug, Default)]
struct ColorschemeCalls {
    found: Option<String>,
}

impl Visitor for ColorschemeCalls {
    fn visit_function_call(&mut self, call: &FunctionCall) {
        if self.found.is_some() {
            return;
        }
        let Prefix::Name(prefix) = call.prefix() else {
            return;
        };
        if identifier(prefix) != Some("vim") {
            return;
        }
        let mut path = Vec::new();
        let mut argument = None;
        for suffix in call.suffixes() {
            match suffix {
                Suffix::Index(full_moon::ast::Index::Dot { name, .. }) => {
                    path.push(identifier(name));
                }
                Suffix::Call(Call::AnonymousCall(args)) => {
                    argument = only_string_argument(args);
                    break;
                }
                _ => return,
            }
        }
        let name = match (path.as_slice(), argument) {
            ([Some("cmd"), Some("colorscheme")], Some(arg)) => Some(arg.trim()),
            ([Some("cmd")], Some(arg)) => arg.trim().strip_prefix("colorscheme ").map(str::trim),
            _ => None,
        };
        if let Some(name) = name.filter(|n| is_colorscheme(n)) {
            self.found = Some(name.to_owned());
        }
    }
}

/// Returns the argument of a call with a single string literal argument.
fn only_string_argument(args: &FunctionArgs) -> Option<&str> {
    match args {
        FunctionArgs::String(token) => string_token(token),
        FunctionArgs::Parentheses { arguments, .. } if arguments.len() == 1 => {
            arguments.iter().next().and_then(string)
        }
        _ => None,
    }
}

/// Returns the positional items of a table.
fn positional<'a>(
    fields: impl IntoIterator<Item = &'a Field>,
) -> impl Iterator<Item = &'a Expression> {
    fields.into_iter().filter_map(|field| match field {
        Field::NoKey(expression) => Some(expression),
        _ => None,
    })
}

/// Returns the value of `key = value` in a table.
fn named<'a>(fields: impl IntoIterator<Item = &'a Field>, key: &str) -> Option<&'a Expression> {
    fields.into_iter().find_map(|field| match field {
        Field::NameKey { key: k, value, .. } if identifier(k) == Some(key) => Some(&**value),
        _ => None,
    })
}

/// Returns the name an expression consists of, as in `return M`.
fn var_name(expression: &Expression) -> Option<&str> {
    match expression {
        Expression::Var(Var::Name(token)) => identifier(token),
        _ => None,
    }
}

fn identifier(token: &TokenReference) -> Option<&str> {
    match token.token_type() {
        TokenType::Identifier { identifier } => Some(identifier.as_str()),
        _ => None,
    }
}

/// Returns the contents of a string literal expression.
fn string(expression: &Expression) -> Option<&str> {
    match expression {
        Expression::String(token) => string_token(token),
        _ => None,
    }
}

/// Returns the contents of a string literal without escapes. `full_moon`
/// keeps escapes as written, so a string with a backslash is not read.
fn string_token(token: &TokenReference) -> Option<&str> {
    match token.token_type() {
        TokenType::StringLiteral { literal, .. } if !literal.contains('\\') => {
            Some(literal.as_str())
        }
        _ => None,
    }
}

/// Reports whether `name` is a plain colorscheme name.
fn is_colorscheme(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Measures how deeply the source nests, by the largest of three counts,
/// each a bound on how far `full_moon` recurses:
///
/// - brackets and blocks open at once (`(`, `{`, `[`, `function`, `do`,
///   `if`, `repeat`);
/// - operators in a row, as in `not not not x` or `- - x`;
/// - right-associative operators (`..` and `^`) in one expression.
///
/// The scan skips strings and comments but is otherwise rough: it may
/// overcount, which only refuses unusual files, but it never undercounts.
fn nesting(source: &str) -> usize {
    let bytes = source.as_bytes();
    let mut depth = Depth::default();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'-' if bytes.get(i + 1) == Some(&b'-') => {
                i = skip_comment(bytes, i + 2);
                continue;
            }
            b'"' | b'\'' => {
                i = skip_short_string(bytes, i);
                depth.operand();
                continue;
            }
            b'[' if long_bracket(bytes, i).is_some() => {
                i = skip_long_bracket(bytes, i);
                depth.operand();
                continue;
            }
            b'(' | b'{' | b'[' => depth.open(),
            b')' | b'}' | b']' => depth.close(),
            b',' | b';' | b'=' => depth.separator(),
            b'.' if bytes.get(i + 1) == Some(&b'.') && bytes.get(i + 2) != Some(&b'.') => {
                depth.right_operator();
                i += 1;
            }
            b'^' => depth.right_operator(),
            b'-' | b'+' | b'*' | b'/' | b'%' | b'#' | b'~' | b'<' | b'>' => depth.operator(),
            b if b.is_ascii_alphabetic() || b == b'_' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                match &source[start..i] {
                    "function" | "do" | "if" | "repeat" => depth.open(),
                    "end" | "until" => depth.close(),
                    "not" | "and" | "or" => depth.operator(),
                    _ => depth.operand(),
                }
                continue;
            }
            b if b.is_ascii_digit() => {
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.') {
                    i += 1;
                }
                depth.operand();
                continue;
            }
            b if b.is_ascii_whitespace() => {}
            _ => depth.operand(),
        }
        i += 1;
    }
    depth.deepest
}

/// The counts [`nesting`] keeps while it scans.
#[derive(Debug)]
struct Depth {
    /// The deepest nesting seen.
    deepest: usize,
    /// Brackets and blocks open.
    open: usize,
    /// Operators since the last operand.
    operators: usize,
    /// For each open bracket or block, `..` and `^` since the last
    /// separator.
    chains: Vec<usize>,
}

impl Default for Depth {
    fn default() -> Self {
        Self {
            deepest: 0,
            open: 0,
            operators: 0,
            chains: vec![0],
        }
    }
}

impl Depth {
    fn open(&mut self) {
        self.open += 1;
        self.chains.push(0);
        self.operators = 0;
        self.update();
    }

    fn close(&mut self) {
        self.open = self.open.saturating_sub(1);
        if self.chains.len() > 1 {
            self.chains.pop();
        }
        self.operators = 0;
    }

    fn separator(&mut self) {
        if let Some(chain) = self.chains.last_mut() {
            *chain = 0;
        }
        self.operators = 0;
    }

    fn operator(&mut self) {
        self.operators += 1;
        self.update();
    }

    fn right_operator(&mut self) {
        if let Some(chain) = self.chains.last_mut() {
            *chain += 1;
        }
        self.operator();
    }

    fn operand(&mut self) {
        self.operators = 0;
    }

    fn update(&mut self) {
        let chain = self.chains.last().copied().unwrap_or(0);
        self.deepest = self.deepest.max(self.open).max(self.operators).max(chain);
    }
}

/// Returns the index after a comment that starts at `i`, just after `--`.
fn skip_comment(bytes: &[u8], i: usize) -> usize {
    if bytes.get(i) == Some(&b'[') && long_bracket(bytes, i).is_some() {
        return skip_long_bracket(bytes, i);
    }
    // Lua ends a line at either a line feed or a carriage return.
    bytes[i..]
        .iter()
        .position(|&b| b == b'\n' || b == b'\r')
        .map_or(bytes.len(), |n| i + n + 1)
}

/// Returns the index after a quoted string that starts at `i`. An
/// unfinished string ends at the end of its line.
fn skip_short_string(bytes: &[u8], i: usize) -> usize {
    let quote = bytes[i];
    let mut j = i + 1;
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => j += 2,
            b'\n' | b'\r' => return j + 1,
            b if b == quote => return j + 1,
            _ => j += 1,
        }
    }
    bytes.len()
}

/// Returns the level of a long bracket `[==[` at `i`, if one starts there.
fn long_bracket(bytes: &[u8], i: usize) -> Option<usize> {
    let level = bytes[i + 1..].iter().take_while(|&&b| b == b'=').count();
    (bytes.get(i + 1 + level) == Some(&b'[')).then_some(level)
}

/// Returns the index after a long string or comment that starts at `i`.
fn skip_long_bracket(bytes: &[u8], i: usize) -> usize {
    let level = long_bracket(bytes, i).unwrap_or(0);
    let mut close = Vec::with_capacity(level + 2);
    close.push(b']');
    close.resize(level + 1, b'=');
    close.push(b']');
    let start = i + level + 2;
    bytes[start..]
        .windows(close.len())
        .position(|w| w == close.as_slice())
        .map_or(bytes.len(), |n| start + n + close.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(plugin: Option<&str>, colorscheme: Option<&str>) -> NeovimSpec {
        NeovimSpec {
            plugin: plugin.map(str::to_owned),
            colorscheme: colorscheme.map(str::to_owned),
        }
    }

    #[test]
    fn reads_a_lazyvim_spec() {
        let source = r#"return {
	{
		"folke/tokyonight.nvim",
		priority = 1000,
	},
	{
		"LazyVim/LazyVim",
		opts = {
			colorscheme = "tokyonight-night",
		},
	},
}"#;
        let found = extract(source);
        assert_eq!(found.warnings, Vec::<String>::new());
        assert_eq!(
            found.spec,
            Some(spec(
                Some("folke/tokyonight.nvim"),
                Some("tokyonight-night")
            ))
        );
    }

    #[test]
    fn reads_a_single_spec_with_a_colorscheme_call() {
        for call in [
            r#"vim.cmd.colorscheme("solarized")"#,
            r#"vim.cmd("colorscheme solarized")"#,
            r"vim.cmd([[colorscheme solarized]])",
            r"vim.cmd[[colorscheme solarized]]",
        ] {
            let source = format!(
                "return {{\n  \"maxmx03/solarized.nvim\",\n  lazy = false,\n  \
                 config = function(_, opts)\n    require(\"solarized\").setup(opts)\n    \
                 {call}\n  end,\n}}\n"
            );
            let found = extract(&source);
            assert_eq!(
                found.spec,
                Some(spec(Some("maxmx03/solarized.nvim"), Some("solarized"))),
                "{call}"
            );
        }
    }

    #[test]
    fn reads_specs_nested_in_a_spec() {
        let source = r#"return {
	"EdenEast/nightfox.nvim",
	config = function() require("nightfox").setup({}) end,
	{ "LazyVim/LazyVim", opts = { colorscheme = "carbonfox" } },
}"#;
        assert_eq!(
            extract(source).spec,
            Some(spec(Some("EdenEast/nightfox.nvim"), Some("carbonfox")))
        );
        let source = r#"return { { "https://codeberg.org/evergarden/nvim" } }"#;
        assert_eq!(
            extract(source).spec,
            Some(spec(Some("https://codeberg.org/evergarden/nvim"), None))
        );
    }

    #[test]
    fn reads_files_with_backticks_in_comments_and_strings() {
        let source = "-- `quoted`\nreturn { \"a/b\", opts = { x = \"`\" } }";
        assert_eq!(extract(source).spec, Some(spec(Some("a/b"), None)));
    }

    #[test]
    fn follows_a_returned_local() {
        let source = r#"local M = {
  { "LazyVim/LazyVim", opts = { colorscheme = "habamax" } },
}
return M"#;
        assert_eq!(extract(source).spec, Some(spec(None, Some("habamax"))));
    }

    #[test]
    fn warns_about_code_where_a_name_belongs() {
        let source = r#"return {
  { "LazyVim/LazyVim", opts = { colorscheme = function() vim.cmd("hi clear") end } },
}"#;
        let found = extract(source);
        assert_eq!(found.spec, None);
        assert_eq!(found.warnings.len(), 1);
        assert!(found.warnings[0].contains("with code"));

        let found = extract(
            r#"local name = "x" return { { "a/b", opts = {} }, { "LazyVim/LazyVim", opts = { colorscheme = name } } }"#,
        );
        assert_eq!(found.spec, Some(spec(Some("a/b"), None)));
        assert!(found.warnings[0].contains("with code"));
    }

    #[test]
    fn never_reads_names_that_are_not_plain() {
        let found = extract(
            r#"return { { "a/b", opts = {} }, { "LazyVim/LazyVim", opts = { colorscheme = "x; !rm" } } }"#,
        );
        assert_eq!(found.spec, Some(spec(Some("a/b"), None)));
        let found = extract(
            r#"return { "../../etc", config = function() vim.cmd("colorscheme a\"b") end }"#,
        );
        assert_eq!(found.spec, None);
        assert!(found.warnings[0].contains("neither owner/repo"));
    }

    #[test]
    fn reports_files_it_cannot_read() {
        for (source, message) in [
            ("", "returns no plugin spec"),
            ("return", "returns no plugin spec"),
            ("return 1", "does not return a table"),
            ("return M", "not a local table"),
            ("return {", "not valid Lua"),
            ("-- return { 'a/b' }", "returns no plugin spec"),
            ("return {}", "names no plugin"),
            ("return { `x` }", "not valid Lua"),
            ("x = 1 `", "not valid Lua"),
            ("x = \"a\r` b\"", "not valid Lua"),
            ("-- a\r` b", "returns no plugin spec"),
        ] {
            let found = extract(source);
            assert_eq!(found.spec, None, "{source}");
            assert!(
                found.warnings[0].contains(message),
                "{source}: {:?}",
                found.warnings
            );
        }
    }

    #[test]
    fn measures_nesting() {
        assert_eq!(nesting("return { { 'a' } }"), 2);
        assert_eq!(nesting("return not not - x"), 3);
        assert_eq!(nesting("return a .. b .. c"), 2);
        assert_eq!(nesting("x = a .. b, c .. d"), 1);
        assert_eq!(nesting("function f() if x then do end end end"), 3);
        assert_eq!(nesting("return '((((', [[ {{{{ ]], -- ((((\n 1"), 0);
        assert_eq!(nesting("--[==[ ((( ]] ]==] return 1"), 0);
        assert_eq!(nesting("return a[ [=[x]=] ]"), 1);
    }

    #[test]
    fn refuses_deep_nesting_without_overflowing() {
        let n = usize::try_from(MAX_SIZE).unwrap() / 8;
        for source in [
            format!("return {}1{}", "(".repeat(n), ")".repeat(n)),
            format!("return {}{}", "{".repeat(n), "}".repeat(n)),
            format!("return {}1", "not ".repeat(n)),
            format!("return {}1", "- ".repeat(n)),
            format!("return 1{}", " .. 1".repeat(n)),
            format!("return 1{}", " ^ 1".repeat(n)),
            format!("{}{}", "do ".repeat(n / 2), "end ".repeat(n / 2)),
            format!("{}{}", "function f() ".repeat(n / 8), "end ".repeat(n / 8)),
        ] {
            let found = extract(&source);
            assert_eq!(found.spec, None);
            assert!(found.warnings[0].contains("nested"), "{}", &source[..20]);
        }
    }

    #[test]
    fn parses_the_worst_that_passes() {
        let m = MAX_NESTING;
        let half = m / 2;
        let source = format!(
            "return {{ {}{}{}1{}{}{} }}",
            "function() return ".repeat(half),
            "({".repeat(half / 2 - 1),
            "not - ".repeat(half),
            " .. 1 ^ 1".repeat(half),
            "})".repeat(half / 2 - 1),
            " end".repeat(half),
        );
        assert!(nesting(&source) <= m);
        let found = extract(&source);
        assert_eq!(found.warnings, ["names no plugin or colorscheme"]);
        let long = format!(
            "return 1{}",
            " + 1".repeat(usize::try_from(MAX_SIZE).unwrap() / 5)
        );
        assert!(nesting(&long) <= 1);
        let _ = extract(&long);
    }
}
