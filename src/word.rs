//! One shell word from its parse node: quote removal, and whether an expansion builds it or may split it.

use tree_sitter::Node;

use crate::Word;

/// The text of `node` in `source`, or nothing when its bytes aren't a whole slice of it.
pub(crate) fn text<'s>(node: Node<'_>, source: &'s str) -> &'s str {
    source.get(node.byte_range()).unwrap_or("")
}

/// A word built from one argument node.
pub(crate) fn word(node: Node<'_>, source: &str) -> Word {
    let mut builder = Builder::default();
    builder.add(node, source);
    builder.finish(text(node, source), node.byte_range())
}

/// A word whose text is `literal` exactly, for a keyword the grammar keeps as a token.
pub(crate) fn literal(node: Node<'_>, source: &str) -> Word {
    let text = text(node, source);
    Word {
        text: text.to_owned(),
        value: Some(text.to_owned()),
        pattern: false,
        span: node.byte_range(),
    }
}

/// A word an expansion builds, for a node the walk keeps but can't read.
pub(crate) fn dynamic(node: Node<'_>, source: &str) -> Word {
    Word {
        text: text(node, source).to_owned(),
        value: None,
        pattern: false,
        span: node.byte_range(),
    }
}

#[derive(Default)]
struct Builder {
    value: String,
    /// The unquoted, unescaped characters as written, and a NUL for every quoted or escaped one: what brace and
    /// tilde expansion look at.
    shape: String,
    dynamic: bool,
    pattern: bool,
}

impl Builder {
    fn add(&mut self, node: Node<'_>, source: &str) {
        let text = text(node, source);
        if !node.is_named() {
            // A token in an argument's place: `$` opens a `$"…"` string, which is translated at run time.
            if text == "$" {
                self.dynamic = true
            } else {
                self.unquoted(text)
            }
            return;
        }
        match node.kind() {
            "word" | "number" | "variable_name" => self.unquoted(text),
            "raw_string" => match text
                .strip_prefix('\'')
                .and_then(|rest| rest.strip_suffix('\''))
            {
                Some(inner) => self.quoted(inner),
                None => self.dynamic = true,
            },
            "string" => self.double_quoted(node, text),
            "ansi_c_string" => match text
                .strip_prefix("$'")
                .and_then(|rest| rest.strip_suffix('\''))
            {
                Some(inner) => match ansi_c(inner) {
                    Some(value) => self.quoted(&value),
                    None => self.dynamic = true,
                },
                None => self.dynamic = true,
            },
            "concatenation" => {
                let mut cursor = node.walk();
                for child in node.children(&mut cursor) {
                    self.add(child, source);
                }
            }
            "brace_expression" | "extglob_pattern" => {
                self.pattern = true;
                self.unquoted(text);
            }
            // Variables, substitutions, arithmetic, translated strings, and any node this walk doesn't know.
            _ => self.dynamic = true,
        }
    }

    fn quoted(&mut self, value: &str) {
        self.value.push_str(value);
        self.shape.extend(value.chars().map(|_| '\0'));
    }

    /// Unquoted text: a backslash quotes the next character and a backslash-newline joins lines.
    fn unquoted(&mut self, text: &str) {
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some('\n') => {}
                    Some(next) => self.quoted(next.encode_utf8(&mut [0; 4])),
                    None => self.quoted("\\"),
                },
                '\'' | '"' | '`' => self.dynamic = true,
                '$' if chars.peek().is_some_and(|&next| expands_after_dollar(next)) => {
                    self.dynamic = true
                }
                '*' | '?' | '[' => {
                    self.pattern = true;
                    self.push(c);
                }
                _ => self.push(c),
            }
        }
    }

    /// A `"…"` string: literal only when it holds no expansion, its text decoded by double-quote rules.
    fn double_quoted(&mut self, node: Node<'_>, text: &str) {
        let mut cursor = node.walk();
        let only_text = node
            .named_children(&mut cursor)
            .all(|child| child.kind() == "string_content");
        let inner = text
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'));
        let Some(inner) = inner.filter(|_| only_text) else {
            self.dynamic = true;
            return;
        };
        let mut value = String::new();
        let mut chars = inner.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.peek().copied() {
                    Some('\n') => {
                        chars.next();
                    }
                    Some(next @ ('$' | '`' | '"' | '\\')) => {
                        chars.next();
                        value.push(next);
                    }
                    _ => value.push('\\'),
                },
                '`' | '"' => self.dynamic = true,
                '$' if chars.peek().is_some_and(|&next| expands_after_dollar(next)) => {
                    self.dynamic = true
                }
                _ => value.push(c),
            }
        }
        self.quoted(&value);
    }

    fn push(&mut self, c: char) {
        self.value.push(c);
        self.shape.push(c);
    }

    fn finish(self, text: &str, span: std::ops::Range<usize>) -> Word {
        let pattern = self.pattern || braces_expand(&self.shape) || tilde_expands(&self.shape);
        Word {
            text: text.to_owned(),
            value: (!self.dynamic).then_some(self.value),
            pattern,
            span,
        }
    }
}

/// A `$` followed by `next` starts an expansion: a name, `{`, `(`, a digit or a special parameter.
fn expands_after_dollar(next: char) -> bool {
    next.is_ascii_alphanumeric()
        || matches!(
            next,
            '_' | '{' | '(' | '[' | '@' | '*' | '#' | '?' | '$' | '!' | '-' | '\'' | '"'
        )
}

/// An unquoted `{` with a later unquoted `}`, and a `,` or `..` between them.
fn braces_expand(shape: &str) -> bool {
    let Some(open) = shape.find('{') else {
        return false;
    };
    let Some(close) = shape.rfind('}') else {
        return false;
    };
    shape
        .get(open + 1..close)
        .is_some_and(|inside| inside.contains(',') || inside.contains(".."))
}

/// An unquoted `~` at the start, or after `=` or `:` as in an assignment's value.
fn tilde_expands(shape: &str) -> bool {
    shape.starts_with('~') || shape.contains("=~") || shape.contains(":~")
}

/// The value of a `$'…'` string's body; `None` when it isn't UTF-8 once decoded. The value ends at a NUL, as the
/// shell's does.
fn ansi_c(inner: &str) -> Option<String> {
    let mut out: Vec<u8> = Vec::new();
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
            continue;
        }
        let Some(escape) = chars.next() else {
            out.push(b'\\');
            break;
        };
        let byte = |b: u8| Some(vec![b]);
        let decoded: Option<Vec<u8>> = match escape {
            'a' => byte(0x07),
            'b' => byte(0x08),
            'e' | 'E' => byte(0x1b),
            'f' => byte(0x0c),
            'n' => byte(b'\n'),
            'r' => byte(b'\r'),
            't' => byte(b'\t'),
            'v' => byte(0x0b),
            '\\' => byte(b'\\'),
            '\'' => byte(b'\''),
            '"' => byte(b'"'),
            '?' => byte(b'?'),
            '0'..='7' => {
                let mut value = escape.to_digit(8).unwrap_or(0);
                for _ in 0..2 {
                    match chars.peek().and_then(|next| next.to_digit(8)) {
                        Some(digit) => {
                            value = value * 8 + digit;
                            chars.next();
                        }
                        None => break,
                    }
                }
                byte((value & 0xff) as u8)
            }
            'x' => match hex(&mut chars, 2) {
                Some(value) => byte((value & 0xff) as u8),
                None => Some(b"\\x".to_vec()),
            },
            'u' | 'U' => {
                let digits = if escape == 'u' { 4 } else { 8 };
                match hex(&mut chars, digits) {
                    Some(value) => Some(char::from_u32(value)?.to_string().into_bytes()),
                    None => Some(format!("\\{escape}").into_bytes()),
                }
            }
            'c' => match chars.next() {
                Some(control) if control.is_ascii() => byte((control as u8) & 0x1f),
                Some(_) => return None,
                None => Some(b"\\c".to_vec()),
            },
            other => {
                let mut kept = vec![b'\\'];
                kept.extend_from_slice(other.encode_utf8(&mut [0; 4]).as_bytes());
                Some(kept)
            }
        };
        out.extend(decoded?);
    }
    if let Some(nul) = out.iter().position(|&b| b == 0) {
        out.truncate(nul);
    }
    String::from_utf8(out).ok()
}

/// Up to `max` hex digits; `None` when there is none.
fn hex(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, max: usize) -> Option<u32> {
    let mut value: u32 = 0;
    let mut count = 0;
    while count < max {
        let Some(digit) = chars.peek().and_then(|next| next.to_digit(16)) else {
            break;
        };
        value = value.checked_mul(16)?.checked_add(digit)?;
        chars.next();
        count += 1;
    }
    (count > 0).then_some(value)
}
