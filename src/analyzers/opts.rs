//! Options as a getopt-style parser reads them, from a table per binary. Each analyzer names the
//! options it knows; any other is refused, so an option the analyzer cannot place never passes as
//! a harmless one. A long option is matched whole, never by the prefix GNU's parser also accepts,
//! so `--out` is unknown rather than `--output`.

use super::verdict::Refusal;

/// What an option takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    /// Nothing.
    No,
    /// A value: the rest of a short cluster, the text after `=`, or the next argument.
    Value,
    /// A value only when it is attached (`--color=auto`, `-i.bak`). Written apart from a following
    /// word it is refused: parsers disagree whether that word is its value or an operand.
    Optional,
}

/// One option: its spellings, what it takes and the key the analyzer reads it by.
#[derive(Clone, Copy, Debug)]
pub struct Opt {
    /// Allowed flag spellings (e.g. `["-n", "--lines"]`).
    pub names: &'static [&'static str],
    /// Whether this option takes no value, a required value, or an attached-only optional value.
    pub takes: Takes,
    /// Key under which the parsed option is recorded.
    pub key: &'static str,
}

/// An option that takes nothing.
pub const fn flag(names: &'static [&'static str], key: &'static str) -> Opt {
    Opt {
        names,
        takes: Takes::No,
        key,
    }
}

/// An option that takes a value.
pub const fn value(names: &'static [&'static str], key: &'static str) -> Opt {
    Opt {
        names,
        takes: Takes::Value,
        key,
    }
}

/// An option whose value is optional.
pub const fn optional(names: &'static [&'static str], key: &'static str) -> Opt {
    Opt {
        names,
        takes: Takes::Optional,
        key,
    }
}

/// A binary's options.
#[derive(Clone, Copy, Debug)]
pub struct Grammar {
    /// The options it knows.
    pub opts: &'static [Opt],
    /// Options may follow operands, as GNU's parser allows. When false, an option after an operand
    /// is refused, since a BSD parser reads it as an operand.
    pub permute: bool,
    /// The key a bare number (`-5`) is read as, when the binary takes one.
    pub numeric: Option<&'static str>,
    /// Options the analyzer refuses by name, each with its reason.
    pub refused: &'static [(&'static str, &'static str)],
}

/// The options and operands of one command, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    /// Parsed options as `(key, optional_value)`.
    pub opts: Vec<(&'static str, Option<String>)>,
    /// Positional operands in order.
    pub operands: Vec<String>,
}

impl Parsed {
    /// Whether the option keyed `key` was given.
    pub fn has(&self, key: &str) -> bool {
        self.opts.iter().any(|(k, _)| *k == key)
    }

    /// The values given to the option keyed `key`, in order.
    pub fn values<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.opts
            .iter()
            .filter(move |(k, _)| *k == key)
            .filter_map(|(_, v)| v.as_deref())
    }
}

/// `args`, the words after the program's name, read by `grammar`.
pub fn parse(args: &[String], grammar: &Grammar) -> Result<Parsed, Refusal> {
    let mut parsed = Parsed::default();
    let mut i = 0;
    let mut ended = false;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if ended || arg == "-" || !arg.starts_with('-') {
            parsed.operands.push(arg.clone());
            continue;
        }
        if arg == "--" {
            ended = true;
            continue;
        }
        if !parsed.operands.is_empty() && !grammar.permute {
            return Err(Refusal::new(format!(
                "option `{arg}` after an operand, which GNU and BSD parsers read differently"
            )));
        }
        if let Some(long) = arg.strip_prefix("--") {
            let (name, attached) = match long.split_once('=') {
                Some((name, value)) => (format!("--{name}"), Some(value.to_string())),
                None => (arg.clone(), None),
            };
            let opt = find(grammar, &name)?;
            let value = match opt.takes {
                Takes::No if attached.is_some() => {
                    return Err(Refusal::new(format!("option `{name}` takes no value")));
                }
                Takes::No => None,
                Takes::Value => match attached {
                    Some(value) => Some(value),
                    None => Some(next(args, &mut i, &name)?),
                },
                Takes::Optional => {
                    if attached.is_none() {
                        apart(args, i, &name)?;
                    }
                    attached
                }
            };
            parsed.opts.push((opt.key, value));
            continue;
        }
        let cluster = &arg[1..];
        if let Some(key) = grammar.numeric
            && cluster.bytes().all(|b| b.is_ascii_digit())
        {
            parsed.opts.push((key, Some(cluster.to_string())));
            continue;
        }
        for (at, c) in cluster.char_indices() {
            let name = format!("-{c}");
            let opt = find(grammar, &name)?;
            let rest = &cluster[at + c.len_utf8()..];
            match opt.takes {
                Takes::No => parsed.opts.push((opt.key, None)),
                Takes::Value => {
                    let value = if rest.is_empty() {
                        next(args, &mut i, &name)?
                    } else {
                        rest.to_string()
                    };
                    parsed.opts.push((opt.key, Some(value)));
                    break;
                }
                Takes::Optional => {
                    if rest.is_empty() {
                        apart(args, i, &name)?;
                    }
                    parsed
                        .opts
                        .push((opt.key, (!rest.is_empty()).then(|| rest.to_string())));
                    break;
                }
            }
        }
    }
    Ok(parsed)
}

fn find(grammar: &Grammar, name: &str) -> Result<&'static Opt, Refusal> {
    if let Some((_, why)) = grammar.refused.iter().find(|(n, _)| *n == name) {
        return Err(Refusal::new(format!("option `{name}` {why}")));
    }
    grammar
        .opts
        .iter()
        .find(|opt| opt.names.contains(&name))
        .ok_or_else(|| Refusal::new(format!("option `{name}` is one the analyzer doesn't know")))
}

fn next(args: &[String], i: &mut usize, name: &str) -> Result<String, Refusal> {
    let value = args
        .get(*i)
        .ok_or_else(|| Refusal::new(format!("option `{name}` needs a value")))?;
    *i += 1;
    Ok(value.clone())
}

/// An optional value's option written bare: refused when a word that could be its value follows.
fn apart(args: &[String], i: usize, name: &str) -> Result<(), Refusal> {
    match args.get(i) {
        Some(word) if !word.starts_with('-') => Err(Refusal::new(format!(
            "option `{name}` has an optional value and `{word}` follows it apart; write `{name}=…`"
        ))),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: Grammar = Grammar {
        opts: &[
            flag(&["-a", "--all"], "all"),
            value(&["-n", "--lines"], "lines"),
            optional(&["--color"], "color"),
        ],
        permute: false,
        numeric: Some("lines"),
        refused: &[("-i", "edits in place")],
    };

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn clusters_values_and_the_end_of_options_read_as_getopt_reads_them() {
        let p = parse(&words("-an5 --lines=3 -n 2 -7 --color=auto -- -a x"), &G).unwrap();
        assert_eq!(
            p.opts,
            vec![
                ("all", None),
                ("lines", Some("5".into())),
                ("lines", Some("3".into())),
                ("lines", Some("2".into())),
                ("lines", Some("7".into())),
                ("color", Some("auto".into()))
            ]
        );
        assert_eq!(p.operands, words("-a x"));
    }

    fn parse_g(text: &str) -> Result<Parsed, Refusal> {
        parse(&words(text), &G)
    }

    #[test]
    fn an_option_the_table_doesnt_place_is_refused() {
        for text in [
            "-z",
            "--al",
            "--all=1",
            "-n",
            "-i",
            "x -a",
            "--color x",
            "-ai",
            "- -a",
        ] {
            assert!(parse_g(text).is_err(), "{text}");
        }
        for text in ["-a x", "--color", "--color -a", "x -", "-a -"] {
            assert!(parse_g(text).is_ok(), "{text}");
        }
    }
}
