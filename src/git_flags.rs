//! Canonical `git` top-level option tables for normalizing git invocations before subcommand
//! matching across command analyzers and permission screens.

/// `git` top-level options that take a value as the next word or after `=` (long options).
pub const VALUED: &[&str] = &[
    "-C",
    "-c",
    "--config-env",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--super-prefix",
    "--attr-source",
];

/// `git` top-level options that take a value only after `=`.
pub const VALUED_JOINED: &[&str] = &["--exec-path", "--list-cmds"];

/// `git` top-level options that take no value (including query/help flags that print and exit).
pub const FLAGS: &[&str] = &[
    "-p",
    "--paginate",
    "-P",
    "--no-pager",
    "--bare",
    "--no-replace-objects",
    "--no-lazy-fetch",
    "--no-optional-locks",
    "--no-advice",
    "--literal-pathspecs",
    "--glob-pathspecs",
    "--noglob-pathspecs",
    "--icase-pathspecs",
    "--no-literal-pathspecs",
    "--no-glob-pathspecs",
    "--no-icase-pathspecs",
    "--exec-path",
    "--html-path",
    "--man-path",
    "--info-path",
    "-h",
    "--help",
    "-v",
    "--version",
];

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{FLAGS, VALUED, VALUED_JOINED};

    #[test]
    fn git_flag_tables_are_unique_and_cover_required_entries() {
        for (name, table) in [
            ("VALUED", VALUED),
            ("VALUED_JOINED", VALUED_JOINED),
            ("FLAGS", FLAGS),
        ] {
            let unique: BTreeSet<&str> = table.iter().copied().collect();
            assert_eq!(unique.len(), table.len(), "{name} has duplicate entries");
        }
        // Options taking a separate value must never also appear in no-value FLAGS.
        for opt in VALUED {
            assert!(
                !FLAGS.contains(opt),
                "{opt} cannot be in both VALUED and FLAGS"
            );
        }
        for required in [
            "--no-literal-pathspecs",
            "--no-glob-pathspecs",
            "--no-icase-pathspecs",
            "--exec-path",
            "--html-path",
            "--man-path",
            "--info-path",
            "-h",
            "--help",
            "-v",
            "--version",
        ] {
            assert!(FLAGS.contains(&required), "FLAGS missing {required}");
        }
    }
}
