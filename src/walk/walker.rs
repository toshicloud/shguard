use std::ops::Range;

use tree_sitter::Node;

use crate::word::{self, text};
use crate::{
    Assignment, Command, Construct, Heredoc, NotPlain, Operator, Reason, Redirect, RedirectOp,
    Target, Unparsed, Within, Word,
};

use super::{CONTAINERS, Held, MAX_DEPTH, STATEMENT_LISTS, Walker, operator, walk_from};

impl Walker<'_> {
    fn not_plain(&mut self, kind: Construct, node: Node<'_>) {
        self.script.not_plain.push(NotPlain {
            kind,
            span: node.byte_range(),
        });
    }

    fn deep(&mut self, node: Node<'_>, depth: usize) -> bool {
        if depth > MAX_DEPTH {
            self.too_deep.get_or_insert(node.byte_range());
            return true;
        }
        false
    }

    /// The operator after the commands walked since `start` follows the last of them.
    fn follow(&mut self, start: usize, op: Operator) {
        if self.script.commands.len() > start
            && let Some(last) = self.script.commands.last_mut()
        {
            last.then.get_or_insert(op);
        }
    }

    fn token(&mut self, node: Node<'_>, start: usize) {
        if let Some(op) = operator(node.kind()) {
            if !op.is_separator() {
                self.not_plain(Construct::Operator, node);
            }
            self.follow(start, op);
        }
    }

    /// The children of a node: operator tokens in a container, statements and words alike.
    pub(super) fn statements(&mut self, node: Node<'_>, within: Within, depth: usize) {
        let joins = CONTAINERS.contains(&node.kind());
        let lines = STATEMENT_LISTS.contains(&node.kind());
        let mut start = self.script.commands.len();
        let mut after_statement = false;
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            if !child.is_named() {
                if joins {
                    self.token(child, start);
                    after_statement = false;
                } else if child.kind() == "$" && node.kind() == "concatenation" {
                    // `$"…"` inside a longer word.
                    self.not_plain(Construct::Variable, child);
                }
                continue;
            }
            if child.kind() == "comment" {
                continue;
            }
            if lines && after_statement {
                self.follow(start, Operator::Semi);
            }
            start = self.script.commands.len();
            self.node(child, within, depth + 1);
            after_statement = true;
        }
    }

    fn node(&mut self, node: Node<'_>, within: Within, depth: usize) {
        if self.deep(node, depth) {
            return;
        }
        match node.kind() {
            "command" => self.command(node, node, &[], within, depth),
            "declaration_command" | "unset_command" => self.declaration(node, within, depth),
            "variable_assignment" | "variable_assignments" => self.assignments(node, within, depth),
            "redirected_statement" => self.redirected(node, within, depth),
            "list" => self.list(node, within, depth),
            "subshell" => {
                self.not_plain(Construct::Subshell, node);
                self.statements(node, Within::Subshell, depth);
            }
            "compound_statement"
            | "if_statement"
            | "while_statement"
            | "for_statement"
            | "c_style_for_statement"
            | "case_statement"
            | "function_definition"
            | "test_command"
            | "negated_command" => {
                self.not_plain(Construct::Compound, node);
                self.statements(node, Within::Compound, depth);
            }
            "command_substitution" => {
                self.not_plain(Construct::Substitution, node);
                self.statements(node, Within::Substitution, depth);
            }
            "process_substitution" => {
                self.not_plain(Construct::ProcessSubstitution, node);
                self.statements(node, Within::ProcessSubstitution, depth);
            }
            "simple_expansion" | "expansion" | "translated_string" => {
                self.not_plain(Construct::Variable, node);
                self.statements(node, within, depth);
            }
            "arithmetic_expansion" => {
                self.not_plain(Construct::Arithmetic, node);
                self.statements(node, within, depth);
            }
            "file_redirect" | "herestring_redirect" | "heredoc_redirect" => {
                // A redirect with no command to hold it still counts, and still runs what its target runs.
                let mut held = Held::default();
                self.redirect(node, &mut held, within, depth);
                for continuation in held.continuations {
                    self.continuation(continuation, within, depth);
                }
            }
            "comment" => {}
            _ => self.statements(node, within, depth),
        }
    }

    /// A chain of `&&` and `||`, which the grammar nests to the left, walked without nesting.
    fn list(&mut self, node: Node<'_>, within: Within, depth: usize) {
        let mut tails: Vec<Node<'_>> = Vec::new();
        let mut head = node;
        while head.kind() == "list" {
            let mut cursor = head.walk();
            let children: Vec<Node<'_>> = head.children(&mut cursor).collect();
            let Some((&first, rest)) = children.split_first() else {
                break;
            };
            tails.extend(rest.iter().rev());
            head = first;
        }
        let mut start = self.script.commands.len();
        self.node(head, within, depth + 1);
        for child in tails.into_iter().rev() {
            if !child.is_named() {
                self.token(child, start);
            } else if child.kind() != "comment" {
                start = self.script.commands.len();
                self.node(child, within, depth + 1);
            }
        }
    }

    /// A simple command, with the redirects a `redirected_statement` around it gives; `holder` is that statement, or
    /// the command itself.
    fn command(
        &mut self,
        node: Node<'_>,
        holder: Node<'_>,
        outer: &[Node<'_>],
        within: Within,
        depth: usize,
    ) {
        let mut held = Held::default();
        let mut cursor = node.walk();
        for (index, child) in node.children(&mut cursor).enumerate() {
            let field = u32::try_from(index)
                .ok()
                .and_then(|index| node.field_name_for_child(index));
            match (field, child.kind()) {
                (_, "comment") => {}
                (_, "variable_assignment") => {
                    let assignment = self.assignment(child, within, depth);
                    held.assignments.push(assignment);
                }
                (Some("name"), _) => {
                    let mut inner = child.walk();
                    let named: Vec<Node<'_>> = child.named_children(&mut inner).collect();
                    match named.as_slice() {
                        [only] => held.words.push(self.word(*only, within, depth)),
                        _ => held.words.push(self.word(child, within, depth)),
                    }
                }
                (_, "file_redirect" | "herestring_redirect" | "heredoc_redirect") => {
                    self.redirect(child, &mut held, within, depth);
                }
                (_, "subshell") => {
                    held.words.push(word::dynamic(child, self.source));
                    self.node(child, within, depth + 1);
                }
                (_, _) if !child.is_named() => {
                    if child.kind() == "$" {
                        self.not_plain(Construct::Variable, child);
                        held.words.push(word::dynamic(child, self.source));
                    } else {
                        held.words.push(word::literal(child, self.source));
                    }
                }
                _ => {
                    let word = self.word(child, within, depth);
                    held.push_word(word, self.source);
                }
            }
        }
        for redirect in outer {
            self.redirect(*redirect, &mut held, within, depth);
        }
        self.push_in(held, node, holder, within, depth);
    }

    fn push(&mut self, held: Held<'_>, node: Node<'_>, within: Within, depth: usize) {
        self.push_in(held, node, node, within, depth);
    }

    /// The command `node` gathered in `held`, spanning `holder` up to the first statement a here-document carries.
    fn push_in(
        &mut self,
        held: Held<'_>,
        node: Node<'_>,
        holder: Node<'_>,
        within: Within,
        depth: usize,
    ) {
        let Held {
            assignments,
            words,
            redirects,
            continuations,
        } = held;
        let mut end = continuations
            .first()
            .map_or(holder.end_byte(), |first| first.start_byte())
            .max(node.end_byte());
        let start = holder.start_byte().min(node.start_byte());
        if let Some(written) = self.source.get(start..end) {
            end = start + written.trim_end().len();
        }
        self.script.commands.push(Command {
            assignments,
            words,
            redirects,
            then: None,
            within,
            span: start..end,
        });
        for continuation in continuations {
            self.continuation(continuation, within, depth);
        }
    }

    /// What a here-document's redirect carries after its delimiter: an operator, and the statement it joins.
    fn continuation(&mut self, node: Node<'_>, within: Within, depth: usize) {
        if !node.is_named() {
            let start = self.script.commands.len().saturating_sub(1);
            self.token(node, start);
        } else if node.kind() == "pipeline" {
            // The pipeline starts with its `|`: the command before it is the one the redirect belongs to.
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                self.continuation(child, within, depth + 1);
            }
        } else if node.kind() != "comment" {
            self.node(node, within, depth + 1);
        }
    }

    /// `declare`, `local`, `export`, `readonly`, `typeset` and `unset`: a command whose words the grammar
    /// splits up.
    fn declaration(&mut self, node: Node<'_>, within: Within, depth: usize) {
        let mut held = Held::default();
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            match child.kind() {
                "comment" => {}
                "variable_assignment" => {
                    let assignment = self.assignment(child, within, depth);
                    let value = assignment.value.value.as_ref().map(|value| {
                        format!(
                            "{}{}{value}",
                            assignment.name,
                            if assignment.append { "+=" } else { "=" }
                        )
                    });
                    held.words.push(Word {
                        text: text(child, self.source).to_owned(),
                        value,
                        pattern: assignment.value.pattern,
                        span: child.byte_range(),
                    });
                }
                _ if !child.is_named() => held.words.push(word::literal(child, self.source)),
                _ => held.words.push(self.word(child, within, depth)),
            }
        }
        self.push(held, node, within, depth);
    }

    /// A line of assignments alone: a command with no words.
    fn assignments(&mut self, node: Node<'_>, within: Within, depth: usize) {
        let mut held = Held::default();
        if node.kind() == "variable_assignment" {
            held.assignments.push(self.assignment(node, within, depth));
        } else {
            let mut cursor = node.walk();
            let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
            for child in children {
                if child.kind() == "variable_assignment" {
                    let assignment = self.assignment(child, within, depth);
                    held.assignments.push(assignment);
                }
            }
        }
        self.push(held, node, within, depth);
    }

    fn assignment(&mut self, node: Node<'_>, within: Within, depth: usize) -> Assignment {
        let name = node.child_by_field_name("name");
        let value = node.child_by_field_name("value");
        let mut cursor = node.walk();
        let append = node
            .children(&mut cursor)
            .any(|child| !child.is_named() && child.kind() == "+=");
        if let Some(name) = name {
            self.node(name, within, depth + 1);
        }
        let value = match value {
            Some(value) if value.kind() == "array" => {
                self.node(value, within, depth + 1);
                word::dynamic(value, self.source)
            }
            Some(value) => self.word(value, within, depth),
            None => Word {
                text: String::new(),
                value: Some(String::new()),
                pattern: false,
                span: node.end_byte()..node.end_byte(),
            },
        };
        Assignment {
            name: name
                .map(|name| text(name, self.source).to_owned())
                .unwrap_or_default(),
            append,
            value,
            span: node.byte_range(),
        }
    }

    /// A word, and whatever runs or expands inside it.
    fn word(&mut self, node: Node<'_>, within: Within, depth: usize) -> Word {
        self.node(node, within, depth + 1);
        word::word(node, self.source)
    }

    /// A statement with redirects around it.
    fn redirected(&mut self, node: Node<'_>, within: Within, depth: usize) {
        let body = node.child_by_field_name("body");
        let mut redirects: Vec<Node<'_>> = Vec::new();
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            if matches!(
                child.kind(),
                "file_redirect" | "herestring_redirect" | "heredoc_redirect"
            ) {
                redirects.push(child);
            }
        }
        match body {
            Some(body) if body.kind() == "command" => {
                self.command(body, node, &redirects, within, depth + 1)
            }
            body => {
                let start = self.script.commands.len();
                if let Some(body) = body {
                    self.node(body, within, depth + 1);
                }
                let mut held = Held::default();
                for redirect in &redirects {
                    self.redirect(*redirect, &mut held, within, depth);
                }
                if !held.words.is_empty() {
                    self.broken.get_or_insert(node.byte_range());
                }
                for command in self.script.commands.get_mut(start..).into_iter().flatten() {
                    command.redirects.extend(held.redirects.iter().cloned());
                }
                for continuation in held.continuations {
                    self.continuation(continuation, within, depth);
                }
            }
        }
    }

    /// One redirect onto `held`: the grammar may hang the command's later arguments, redirects and following
    /// statements off it, and they go where they belong.
    fn redirect<'t>(&mut self, node: Node<'t>, held: &mut Held<'t>, within: Within, depth: usize) {
        if self.deep(node, depth) {
            return;
        }
        let mut fd = None;
        let mut op_token = "";
        let mut target: Option<Target> = None;
        let mut nested: Vec<Node<'t>> = Vec::new();
        let mut cursor = node.walk();
        let children: Vec<(Option<&str>, Node<'t>)> = node
            .children(&mut cursor)
            .enumerate()
            .map(|(index, child)| {
                (
                    u32::try_from(index)
                        .ok()
                        .and_then(|index| node.field_name_for_child(index)),
                    child,
                )
            })
            .collect();
        let heredoc = node.kind() == "heredoc_redirect";
        let mut heredoc_parts: (Option<Node<'t>>, Option<Node<'t>>) = (None, None);
        for (field, child) in children {
            match (field, child.kind()) {
                (Some("descriptor"), _) | (_, "file_descriptor") => {
                    fd = text(child, self.source).parse::<u32>().ok();
                }
                (_, "heredoc_start") => heredoc_parts.0 = Some(child),
                (_, "heredoc_body") => heredoc_parts.1 = Some(child),
                (_, "heredoc_end") => {}
                (Some("redirect"), _) if heredoc => nested.push(child),
                (Some("argument"), _) if heredoc => {
                    held.words.push(self.word(child, within, depth))
                }
                (Some("operator" | "right"), _) | (_, "pipeline") if heredoc => {
                    held.continuations.push(child)
                }
                (_, _) if !child.is_named() => {
                    if op_token.is_empty() && !matches!(child.kind(), "&&" | "||") {
                        op_token = child.kind();
                    }
                }
                (_, "comment") => {}
                _ => {
                    // A target, or one of the command's own words after it.
                    let word = self.word(child, within, depth);
                    if target.is_none() {
                        target = Some(Self::target(op_token, word));
                    } else {
                        held.words.push(word);
                    }
                }
            }
        }
        let (op, target) = match op_token {
            "<<" | "<<-" => {
                let strip = op_token == "<<-";
                let heredoc = self.heredoc(heredoc_parts, strip, within, depth);
                (
                    if strip {
                        RedirectOp::HeredocStrip
                    } else {
                        RedirectOp::Heredoc
                    },
                    Target::Heredoc(heredoc),
                )
            }
            "<<<" => (RedirectOp::Herestring, target.unwrap_or(Target::Close)),
            "<&-" => (RedirectOp::DupRead, Target::Close),
            ">&-" => (RedirectOp::DupWrite, Target::Close),
            token => {
                let op = match token {
                    "<" => RedirectOp::Read,
                    ">" => RedirectOp::Write,
                    ">>" => RedirectOp::Append,
                    ">|" => RedirectOp::Clobber,
                    "&>" => RedirectOp::WriteAll,
                    "&>>" => RedirectOp::AppendAll,
                    "<&" => RedirectOp::DupRead,
                    ">&" => RedirectOp::DupWrite,
                    _ => {
                        self.broken.get_or_insert(node.byte_range());
                        RedirectOp::Write
                    }
                };
                (op, target.unwrap_or(Target::Close))
            }
        };
        let redirect = Redirect {
            fd,
            op,
            target,
            span: node.byte_range(),
        };
        if !redirect.exempt() {
            self.not_plain(Construct::Redirect, node);
        }
        held.redirects.push(redirect);
        for child in nested {
            self.redirect(child, held, within, depth + 1);
        }
    }

    /// `N>&M` with digits only names a descriptor; anything else after `>&` or `<&` is a file.
    fn target(op: &str, word: Word) -> Target {
        let digits = !word.text.is_empty() && word.text.bytes().all(|b| b.is_ascii_digit());
        if matches!(op, "<&" | ">&")
            && digits
            && let Ok(fd) = word.text.parse::<u32>()
        {
            return Target::Fd(fd);
        }
        Target::Word(word)
    }

    fn heredoc(
        &mut self,
        (start, body): (Option<Node<'_>>, Option<Node<'_>>),
        strip: bool,
        within: Within,
        depth: usize,
    ) -> Heredoc {
        let start_text = start.map(|start| text(start, self.source)).unwrap_or("");
        let expands = !start_text.contains(['\'', '"', '\\']);
        let delimiter: String = start_text
            .chars()
            .filter(|c| !matches!(c, '\'' | '"' | '\\'))
            .collect();
        let mut body_text = body
            .map(|body| text(body, self.source))
            .unwrap_or("")
            .to_owned();
        if strip {
            body_text = body_text
                .split_inclusive('\n')
                .map(|line| line.trim_start_matches('\t'))
                .collect();
        }
        if let (true, Some(body)) = (expands, body) {
            self.statements(body, within, depth + 1);
            self.backticks(body, depth + 1);
        }
        Heredoc {
            delimiter,
            body: body_text,
            expands,
        }
    }

    /// The grammar doesn't parse backticks in a here-document's body, so the walk finds them in the text the
    /// grammar left as content and parses each one as a script of its own. One it can't map onto the text exactly
    /// (a backslash inside, or no closing backtick) makes the line unparsed.
    fn backticks(&mut self, body: Node<'_>, depth: usize) {
        let mut parsed: Vec<Range<usize>> = Vec::new();
        let mut cursor = body.walk();
        for child in body.named_children(&mut cursor) {
            if child.kind() != "heredoc_content" {
                parsed.push(child.byte_range());
            }
        }
        let bytes = self.source.as_bytes();
        let mut at = body.start_byte();
        let mut open: Option<usize> = None;
        let mut parsed = parsed.into_iter().peekable();
        while at < body.end_byte() {
            while parsed.next_if(|range| range.end <= at).is_some() {}
            if let Some(skip) = parsed.next_if(|range| range.contains(&at)) {
                // An expansion the grammar parsed; inside backticks the script parsed on its own reads it again.
                at = skip.end;
                continue;
            }
            match bytes.get(at) {
                Some(b'\\') if open.is_some() => {
                    self.broken.get_or_insert(body.byte_range());
                    return;
                }
                Some(b'\\') => at += 2,
                Some(b'`') => {
                    match open.take() {
                        None => open = Some(at),
                        Some(start) => self.substitution(start..at + 1, depth),
                    }
                    at += 1;
                }
                _ => at += 1,
            }
        }
        if open.is_some() {
            self.broken.get_or_insert(body.byte_range());
        }
    }

    /// A backtick substitution at `span`, the backticks included, parsed on its own and placed at its offset.
    fn substitution(&mut self, span: Range<usize>, depth: usize) {
        if self.deep_span(&span, depth) {
            return;
        }
        let inner = (span.start + 1)..(span.end - 1);
        let Some(text) = self.source.get(inner.clone()) else {
            self.broken.get_or_insert(span);
            return;
        };
        let offset = inner.start;
        let shift = |range: Range<usize>| (range.start + offset)..(range.end + offset);
        let nested = walk_from(text, depth + 1);
        // What the grammar parsed inside the backticks is in the nested script too.
        let inside = |range: &Range<usize>| range.start >= inner.start && range.end <= inner.end;
        self.script
            .commands
            .retain(|command| !inside(&command.span));
        self.script
            .not_plain
            .retain(|not_plain| !inside(&not_plain.span));
        self.script.not_plain.push(NotPlain {
            kind: Construct::Substitution,
            span: span.clone(),
        });
        self.script
            .not_plain
            .extend(nested.not_plain.into_iter().map(|not_plain| NotPlain {
                kind: not_plain.kind,
                span: shift(not_plain.span),
            }));
        for mut command in nested.commands {
            command.span = shift(command.span);
            if command.within == Within::Top {
                command.within = Within::Substitution;
            }
            for word in command.words.iter_mut().chain(
                command
                    .assignments
                    .iter_mut()
                    .map(|assignment| &mut assignment.value),
            ) {
                word.span = shift(word.span.clone());
            }
            for assignment in &mut command.assignments {
                assignment.span = shift(assignment.span.clone());
            }
            for redirect in &mut command.redirects {
                redirect.span = shift(redirect.span.clone());
                if let Target::Word(word) = &mut redirect.target {
                    word.span = shift(word.span.clone());
                }
            }
            self.script.commands.push(command);
        }
        match nested.unparsed {
            Some(Unparsed {
                reason: Reason::TooDeep,
                span,
            }) => {
                self.too_deep.get_or_insert(shift(span));
            }
            Some(Unparsed { span, .. }) => {
                self.broken.get_or_insert(shift(span));
            }
            None => {}
        }
    }

    fn deep_span(&mut self, span: &Range<usize>, depth: usize) -> bool {
        if depth > MAX_DEPTH {
            self.too_deep.get_or_insert(span.clone());
            return true;
        }
        false
    }
}
