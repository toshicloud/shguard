//! How a command line runs: straight through `execve`, or through a shell.
//!
//! [`plan_command`] (or [`Script::plan`](crate::Script::plan) on a line already parsed) returns
//! [`ShellPlan::DirectExec`] only for one simple command whose every word is a literal and whose program is one
//! of a short list of audited read-only programs, with the options that would make it write, run another program,
//! follow a link tree or never end refused. Anything else, and anything in doubt, is [`ShellPlan::Shell`]: the
//! line as written, for the shell to run under policy and the OS sandbox.
//!
//! [`command_domain`] names the domain of a high-risk core program ([`HIGH_RISK_CORE_BINARIES`]): one that
//! mutates files, drives version control, reaches the network, runs another command, runs a script over its
//! input, or installs and builds.

use crate::{Construct, Operator, Programs, Script, Within, parse};

/// How a command line runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellPlan {
    /// Validated simple safe-read command that can execute via direct `execve` without `/bin/sh -c` re-parsing.
    /// `program` is the literal executable (`argv[0]`), and `argv` is the literal argument list (`argv[1..]`).
    DirectExec { program: String, argv: Vec<String> },
    /// Compound, mutating, shell-syntax, or non-allowlisted command that requires shell execution under policy
    /// and OS sandbox confinement.
    Shell { command: String },
}

impl ShellPlan {
    /// Whether the command runs through `execve` without a shell.
    pub fn is_direct_exec(&self) -> bool {
        matches!(self, ShellPlan::DirectExec { .. })
    }

    /// The program and its arguments (`argv[1..]`), when the command runs without a shell.
    pub fn direct_exec(&self) -> Option<(&str, &[String])> {
        match self {
            ShellPlan::DirectExec { program, argv } => Some((program.as_str(), argv.as_slice())),
            ShellPlan::Shell { .. } => None,
        }
    }

    /// The command line, when a shell runs it.
    pub fn shell_command(&self) -> Option<&str> {
        match self {
            ShellPlan::DirectExec { .. } => None,
            ShellPlan::Shell { command } => Some(command.as_str()),
        }
    }
}

/// Parse `raw_source` as one bash command line and plan how it runs.
pub fn plan_command(raw_source: &str, programs: &Programs<'_>) -> ShellPlan {
    plan_script(&parse(raw_source, programs), raw_source)
}

/// Plan how `script`, parsed from `raw_source`, runs: [`ShellPlan::DirectExec`] when it is one audited read with
/// nothing for a shell to do, else [`ShellPlan::Shell`] with `raw_source` as written.
pub(crate) fn plan_script(script: &Script, raw_source: &str) -> ShellPlan {
    match direct_argv(script) {
        Some((program, argv)) => ShellPlan::DirectExec { program, argv },
        None => ShellPlan::Shell {
            command: raw_source.to_owned(),
        },
    }
}

/// The program and arguments of a script that is one plain, literal, audited read; `None` on any doubt.
fn direct_argv(script: &Script) -> Option<(String, Vec<String>)> {
    if !script.is_plain() {
        return None;
    }
    let [command] = script.commands.as_slice() else {
        return None;
    };
    if command.within != Within::Top
        || command.then.is_some()
        || !command.assignments.is_empty()
        || !command.redirects.is_empty()
    {
        return None;
    }
    let words = command
        .words
        .iter()
        .map(|word| word.literal().map(str::to_owned))
        .collect::<Option<Vec<String>>>()?;
    if words.iter().any(|word| word.contains('\0')) {
        return None;
    }
    let (program, argv) = words.split_first()?;
    (plain_program(program) && is_safe_direct_exec_read(program, argv))
        .then(|| (program.clone(), argv.to_vec()))
}

/// The argv of a line that is one plain simple command whose every word is a literal: static quotes removed, no
/// expansion, glob, brace or tilde, no assignment, no redirect, no operator and no NUL. Any program is accepted;
/// whether it may run is the caller's call. `None` on any doubt.
pub fn parse_single_command_argv(command: &str) -> Option<Vec<String>> {
    let script = parse(command, &Programs::default());
    if !script.is_plain() {
        return None;
    }
    let [cmd] = script.commands.as_slice() else {
        return None;
    };
    if cmd.within != Within::Top
        || cmd.then.is_some()
        || !cmd.assignments.is_empty()
        || !cmd.redirects.is_empty()
    {
        return None;
    }
    let argv = literal_words(cmd)?;
    (!argv.is_empty() && !argv[0].is_empty()).then_some(argv)
}

/// Each word of `cmd` as the literal argument the program gets; `None` when a word is a pattern, is built by an
/// expansion or holds a NUL.
fn literal_words(cmd: &crate::Command) -> Option<Vec<String>> {
    cmd.words
        .iter()
        .map(|word| {
            word.literal()
                .filter(|value| !word.pattern && !value.contains('\0'))
                .map(str::to_owned)
        })
        .collect()
}

/// Each word of `cmd` as an argument for read-only analysis: every word must be a literal, except that an
/// audited read-only `git` subcommand may carry safe relative `*`/`?` pathspec globs strictly after `--`.
fn readonly_words(cmd: &crate::Command) -> Option<Vec<String>> {
    if let Some(argv) = literal_words(cmd) {
        return Some(argv);
    }
    let first = cmd.words.first()?;
    let program = first.literal().filter(|value| !value.contains('\0'))?;
    if !(plain_program(program) && basename(program) == "git") {
        return None;
    }
    let dashdash = cmd
        .words
        .iter()
        .position(|word| word.literal() == Some("--"))?;
    let mut argv = Vec::with_capacity(cmd.words.len());
    for word in &cmd.words[..=dashdash] {
        let value = word.literal().filter(|value| !value.contains('\0'))?;
        argv.push(value.to_owned());
    }
    if !git_supports_pathspec_globs(&argv[1..dashdash]) {
        return None;
    }
    let prev_before_dashdash = cmd.words.get(dashdash - 1).and_then(crate::Word::literal);
    for word in &cmd.words[dashdash + 1..] {
        let value = if word.pattern {
            safe_git_pathspec_glob(word, prev_before_dashdash)?
        } else {
            word.literal().filter(|value| !value.contains('\0'))?
        };
        argv.push(value.to_owned());
    }
    Some(argv)
}

/// What a line of audited reads touches: the path operands its commands read, as written, in order and once each.
/// A relative path is relative to the folder the line runs in; `.` is that folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadOnlyAnalysis {
    pub read_paths: Vec<String>,
    /// Each command of the line as the literal argv it runs, in order, so a caller can hand any of them to the
    /// program's own analyzer.
    pub segments: Vec<Vec<String>>,
}

/// The paths a line reads, when every command is an audited direct read or a `command` lookup, joined only
/// by `;`, `&&`, `||` and `|`, with every word a literal (or, strictly after `--` in an audited read-only
/// `git` subcommand, a safe relative `*`/`?` pathspec glob) and no assignment, redirect, substitution,
/// variable, subshell or compound statement, and when every option of every command is one its program's table
/// knows, so no option can take a path as its value unseen. `None` on any doubt.
pub fn analyze_readonly_shell(command: &str) -> Option<ReadOnlyAnalysis> {
    let script = parse(command, &Programs::default());
    if script.unparsed.is_some() || script.commands.is_empty() {
        return None;
    }
    if script
        .not_plain
        .iter()
        .any(|not_plain| not_plain.kind != Construct::Operator)
    {
        return None;
    }
    let mut read_paths: Vec<String> = Vec::new();
    let mut segments: Vec<Vec<String>> = Vec::new();
    for cmd in &script.commands {
        if cmd.within != Within::Top || !cmd.assignments.is_empty() || !cmd.redirects.is_empty() {
            return None;
        }
        if !matches!(
            cmd.then,
            None | Some(Operator::And | Operator::Or | Operator::Semi | Operator::Pipe)
        ) {
            return None;
        }
        let argv = readonly_words(cmd)?;
        if argv.iter().any(|word| word.starts_with('~')) {
            return None;
        }
        let (program, args) = argv.split_first()?;
        let paths = if program == "command" {
            reads_of("command", args)?
        } else if plain_program(program) && is_safe_direct_exec_read(program, args) {
            reads_of(basename(program), args)?
        } else {
            return None;
        };
        for path in paths {
            if !read_paths.contains(&path) {
                read_paths.push(path);
            }
        }
        segments.push(argv);
    }
    Some(ReadOnlyAnalysis {
        read_paths,
        segments,
    })
}

mod domain;
mod reads;
mod syntax;

pub use self::domain::{
    CommandDomain, HIGH_RISK_CORE_BINARIES, command_domain, is_high_risk_core_binary,
};
pub use self::reads::is_safe_direct_exec_read;
use self::reads::{basename, git_supports_pathspec_globs, plain_program, safe_git_pathspec_glob};
use self::syntax::reads_of;

#[cfg(test)]
mod tests;
