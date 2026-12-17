//! The rules that make one command unparsed: `eval`, a name an expansion builds, and a script a shell or
//! `source` runs that an expansion or a process substitution gives. A word counts as dynamic here when it isn't
//! exactly the one argument the program gets ([`Word::literal`]), so a glob, a brace expansion or a tilde counts
//! as well.
//!
//! The rules check each command position of a command once and keep the answer, and every word they look at
//! spends a step from a budget that grows with the command's words. A command that would need more is unparsed,
//! so no line makes them run long.

use crate::{Command, Programs, Reason, Word};

/// The bash builtins and keywords that run the command after them.
const BUILTIN_RUNNERS: &[&str] = &["command", "builtin", "exec", "time", "coproc"];

/// The bash builtins that run a script file in the current shell.
const SOURCE: &[&str] = &["source", "."];

/// How many runners deep the rules follow: `sudo env timeout …`. Deeper is unparsed.
const MAX_RUNNERS: usize = 64;

/// The steps the rules may take for each word of a command, a step being one word looked at. A command that needs
/// more is unparsed.
const STEPS_PER_WORD: usize = 16;

pub(crate) fn reason(command: &Command, programs: &Programs<'_>) -> Option<Reason> {
    if command.words.is_empty() {
        return None;
    }
    Rules::new(&command.words, *programs).at(0, 0)
}

/// The last path component: `/bin/sh` is `sh`.
fn basename(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Eval,
    Source,
    Shell,
    Runner,
    Other,
}

fn kind(name: &str, programs: &Programs<'_>) -> Kind {
    let base = basename(name);
    if name == "eval" {
        Kind::Eval
    } else if SOURCE.contains(&name) {
        Kind::Source
    } else if programs.shells.contains(&base) {
        Kind::Shell
    } else if BUILTIN_RUNNERS.contains(&name) || programs.runners.contains(&base) {
        Kind::Runner
    } else {
        Kind::Other
    }
}

/// The rules for one command's words.
struct Rules<'w, 'p> {
    words: &'w [Word],
    programs: Programs<'p>,
    /// The answer for each command position already checked.
    checked: Vec<Option<Option<Reason>>>,
    /// The steps left.
    steps: usize,
    /// The position of the last dynamic word.
    last_dynamic: Option<usize>,
}

impl<'w, 'p> Rules<'w, 'p> {
    fn new(words: &'w [Word], programs: Programs<'p>) -> Self {
        Self {
            words,
            programs,
            checked: vec![None; words.len()],
            steps: STEPS_PER_WORD.saturating_mul(words.len() + 1),
            last_dynamic: words.iter().rposition(|word| word.literal().is_none()),
        }
    }

    /// Takes one step, or says none is left.
    fn spend(&mut self) -> bool {
        match self.steps.checked_sub(1) {
            Some(left) => {
                self.steps = left;
                true
            }
            None => false,
        }
    }

    /// The rules for the command named by `words[index]`, checked once.
    fn at(&mut self, index: usize, runners: usize) -> Option<Reason> {
        self.words.get(index)?;
        if let Some(answer) = self.checked[index] {
            return answer;
        }
        let answer = if self.spend() {
            self.check(index, runners)
        } else {
            Some(Reason::DynamicName)
        };
        self.checked[index] = Some(answer);
        answer
    }

    fn check(&mut self, index: usize, runners: usize) -> Option<Reason> {
        let words = self.words;
        let Some(name) = words[index].literal() else {
            return Some(Reason::DynamicName);
        };
        match kind(name, &self.programs) {
            Kind::Eval => Some(Reason::Eval),
            Kind::Source => self.source(index),
            Kind::Shell => self.shell(index),
            Kind::Runner => self.runner(index, runners),
            Kind::Other => None,
        }
    }

    /// `source FILE` and `. FILE`: the file is the first operand; `-p PATH` takes a word.
    fn source(&mut self, index: usize) -> Option<Reason> {
        let words = self.words;
        let mut rest = words.iter().skip(index + 1);
        while let Some(word) = rest.next() {
            if !self.spend() {
                return Some(Reason::DynamicName);
            }
            let Some(value) = word.literal() else {
                return Some(Reason::DynamicScript);
            };
            match value {
                "--" => {
                    return rest.next().and_then(|script| {
                        script.literal().is_none().then_some(Reason::DynamicScript)
                    });
                }
                "-p" => {
                    if rest.next().is_some_and(|path| path.literal().is_none()) {
                        return Some(Reason::DynamicScript);
                    }
                }
                _ => return None,
            }
        }
        None
    }

    /// A shell: its script is the operand after a cluster with `c` in it, or else its first operand, unless `-s`
    /// says it reads its input. A dynamic word up to and including the script hides which word the script is, or
    /// the script itself.
    fn shell(&mut self, index: usize) -> Option<Reason> {
        let words = self.words;
        let mut rest = words.iter().skip(index + 1);
        let mut stdin = false;
        let mut command = false;
        while let Some(word) = rest.next() {
            if !self.spend() {
                return Some(Reason::DynamicName);
            }
            let Some(value) = word.literal() else {
                return Some(Reason::DynamicScript);
            };
            if value == "--" || value == "-" {
                break;
            }
            let Some(flags) = value.strip_prefix('-').or_else(|| value.strip_prefix('+')) else {
                // The first operand: the script, or with `-s` and no `-c` the first positional parameter.
                return None;
            };
            let mut takes = 0usize;
            if let Some(long) = value.strip_prefix("--") {
                if matches!(long, "rcfile" | "init-file") {
                    takes = 1;
                }
            } else {
                for flag in flags.chars() {
                    match flag {
                        'c' if value.starts_with('-') => command = true,
                        's' if value.starts_with('-') => stdin = true,
                        'o' | 'O' => takes += 1,
                        _ => {}
                    }
                }
            }
            for _ in 0..takes {
                if !self.spend() {
                    return Some(Reason::DynamicName);
                }
                match rest.next() {
                    Some(argument) if argument.literal().is_none() => {
                        return Some(Reason::DynamicScript);
                    }
                    Some(_) => {}
                    None => return None,
                }
            }
        }
        if stdin && !command {
            return None;
        }
        // After `--` or `-`, the next word is the script.
        rest.next()
            .and_then(|script| script.literal().is_none().then_some(Reason::DynamicScript))
    }

    /// A program that runs the command it's given. The first word after it that isn't an option, a `NAME=value` or
    /// what may be an option's value is taken for the command, and a dynamic word before or at it hides the
    /// command. A word may be an option's value when it follows an option that may take one (`-u root`, `-iu root`,
    /// `--user root`) or starts with a digit (`timeout 5`); such a word is checked as a command too, and the search
    /// goes on. For the first runner of a command, every later word that names a shell, `source` or another runner
    /// is checked as well, for an option value the search mistook for the command.
    ///
    /// bash's own runners take the command as their first operand. A program the caller lists may take operands
    /// before it (`ssh host cmd`, `chroot /jail cmd`, `su root -c cmd`), so after one any dynamic word may be the
    /// command, and hides it.
    fn runner(&mut self, index: usize, runners: usize) -> Option<Reason> {
        if runners >= MAX_RUNNERS {
            return Some(Reason::DynamicName);
        }
        let words = self.words;
        let name = words.get(index).and_then(Word::literal).unwrap_or_default();
        let mut next = index + 1;
        let mut after_option = false;
        loop {
            if !self.spend() {
                return Some(Reason::DynamicName);
            }
            let word = words.get(next)?;
            let Some(value) = word.literal() else {
                return Some(Reason::DynamicName);
            };
            if name == "command" && value.starts_with('-') && value.contains(['v', 'V']) {
                // `command -v` and `-V` only say what a name is.
                return None;
            }
            if value == "--" {
                next += 1;
                break;
            }
            if value.starts_with('-') && value.len() > 1 {
                after_option = takes_value(value);
                next += 1;
                continue;
            }
            if assigns(value) {
                after_option = false;
                next += 1;
                continue;
            }
            if after_option || value.starts_with(|c: char| c.is_ascii_digit()) {
                if let Some(found) = self.at(next, runners + 1) {
                    return Some(found);
                }
                after_option = false;
                next += 1;
                continue;
            }
            break;
        }
        if let Some(found) = self.at(next, runners + 1) {
            return Some(found);
        }
        if runners == 0 {
            // Every runner after this one is within these words, so this one search covers them all.
            for (later, word) in words.iter().enumerate().skip(index + 1) {
                if !self.spend() {
                    return Some(Reason::DynamicName);
                }
                let Some(value) = word.literal() else {
                    continue;
                };
                let checked = matches!(
                    kind(value, &self.programs),
                    Kind::Source | Kind::Shell | Kind::Runner
                );
                if checked
                    && later != next
                    && let Some(found) = self.at(later, runners + 1)
                {
                    return Some(found);
                }
            }
        }
        if !BUILTIN_RUNNERS.contains(&name) && self.last_dynamic.is_some_and(|last| last > index) {
            return Some(Reason::DynamicName);
        }
        None
    }
}

/// An option that may take the next word as its value: a short option or a cluster of them, whose last letter may
/// take one (`-u`, `-iu`), or a long one with no `=` (`--user`).
fn takes_value(option: &str) -> bool {
    match option.strip_prefix("--") {
        Some(long) => !long.is_empty() && !long.contains('='),
        None => true,
    }
}

/// `NAME=value` with a valid name, as `env` takes it.
fn assigns(value: &str) -> bool {
    let Some((name, _)) = value.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first == '_' || first.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}
