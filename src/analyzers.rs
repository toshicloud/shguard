//! Pure-Rust, data-driven command analyzers for the 17 high-risk core binaries listed in [`HELD`].
//!
//! Given a command's `argv` and working directory, [`analyze`] answers with the command's effects
//! ([`Effect::Read`], [`Effect::Write`], [`Effect::Exec`], [`Effect::Network`]) and the scope they
//! touch: the paths read and written, hosts reached, and any other resources. When the effects are
//! known but what they touch cannot be determined from `argv` alone, the [`Analysis`] marks
//! [`Analysis::unknown_scope`] so [`CommandVerdict`] carries the effects with `scope: None`. When
//! even the effects are unclear, the analyzer returns a [`Refusal`] ([`CommandVerdict::Refused`]).
//! Both fail closed: a command is never reported as doing less than it may.
//!
//! Options are parsed per binary ([`opts`]): an option not listed in a binary's table is refused,
//! long options match whole names only, an optional value written apart from its option is refused,
//! and short options whose meaning differs across GNU and BSD implementations are refused. Options
//! that write a file, run a program, follow symlinks out of a walked folder, or read names or
//! patterns from a file are refused by name. Paths are resolved against `cwd` purely from text
//! ([`path`]), with no filesystem access: `~`, globs, NUL bytes, and any `..` step are refused.
//!
//! `env`, `timeout`, and `nice` analyze the command they run, and `sh -c` and `bash -c` analyze
//! the command line they run through [`mod@line`]; any program outside [`HELD`] refuses the command,
//! as does nesting deeper than [`binary::MAX_DEPTH`].
//!
//! These analyzers assume the execution environment does not set variables that alter what a
//! command reads or runs (such as `CDPATH`, `BASH_ENV`, `ENV`, or `GIT_*`). Configuration files
//! read from a user's home folder (such as `~/.digrc` or a git config) are outside what is
//! reported.

pub mod binary;
pub mod files;
pub mod git;
pub mod line;
pub mod net;
pub mod opts;
pub mod path;
pub mod search;
pub mod sed;
pub mod verdict;
pub mod wrap;

pub use binary::{
    BASH, DIG, ENV, FIND, GIT, HELD, HOST, Held, MAX_DEPTH, MKDIR, NICE, NSLOOKUP, PING, SED, SH,
    SORT, TEE, TIMEOUT, TOUCH, UNIQ, analyze, analyze_verdict, dispatch,
};
pub use verdict::{Analysis, CommandVerdict, Effect, Outcome, Refusal, Scope};
