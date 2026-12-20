//! `toshi-shguard`: splits a shell command line into the simple commands it runs, for permission
//! pipelines and exec analyzers. It parses with the pinned tree-sitter bash grammar, reads no files and runs
//! nothing, and gives the same answer for the same text.
//!
//! [`parse`] returns a [`Script`] with three things in it:
//!
//! - **Every simple command, at any depth.** A command inside a subshell, a group, a loop, a function body, a
//!   command or process substitution, or an expanding here-document's substitution is listed as well, before the
//!   command that holds it, so a compound command can't hide one. Each [`Command`] has its leading assignments,
//!   its words, its redirects, the [`Operator`] that follows it and where it sits ([`Within`]).
//! - **What isn't plain** ([`NotPlain`]): a substitution, a variable, arithmetic, a subshell, a compound
//!   statement, a redirect other than the two exempt ones ([`Redirect::exempt`]) and an operator that isn't one of
//!   the five separators `;`, `&&`, `||`, `|` and `&`. A command that has any of them is out of reach of a rule
//!   that allows by prefix.
//! - **Whether the text can be read at all** ([`Unparsed`]): a syntax error, nesting too deep to walk, `eval`, a
//!   command name that comes from an expansion or may come from one after a runner, and the script a shell or
//!   `source` runs when the command gives it as an expansion or a process substitution. Such a command is refused
//!   outside a sandbox; anything else that is merely dynamic keeps an ordinary unknown scope. A script a program
//!   reads from a file or from its input is the program's data, so `sh build.sh` and `curl -s URL | sh` are not
//!   unparsed.
//!
//! A [`Word`]'s `value` is the argument the program receives, after quote removal, or `None` when an expansion
//! builds it while the command runs. `pattern` marks a word the shell may still expand into other words: an
//! unquoted glob, brace expansion or tilde.
//!
//! Which programs are shells and which run another program is the caller's data ([`Programs`]). Only bash's own
//! words are known here: `eval`, `source` and `.`, and `command`, `builtin`, `exec`, `time` and `coproc`, which run
//! the command that follows them.
//!
//! [`plan_command`] and [`Script::plan`] say how a line runs ([`ShellPlan`]): straight through `execve` when it is
//! one literal, audited read, and through a shell otherwise.
//!
//! [`analyzers`] classifies the 17 high-risk core binaries ([`analyzers::HELD`]) into pure-Rust
//! effects and scopes ([`analyzers::CommandVerdict`]), and [`git_flags`] provides the canonical
//! `git` top-level option tables shared across analyzers and permission screens.

#![forbid(unsafe_code)]

pub mod analyzers;
pub mod git_flags;
pub mod plan;
mod unparsed;
mod walk;
mod word;

use std::ops::Range;

pub use plan::{
    CommandDomain, HIGH_RISK_CORE_BINARIES, ReadOnlyAnalysis, ShellPlan, analyze_readonly_shell,
    command_domain, is_high_risk_core_binary, is_safe_direct_exec_read, parse_single_command_argv,
    plan_command,
};

/// The program names the unparsed rules need, as the caller's policy data lists them. A name matches a command
/// by its last path component, so `/bin/sh` is `sh`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Programs<'a> {
    /// Programs that run a script: `sh`, `bash`, `zsh` and the like. The script is the operand after a `-c`
    /// cluster, or else the first operand.
    pub shells: &'a [&'a str],
    /// Programs that run the command they're given: `env`, `sudo`, `timeout`, `xargs` and the like. Which of
    /// their words is the command isn't known here (`ssh host cmd`, `chroot /jail cmd`), so any dynamic word after
    /// one may be it.
    pub runners: &'a [&'a str],
}

/// A parsed command line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Script {
    /// Every simple command, at any depth: a nested one comes before the command that holds it, and otherwise
    /// commands keep their order in the text.
    pub commands: Vec<Command>,
    /// Every construct that keeps the line from being plain, in the order the walk met them.
    pub not_plain: Vec<NotPlain>,
    /// Why the line can't be read, if it can't: the first reason found.
    pub unparsed: Option<Unparsed>,
}

impl Script {
    /// A line that parsed and has nothing but simple commands joined by the five separators.
    pub fn is_plain(&self) -> bool {
        self.unparsed.is_none() && self.not_plain.is_empty()
    }

    /// How this script, parsed from `raw_source`, runs: [`ShellPlan::DirectExec`] when it is one literal, audited
    /// read with nothing for a shell to do, else [`ShellPlan::Shell`] with `raw_source` as written.
    pub fn plan(&self, raw_source: &str) -> ShellPlan {
        plan::plan_script(self, raw_source)
    }
}

/// One simple command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// `NAME=value` words before the program, in order.
    pub assignments: Vec<Assignment>,
    /// The program and its arguments; empty for a line of assignments alone.
    pub words: Vec<Word>,
    /// Its redirects, in the order the text gives them. A redirect on a compound statement is listed on each
    /// command inside it.
    pub redirects: Vec<Redirect>,
    /// The operator that follows the command, if one does; a newline between statements is `;`.
    pub then: Option<Operator>,
    /// The innermost construct the command sits in.
    pub within: Within,
    /// The command's bytes in the text.
    pub span: Range<usize>,
}

impl Command {
    /// The program's name as written, unless an expansion builds it.
    pub fn name(&self) -> Option<&str> {
        self.words.first().and_then(|word| word.value.as_deref())
    }

    /// The argument vector, when no expansion builds any of it. A `pattern` word is in it as written.
    pub fn argv(&self) -> Option<Vec<&str>> {
        self.words
            .iter()
            .map(|word| word.value.as_deref())
            .collect()
    }
}

/// A `NAME=value` or `NAME+=value` word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    /// The variable, as written (`a[1]` for an element).
    pub name: String,
    /// `+=` rather than `=`.
    pub append: bool,
    /// The value; an array value is never literal.
    pub value: Word,
    pub span: Range<usize>,
}

/// One shell word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    /// The word as written.
    pub text: String,
    /// The word after quote removal, or `None` when a variable, a substitution or arithmetic builds it.
    pub value: Option<String>,
    /// The shell may expand it into other words: an unquoted `*`, `?` or `[`, a brace expansion, an extglob or a
    /// tilde.
    pub pattern: bool,
    pub span: Range<usize>,
}

impl Word {
    /// The value, when it is exactly the one argument the program gets.
    pub fn literal(&self) -> Option<&str> {
        if self.pattern {
            None
        } else {
            self.value.as_deref()
        }
    }
}

/// A redirect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Redirect {
    /// The numbered descriptor before the operator (`2` in `2>&1`).
    pub fd: Option<u32>,
    pub op: RedirectOp,
    pub target: Target,
    pub span: Range<usize>,
}

/// A redirect's operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RedirectOp {
    /// `<`
    Read,
    /// `>`
    Write,
    /// `>>`
    Append,
    /// `>|`
    Clobber,
    /// `&>`
    WriteAll,
    /// `&>>`
    AppendAll,
    /// `<&` and `<&-`
    DupRead,
    /// `>&` and `>&-`
    DupWrite,
    /// `<<`
    Heredoc,
    /// `<<-`
    HeredocStrip,
    /// `<<<`
    Herestring,
}

/// What a redirect names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A file, or a here-string's text.
    Word(Word),
    /// A numbered descriptor, written with digits only (`2>&1`).
    Fd(u32),
    /// The closing forms `N>&-` and `N<&-`.
    Close,
    Heredoc(Heredoc),
}

/// A here-document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heredoc {
    /// The delimiter, with its quotes removed.
    pub delimiter: String,
    /// The body as written, leading tabs removed for `<<-`.
    pub body: String,
    /// The delimiter is unquoted, so the shell expands the body; its substitutions are listed as commands.
    pub expands: bool,
}

/// How a redirect touches a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
    ReadWrite,
}

impl Redirect {
    /// The file this redirect opens and how, if it opens one. `/dev/null` is listed too; [`Redirect::exempt`] says
    /// which ones open nothing that matters. `>&word` names a file when `word` isn't all digits.
    pub fn file(&self) -> Option<(Access, &Word)> {
        let Target::Word(word) = &self.target else {
            return None;
        };
        let access = match self.op {
            RedirectOp::Read | RedirectOp::DupRead => Access::Read,
            RedirectOp::Write
            | RedirectOp::Append
            | RedirectOp::Clobber
            | RedirectOp::WriteAll
            | RedirectOp::AppendAll
            | RedirectOp::DupWrite => Access::Write,
            RedirectOp::Heredoc | RedirectOp::HeredocStrip | RedirectOp::Herestring => return None,
        };
        Some((access, word))
    }

    /// One of the two redirects that keep a command plain: a target written exactly `/dev/null`, whatever operator
    /// names it, or a numbered descriptor written with only digits after the `&`. The closing forms, here-documents
    /// and here-strings never are.
    pub fn exempt(&self) -> bool {
        match (&self.target, self.op) {
            (Target::Fd(_), RedirectOp::DupRead | RedirectOp::DupWrite) => true,
            (Target::Word(word), op) => {
                word.text == "/dev/null"
                    && !matches!(
                        op,
                        RedirectOp::Heredoc | RedirectOp::HeredocStrip | RedirectOp::Herestring
                    )
            }
            _ => false,
        }
    }
}

/// An operator between commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operator {
    /// `;` or a newline
    Semi,
    /// `&&`
    And,
    /// `||`
    Or,
    /// `|`
    Pipe,
    /// `&`
    Background,
    /// `|&`
    PipeAll,
    /// `;;`
    CaseEnd,
    /// `;&`
    CaseFallThrough,
    /// `;;&`
    CaseContinue,
}

impl Operator {
    /// One of the five separators a command line splits at: `;`, `&&`, `||`, `|` and `&`.
    pub fn is_separator(self) -> bool {
        matches!(
            self,
            Operator::Semi | Operator::And | Operator::Or | Operator::Pipe | Operator::Background
        )
    }
}

/// The innermost construct a command sits in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Within {
    /// The line itself, or a pipeline or list in it.
    Top,
    /// `( … )`
    Subshell,
    /// A group, a loop, a conditional, a `case` or a function body.
    Compound,
    /// `$( … )` or backticks, in a word, a redirect target or an expanding here-document.
    Substitution,
    /// `<( … )` or `>( … )`
    ProcessSubstitution,
}

/// A construct that keeps a line from being plain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotPlain {
    pub kind: Construct,
    pub span: Range<usize>,
}

/// The kinds of [`NotPlain`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Construct {
    /// `$( … )` or backticks.
    Substitution,
    /// `<( … )` or `>( … )`.
    ProcessSubstitution,
    /// `$name`, `${…}` or a `$"…"` string.
    Variable,
    /// `$(( … ))`.
    Arithmetic,
    /// `( … )`.
    Subshell,
    /// A group, a loop, a conditional, a `case`, a function, a `[[ … ]]` or `[ … ]` test, or a `!`.
    Compound,
    /// A redirect that isn't exempt, here-documents and here-strings included.
    Redirect,
    /// An operator that isn't a separator: `|&`, `;;`, `;&` or `;;&`.
    Operator,
}

/// Why a line can't be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unparsed {
    pub reason: Reason,
    /// The bytes it is about: the first error, or the command.
    pub span: Range<usize>,
}

/// The kinds of [`Unparsed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The grammar can't parse the text, or it holds a NUL, which the shell would cut it at.
    Syntax,
    /// It nests deeper than the walk follows.
    TooDeep,
    /// `eval`: the text it runs is built while the command runs.
    Eval,
    /// A command name that comes from an expansion, a glob, a brace expansion or a tilde, directly or after a
    /// program that runs the command it's given; after one of [`Programs::runners`], any such word. A command the
    /// rules would need too many steps to check is one as well.
    DynamicName,
    /// The script a shell or `source` runs is given as an expansion or a process substitution.
    DynamicScript,
}

/// Parse `source` as one bash command line.
pub fn parse(source: &str, programs: &Programs<'_>) -> Script {
    let mut script = walk::walk(source);
    if script.unparsed.is_none() {
        script.unparsed = script.commands.iter().find_map(|command| {
            unparsed::reason(command, programs).map(|reason| Unparsed {
                reason,
                span: command.span.clone(),
            })
        });
    }
    script
}

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
mod readme_doctests {}
