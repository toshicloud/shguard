//! The programs that run another one: `env`, `timeout` and `nice`, which run the command after
//! their options, and `sh` and `bash`, which run a command line. Each reports the effects of what
//! it runs, through the crate's own analyzers, and the exec effect of running it; an option that
//! changes how the command runs, or what environment it sees, is refused.

use super::binary::dispatch;
use super::line;
use super::path::resolve;
use super::verdict::{Analysis, Effect, Outcome, Refusal};

/// The effects of the command `argv` runs in `cwd`, and the exec effect of running it.
fn runs(argv: &[String], cwd: &str, depth: usize) -> Outcome {
    let mut analysis = dispatch(argv, cwd, depth + 1)?;
    analysis.effect(Effect::Exec);
    Ok(analysis)
}

/// A wrapper's options, each `(name, value)` as written, and the words after them.
type Leading<'a> = (Vec<(String, Option<String>)>, &'a [String]);

/// The options before a wrapped command: each `(name, value)` as written, and the words after
/// them. A long option takes its value after `=` or as the next word; a short one attached or as
/// the next word. Reading stops at the first word that isn't an option, or after `--`.
fn leading<'a>(
    args: &'a [String],
    program: &str,
    flags: &[&str],
    values: &[&str],
) -> Result<Leading<'a>, Refusal> {
    let mut options = Vec::new();
    let mut i = 0;
    while let Some(word) = args.get(i) {
        if word == "--" {
            return Ok((options, &args[i + 1..]));
        }
        if !word.starts_with('-') || word == "-" {
            break;
        }
        i += 1;
        if flags.contains(&word.as_str()) {
            options.push((word.clone(), None));
            continue;
        }
        let (name, attached) = match word.split_once('=') {
            Some((name, value)) if name.starts_with("--") => {
                (name.to_string(), Some(value.to_string()))
            }
            _ if !word.starts_with("--") => {
                let mut indices = word.char_indices();
                if let (Some(_), Some(_), Some((split, _))) =
                    (indices.next(), indices.next(), indices.next())
                {
                    (word[..split].to_string(), Some(word[split..].to_string()))
                } else {
                    (word.to_string(), None)
                }
            }
            _ => (word.clone(), None),
        };
        if !values.contains(&name.as_str()) {
            return Err(Refusal::new(format!(
                "`{program} {word}` is an option the analyzer doesn't know"
            )));
        }
        let value = match attached {
            Some(value) => value,
            None => {
                let value = args
                    .get(i)
                    .ok_or_else(|| Refusal::new(format!("`{program} {name}` needs a value")))?;
                i += 1;
                value.clone()
            }
        };
        options.push((name, Some(value)));
    }
    Ok((options, &args[i..]))
}

/// `env`: runs its command, in the folder `-C` names. Clearing or unsetting variables, setting them
/// (`NAME=value`) and `-S`, which splits one word into a command, are refused, and so is `env` with
/// no command, which prints the environment.
pub fn env(args: &[String], cwd: &str, depth: usize) -> Outcome {
    for refused in [
        "-i",
        "--ignore-environment",
        "-u",
        "--unset",
        "-S",
        "--split-string",
    ] {
        if args
            .iter()
            .take_while(|w| w.starts_with('-') && *w != "--")
            .any(|w| {
                w == refused
                    || w.starts_with(&format!("{refused}="))
                    || (refused.len() == 2 && w.starts_with(refused))
            })
        {
            return Err(Refusal::new(format!(
                "`env {refused}` changes the environment the command sees"
            )));
        }
    }
    let (options, command) = leading(
        args,
        "env",
        &["-0", "--null", "-v", "--debug"],
        &["-C", "--chdir"],
    )?;
    if command.first().is_some_and(|word| word.contains('=')) {
        return Err(Refusal::new(
            "`env NAME=value` sets a variable the command sees",
        ));
    }
    if command.is_empty() {
        return Err(Refusal::new("`env` with no command prints the environment"));
    }
    let mut folder = cwd.to_string();
    for (_, value) in options
        .iter()
        .filter(|(name, _)| name == "-C" || name == "--chdir")
    {
        folder = resolve(&folder, value.as_deref().unwrap_or_default())?;
    }
    runs(command, &folder, depth)
}

/// `timeout`: runs the command after its duration.
pub fn timeout(args: &[String], cwd: &str, depth: usize) -> Outcome {
    let (_, rest) = leading(
        args,
        "timeout",
        &["--preserve-status", "--foreground", "-v", "--verbose"],
        &["-k", "--kill-after", "-s", "--signal"],
    )?;
    let (_, command) = rest
        .split_first()
        .ok_or_else(|| Refusal::new("`timeout` with no duration"))?;
    if command.is_empty() {
        return Err(Refusal::new("`timeout` with no command"));
    }
    runs(command, cwd, depth)
}

/// `nice`: runs its command at a lower priority; with none it prints the priority.
pub fn nice(args: &[String], cwd: &str, depth: usize) -> Outcome {
    let numeric = args.first().is_some_and(|w| {
        w.len() > 1 && w.starts_with('-') && w[1..].chars().all(|c| c.is_ascii_digit())
    });
    let args = if numeric { &args[1..] } else { args };
    let (_, command) = leading(args, "nice", &[], &["-n", "--adjustment"])?;
    if command.is_empty() {
        return Ok(Analysis::none());
    }
    runs(command, cwd, depth)
}

/// The `-o` options a shell may set: none changes what a command does.
const SHELL_SETTINGS: &[&str] = &[
    "errexit",
    "nounset",
    "xtrace",
    "pipefail",
    "noglob",
    "verbose",
    "noclobber",
];

/// The letters of a shell's option cluster that change nothing a command does, besides `c`.
const SHELL_LETTERS: &[char] = &['e', 'u', 'x', 'f', 'v', 'C'];

/// `sh -c LINE` or `bash -c LINE`: the effects of the line, and the exec effect of running it. A
/// shell given a script file or its input, `-i`, `-l` and any option the analyzer doesn't know are
/// refused. `sh` is POSIX's shell, which reads `$'…'` as two words where bash reads one, so `sh`
/// refuses a line that holds it.
fn shell(program: &str, args: &[String], cwd: &str, depth: usize) -> Outcome {
    let mut words = args.iter();
    let mut command = false;
    let line = loop {
        let Some(word) = words.next() else {
            return Err(Refusal::new(format!(
                "`{program}` with no `-c` runs a script file or its input"
            )));
        };
        if command {
            break word;
        }
        match word.as_str() {
            "-o" | "+o" => {
                let setting = words
                    .next()
                    .ok_or_else(|| Refusal::new(format!("`{program} {word}` needs a setting")))?;
                if !SHELL_SETTINGS.contains(&setting.as_str()) {
                    return Err(Refusal::new(format!(
                        "`{program} -o {setting}` is a setting the analyzer doesn't know"
                    )));
                }
            }
            "--norc" | "--noprofile" | "--posix" if program == "bash" => {}
            _ if (word.starts_with('-') || word.starts_with('+'))
                && word.len() > 1
                && !word.starts_with("--") =>
            {
                for letter in word.chars().skip(1) {
                    if letter == 'c' && word.starts_with('-') {
                        command = true;
                    } else if !SHELL_LETTERS.contains(&letter) {
                        return Err(Refusal::new(format!(
                            "`{program} -{letter}` is an option the analyzer refuses"
                        )));
                    }
                }
            }
            _ if word.starts_with('-') => {
                return Err(Refusal::new(format!(
                    "`{program} {word}` is an option the analyzer doesn't know"
                )));
            }
            _ => {
                return Err(Refusal::new(format!(
                    "`{program} {word}` runs a script file, which the analyzer doesn't read"
                )));
            }
        }
    };
    if program != "bash" && line.contains("$'") {
        return Err(Refusal::new(format!(
            "`{program}` reads `$'…'` differently from bash"
        )));
    }
    let mut analysis = line::analyze(line, cwd, depth + 1)?;
    analysis.effect(Effect::Exec);
    Ok(analysis)
}

/// `sh -c LINE`: analyzes the POSIX shell command line and adds [`Effect::Exec`]. Refuses
/// script files, stdin scripts, interactive/login options, unknown options, and `$'…'`.
pub fn sh(args: &[String], cwd: &str, depth: usize) -> Outcome {
    shell("sh", args, cwd, depth)
}

/// `bash -c LINE`: analyzes the bash command line and adds [`Effect::Exec`]. Refuses script
/// files, stdin scripts, interactive/login options, and unknown options.
pub fn bash(args: &[String], cwd: &str, depth: usize) -> Outcome {
    shell("bash", args, cwd, depth)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|part| (*part).to_owned()).collect()
    }

    #[test]
    fn a_multibyte_short_option_is_refused_at_its_character_boundary() {
        for args in [words(&["-é", "foo"]), words(&["-ébar", "foo"])] {
            let refusal = env(&args, ".", 0).unwrap_err();
            assert!(
                refusal.0.contains("is an option the analyzer doesn't know"),
                "{}",
                refusal.0
            );
        }
    }

    #[test]
    fn an_ascii_short_option_keeps_its_attached_value() {
        let args = words(&["-uFOO", "echo", "hi"]);
        let (options, command) = leading(&args, "env", &["-0"], &["-u", "--unset"]).unwrap();
        assert_eq!(options, vec![("-u".to_owned(), Some("FOO".to_owned()))]);
        let expected = words(&["echo", "hi"]);
        assert_eq!(command, expected.as_slice());
    }
}
