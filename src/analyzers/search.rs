//! `find`, which walks folders and tests what it finds. A primary that runs a program, deletes,
//! writes a file or follows links out of the walked folders is refused.

use super::path::{here, resolve, under};
use super::verdict::{Analysis, Outcome, Refusal};

const FOLLOWS_LINKS: &str = "follows links out of the folders it walks";
const RUNS_A_PROGRAM: &str = "runs another program";

/// Adds a read of `path` and everything under it.
fn walks(analysis: &mut Analysis, path: String) {
    analysis.read(under(&path));
    analysis.read(path);
}

/// `find`'s primaries that take no argument.
const FIND_TESTS: &[&str] = &[
    "-print",
    "-print0",
    "-prune",
    "-not",
    "!",
    "-a",
    "-and",
    "-o",
    "-or",
    "(",
    ")",
    ",",
    "-empty",
    "-readable",
    "-writable",
    "-executable",
    "-depth",
    "-d",
    "-xdev",
    "-mount",
    "-ls",
    "-true",
    "-false",
    "-nouser",
    "-nogroup",
    "-quit",
    "-noleaf",
    "-daystart",
    "-ignore_readdir_race",
    "-noignore_readdir_race",
];

/// `find`'s primaries that take one argument which names no file.
const FIND_VALUES: &[&str] = &[
    "-name",
    "-iname",
    "-path",
    "-ipath",
    "-wholename",
    "-iwholename",
    "-type",
    "-xtype",
    "-maxdepth",
    "-mindepth",
    "-size",
    "-mtime",
    "-mmin",
    "-atime",
    "-amin",
    "-ctime",
    "-cmin",
    "-regex",
    "-iregex",
    "-regextype",
    "-perm",
    "-user",
    "-group",
    "-uid",
    "-gid",
    "-links",
    "-inum",
    "-lname",
    "-ilname",
    "-printf",
    "-fstype",
    "-used",
];

/// `find`'s primaries that take a file whose times or identity they read.
const FIND_FILES: &[&str] = &["-newer", "-anewer", "-cnewer", "-samefile"];

/// `find`'s primaries that are refused, each with its reason.
const FIND_REFUSED: &[(&str, &str)] = &[
    ("-exec", RUNS_A_PROGRAM),
    ("-execdir", RUNS_A_PROGRAM),
    ("-ok", RUNS_A_PROGRAM),
    ("-okdir", RUNS_A_PROGRAM),
    ("-delete", "deletes what it finds"),
    ("-fprint", "writes a file"),
    ("-fprint0", "writes a file"),
    ("-fprintf", "writes a file"),
    ("-fls", "writes a file"),
    ("-follow", FOLLOWS_LINKS),
    ("-L", FOLLOWS_LINKS),
    ("-files0-from", "reads the folders it walks from a file"),
];

/// `find`: reads each starting folder and all it holds, or the folder it runs in when there is
/// none, and each file a time or identity test names. Its leading options (`-H`, `-P`) come
/// before the folders; the expression starts at the first word that begins with `-`, `!` or `(`.
/// A primary that runs a program, deletes, writes a file or follows links is refused, and so is
/// one the analyzer doesn't know.
pub fn find(args: &[String], cwd: &str) -> Outcome {
    let mut words = args.iter().peekable();
    while let Some(option) = words.next_if(|w| w.starts_with('-') && !is_primary(w)) {
        match option.as_str() {
            "-H" | "-P" => {}
            "--" => break,
            _ => return Err(refuse_primary(option)),
        }
    }
    let mut analysis = Analysis::none();
    let mut started = false;
    while let Some(start) = words.next_if(|w| !w.starts_with('-') && *w != "!" && *w != "(") {
        started = true;
        walks(&mut analysis, resolve(cwd, start)?);
    }
    if !started {
        walks(&mut analysis, here(cwd)?);
    }
    while let Some(word) = words.next() {
        let primary = word.as_str();
        if FIND_TESTS.contains(&primary) {
            continue;
        }
        if FIND_VALUES.contains(&primary) || FIND_FILES.contains(&primary) {
            let value = words
                .next()
                .ok_or_else(|| Refusal::new(format!("`find {primary}` needs a value")))?;
            if FIND_FILES.contains(&primary) {
                analysis.read(resolve(cwd, value)?);
            }
            continue;
        }
        return Err(refuse_primary(word));
    }
    Ok(analysis)
}

fn is_primary(word: &str) -> bool {
    FIND_TESTS.contains(&word)
        || FIND_VALUES.contains(&word)
        || FIND_FILES.contains(&word)
        || FIND_REFUSED.iter().any(|(name, _)| *name == word)
}

fn refuse_primary(word: &str) -> Refusal {
    match FIND_REFUSED.iter().find(|(name, _)| *name == word) {
        Some((name, why)) => Refusal::new(format!("`find {name}` {why}")),
        None => Refusal::new(format!("`find {word}` is one the analyzer doesn't know")),
    }
}
