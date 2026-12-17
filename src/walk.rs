//! The walk over the parse tree: every simple command at any depth, what isn't plain, and syntax errors.

use std::ops::Range;

use tree_sitter::{Node, Parser};

use crate::{Assignment, Operator, Reason, Redirect, Script, Unparsed, Within, Word};

mod walker;

/// How deep the walk follows the tree. A deeper line is unparsed: no command line written to be read nests this far,
/// and the bound keeps the walk's stack small whatever the text. A chain of `&&` and `||` doesn't count against it.
const MAX_DEPTH: usize = 256;

pub(crate) fn walk(source: &str) -> Script {
    walk_from(source, 0)
}

/// The walk of `source` as if it sat `depth` levels down.
fn walk_from(source: &str, depth: usize) -> Script {
    let mut script = Script::default();
    if let Some(nul) = source.find('\0') {
        script.unparsed = Some(Unparsed {
            reason: Reason::Syntax,
            span: nul..nul + 1,
        });
        return script;
    }
    let mut parser = Parser::new();
    let tree = match parser.set_language(&tree_sitter_bash::LANGUAGE.into()) {
        Ok(()) => parser.parse(source, None),
        Err(_) => None,
    };
    let Some(tree) = tree else {
        script.unparsed = Some(Unparsed {
            reason: Reason::Syntax,
            span: 0..source.len(),
        });
        return script;
    };
    let root = tree.root_node();
    let mut walker = Walker {
        source,
        script,
        too_deep: None,
        broken: None,
    };
    walker.statements(root, Within::Top, depth);
    let Walker {
        mut script,
        too_deep,
        broken,
        ..
    } = walker;
    script.unparsed = first_error(root)
        .or(broken)
        .map(|span| Unparsed {
            reason: Reason::Syntax,
            span,
        })
        .or_else(|| {
            too_deep.map(|span| Unparsed {
                reason: Reason::TooDeep,
                span,
            })
        });
    script
}

/// The first error or missing node, in text order, found without recursion.
fn first_error(root: Node<'_>) -> Option<Range<usize>> {
    if !root.has_error() {
        return None;
    }
    let mut cursor = root.walk();
    loop {
        let node = cursor.node();
        if node.is_error() || node.is_missing() {
            return Some(node.byte_range());
        }
        if node.has_error() && cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Some(root.byte_range());
            }
        }
    }
}

struct Walker<'s> {
    source: &'s str,
    script: Script,
    too_deep: Option<Range<usize>>,
    /// A shape the grammar accepts but the shell doesn't, such as a word after a redirect on a group.
    broken: Option<Range<usize>>,
}

/// Nodes whose operator tokens join statements.
const CONTAINERS: &[&str] = &[
    "program",
    "list",
    "pipeline",
    "compound_statement",
    "subshell",
    "do_group",
    "if_statement",
    "elif_clause",
    "else_clause",
    "while_statement",
    "for_statement",
    "c_style_for_statement",
    "case_item",
    "negated_command",
    "function_definition",
];

/// Nodes whose named children are statements, so two of them in a row are joined by a newline.
const STATEMENT_LISTS: &[&str] = &["program", "compound_statement", "subshell", "do_group"];

fn operator(token: &str) -> Option<Operator> {
    Some(match token {
        ";" => Operator::Semi,
        "&&" => Operator::And,
        "||" => Operator::Or,
        "|" => Operator::Pipe,
        "&" => Operator::Background,
        "|&" => Operator::PipeAll,
        ";;" => Operator::CaseEnd,
        ";&" => Operator::CaseFallThrough,
        ";;&" => Operator::CaseContinue,
        _ => return None,
    })
}

/// A command as the walk gathers it.
#[derive(Default)]
struct Held<'t> {
    assignments: Vec<Assignment>,
    words: Vec<Word>,
    redirects: Vec<Redirect>,
    continuations: Vec<Node<'t>>,
}

impl Held<'_> {
    /// A word, joined to the one before it when the grammar split one shell word in two: a bare `$` before a
    /// string (`$"…"`), or a backslash-newline, which the shell removes, between them.
    fn push_word(&mut self, word: Word, source: &str) {
        let Some(last) = self.words.last_mut() else {
            self.words.push(word);
            return;
        };
        let gap = source.get(last.span.end..word.span.start).unwrap_or(" ");
        let translated = last.text == "$" && last.value.is_none() && gap.is_empty();
        let continued = !gap.is_empty() && gap.split("\\\n").all(str::is_empty);
        if !translated && !continued {
            self.words.push(word);
            return;
        }
        let span = last.span.start..word.span.end;
        last.text = source.get(span.clone()).unwrap_or_default().to_owned();
        last.value = match (last.value.take(), word.value) {
            (Some(head), Some(tail)) if !translated => Some(head + &tail),
            _ => None,
        };
        // A brace expansion may open in one piece and close in the next.
        last.pattern |= word.pattern
            || last
                .value
                .as_deref()
                .is_some_and(|value| value.contains(['{', '~']));
        last.span = span;
    }
}
