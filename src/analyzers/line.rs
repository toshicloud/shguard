//! A shell command line, as `sh -c` and `bash -c` run it. The line is parsed with [`crate::parse`]
//! and each simple command in it, at any depth, is analyzed by the crate's own analyzers; their
//! effects compose, and one refusal refuses the line. A command substitution's commands are
//! analyzed too, but the word it builds is known only when the command runs, so the command that
//! holds it is refused.
//!
//! Refused as well: a line the parser can't read; a variable or arithmetic, whose value the
//! analyzer can't see; a group, loop, conditional, test or function, whose flow it doesn't follow;
//! an operator other than the five separators; an assignment, which changes what later commands
//! see; a program named by its path, which may not be the program its name says; a program with no
//! registered analyzer; and a redirect to a device other than the standard streams, such as bash's
//! `/dev/tcp`.
//!
//! `cd` moves the commands after it. When those run only if it succeeded (it is followed by `&&`
//! alone and nothing before it can skip it), they run in its folder; otherwise each runs in either
//! folder, and both are analyzed. A line whose only commands are `cd` (and the inert builtins) runs
//! nothing with a registered analyzer, so it is refused.

use crate::{Access, Command, Construct, Operator, Programs, Reason, Within, parse};

use super::binary::{MAX_DEPTH, dispatch};
use super::files::cd_target;
use super::path::resolve;
use super::verdict::{Analysis, Outcome, Refusal};

/// The shells and the programs that run another one, for the parser's unparsed rules.
const PROGRAMS: Programs<'static> = Programs {
    shells: &[
        "sh", "bash", "dash", "zsh", "ksh", "ash", "mksh", "fish", "busybox",
    ],
    runners: &[
        "env", "timeout", "nice", "nohup", "xargs", "sudo", "doas", "su", "runuser", "chroot",
        "ssh", "strace", "stdbuf", "setsid", "flock", "taskset", "ionice", "watch", "parallel",
        "script", "unbuffer", "busybox",
    ],
};

/// Builtins that do nothing a permission sees.
const INERT: &[&str] = &["true", "false", ":"];

/// The standard streams, which a redirect may name as files.
const STREAMS: &[&str] = &["/dev/stdin", "/dev/stdout", "/dev/stderr"];

/// The effects of the command line `text` run in `cwd`.
pub fn analyze(text: &str, cwd: &str, depth: usize) -> Outcome {
    if depth > MAX_DEPTH {
        return Err(Refusal::new(
            "commands nested deeper than the analyzer follows",
        ));
    }
    let script = parse(text, &PROGRAMS);
    if let Some(unparsed) = &script.unparsed {
        let part = text.get(unparsed.span.clone()).unwrap_or(text);
        return Err(Refusal::new(format!(
            "the analyzer can't parse {}: `{part}`",
            reason(unparsed.reason)
        )));
    }
    if let Some(construct) = script.not_plain.iter().find(|n| refused(n.kind)) {
        let part = text.get(construct.span.clone()).unwrap_or(text);
        return Err(Refusal::new(format!(
            "{}: `{part}`",
            construct_why(construct.kind)
        )));
    }
    let commands = &script.commands;
    let mut analysis = Analysis::none();
    let mut folders = vec![cwd.to_string()];
    let mut moves = false;
    let mut runs = false;
    for (at, command) in commands.iter().enumerate() {
        let shown = text.get(command.span.clone()).unwrap_or(text);
        let argv =
            words(command).map_err(|Refusal(why)| Refusal::new(format!("{why}: `{shown}`")))?;
        if let Some(first) = command.assignments.first() {
            return Err(Refusal::new(format!(
                "an assignment to `{}` changes what the commands see: `{shown}`",
                first.name
            )));
        }
        let mut moved = Vec::new();
        for folder in &folders {
            redirects(&mut analysis, command, folder)?;
            match argv.first().map(String::as_str) {
                None => {}
                Some(name) if INERT.contains(&name) => {}
                Some("cd") => {
                    let target = cd_target(&argv[1..], folder)?;
                    analysis.read(target.clone());
                    moved.push(target);
                    moves = true;
                }
                Some(_) => {
                    analysis.merge(dispatch(&argv, folder, depth)?);
                    runs = true;
                }
            }
        }
        if !moved.is_empty() {
            if !definite(commands, at) {
                moved.extend(folders.iter().cloned());
            }
            folders.clear();
            for folder in moved {
                if !folders.contains(&folder) {
                    folders.push(folder);
                }
            }
        }
    }
    if moves && !runs {
        return Err(Refusal::new(
            "a line that only runs `cd` has no analyzer: `cd` moves no command the analyzer knows",
        ));
    }
    Ok(analysis)
}

/// Whether the constructs of kind `kind` refuse the line. A subshell is followed and a
/// substitution's commands are analyzed; redirects are checked per command.
fn refused(kind: Construct) -> bool {
    !matches!(
        kind,
        Construct::Subshell
            | Construct::Substitution
            | Construct::ProcessSubstitution
            | Construct::Redirect
    )
}

fn construct_why(kind: Construct) -> &'static str {
    match kind {
        Construct::Variable => "a variable, whose value the analyzer can't see",
        Construct::Arithmetic => "arithmetic, whose value the analyzer can't see",
        Construct::Compound => {
            "a group, loop, conditional, test or function, whose flow the analyzer doesn't follow"
        }
        Construct::Operator => "an operator other than `;`, `&&`, `||`, `|` and `&`",
        _ => "a construct the analyzer doesn't follow",
    }
}

fn reason(reason: Reason) -> &'static str {
    match reason {
        Reason::Syntax => "the line",
        Reason::TooDeep => "a line nested this deep",
        Reason::Eval => "`eval`",
        Reason::DynamicName => "a command name built while it runs",
        Reason::DynamicScript => "a script built while it runs",
    }
}

/// The command's words as its program gets them, refused when an expansion builds one or the shell
/// may expand one into others. A program named by its path is refused.
fn words(command: &Command) -> Result<Vec<String>, Refusal> {
    let argv = command
        .words
        .iter()
        .map(|word| word.literal().map(str::to_string))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| Refusal::new("a word the shell builds or expands while it runs"))?;
    if argv.first().is_some_and(|name| name.contains('/')) {
        return Err(Refusal::new(
            "a program named by its path, which may not be the one its name says",
        ));
    }
    Ok(argv)
}

/// Adds the files `command`'s redirects open, resolved in `folder`.
fn redirects(analysis: &mut Analysis, command: &Command, folder: &str) -> Result<(), Refusal> {
    for redirect in command.redirects.iter().filter(|r| !r.exempt()) {
        let Some((access, word)) = redirect.file() else {
            continue;
        };
        let target = word.literal().ok_or_else(|| {
            Refusal::new(format!(
                "a redirect to a file built while it runs: `{}`",
                word.text
            ))
        })?;
        if STREAMS.contains(&target) {
            continue;
        }
        if target.starts_with("/dev/") {
            return Err(Refusal::new(format!("a redirect to the device `{target}`")));
        }
        let path = resolve(folder, target)?;
        match access {
            Access::Read => analysis.read(path),
            Access::Write => analysis.write(path),
            Access::ReadWrite => analysis.read(path.clone()).write(path),
        };
    }
    Ok(())
}

/// Whether the commands after the `cd` at `at` run only once it has moved: every command from it
/// on is at the top of the line and joined by `&&`, and every command before it is at the top too,
/// the last one followed by `;`, `&&` or `&`, so the `cd` runs whenever what follows does.
fn definite(commands: &[Command], at: usize) -> bool {
    let top = |c: &Command| c.within == Within::Top;
    let after = &commands[at..];
    let before = &commands[..at];
    after.iter().all(top)
        && after[..after.len() - 1]
            .iter()
            .all(|c| c.then == Some(Operator::And))
        && before.iter().all(top)
        && before.last().is_none_or(|c| {
            matches!(
                c.then,
                Some(Operator::Semi | Operator::And | Operator::Background)
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cd_that_gates_what_follows_moves_it() {
        let analysis = analyze("cd src && sort a.rs", "", 0).unwrap();
        assert_eq!(
            analysis.read,
            vec!["src".to_string(), "src/a.rs".to_string()]
        );
    }

    #[test]
    fn a_line_that_only_runs_cd_is_refused() {
        for text in ["cd src", "cd src && true", "cd a; cd b"] {
            assert!(analyze(text, "", 0).is_err(), "{text}");
        }
    }

    #[test]
    fn a_cd_that_may_be_skipped_leaves_both_folders() {
        for text in [
            "cd src; sort a.rs",
            "false || cd src && sort a.rs",
            "cd src && sort x || sort a.rs",
        ] {
            let analysis = analyze(text, "", 0).unwrap();
            assert!(
                analysis.read.contains(&"a.rs".to_string()),
                "{text}: {:?}",
                analysis.read
            );
            assert!(
                analysis.read.contains(&"src/a.rs".to_string()),
                "{text}: {:?}",
                analysis.read
            );
        }
    }
}
