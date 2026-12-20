//! `git`: distinguish repository reads, local mutations and operations that may reach a remote.
//! Local mutations can write and run programs, but don't imply network access just because a hook
//! could use it. We classify the invocation, not repository settings such as lazy fetching.
//! Unknown subcommands and aliases keep the network effect. The repository can sit above the
//! working folder, so the analyzer leaves its scope unknown.
//!
//! Before the subcommand, options are classified against [`crate::git_flags`]. `-C`, `--git-dir`
//! and `--work-tree` choose the repository git opens, which the scope leaves unknown anyway, so
//! they take their value and the subcommand still decides the verdict. An option that sets a
//! configuration value is refused, since a value can make even a read run a program (a pager, an
//! fsmonitor), and so is one that runs a pager or a help browser, loads attributes from an
//! arbitrary tree (`--attr-source`), or one the analyzer doesn't allow or that misses its value.
//! In a read subcommand, an option that writes a file, recurses into submodules, verifies
//! signatures, or runs a program/filter is refused, by its whole name or any unambiguous prefix
//! git accepts as an abbreviation of it. Callers running plain read-only `git` commands directly
//! should apply hardened `GIT_CONFIG_*` defaults (such as disabling hooks and fsmonitor) so reads
//! stay [`Effect::Read`] without executing repository-configured programs.
//!
//! `git ls-remote` writes nothing but reaches a remote and can run a program (a transport helper,
//! a configured upload-pack), so it reads, runs and reaches the network, and its options are read
//! as a read subcommand's, with its short `-u` (`--upload-pack`) and `-h` refused too.

use crate::git_flags;

use super::verdict::{Analysis, Effect, Outcome, Refusal};

/// The subcommands that only read.
const READS: &[&str] = &[
    "ls-files",
    "status",
    "diff",
    "log",
    "show",
    "grep",
    "blame",
    "rev-parse",
    "ls-tree",
    "merge-base",
    "cat-file",
    "describe",
];

/// The forms of `git stash` that only read.
const STASH_READS: &[&str] = &["list", "show"];

/// Built-ins that operate on local state without requesting a transport. Remote-tracking refs and
/// checked-out submodules are local, too. Never infer locality for an unknown name or alias.
const LOCAL_MUTATING: &[&str] = &[
    "add",
    "commit",
    "checkout",
    "switch",
    "branch",
    "reset",
    "restore",
    "rm",
    "mv",
    "stash",
    "rebase",
    "merge",
    "cherry-pick",
    "revert",
    "tag",
    "worktree",
    "init",
    "clean",
    "apply",
    "am",
    "bisect",
    "notes",
    "reflog",
    "gc",
    "prune",
    "repack",
    "config",
    "update-index",
    "read-tree",
    "write-tree",
    "commit-tree",
    "update-ref",
    "symbolic-ref",
    "pack-refs",
    "sparse-checkout",
    "format-patch",
    "cherry",
];

/// Options of a read subcommand that are refused, each with its reason. A long one is matched by
/// any abbreviation git accepts.
const READ_REFUSED: &[(&str, &str)] = &[
    ("--output", "writes a file"),
    ("--ext-diff", "runs an external diff program"),
    ("--open-files-in-pager", "runs a pager"),
    ("--help", "runs a help program"),
    ("--textconv", "runs a textconv filter"),
    ("--filters", "runs clean/smudge filters"),
    ("--exec", "runs a program"),
    ("--upload-pack", "runs a program"),
    ("--receive-pack", "runs a program"),
];

/// Returns the refusal reason for a top-level `git` option from [`git_flags`] that the analyzer
/// explicitly rejects.
fn global_refused_reason(name: &str) -> Option<&'static str> {
    match name {
        "-c" | "--config-env" => Some("sets a configuration value"),
        "--exec-path" => Some("changes where git finds its programs"),
        "--attr-source" => Some("loads attributes from an arbitrary tree"),
        "--namespace" => Some("chooses the refs it reads"),
        "--bare" => Some("chooses the repository"),
        "-p" | "--paginate" => Some("runs a pager"),
        "-h" | "--help" => Some("runs a help program"),
        "--html-path" => Some("prints an install path, which the analyzer doesn't follow"),
        _ => None,
    }
}

/// Whether `name` is a [`git_flags::VALUED`] option that only selects the repository git opens.
fn is_global_repository_opt(name: &str) -> bool {
    git_flags::VALUED.contains(&name) && matches!(name, "-C" | "--git-dir" | "--work-tree")
}

/// Whether `word` is a [`git_flags::FLAGS`] entry that changes nothing git reads or executes.
fn is_safe_global_flag(word: &str) -> bool {
    git_flags::FLAGS.contains(&word)
        && matches!(
            word,
            "-P" | "--no-pager"
                | "--no-replace-objects"
                | "--no-lazy-fetch"
                | "--no-optional-locks"
                | "--no-advice"
                | "--literal-pathspecs"
                | "--glob-pathspecs"
                | "--noglob-pathspecs"
                | "--icase-pathspecs"
                | "--version"
        )
}

/// The verdict for a read: the repository's files, which the text doesn't place.
fn read() -> Analysis {
    let mut analysis = Analysis::none();
    analysis.effect(Effect::Read).unknown();
    analysis
}

/// A local mutation can still run hooks, filters or merge drivers.
fn local_mutating() -> Analysis {
    let mut analysis = Analysis::none();
    analysis
        .effect(Effect::Read)
        .effect(Effect::Write)
        .effect(Effect::Exec)
        .unknown();
    analysis
}

/// Remote operations and unknown commands (including aliases) may also use the network.
fn mutating() -> Analysis {
    let mut analysis = local_mutating();
    analysis.effect(Effect::Network);
    analysis
}

/// These forms explicitly delegate to another command whose effects we don't know.
fn runs_command(subcommand: &str, rest: &[&String]) -> bool {
    match subcommand {
        "bisect" => rest.first().is_some_and(|word| word.as_str() == "run"),
        "rebase" => rest.iter().any(|word| {
            if let Some(long) = word.strip_prefix("--") {
                let name = long.split_once('=').map_or(long, |(name, _)| name);
                !name.is_empty() && "exec".starts_with(name)
            } else {
                word.starts_with('-') && word.contains('x')
            }
        }),
        _ => false,
    }
}

/// The verdict for `git ls-remote`: it lists a remote's refs, so it runs a transport and reaches
/// the network, and writes nothing.
fn ls_remote() -> Analysis {
    let mut analysis = Analysis::none();
    analysis
        .effect(Effect::Read)
        .effect(Effect::Exec)
        .effect(Effect::Network)
        .unknown();
    analysis
}

/// `git`, from the words after its name.
pub fn git(args: &[String], _cwd: &str) -> Outcome {
    let mut words = args.iter();
    let subcommand = loop {
        let Some(word) = words.next() else {
            return Ok(Analysis::none());
        };
        if !word.starts_with('-') {
            break word.as_str();
        }
        let name = word.split_once('=').map_or(word.as_str(), |(name, _)| name);
        if let Some(why) = global_refused_reason(name) {
            return Err(Refusal::new(format!("`git {name}` {why}")));
        }
        if is_global_repository_opt(name) {
            let joined = name.starts_with("--") && word.len() > name.len();
            if word.len() > name.len() && !joined {
                return Err(Refusal::new(format!(
                    "`git {word}` before the subcommand is an option the analyzer doesn't know"
                )));
            }
            if !joined {
                words
                    .next()
                    .ok_or_else(|| Refusal::new(format!("`git {name}` needs a folder")))?;
            }
            continue;
        }
        if word.starts_with("-C") && !word.starts_with("--") {
            continue;
        }
        if !is_safe_global_flag(word) {
            return Err(Refusal::new(format!(
                "`git {word}` before the subcommand is an option the analyzer doesn't know"
            )));
        }
    };
    let rest: Vec<&String> = words.collect();
    if subcommand == "ls-remote" {
        // `--` can be the value of `--server-option`/`-o`/`--sort`, so it does not end the
        // options here.
        for word in &rest {
            refused_in_read(subcommand, word)?;
        }
        return Ok(ls_remote());
    }
    let reads = READS.contains(&subcommand)
        || (subcommand == "stash"
            && rest
                .first()
                .is_some_and(|form| STASH_READS.contains(&form.as_str())));
    if !reads {
        if LOCAL_MUTATING.contains(&subcommand) && !runs_command(subcommand, &rest) {
            return Ok(local_mutating());
        }
        return Ok(mutating());
    }
    if subcommand == "cat-file" {
        // `--` can be the value of `--path`, so it does not end the options here.
        for word in &rest {
            refused_in_read(subcommand, word)?;
        }
    } else {
        // Always check every word before a genuine `--` separator; never skip checking a token
        // after an optional-value flag such as `--pretty`. Only suppress `--` termination when the
        // preceding token may consume `--` as its argument.
        let mut prev_may_take_value = false;
        for word in &rest {
            if word.as_str() == "--" && !prev_may_take_value {
                break;
            }
            refused_in_read(subcommand, word)?;
            prev_may_take_value = may_take_separate_value(word);
        }
    }
    Ok(read())
}

/// Options on read subcommands that may consume the following argv token as their value, so an
/// immediately following `--` is NOT treated as an end-of-options separator. Never used to skip
/// option checks on the following token.
fn may_take_separate_value(word: &str) -> bool {
    matches!(
        word,
        "-e" | "-f"
            | "-S"
            | "-G"
            | "-L"
            | "-o"
            | "-O"
            | "--format"
            | "--pretty"
            | "--grep"
            | "--author"
            | "--committer"
            | "--since"
            | "--after"
            | "--until"
            | "--before"
            | "--match"
            | "--exclude"
            | "--file"
            | "--contents"
            | "--orderfile"
            | "--path"
            | "--sort"
    )
}

/// Refuses `word` when it is one of [`READ_REFUSED`], whole or abbreviated, or `git grep`'s `-O`.
fn refused_in_read(subcommand: &str, word: &str) -> Result<(), Refusal> {
    if let Some(long) = word.strip_prefix("--") {
        let (name, value) = match long.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (long, None),
        };
        if name.is_empty() {
            return Ok(());
        }
        let written = format!("--{name}");
        // `--dirty` on `describe` refreshes (and can rewrite) the index, whole or abbreviated.
        if subcommand == "describe"
            && written.starts_with("--di")
            && "--dirty".starts_with(&written)
        {
            return Err(Refusal::new(format!(
                "`git {subcommand} {written}` (--dirty) refreshes the index"
            )));
        }
        // `--show-signature` invokes `gpg.program`; require `--show-si` prefix so `--short`,
        // `--show-stash`, and `--show-name` stay allowed.
        if written.starts_with("--show-si") && "--show-signature".starts_with(&written) {
            return Err(Refusal::new(format!(
                "`git {subcommand} {written}` (--show-signature) runs gpg.program"
            )));
        }
        // `--recurse-submodules` enters submodule repositories and loads their local config;
        // require `--rec` prefix so `--relative`, `--renames`, and `--reverse` stay allowed.
        if written.starts_with("--rec") && "--recurse-submodules".starts_with(&written) {
            return Err(Refusal::new(format!(
                "`git {subcommand} {written}` (--recurse-submodules) recurses into submodules"
            )));
        }
        // `--submodule` (except `=short`) inspects submodule repositories; require `--sub` prefix
        // so `--stat`, `--summary`, and `--short` stay allowed.
        if written.starts_with("--sub")
            && "--submodule".starts_with(&written)
            && value != Some("short")
        {
            return Err(Refusal::new(format!(
                "`git {subcommand} {written}` (--submodule) inspects submodule repositories"
            )));
        }
        if let Some((full, why)) = READ_REFUSED.iter().find(|(full, _)| {
            // `--text` is a safe read flag only on subcommands that have one; elsewhere git parses
            // it as an abbreviation of `--textconv`, which runs a filter.
            full.starts_with(&written)
                && !(*full == "--textconv"
                    && written == "--text"
                    && matches!(subcommand, "diff" | "log" | "show" | "grep"))
        }) {
            return Err(Refusal::new(format!(
                "`git {subcommand} {written}` ({full}) {why}"
            )));
        }
        return Ok(());
    }
    if subcommand == "grep" && word.starts_with('-') && word.contains('O') {
        return Err(Refusal::new("`git grep -O` runs a pager"));
    }
    // `-u` is `ls-remote`'s `--upload-pack`, alone or bundled with other short options, and `-h`
    // its help.
    if subcommand == "ls-remote" && word.starts_with('-') && word.contains(['u', 'h']) {
        return Err(Refusal::new(format!(
            "`git ls-remote {word}` runs a program or its help"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Outcome {
        let args: Vec<String> = text.split_whitespace().map(str::to_string).collect();
        git(&args, "")
    }

    #[test]
    fn a_read_subcommand_reads_with_its_scope_unknown() {
        for text in [
            "status",
            "status --porcelain",
            "-C sub log --oneline -5",
            "--no-pager diff --stat",
            "diff --output-indicator-new=+",
            "show HEAD:a.txt",
            "grep -n foo",
            "grep -e FOO -- --output",
            "stash list",
            "stash show -p",
            "ls-files",
            "rev-parse HEAD",
            "blame a.rs",
            "ls-tree -r --name-only HEAD",
            "merge-base main HEAD",
            "cat-file -t HEAD",
            "cat-file -p HEAD:a",
            "describe --tags",
            "describe --debug",
            "diff --text",
            "log --text",
            "show --text",
            "grep --text",
            "status --short",
            "status --show-stash",
            "diff --relative",
            "diff --summary",
            "diff --submodule=short",
            "log --reverse",
        ] {
            assert_eq!(run(text), Ok(read()), "{text}");
        }
    }

    #[test]
    fn a_repository_option_takes_its_value_and_the_subcommand_still_decides() {
        for text in [
            "--git-dir=/w/.git status",
            "--git-dir /w/.git status",
            "--work-tree=/w diff --stat",
            "--work-tree /w log",
            "-C /w --git-dir /w/.git --work-tree=/w --no-pager show HEAD",
            "-C/w status",
        ] {
            assert_eq!(run(text), Ok(read()), "{text}");
        }
        assert_eq!(
            run("--git-dir=/w/.git push --force origin main"),
            Ok(mutating())
        );
        for text in [
            "--work-tree /w commit -m x",
            "-C /w --git-dir /w/.git stash pop",
        ] {
            assert_eq!(run(text), Ok(local_mutating()), "{text}");
        }
        for text in [
            "--git-dir",
            "--work-tree",
            "--git-dir=/w/.git -C",
            "-C=/w status",
            "--git-dir /w/.git -c core.pager=sh status",
            "--work-tree=/w --frobnicate status",
            "--git-dir=/w/.git diff --output=x",
        ] {
            assert!(run(text).is_err(), "{text}");
        }
    }

    #[test]
    fn local_mutations_can_write_and_run_without_implying_network_access() {
        for text in [
            "add src/lib.rs",
            "commit -m x",
            "checkout --recurse-submodules main",
            "switch topic",
            "branch",
            "branch -D foo",
            "branch --remotes",
            "reset --hard",
            "restore src/lib.rs",
            "stash",
            "stash pop",
            "stash push",
            "rebase origin/main",
            "merge topic",
            "cherry-pick HEAD",
            "tag v1",
            "worktree add ../topic",
            "config user.name x",
            "bisect start",
        ] {
            let analysis = run(text).unwrap();
            assert_eq!(analysis, local_mutating(), "{text}");
            assert!(analysis.unknown_scope, "{text}");
            assert!(!analysis.effects.contains(&Effect::Network), "{text}");
        }
    }

    #[test]
    fn remote_operations_external_commands_and_aliases_keep_the_network_effect() {
        for text in [
            "push origin main",
            "fetch",
            "pull",
            "clone repo",
            "remote update",
            "submodule update --init",
            "archive --remote=origin HEAD",
            "bundle create backup.bundle --all",
            "send-email patch",
            "request-pull main origin",
            "bisect run check",
            "rebase --exec=check main",
            "rebase -ix check main",
            "st",
            "myalias",
            "unknown-alias",
        ] {
            let analysis = run(text).unwrap();
            assert_eq!(analysis, mutating(), "{text}");
            assert!(analysis.unknown_scope, "{text}");
            assert!(analysis.effects.contains(&Effect::Network), "{text}");
        }
        assert_eq!(run(""), Ok(Analysis::none()));
    }

    #[test]
    fn an_option_that_reconfigures_writes_or_runs_is_refused() {
        for text in [
            "-c core.pager=sh status",
            "-c=x status",
            "--config-env=a=B status",
            "--exec-path=/x status",
            "-c core.fsmonitor=/tmp/x status",
            "-p log",
            "--help",
            "--frobnicate status",
            "diff --output=x",
            "log --outp=x",
            "diff --ext-diff",
            "show --ext",
            "grep -O foo",
            "grep -iOvim foo",
            "grep --open-files-in-pager foo",
            "status --help",
            "cat-file --text HEAD:a",
            "cat-file --textconv HEAD:a",
            "cat-file --textc HEAD:a",
            "cat-file --filters HEAD:a",
            "cat-file --filt HEAD:a",
            "cat-file --path -- --filters HEAD:a",
            "describe --dirty",
            "describe --dirty=-wip",
            "describe --dir",
            "diff --textconv",
            "log --exec=sh",
            "log --show-signature",
            "show --show-si HEAD",
            "status --recurse-submodules",
            "grep --rec foo",
            "diff --submodule",
            "diff --submodule=diff",
            "diff --submodule=log",
            "diff --sub=diff",
            "--attr-source=HEAD status",
            "grep -e -- --open-files-in-pager",
            "log --format -- --output=x",
            "log --pretty --output=/tmp/pwn",
            "log --pretty -- --output=/tmp/pwn",
            "log --pretty -S -- --output=/tmp/pwn",
            "-C",
        ] {
            assert!(run(text).is_err(), "{text}");
        }
    }

    #[test]
    fn ls_remote_reads_runs_and_reaches_a_remote_but_writes_nothing() {
        for text in [
            "ls-remote origin refs/heads/main",
            "-C repo ls-remote origin",
            "ls-remote --heads --tags origin",
            "ls-remote --exit-code --symref origin HEAD",
            "ls-remote --get-url origin",
            "ls-remote -q -t origin",
            "ls-remote --server-option=foo origin",
            "ls-remote -o foo origin",
            "ls-remote -ofoo origin",
            "ls-remote --sort=-v:refname origin",
            "ls-remote origin -- refs/heads/main",
        ] {
            let analysis = run(text).unwrap_or_else(|refusal| panic!("{text}: {refusal:?}"));
            assert_eq!(analysis, ls_remote(), "{text}");
            assert!(analysis.effects.contains(&Effect::Read), "{text}");
            assert!(analysis.effects.contains(&Effect::Exec), "{text}");
            assert!(analysis.effects.contains(&Effect::Network), "{text}");
            assert!(!analysis.effects.contains(&Effect::Write), "{text}");
            assert!(analysis.unknown_scope, "{text}");
        }
    }

    #[test]
    fn ls_remote_refuses_an_option_that_runs_a_program_or_its_help() {
        for text in [
            "ls-remote --upload-pack=evil origin",
            "ls-remote --upload-pack evil origin",
            "ls-remote --upload=evil origin",
            "ls-remote --exec=evil origin",
            "ls-remote --exec evil origin",
            "ls-remote --receive-pack=evil origin",
            "ls-remote --help",
            "ls-remote -h",
            "ls-remote -u evil origin",
            "ls-remote -qu evil origin",
            "ls-remote --server-option -- --help origin",
            "ls-remote --server-option -- --upload-pack=evil origin",
            "ls-remote --server-opt -- --upload-pack=evil origin",
            "ls-remote -o -- --exec=evil origin",
            "ls-remote -ofoo --upload-pack=evil origin",
            "ls-remote -qo -- --help origin",
            "ls-remote --sort -- --upload-pack=evil origin",
            "-C repo ls-remote --upload-pack=evil origin",
        ] {
            assert!(run(text).is_err(), "{text}");
        }
    }

    #[test]
    fn global_flag_tables_stay_classified_fail_closed() {
        for flag in git_flags::VALUED {
            if is_global_repository_opt(flag) {
                assert!(global_refused_reason(flag).is_none(), "{flag}");
            } else {
                let args = vec![flag.to_string(), "val".to_string(), "status".to_string()];
                assert!(git(&args, "").is_err(), "expected {flag} refused");
            }
        }
        for flag in git_flags::VALUED_JOINED {
            let args = vec![format!("{flag}=val"), "status".to_string()];
            assert!(git(&args, "").is_err(), "expected {flag} refused");
        }
        for flag in git_flags::FLAGS {
            if is_safe_global_flag(flag) {
                assert!(global_refused_reason(flag).is_none(), "{flag}");
                let args = vec![flag.to_string(), "status".to_string()];
                assert_eq!(git(&args, ""), Ok(read()), "expected {flag} safe");
            } else {
                let args = vec![flag.to_string(), "status".to_string()];
                assert!(git(&args, "").is_err(), "expected {flag} refused");
            }
        }
    }
}
