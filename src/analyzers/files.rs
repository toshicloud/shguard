//! File utilities: `sort` and `uniq`, which read their operands and may write a file, and `touch`,
//! `mkdir`, and `tee`, which write theirs, plus the grammar of `cd`, whose target a command line
//! follows ([`super::line`]). An operand `-` is standard input, not a path, except to `tee`, which
//! opens a file named `-`.

use super::opts::{Grammar, Parsed, flag, optional, parse, value};
use super::path::{resolve, under};
use super::verdict::{Analysis, Outcome, Refusal};

const OPERANDS_FROM_A_FILE: &str = "reads the names it works on from a file";
const RUNS_A_PROGRAM: &str = "runs another program";

/// Adds a read of each operand.
fn reads(analysis: &mut Analysis, cwd: &str, operands: &[String]) -> Result<(), Refusal> {
    for operand in operands.iter().filter(|o| *o != "-") {
        analysis.read(resolve(cwd, operand)?);
    }
    Ok(())
}

/// Adds a read of each value of the option keyed `key`.
fn read_values(
    analysis: &mut Analysis,
    cwd: &str,
    parsed: &Parsed,
    key: &str,
) -> Result<(), Refusal> {
    for path in parsed.values(key) {
        analysis.read(resolve(cwd, path)?);
    }
    Ok(())
}

const SORT: Grammar = Grammar {
    opts: &[
        flag(&["-b", "--ignore-leading-blanks"], "x"),
        flag(&["-d", "--dictionary-order"], "x"),
        flag(&["-f", "--ignore-case"], "x"),
        flag(&["-g", "--general-numeric-sort"], "x"),
        flag(&["-h", "--human-numeric-sort"], "x"),
        flag(&["-i", "--ignore-nonprinting"], "x"),
        flag(&["-M", "--month-sort"], "x"),
        flag(&["-n", "--numeric-sort"], "x"),
        flag(&["-R", "--random-sort"], "x"),
        flag(&["-r", "--reverse"], "x"),
        flag(&["-V", "--version-sort"], "x"),
        flag(&["-c", "-C", "--check"], "x"),
        flag(&["-m", "--merge"], "x"),
        flag(&["-s", "--stable"], "x"),
        flag(&["-u", "--unique"], "x"),
        flag(&["-z", "--zero-terminated"], "x"),
        value(&["-k", "--key"], "x"),
        value(&["-t", "--field-separator"], "x"),
        value(&["-S", "--buffer-size"], "x"),
        value(&["--parallel"], "x"),
        value(&["--sort"], "x"),
        value(&["-o", "--output"], "output"),
        value(&["-T", "--temporary-directory"], "temp"),
        value(&["--random-source"], "random"),
    ],
    permute: false,
    numeric: None,
    refused: &[
        ("--files0-from", OPERANDS_FROM_A_FILE),
        ("--compress-program", RUNS_A_PROGRAM),
    ],
};

/// `sort`: reads its operands and `--random-source`; `-o` writes its file and `-T` its folder's
/// temporary files.
pub fn sort(args: &[String], cwd: &str) -> Outcome {
    let parsed = parse(args, &SORT)?;
    let mut analysis = Analysis::none();
    reads(&mut analysis, cwd, &parsed.operands)?;
    read_values(&mut analysis, cwd, &parsed, "random")?;
    for path in parsed.values("output") {
        analysis.write(resolve(cwd, path)?);
    }
    for folder in parsed.values("temp") {
        analysis.write(under(&resolve(cwd, folder)?));
    }
    Ok(analysis)
}

const UNIQ: Grammar = Grammar {
    opts: &[
        flag(&["-c", "--count"], "x"),
        flag(&["-d", "--repeated"], "x"),
        flag(&["-D"], "x"),
        optional(&["--all-repeated", "--group"], "x"),
        value(&["-f", "--skip-fields"], "x"),
        flag(&["-i", "--ignore-case"], "x"),
        value(&["-s", "--skip-chars"], "x"),
        flag(&["-u", "--unique"], "x"),
        value(&["-w", "--check-chars"], "x"),
        flag(&["-z", "--zero-terminated"], "x"),
    ],
    permute: false,
    numeric: None,
    refused: &[],
};

/// `uniq`: reads its first operand and writes its second.
pub fn uniq(args: &[String], cwd: &str) -> Outcome {
    let parsed = parse(args, &UNIQ)?;
    let mut analysis = Analysis::none();
    match parsed.operands.as_slice() {
        [] => {}
        [input] => reads(&mut analysis, cwd, std::slice::from_ref(input))?,
        [input, output] => {
            reads(&mut analysis, cwd, std::slice::from_ref(input))?;
            if output != "-" {
                analysis.write(resolve(cwd, output)?);
            }
        }
        _ => return Err(Refusal::new("`uniq` takes at most an input and an output")),
    }
    Ok(analysis)
}

const TOUCH: Grammar = Grammar {
    opts: &[
        flag(&["-a"], "x"),
        flag(&["-c", "--no-create"], "x"),
        flag(&["-m"], "x"),
        flag(&["-h", "--no-dereference"], "x"),
        flag(&["-f"], "x"),
        value(&["-d", "--date"], "x"),
        value(&["-t"], "x"),
        value(&["--time"], "x"),
        value(&["-r", "--reference"], "reference"),
    ],
    permute: false,
    numeric: None,
    refused: &[],
};

/// `touch`: writes its operands and reads `-r`'s file.
pub fn touch(args: &[String], cwd: &str) -> Outcome {
    let parsed = parse(args, &TOUCH)?;
    if parsed.operands.is_empty() {
        return Err(Refusal::new("`touch` with no file"));
    }
    let mut analysis = Analysis::none();
    read_values(&mut analysis, cwd, &parsed, "reference")?;
    for operand in &parsed.operands {
        analysis.write(resolve(cwd, operand)?);
    }
    Ok(analysis)
}

const MKDIR: Grammar = Grammar {
    opts: &[
        flag(&["-p", "--parents"], "parents"),
        flag(&["-v", "--verbose"], "x"),
        value(&["-m", "--mode"], "x"),
    ],
    permute: false,
    numeric: None,
    refused: &[],
};

/// `mkdir`: writes its operands; with `-p` also each folder the operand names on its way.
pub fn mkdir(args: &[String], cwd: &str) -> Outcome {
    let parsed = parse(args, &MKDIR)?;
    if parsed.operands.is_empty() {
        return Err(Refusal::new("`mkdir` with no folder"));
    }
    let mut analysis = Analysis::none();
    for operand in &parsed.operands {
        let path = resolve(cwd, operand)?;
        if parsed.has("parents") {
            let steps: Vec<&str> = operand
                .split('/')
                .filter(|s| !s.is_empty() && *s != ".")
                .collect();
            for n in 1..steps.len() {
                let prefix = steps[..n].join("/");
                let prefix = if operand.starts_with('/') {
                    format!("/{prefix}")
                } else {
                    prefix
                };
                analysis.write(resolve(cwd, &prefix)?);
            }
        }
        analysis.write(path);
    }
    Ok(analysis)
}

const TEE: Grammar = Grammar {
    opts: &[
        flag(&["-a", "--append"], "x"),
        flag(&["-i", "--ignore-interrupts"], "x"),
        flag(&["-p"], "x"),
        optional(&["--output-error"], "x"),
    ],
    permute: false,
    numeric: None,
    refused: &[],
};

/// `tee`: writes its operands. An operand `-` is a file named `-` to POSIX, GNU and BSD `tee`
/// alike, not standard output, so it is a write too.
pub fn tee(args: &[String], cwd: &str) -> Outcome {
    let parsed = parse(args, &TEE)?;
    let mut analysis = Analysis::none();
    for operand in &parsed.operands {
        analysis.write(resolve(cwd, operand)?);
    }
    Ok(analysis)
}

const CD: Grammar = Grammar {
    opts: &[flag(&["-L"], "x"), flag(&["-P"], "x")],
    permute: false,
    numeric: None,
    refused: &[
        ("-e", "changes what `cd` reports, not where it goes"),
        ("-@", "enters a file's extended attributes"),
    ],
};

/// The folder `cd` moves to: its one operand, resolved. Refused with no operand, whose target is
/// `$HOME`, and for `cd -`, whose target is `$OLDPWD`.
pub fn cd_target(args: &[String], cwd: &str) -> Result<String, Refusal> {
    let parsed = parse(args, &CD)?;
    match parsed.operands.as_slice() {
        [] => Err(Refusal::new(
            "`cd` with no folder goes to `$HOME`, not a path",
        )),
        [dash] if dash == "-" => Err(Refusal::new("`cd -` goes to `$OLDPWD`, not a path")),
        [target] => resolve(cwd, target),
        _ => Err(Refusal::new("`cd` takes one folder")),
    }
}
