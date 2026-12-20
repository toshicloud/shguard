//! `ping`, `dig`, `nslookup` and `host`: network effects. A DNS query carries data out like any
//! request, so each names the host it sends to: `ping`'s target, or the server a lookup is sent
//! to. A lookup that names no server goes to the system's resolver, and `dig +trace` to whichever
//! servers the answers name, which the text doesn't show, so those leave the scope unknown.

use super::opts::{Grammar, flag, parse, value};
use super::path::resolve;
use super::verdict::{Analysis, Effect, Outcome, Refusal};

/// `text` as a host name or address, lowercased: letters, digits, `.`, `-`, `_` and the `:` of an
/// IPv6 address, not starting with `-`.
pub fn host_name(text: &str) -> Result<String, Refusal> {
    let plain = !text.is_empty()
        && !text.starts_with('-')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'));
    if !plain {
        return Err(Refusal::new(format!(
            "`{text}` isn't a plain host name or address"
        )));
    }
    Ok(text.to_ascii_lowercase())
}

/// A request to the servers named, or to an unknown one when none is.
fn lookup(servers: Vec<String>) -> Analysis {
    let mut analysis = Analysis::none();
    analysis.effect(Effect::Network);
    if servers.is_empty() {
        analysis.unknown();
    }
    for server in servers {
        analysis.host(server);
    }
    analysis
}

const PING: Grammar = Grammar {
    opts: &[
        flag(&["-q"], "x"),
        flag(&["-n"], "x"),
        flag(&["-4"], "x"),
        flag(&["-6"], "x"),
        flag(&["-v"], "x"),
        flag(&["-D"], "x"),
        flag(&["-O"], "x"),
        flag(&["-a"], "x"),
        flag(&["-A"], "x"),
        flag(&["-U"], "x"),
        value(&["-c"], "x"),
        value(&["-i"], "x"),
        value(&["-w"], "x"),
        value(&["-W"], "x"),
        value(&["-s"], "x"),
        value(&["-t"], "x"),
        value(&["-I"], "x"),
        value(&["-p"], "x"),
        value(&["-Q"], "x"),
        value(&["-M"], "x"),
    ],
    permute: false,
    numeric: None,
    refused: &[
        ("-f", "floods the host"),
        ("-b", "reaches every host on a broadcast address"),
        ("-l", "sends a burst of packets before it waits"),
    ],
};

/// `ping`: reaches its one target.
pub fn ping(args: &[String], _cwd: &str) -> Outcome {
    let parsed = parse(args, &PING)?;
    match parsed.operands.as_slice() {
        [target] => Ok(lookup(vec![host_name(target)?])),
        _ => Err(Refusal::new("`ping` takes one host")),
    }
}

/// `dig`'s options that take a value; the value may be attached (`-tMX`) or the next word.
const DIG_VALUES: &[char] = &['b', 'c', 'p', 'q', 't', 'x', 'y'];

/// `dig`'s options that take a file it reads.
const DIG_FILES: &[char] = &['f', 'k'];

/// `dig`'s options that take nothing.
const DIG_FLAGS: &[char] = &['4', '6', 'm', 'r', 'u', 'v', 'h'];

/// `dig`: sends its queries to each `@server`. A `+` query option is the query's own, except
/// `+trace` and `+nssearch`, which dig accepts abbreviated and which query servers the answers
/// name.
pub fn dig(args: &[String], cwd: &str) -> Outcome {
    let mut servers = Vec::new();
    let mut reads = Vec::new();
    let mut follows = false;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if let Some(server) = word.strip_prefix('@') {
            servers.push(host_name(server)?);
        } else if let Some(option) = word.strip_prefix('+') {
            let name = option.split_once('=').map_or(option, |(name, _)| name);
            let name = name.strip_prefix("no").unwrap_or(name);
            follows |=
                !name.is_empty() && ("trace".starts_with(name) || "nssearch".starts_with(name));
        } else if let Some(option) = word.strip_prefix('-') {
            let mut letters = option.chars();
            let letter = letters
                .next()
                .ok_or_else(|| Refusal::new("`dig -` is an option the analyzer doesn't know"))?;
            let attached = letters.as_str();
            if DIG_FLAGS.contains(&letter) && attached.is_empty() {
                continue;
            }
            if !DIG_VALUES.contains(&letter) && !DIG_FILES.contains(&letter) {
                return Err(Refusal::new(format!(
                    "`dig {word}` is an option the analyzer doesn't know"
                )));
            }
            let value = if attached.is_empty() {
                words
                    .next()
                    .map(String::as_str)
                    .ok_or_else(|| Refusal::new(format!("`dig {word}` needs a value")))?
            } else {
                attached
            };
            if DIG_FILES.contains(&letter) {
                reads.push(resolve(cwd, value)?);
            }
        }
    }
    let mut analysis = lookup(if follows { Vec::new() } else { servers });
    for path in reads {
        analysis.read(path);
    }
    Ok(analysis)
}

/// `nslookup`: `nslookup [-option…] name [server]`, sent to `server` when one is named. With no
/// name it reads its queries from its input, which is refused.
pub fn nslookup(args: &[String], _cwd: &str) -> Outcome {
    let mut operands = Vec::new();
    for word in args {
        if let Some(option) = word.strip_prefix('-') {
            let name = option.split_once('=').map_or(option, |(name, _)| name);
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric()) {
                return Err(Refusal::new(format!(
                    "`nslookup {word}` is an option the analyzer doesn't know"
                )));
            }
        } else {
            operands.push(word);
        }
    }
    match operands.as_slice() {
        [_name] => Ok(lookup(Vec::new())),
        [_name, server] => Ok(lookup(vec![host_name(server)?])),
        [] => Err(Refusal::new(
            "`nslookup` with no name reads its queries from its input",
        )),
        _ => Err(Refusal::new("`nslookup` takes a name and a server")),
    }
}

const HOST: Grammar = Grammar {
    opts: &[
        flag(&["-a"], "x"),
        flag(&["-A"], "x"),
        flag(&["-C"], "x"),
        flag(&["-d"], "x"),
        flag(&["-l"], "x"),
        flag(&["-n"], "x"),
        flag(&["-r"], "x"),
        flag(&["-s"], "x"),
        flag(&["-T"], "x"),
        flag(&["-U"], "x"),
        flag(&["-v"], "x"),
        flag(&["-w"], "x"),
        flag(&["-4"], "x"),
        flag(&["-6"], "x"),
        value(&["-c"], "x"),
        value(&["-N"], "x"),
        value(&["-R"], "x"),
        value(&["-t"], "x"),
        value(&["-W"], "x"),
        value(&["-m"], "x"),
    ],
    permute: false,
    numeric: None,
    refused: &[],
};

/// `host`: `host [-option…] name [server]`, sent to `server` when one is named.
pub fn host(args: &[String], _cwd: &str) -> Outcome {
    let parsed = parse(args, &HOST)?;
    match parsed.operands.as_slice() {
        [_name] => Ok(lookup(Vec::new())),
        [_name, server] => Ok(lookup(vec![host_name(server)?])),
        _ => Err(Refusal::new("`host` takes a name and a server")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn a_lookup_names_its_server_or_leaves_the_scope_unknown() {
        assert_eq!(
            dig(&words("@1.1.1.1 example.com MX +short"), "")
                .unwrap()
                .hosts,
            vec!["1.1.1.1"]
        );
        assert!(dig(&words("example.com"), "").unwrap().unknown_scope);
        assert!(
            dig(&words("@1.1.1.1 +tr example.com"), "")
                .unwrap()
                .unknown_scope
        );
        assert!(
            !dig(&words("@1.1.1.1 +tcp example.com"), "")
                .unwrap()
                .unknown_scope
        );
        assert_eq!(
            nslookup(&words("-type=MX example.com 8.8.8.8"), "")
                .unwrap()
                .hosts,
            vec!["8.8.8.8"]
        );
        assert!(host(&words("example.com"), "").unwrap().unknown_scope);
        assert_eq!(
            ping(&words("-c 1 Example.COM"), "").unwrap().hosts,
            vec!["example.com"]
        );
    }

    #[test]
    fn a_target_that_isnt_a_plain_host_is_refused() {
        assert!(ping(&words("-c 1 a/b"), "").is_err());
        assert!(ping(&words("-f example.com"), "").is_err());
        assert!(ping(&words("a b"), "").is_err());
        assert!(dig(&words("@-x example.com"), "").is_err());
        assert!(dig(&words("-z example.com"), "").is_err());
        assert!(nslookup(&words(""), "").is_err());
        assert!(host(&words("a b c"), "").is_err());
    }
}
