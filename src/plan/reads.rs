/// Read-only `git` subcommands that accept pathspecs after `--` (plus `stash show`).
const GIT_PATHSPEC_READS: &[&str] = &[
    "status", "log", "show", "diff", "grep", "blame", "ls-files", "ls-tree",
];

/// Read-only `git` flags before `--` known to take no separate value word, so they cannot consume `--`.
const GIT_BOOL_FLAGS_BEFORE_PATHSPEC: &[&str] = &[
    "--stat",
    "--cached",
    "--staged",
    "--name-only",
    "--name-status",
    "--numstat",
    "--shortstat",
    "--summary",
    "--oneline",
    "--short",
    "-s",
    "--porcelain",
    "--first-parent",
    "--no-merges",
    "--merges",
    "--all",
    "--patch",
    "--raw",
    "--check",
    "--quiet",
    "-q",
    "--no-patch",
];

/// Whether `args` (the words after `git`, up to `--` or end) names a read-only `git` subcommand that accepts
/// pathspecs after `--`.
pub(super) fn git_supports_pathspec_globs(args: &[String]) -> bool {
    let mut folder: Option<&str> = None;
    let mut rest = args;
    loop {
        match rest {
            [flag, dir, tail @ ..] if flag == "-C" && !dir.is_empty() => {
                if folder.replace(dir.as_str()).is_some() {
                    return false;
                }
                rest = tail;
            }
            [flag, tail @ ..] if flag == "--no-pager" => rest = tail,
            [subcommand, tail @ ..] if !subcommand.starts_with('-') => {
                return match subcommand.as_str() {
                    "stash" => matches!(tail.first().map(String::as_str), Some("show")),
                    other => GIT_PATHSPEC_READS.contains(&other),
                };
            }
            _ => return false,
        }
    }
}

/// Whether `prev` immediately before `--` could consume `--` as its own option value.
fn could_consume_next_word(prev: &str) -> bool {
    prev.starts_with('-')
        && !prev.contains('=')
        && !prev[1..].bytes().all(|b| b.is_ascii_digit())
        && !GIT_BOOL_FLAGS_BEFORE_PATHSPEC.contains(&prev)
}

/// Whether `value` is a safe relative pathspec glob (containing `*` or `?` only, no `..`, no leading `/`, no
/// `~`, no pathspec magic `:`, no option-like leading `-`, no other shell metacharacters, and no dotfile or
/// credential path segment).
pub(super) fn is_safe_git_pathspec_glob_value(value: &str) -> bool {
    if value.is_empty()
        || !value.contains(['*', '?'])
        || value.starts_with(['/', '~', ':', '-'])
        || value.chars().any(|c| {
            matches!(
                c,
                '\0' | '$'
                    | '`'
                    | '('
                    | ')'
                    | '{'
                    | '}'
                    | '['
                    | ']'
                    | '~'
                    | '!'
                    | ':'
                    | '\\'
                    | '\n'
                    | '\r'
            )
        })
    {
        return false;
    }
    for segment in value.split('/') {
        if segment.is_empty() || segment == ".." || (segment.starts_with('.') && segment != ".") {
            return false;
        }
        let lower = segment.to_ascii_lowercase();
        let p_wildcard_ext = lower
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.starts_with('p') && ext.contains(['*', '?']));
        if lower.starts_with("id_")
            || lower.starts_with("id*")
            || lower.starts_with("id?")
            || lower.ends_with(".p12")
            || lower.ends_with(".pfx")
            || p_wildcard_ext
            || lower == "_netrc"
        {
            return false;
        }
    }
    true
}

/// Validate a shell pattern word appearing strictly after `--` in a read-only `git` command.
pub(super) fn safe_git_pathspec_glob<'a>(
    word: &'a crate::Word,
    prev_before_dashdash: Option<&str>,
) -> Option<&'a str> {
    if !word.pattern {
        return None;
    }
    if word.text.chars().any(|c| {
        matches!(
            c,
            '$' | '`' | '(' | ')' | '{' | '}' | '[' | ']' | '~' | '!' | ':'
        )
    }) {
        return None;
    }
    let value = word.value.as_deref()?;
    if !is_safe_git_pathspec_glob_value(value) {
        return None;
    }
    if value.starts_with(['*', '?']) && prev_before_dashdash.is_some_and(could_consume_next_word) {
        return None;
    }
    Some(value)
}

/// The static parent directory prefix of a relative glob pathspec before its first `*` or `?` (`"."` when no
/// `/` precedes the first wildcard).
fn glob_static_parent(pathspec: &str) -> &str {
    let first_glob = pathspec.find(['*', '?']).unwrap_or(pathspec.len());
    let prefix = &pathspec[..first_glob];
    match prefix.rfind('/') {
        Some(slash) if slash > 0 => &prefix[..slash],
        _ => ".",
    }
}

/// Long options of a read-only `git` subcommand that read a file named by their value, or by the words after
/// them (`--no-index`), which a scope of the repository's folder would leave out.
const GIT_FILE_OPTIONS: &[&str] = &[
    "no-index",
    "contents",
    "ignore-revs-file",
    "file",
    "exclude-from",
    "orderfile",
    "pathspec-from-file",
];

/// The paths a read-only `git` command reads: the folder it runs in (`-C DIR`, or `.`) and each path spec
/// after `--`, joined to that folder. Options and their values before `--` name no path, except that
/// `blame`, `diff`, `grep` and `ls-files` report each word there that isn't an option, since it may be a file. An option that reads a file its value names
/// (`GIT_FILE_OPTIONS`, and `grep -f`, `ls-files -X`, `blame -S`), a path spec with magic (`:`) or more
/// than one `-C` is refused.
pub(super) fn git_reads(args: &[String]) -> Option<Vec<String>> {
    let mut folder: Option<&str> = None;
    let mut rest = args;
    let (subcommand, tail) = loop {
        match rest {
            [flag, dir, tail @ ..] if flag == "-C" => {
                if folder.replace(dir.as_str()).is_some() {
                    return None;
                }
                rest = tail;
            }
            [flag, tail @ ..] if flag == "--no-pager" => rest = tail,
            [subcommand, tail @ ..] => break (subcommand.as_str(), tail),
            [] => return None,
        }
    };
    let tail = if subcommand == "stash" {
        tail.get(1..).unwrap_or(&[])
    } else {
        tail
    };
    let (options, pathspecs) = match tail.iter().position(|word| word == "--") {
        Some(at) => (&tail[..at], &tail[at + 1..]),
        None => (tail, &[][..]),
    };
    let reads_a_file: &[char] = match subcommand {
        "grep" => &['f'],
        "ls-files" => &['X'],
        "blame" => &['S'],
        _ => &[],
    };
    if rejects(options, reads_a_file, GIT_FILE_OPTIONS) {
        return None;
    }
    // These subcommands read files their words name before `--` too (`git blame README.md`), and outside a
    // repository `git diff A B` compares two files as `--no-index` does. A word there may be a revision, a
    // pattern or an option's value instead, which reporting as a path only widens the scope.
    let named: Vec<&String> = if matches!(subcommand, "blame" | "diff" | "grep" | "ls-files") {
        options
            .iter()
            .filter(|word| !word.starts_with('-'))
            .collect()
    } else {
        Vec::new()
    };
    let base = folder.unwrap_or(".");
    let mut paths = vec![base.to_string()];
    let push_path = |paths: &mut Vec<String>, target: &str| {
        let path = if target == "." {
            base.to_string()
        } else if target.starts_with('/') || base == "." {
            target.to_string()
        } else {
            format!("{}/{target}", base.trim_end_matches('/'))
        };
        if !paths.contains(&path) {
            paths.push(path);
        }
    };
    for word in named {
        if word.starts_with(':') || word.is_empty() {
            return None;
        }
        push_path(&mut paths, word);
    }
    let pathspec_globs_ok = git_supports_pathspec_globs(args);
    for word in pathspecs {
        if word.starts_with(':') || word.is_empty() {
            return None;
        }
        if word.contains(['*', '?']) {
            if !pathspec_globs_ok || !is_safe_git_pathspec_glob_value(word) {
                return None;
            }
            push_path(&mut paths, glob_static_parent(word));
        } else {
            push_path(&mut paths, word);
        }
    }
    Some(paths)
}

/// Bash's words that run or change something other than a program of that name, so `execve` can't stand in for
/// them.
const SHELL_BUILTINS: &[&str] = &[
    "cd", "eval", "exec", "source", ".", "command", "builtin", "time", "coproc", "export", "unset",
    "alias", "[", "test",
];

/// Characters that mean something to a shell; a program name holding one is never run without it.
const SHELL_META: &[char] = &[
    '|', '&', ';', '<', '>', '(', ')', '$', '`', '\\', '"', '\'', '*', '?', '[', ']', '{', '}',
    '!', '#', '~', '=',
];

/// System folders whose programs an absolute program path may name. Any other absolute path (`/tmp/cat`,
/// `/repo/cat`) may be a file someone planted under an audited program's name.
const TRUSTED_BIN_DIRS: &[&str] = &[
    "/bin/",
    "/usr/bin/",
    "/usr/local/bin/",
    "/opt/homebrew/bin/",
];

/// A program name `execve` runs as the shell would: not empty, no tilde, no whitespace, control character or
/// shell metacharacter, not a shell builtin, and either a bare name looked up on `PATH` or a file directly in a
/// trusted system bin folder (`/usr/bin/cat`, never `/usr/bin/sub/cat` or `/usr/bin/../cat`). A relative path
/// (`./cat`, `bin/cat`) names a file in the working tree, and any other absolute path an unaudited file.
pub(super) fn plain_program(program: &str) -> bool {
    !program.is_empty()
        && !program.starts_with('~')
        && trusted_location(program)
        && !program
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || SHELL_META.contains(&c))
        && !SHELL_BUILTINS.contains(&basename(program))
}

/// A bare name, or one file name directly inside one of `TRUSTED_BIN_DIRS`.
fn trusted_location(program: &str) -> bool {
    !program.contains('/')
        || TRUSTED_BIN_DIRS.iter().any(|dir| {
            program.strip_prefix(dir).is_some_and(|name| {
                !name.is_empty() && !name.contains('/') && name != "." && name != ".."
            })
        })
}

/// The last path component, as a command matches by.
pub(super) fn basename(program: &str) -> &str {
    program.rsplit('/').next().unwrap_or(program)
}

/// One option word.
#[derive(Clone, Copy)]
enum Opt<'a> {
    /// A short-option cluster without its `-`: `RL` for `-RL`, `n5` for `-n5`.
    Short(&'a str),
    /// A long option's name without its `--` or `=value`.
    Long(&'a str),
}

impl Opt<'_> {
    /// A short cluster holding any of `letters`; a letter in an attached value counts too, which only refuses
    /// more.
    fn short_any(self, letters: &[char]) -> bool {
        matches!(self, Opt::Short(cluster) if cluster.chars().any(|c| letters.contains(&c)))
    }

    /// A long option that is, or abbreviates, any of `names`: getopt and git take a unique prefix for the whole
    /// name, so `--fol` is `--follow`. An empty name matches every one.
    fn long_any(self, names: &[&str]) -> bool {
        matches!(self, Opt::Long(name) if names.iter().any(|full| full.starts_with(name)))
    }
}

/// Every word that looks like an option, wherever it sits, since GNU programs take options after operands too.
/// A lone `-` is an operand. `--` is skipped but never ends the scan: an option that takes a value
/// (`rg -e -- --pre=sh`, `git cat-file --path -- --filters`) consumes `--` as that value and keeps parsing
/// options, so a word after it may still be one. A pattern or path after `--` that looks like a refused option
/// only refuses more.
fn opts(args: &[String]) -> impl Iterator<Item = Opt<'_>> {
    args.iter().filter(|arg| *arg != "--").filter_map(|arg| {
        if let Some(long) = arg.strip_prefix("--") {
            Some(Opt::Long(
                long.split_once('=').map_or(long, |(name, _)| name),
            ))
        } else {
            arg.strip_prefix('-')
                .filter(|cluster| !cluster.is_empty())
                .map(Opt::Short)
        }
    })
}

/// Whether any option word, anywhere in `args`, is a short cluster holding one of `letters` or a long option
/// among `names`.
fn rejects(args: &[String], letters: &[char], names: &[&str]) -> bool {
    opts(args).any(|opt| opt.short_any(letters) || opt.long_any(names))
}

/// Whether `program` with `args` (`argv[1..]`) is an audited read: it changes no file, runs no other program,
/// reads no list of further paths or patterns from a file, doesn't follow a link tree and ends on its own. The
/// program matches by its last path component. Every program not listed here is refused, and so is every
/// option on the listed ones that would break the rule, in its short, bundled, `--name=value` and abbreviated
/// long forms, anywhere in `args`: when an option may take `--` as its value, `--` doesn't stop the scan.
pub fn is_safe_direct_exec_read(program: &str, args: &[String]) -> bool {
    match basename(program) {
        "basename" | "dirname" | "echo" | "true" | "false" | "pwd" => true,
        "which" => super::syntax::reads_of("which", args).is_some(),
        // `arch` with an argument runs a program (`arch -arm64 /usr/bin/true` on macOS).
        "arch" | "whoami" => args.is_empty(),
        "nproc" => args.iter().all(|arg| {
            arg == "--all"
                || arg.strip_prefix("--ignore=").is_some_and(|count| {
                    !count.is_empty() && count.bytes().all(|byte| byte.is_ascii_digit())
                })
        }),
        "uname" => args
            .iter()
            .all(|arg| short_cluster_of(arg, "asnrvmpio") || UNAME_LONG.contains(&arg.as_str())),
        "id" => id_read(args),
        "hostname" => hostname_read(args),
        "date" => date_read(args),
        "printf" => !rejects(args, &['v'], &[]),
        "cat" | "head" | "nl" | "cut" | "cmp" | "realpath" | "stat" => true,
        "wc" => !rejects(args, &[], &["files0-from"]),
        "tail" => !rejects(args, &['f', 'F'], &["follow"]) && !tail_obsolete_follow(args),
        "ls" => ls_read(args),
        "du" => !rejects(
            args,
            &['L', 'X'],
            &["dereference", "exclude-from", "files0-from"],
        ),
        "diff" => diff_read(args),
        "file" => !rejects(
            args,
            &['C', 'f', 'm', 'Z', 'z'],
            &[
                "compile",
                "files-from",
                "magic-file",
                "uncompress",
                "uncompress-noreport",
            ],
        ),
        "rg" => !rejects(
            args,
            &['L', 'f', 'z'],
            &[
                "search-zip",
                "pre",
                "pre-glob",
                "follow",
                "file",
                "ignore-file",
                "hostname-bin",
            ],
        ),
        "grep" => !rejects(
            args,
            &['R', 'f'],
            &["dereference-recursive", "file", "exclude-from"],
        ),
        "git" => git_read(args),
        _ => false,
    }
}

/// A short-option cluster made only of `letters`: `-sn` for `sn`.
fn short_cluster_of(arg: &str, letters: &str) -> bool {
    arg.strip_prefix('-')
        .is_some_and(|cluster| !cluster.is_empty() && cluster.chars().all(|c| letters.contains(c)))
}

/// `uname`'s long options, all of which only print.
const UNAME_LONG: &[&str] = &[
    "--all",
    "--kernel-name",
    "--nodename",
    "--kernel-release",
    "--kernel-version",
    "--machine",
    "--processor",
    "--hardware-platform",
    "--operating-system",
];

/// `id`'s long options, written whole.
const ID_LONG: &[&str] = &[
    "--user",
    "--group",
    "--groups",
    "--name",
    "--real",
    "--context",
];

/// `id` with only short clusters of `ugGnraZ` and the options in [`ID_LONG`], and at most one user name that
/// isn't an option; no `--`.
fn id_read(args: &[String]) -> bool {
    let mut users = 0;
    for arg in args {
        if arg.starts_with('-') {
            if !(short_cluster_of(arg, "ugGnraZ") || ID_LONG.contains(&arg.as_str())) {
                return false;
            }
        } else {
            users += 1;
        }
    }
    users <= 1
}

/// `hostname` options that only print a name or address. Any other word is refused: an operand sets the host
/// name (`hostname evil`), and `-F`/`--file` and `-b`/`--boot` set it too.
const HOSTNAME_QUERIES: &[&str] = &[
    "-s",
    "-f",
    "-i",
    "-I",
    "-d",
    "-a",
    "-A",
    "-y",
    "--short",
    "--fqdn",
    "--long",
    "--ip-address",
    "--all-ip-addresses",
    "--domain",
    "--alias",
    "--aliases",
    "--all-fqdns",
    "--nis",
    "--yp",
];

/// `hostname` bare, or with only options that print: each word written exactly as one of [`HOSTNAME_QUERIES`].
fn hostname_read(args: &[String]) -> bool {
    args.iter()
        .all(|arg| HOSTNAME_QUERIES.contains(&arg.as_str()))
}

/// `date` long options that only print; `date` and `rfc-3339` take a value, after `=` or as the next word.
const DATE_LONG_FLAGS: &[&str] = &[
    "utc",
    "universal",
    "iso-8601",
    "rfc-email",
    "rfc-2822",
    "resolution",
    "debug",
    "help",
    "version",
];

/// `date` that only prints: no `-s`/`--set`, `-f`/`--file` or `-r`/`--reference` in any form, only the short
/// options `-u`, `-R`, `-I[FMT]` and `-d VALUE`, long options written whole, and no operand but a `+FORMAT`: any
/// other operand (`date 01010000`) sets the clock.
fn date_read(args: &[String]) -> bool {
    if rejects(args, &['s', 'f', 'r'], &["set", "file", "reference"]) {
        return false;
    }
    let mut words = args.iter();
    let mut operands = false;
    while let Some(word) = words.next() {
        if operands || !word.starts_with('-') || word == "-" {
            if !word.starts_with('+') {
                return false;
            }
        } else if word == "--" {
            operands = true;
        } else if let Some(long) = word.strip_prefix("--") {
            let (name, joined) = long
                .split_once('=')
                .map_or((long, false), |(name, _)| (name, true));
            if name == "date" || name == "rfc-3339" {
                if !joined && words.next().is_none() {
                    return false;
                }
            } else if !DATE_LONG_FLAGS.contains(&name) {
                return false;
            }
        } else {
            let cluster = &word[1..];
            for (at, letter) in cluster.char_indices() {
                match letter {
                    'u' | 'R' => {}
                    // `-I` takes an optional value, attached only.
                    'I' => break,
                    'd' => {
                        if at + 1 == cluster.len() && words.next().is_none() {
                            return false;
                        }
                        break;
                    }
                    _ => return false,
                }
            }
        }
    }
    true
}

/// `tail`'s obsolete `+N` form takes a trailing `f` to follow (`tail +5f log`).
fn tail_obsolete_follow(args: &[String]) -> bool {
    args.iter()
        .any(|arg| arg.starts_with('+') && arg.contains(['f', 'F']))
}

/// `ls`, unless it both recurses and follows links.
fn ls_read(args: &[String]) -> bool {
    let recursive = opts(args).any(|opt| opt.short_any(&['R']) || opt.long_any(&["recursive"]));
    let dereference = opts(args).any(|opt| {
        opt.short_any(&['L', 'H']) || opt.long_any(&["dereference", "dereference-command-line"])
    });
    !(recursive && dereference)
}

/// `diff`, without `--from-file` or `--to-file` and without recursing. A recursive `diff` follows links unless
/// `--no-dereference` is in force, and a word that looks like it may be another option's value
/// (`--label --no-dereference`), so recursion is refused outright.
fn diff_read(args: &[String]) -> bool {
    !rejects(args, &['r'], &["from-file", "to-file", "recursive"])
}

/// `git` subcommands that only read the repository.
const GIT_READS: &[&str] = &[
    "status",
    "log",
    "show",
    "diff",
    "grep",
    "blame",
    "rev-parse",
    "ls-files",
    "ls-tree",
    "merge-base",
    "cat-file",
    "describe",
];

/// Short options a read-only `git` subcommand refuses: `-o` (an output file, or a pager in `git grep`'s `-O`)
/// and `-O` (an order file).
const GIT_DANGER_SHORT: &[char] = &['o', 'O'];

/// Long options a read-only `git` subcommand refuses: they write a file, or run a program (`--filters` runs
/// the configured clean or smudge filter in `git cat-file`).
const GIT_DANGER_LONG: &[&str] = &[
    "output",
    "ext-diff",
    "textconv",
    "filters",
    "exec",
    "upload-pack",
    "receive-pack",
    "open-files-in-pager",
];

/// `git` with only `-C <dir>` and `--no-pager` before a read-only subcommand.
fn git_read(args: &[String]) -> bool {
    let mut rest = args;
    loop {
        match rest {
            [flag, dir, tail @ ..] if flag == "-C" && !dir.is_empty() => rest = tail,
            [flag, tail @ ..] if flag == "--no-pager" => rest = tail,
            [subcommand, tail @ ..] if !subcommand.starts_with('-') => {
                return git_subcommand_read(subcommand, tail);
            }
            _ => return false,
        }
    }
}

/// One `git` subcommand and its arguments.
fn git_subcommand_read(subcommand: &str, args: &[String]) -> bool {
    match subcommand {
        "branch" => git_branch_read(args),
        "stash" => match args.split_first() {
            Some((action, rest)) if action == "list" || action == "show" => {
                !rejects(rest, GIT_DANGER_SHORT, GIT_DANGER_LONG)
            }
            _ => false,
        },
        read if GIT_READS.contains(&read) => !rejects(args, GIT_DANGER_SHORT, GIT_DANGER_LONG),
        _ => false,
    }
}

/// `git branch` options that only list and stand alone: none takes a separate value word. `--merged`,
/// `--no-merged`, `--contains` and `--no-contains` take an optional commit as the next word, so they appear only
/// in their `=` forms.
const GIT_BRANCH_LIST_FLAGS: &[&str] = &[
    "--list",
    "-l",
    "-a",
    "--all",
    "-r",
    "--remotes",
    "--show-current",
    "-v",
    "-vv",
    "--verbose",
    "--no-color",
    "--no-column",
    "--no-abbrev",
    "--abbrev",
];

/// `git branch` options that only list, written with their value after `=`.
const GIT_BRANCH_LIST_VALUED: &[&str] = &[
    "--format=",
    "--sort=",
    "--color=",
    "--abbrev=",
    "--contains=",
    "--no-contains=",
    "--merged=",
    "--no-merged=",
    "--points-at=",
];

/// `git branch` that lists: bare, or with every word an allowlisted list option, standalone or in its `=` form.
/// Any operand, and any option written with its value as the next word, is refused: `git branch name` creates
/// `name`, even beside `-v`, and `git branch --format -r name` takes `-r` as the format and creates `name`.
fn git_branch_read(args: &[String]) -> bool {
    args.iter().all(|arg| {
        GIT_BRANCH_LIST_FLAGS.contains(&arg.as_str())
            || GIT_BRANCH_LIST_VALUED
                .iter()
                .any(|prefix| arg.starts_with(prefix))
    })
}
