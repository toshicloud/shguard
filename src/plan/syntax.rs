use super::reads::git_reads;

/// A program's option table: which options it knows and which of them take a value.
struct Syntax {
    /// Short options that take no value.
    flags: &'static str,
    /// Short options that take a value: the rest of the cluster, or else the next word.
    values: &'static str,
    /// Long options that take no value, or only one written after `=`.
    long_flags: &'static [&'static str],
    /// Long options that take a value: after `=`, or else the next word.
    long_values: &'static [&'static str],
    /// A cluster of digits counts too (`head -20`, `grep -3`).
    digits: bool,
}

/// The operand words of `args` read by `syntax` ([`scan`]).
fn operands<'a>(args: &'a [String], syntax: &Syntax) -> Option<Vec<&'a str>> {
    scan(args, syntax).map(|scanned| scanned.operands)
}

/// `args` read by a program's option table in one pass.
struct Scanned<'a> {
    /// The operand words, in order.
    operands: Vec<&'a str>,
    /// Each short option given before `--`, a value-taking one included; never a letter of a value.
    shorts: Vec<char>,
    /// Each long option's name given before `--`.
    longs: Vec<&'a str>,
}

/// `args` read by `syntax`, GNU style: options may follow operands, `--` ends the options, and a lone `-` is an
/// operand. A long option is known only written whole. A value an option takes is never read as an option or an
/// operand, and nothing after `--` as an option. `None` when a word is an option the table doesn't know, or a
/// value is missing.
fn scan<'a>(args: &'a [String], syntax: &Syntax) -> Option<Scanned<'a>> {
    let mut scanned = Scanned {
        operands: Vec::new(),
        shorts: Vec::new(),
        longs: Vec::new(),
    };
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if word == "--" {
            scanned.operands.extend(words.map(String::as_str));
            break;
        }
        if let Some(long) = word.strip_prefix("--") {
            let (name, joined) = long
                .split_once('=')
                .map_or((long, false), |(name, _)| (name, true));
            if syntax.long_values.contains(&name) {
                if !joined {
                    words.next()?;
                }
            } else if !syntax.long_flags.contains(&name) {
                return None;
            }
            scanned.longs.push(name);
        } else if let Some(cluster) = word.strip_prefix('-').filter(|cluster| !cluster.is_empty()) {
            for (at, letter) in cluster.char_indices() {
                if syntax.values.contains(letter) {
                    scanned.shorts.push(letter);
                    if at + letter.len_utf8() == cluster.len() {
                        words.next()?;
                    }
                    break;
                }
                if !(syntax.flags.contains(letter) || (syntax.digits && letter.is_ascii_digit())) {
                    return None;
                }
                scanned.shorts.push(letter);
            }
        } else {
            scanned.operands.push(word.as_str());
        }
    }
    Some(scanned)
}

const NO_FLAGS: &[&str] = &[];

const CAT: Syntax = Syntax {
    flags: "AbeEnstTuv",
    values: "",
    long_flags: &[
        "show-all",
        "number-nonblank",
        "show-ends",
        "number",
        "squeeze-blank",
        "show-tabs",
        "show-nonprinting",
        "help",
        "version",
    ],
    long_values: NO_FLAGS,
    digits: false,
};

const HEAD: Syntax = Syntax {
    flags: "qvz",
    values: "cn",
    long_flags: &[
        "quiet",
        "silent",
        "verbose",
        "zero-terminated",
        "help",
        "version",
    ],
    long_values: &["bytes", "lines"],
    digits: true,
};

const TAIL: Syntax = Syntax {
    flags: "qvz",
    values: "cns",
    long_flags: &[
        "quiet",
        "silent",
        "verbose",
        "zero-terminated",
        "retry",
        "help",
        "version",
    ],
    long_values: &[
        "bytes",
        "lines",
        "pid",
        "sleep-interval",
        "max-unchanged-stats",
    ],
    digits: true,
};

const WC: Syntax = Syntax {
    flags: "cmlLw",
    values: "",
    long_flags: &[
        "bytes",
        "chars",
        "lines",
        "max-line-length",
        "words",
        "help",
        "version",
    ],
    long_values: &["total"],
    digits: false,
};

const NL: Syntax = Syntax {
    flags: "p",
    values: "bdfhilnsvw",
    long_flags: &["no-renumber", "help", "version"],
    long_values: &[
        "body-numbering",
        "section-delimiter",
        "footer-numbering",
        "header-numbering",
        "line-increment",
        "join-blank-lines",
        "number-format",
        "number-separator",
        "starting-line-number",
        "number-width",
    ],
    digits: false,
};

const CUT: Syntax = Syntax {
    flags: "nsz",
    values: "bcdf",
    long_flags: &[
        "complement",
        "only-delimited",
        "zero-terminated",
        "help",
        "version",
    ],
    long_values: &[
        "bytes",
        "characters",
        "delimiter",
        "fields",
        "output-delimiter",
    ],
    digits: false,
};

const CMP: Syntax = Syntax {
    flags: "bls",
    values: "in",
    long_flags: &[
        "print-bytes",
        "verbose",
        "quiet",
        "silent",
        "help",
        "version",
    ],
    long_values: &["ignore-initial", "bytes"],
    digits: false,
};

/// `file` without `-p`/`--preserve-date`, which sets a file's access time back.
const FILE: Syntax = Syntax {
    flags: "bcdEhiklLNnrsSv0",
    values: "eFP",
    long_flags: &[
        "brief",
        "checking-printout",
        "debug",
        "extension",
        "apple",
        "keep-going",
        "list",
        "dereference",
        "no-dereference",
        "mime",
        "mime-type",
        "mime-encoding",
        "no-buffer",
        "no-pad",
        "print0",
        "raw",
        "special-files",
        "no-sandbox",
        "help",
        "version",
    ],
    long_values: &["exclude", "exclude-quiet", "separator", "parameter"],
    digits: false,
};

const REALPATH: Syntax = Syntax {
    flags: "eLmPqsz",
    values: "",
    long_flags: &[
        "canonicalize-existing",
        "canonicalize-missing",
        "logical",
        "physical",
        "quiet",
        "strip",
        "no-symlinks",
        "zero",
        "help",
        "version",
    ],
    long_values: NO_FLAGS,
    digits: false,
};

const STAT: Syntax = Syntax {
    flags: "Lft",
    values: "c",
    long_flags: &["dereference", "file-system", "terse", "help", "version"],
    long_values: &["format", "printf", "cached"],
    digits: false,
};

/// `diff` without `-l`/`--paginate`, which runs `pr`, and `-X`/`--exclude-from`, which reads a file of
/// patterns; recursion and `--from-file`/`--to-file` are refused before this.
const DIFF: Syntax = Syntax {
    flags: "qscuenytTawbEZBiNPpd",
    values: "CUDFIxSW",
    long_flags: &[
        "brief",
        "report-identical-files",
        "normal",
        "ed",
        "rcs",
        "side-by-side",
        "left-column",
        "suppress-common-lines",
        "show-c-function",
        "expand-tabs",
        "initial-tab",
        "suppress-blank-empty",
        "text",
        "ignore-all-space",
        "ignore-space-change",
        "ignore-tab-expansion",
        "ignore-trailing-space",
        "ignore-blank-lines",
        "ignore-case",
        "ignore-file-name-case",
        "no-ignore-file-name-case",
        "new-file",
        "unidirectional-new-file",
        "minimal",
        "speed-large-files",
        "strip-trailing-cr",
        "no-dereference",
        "context",
        "unified",
        "color",
        "help",
        "version",
    ],
    long_values: &[
        "ifdef",
        "show-function-line",
        "ignore-matching-lines",
        "exclude",
        "starting-file",
        "width",
        "label",
        "line-format",
        "old-line-format",
        "new-line-format",
        "unchanged-line-format",
        "old-group-format",
        "new-group-format",
        "unchanged-group-format",
        "changed-group-format",
        "horizon-lines",
        "tabsize",
        "palette",
    ],
    digits: false,
};

const LS: Syntax = Syntax {
    flags: "aAbBcCdDfFgGhHiklLmnNopqQrRsStuUvxXZ1",
    values: "ITw",
    long_flags: &[
        "all",
        "almost-all",
        "author",
        "escape",
        "ignore-backups",
        "directory",
        "dired",
        "classify",
        "file-type",
        "full-time",
        "group-directories-first",
        "no-group",
        "human-readable",
        "si",
        "dereference-command-line",
        "dereference-command-line-symlink-to-dir",
        "dereference",
        "inode",
        "kibibytes",
        "literal",
        "numeric-uid-gid",
        "hide-control-chars",
        "show-control-chars",
        "quote-name",
        "reverse",
        "recursive",
        "size",
        "context",
        "zero",
        "color",
        "hyperlink",
        "help",
        "version",
    ],
    long_values: &[
        "block-size",
        "format",
        "hide",
        "ignore",
        "indicator-style",
        "quoting-style",
        "sort",
        "tabsize",
        "time",
        "time-style",
        "width",
    ],
    digits: false,
};

/// `du` without `-L` and `-X`, refused before this.
const DU: Syntax = Syntax {
    flags: "0abcDHhklmPSsx",
    values: "Bdt",
    long_flags: &[
        "null",
        "all",
        "apparent-size",
        "bytes",
        "total",
        "dereference-args",
        "human-readable",
        "inodes",
        "count-links",
        "no-dereference",
        "separate-dirs",
        "si",
        "summarize",
        "one-file-system",
        "time",
        "help",
        "version",
    ],
    long_values: &[
        "block-size",
        "max-depth",
        "threshold",
        "time-style",
        "exclude",
    ],
    digits: false,
};

/// `grep` without `-f` and `-R`, refused before this.
const GREP: Syntax = Syntax {
    flags: "EFGPiyvwxcLloqsbHhnTZzarIUV",
    values: "emABCdD",
    long_flags: &[
        "extended-regexp",
        "fixed-strings",
        "basic-regexp",
        "perl-regexp",
        "ignore-case",
        "no-ignore-case",
        "invert-match",
        "word-regexp",
        "line-regexp",
        "count",
        "files-with-matches",
        "files-without-match",
        "only-matching",
        "quiet",
        "silent",
        "no-messages",
        "byte-offset",
        "with-filename",
        "no-filename",
        "line-number",
        "initial-tab",
        "null",
        "null-data",
        "text",
        "recursive",
        "binary",
        "line-buffered",
        "no-group-separator",
        "color",
        "colour",
        "help",
        "version",
    ],
    long_values: &[
        "regexp",
        "max-count",
        "label",
        "after-context",
        "before-context",
        "context",
        "devices",
        "directories",
        "binary-files",
        "include",
        "exclude",
        "exclude-dir",
        "group-separator",
    ],
    digits: true,
};

/// `rg` without `-f`, `-L`, `-z`, `--pre` and the like, refused before this.
const RG: Syntax = Syntax {
    flags: "abcFHhiIlnNopPqsSuUvVwx0",
    values: "ABCdeEgjmMrtT",
    long_flags: &[
        "hidden",
        "no-hidden",
        "no-ignore",
        "no-ignore-vcs",
        "no-ignore-parent",
        "no-ignore-dot",
        "no-ignore-global",
        "no-ignore-exclude",
        "no-ignore-files",
        "no-require-git",
        "ignore-case",
        "case-sensitive",
        "smart-case",
        "word-regexp",
        "line-regexp",
        "invert-match",
        "count",
        "count-matches",
        "files-with-matches",
        "files-without-match",
        "line-number",
        "no-line-number",
        "with-filename",
        "no-filename",
        "only-matching",
        "quiet",
        "fixed-strings",
        "pcre2",
        "multiline",
        "multiline-dotall",
        "heading",
        "no-heading",
        "vimgrep",
        "json",
        "column",
        "no-column",
        "byte-offset",
        "null",
        "null-data",
        "text",
        "binary",
        "trim",
        "stats",
        "crlf",
        "no-messages",
        "no-config",
        "files",
        "type-list",
        "unrestricted",
        "passthru",
        "one-file-system",
        "sort-files",
        "help",
        "version",
    ],
    long_values: &[
        "regexp",
        "glob",
        "iglob",
        "type",
        "type-not",
        "type-add",
        "type-clear",
        "after-context",
        "before-context",
        "context",
        "max-count",
        "max-columns",
        "max-depth",
        "max-filesize",
        "threads",
        "encoding",
        "replace",
        "sort",
        "sortr",
        "color",
        "colors",
        "path-separator",
        "context-separator",
        "field-match-separator",
        "field-context-separator",
        "engine",
        "dfa-size-limit",
        "regex-size-limit",
    ],
    digits: false,
};

/// Only explicit paths need a path check; a bare name asks for a PATH lookup.
fn lookup_paths<'a>(operands: impl IntoIterator<Item = &'a String>) -> Option<Vec<String>> {
    let mut paths = Vec::new();
    let mut has_operand = false;
    for operand in operands {
        if operand.is_empty() {
            return None;
        }
        has_operand = true;
        if operand.contains('/') || operand == "." || operand == ".." {
            paths.push(operand.clone());
        }
    }
    has_operand.then_some(paths)
}

/// The builtin stops parsing options at its first operand. A later `-v` in `command rm -v file`
/// belongs to the program being run, not to `command`.
fn command_lookup_reads(args: &[String]) -> Option<Vec<String>> {
    let mut has_v = false;
    let mut has_big_v = false;
    let mut idx = 0;
    while let Some(arg) = args.get(idx) {
        if arg == "--" {
            idx += 1;
            break;
        }
        if !arg.starts_with('-') || arg == "-" {
            break;
        }
        if arg.starts_with("--") {
            return None;
        }
        for letter in arg[1..].chars() {
            match letter {
                'p' => {}
                'v' => has_v = true,
                'V' => has_big_v = true,
                _ => return None,
            }
        }
        idx += 1;
    }
    if has_v == has_big_v {
        return None;
    }
    lookup_paths(&args[idx..])
}

/// `which` may take options after names, but none of the allowed options takes a value.
fn which_reads(args: &[String]) -> Option<Vec<String>> {
    let mut operands = Vec::new();
    let mut words = args.iter();
    while let Some(arg) = words.next() {
        if arg == "--" {
            operands.extend(words);
            break;
        }
        if !arg.starts_with('-') || arg == "-" {
            operands.push(arg);
        } else if arg != "--all" && !arg[1..].chars().all(|c| matches!(c, 'a' | 's')) {
            return None;
        }
    }
    lookup_paths(operands)
}

/// The paths one audited read (`name` is its program's base name) reads, as written; `None` when its options
/// don't parse by its table.
pub(super) fn reads_of(name: &str, args: &[String]) -> Option<Vec<String>> {
    let owned = |words: Vec<&str>| words.into_iter().map(str::to_owned).collect::<Vec<_>>();
    // Operands other than `-`, which reads standard input.
    let files = |syntax: &Syntax| -> Option<Vec<String>> {
        Some(owned(
            operands(args, syntax)?
                .into_iter()
                .filter(|operand| *operand != "-")
                .collect(),
        ))
    };
    // Operands, else the folder the command runs in.
    let or_here = |paths: Vec<String>| {
        if paths.is_empty() {
            vec![".".to_string()]
        } else {
            paths
        }
    };
    match name {
        "basename" | "dirname" | "echo" | "true" | "false" | "printf" | "pwd" | "hostname"
        | "uname" | "whoami" | "id" | "date" | "arch" | "nproc" => Some(Vec::new()),
        "command" => command_lookup_reads(args),
        "which" => which_reads(args),
        "cat" => files(&CAT),
        "head" => files(&HEAD),
        "tail" => {
            let operands = operands(args, &TAIL)?;
            // `tail +5 file`: whether `+5` is an offset or a file depends on the system.
            if operands.iter().any(|operand| operand.starts_with('+')) {
                return None;
            }
            files(&TAIL)
        }
        "wc" => files(&WC),
        "nl" => files(&NL),
        "cut" => files(&CUT),
        // `cmp FILE1 [FILE2 [SKIP1 [SKIP2]]]`: only the first two operands are files.
        "cmp" => Some(owned(
            operands(args, &CMP)?
                .into_iter()
                .take(2)
                .filter(|operand| *operand != "-")
                .collect(),
        )),
        "file" => files(&FILE),
        "realpath" => Some(owned(operands(args, &REALPATH)?)),
        "stat" => files(&STAT),
        "diff" => files(&DIFF),
        "ls" => Some(or_here(owned(operands(args, &LS)?))),
        "du" => Some(or_here(owned(operands(args, &DU)?))),
        // The first operand is the pattern unless an option gave one (`-e`, `--regexp`) or `rg` takes none
        // (`--files`, `--type-list`), as the options before `--` say: `grep -r -- -e` searches for `-e`.
        "grep" | "rg" => {
            let scanned = scan(args, if name == "grep" { &GREP } else { &RG })?;
            let explicit = scanned.shorts.contains(&'e')
                || scanned.longs.iter().any(|long| {
                    *long == "regexp" || (name == "rg" && matches!(*long, "files" | "type-list"))
                });
            let paths = if explicit {
                &scanned.operands[..]
            } else {
                scanned.operands.get(1..).unwrap_or(&[])
            };
            Some(or_here(owned(
                paths.iter().copied().filter(|path| *path != "-").collect(),
            )))
        }
        "git" => git_reads(args),
        _ => None,
    }
}
