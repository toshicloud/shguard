//! The 17 core binaries analyzed by this module. [`analyze`] and [`analyze_verdict`] dispatch each
//! invocation by `argv[0]`'s base name across [`HELD`].

use super::verdict::{Analysis, CommandVerdict, Outcome, Refusal};
use super::{files, git, net, search, sed, wrap};

/// How many wrappers and shells deep a command may nest: `sh -c 'env timeout 5 git status'` is
/// three.
pub const MAX_DEPTH: usize = 4;

/// How a binary's analyzer reads the words after the binary's name.
#[derive(Clone, Copy)]
enum AnalyzeFn {
    /// From the words and the folder alone.
    Plain(fn(&[String], &str) -> Outcome),
    /// A program that runs another one: it also gets how deep it is nested.
    Nested(fn(&[String], &str, usize) -> Outcome),
}

/// One binary analyzer entry in [`HELD`].
pub struct Held {
    /// The base binary name this entry analyzes.
    pub binary: &'static str,
    analyze: AnalyzeFn,
}

impl Held {
    /// What `argv` does when it runs in `cwd`. `argv[0]` must name this entry's binary, by name or
    /// by a path that ends in it.
    pub fn outcome(&self, argv: &[String], cwd: &str) -> Outcome {
        let (program, args) = argv
            .split_first()
            .ok_or_else(|| Refusal::new("an empty command"))?;
        let name = program.rsplit('/').next().unwrap_or(program);
        if name != self.binary {
            return Err(Refusal::new(format!(
                "the `{}` analyzer analyzes `{}`, not `{program}`",
                self.binary, self.binary
            )));
        }
        self.run(args, cwd, 0)
    }

    /// Runs [`Self::outcome`] and converts the result into a [`CommandVerdict`].
    pub fn verdict(&self, argv: &[String], cwd: &str) -> CommandVerdict {
        Analysis::verdict(self.outcome(argv, cwd))
    }

    fn run(&self, args: &[String], cwd: &str, depth: usize) -> Outcome {
        match self.analyze {
            AnalyzeFn::Plain(analyze) => analyze(args, cwd),
            AnalyzeFn::Nested(analyze) => analyze(args, cwd, depth),
        }
    }
}

/// What the command `argv` does when run in `cwd` at top level: dispatches by `argv[0]`'s base
/// name (a bare binary name or a path ending in it) across [`HELD`].
pub fn analyze(argv: &[String], cwd: &str) -> Outcome {
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| Refusal::new("an empty command"))?;
    let name = program.rsplit('/').next().unwrap_or(program);
    let held = HELD
        .iter()
        .find(|held| held.binary == name)
        .ok_or_else(|| {
            Refusal::new(format!(
                "`{program}` is a program with no registered analyzer"
            ))
        })?;
    held.run(args, cwd, 0)
}

/// Convenience wrapper returning a [`CommandVerdict`] for `argv` in `cwd`.
pub fn analyze_verdict(argv: &[String], cwd: &str) -> CommandVerdict {
    Analysis::verdict(analyze(argv, cwd))
}

/// What the command `argv` does when a wrapper or a shell runs it in `cwd`, `depth` levels down:
/// dispatches by its program name, which must not contain a path separator. A program outside
/// [`HELD`] is refused.
pub fn dispatch(argv: &[String], cwd: &str, depth: usize) -> Outcome {
    if depth > MAX_DEPTH {
        return Err(Refusal::new(
            "commands nested deeper than the analyzer follows",
        ));
    }
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| Refusal::new("an empty command"))?;
    if program.contains('/') {
        return Err(Refusal::new(format!(
            "`{program}` is a program named by its path, which may not be the one its name says"
        )));
    }
    let held = HELD
        .iter()
        .find(|held| held.binary == program)
        .ok_or_else(|| {
            Refusal::new(format!(
                "`{program}` is a program with no registered analyzer"
            ))
        })?;
    held.run(args, cwd, depth)
}

macro_rules! held {
    ($($konst:ident: $binary:literal => $kind:ident($analyze:path);)*) => {
        $(
            #[doc = concat!("The analyzer entry for `", $binary, "`.")]
            pub const $konst: &Held = &Held {
                binary: $binary,
                analyze: AnalyzeFn::$kind($analyze),
            };
        )*

        /// Every binary analyzer registered in this crate.
        pub const HELD: &[&Held] = &[$($konst),*];
    };
}

held! {
    BASH: "bash" => Nested(wrap::bash);
    DIG: "dig" => Plain(net::dig);
    ENV: "env" => Nested(wrap::env);
    FIND: "find" => Plain(search::find);
    GIT: "git" => Plain(git::git);
    HOST: "host" => Plain(net::host);
    MKDIR: "mkdir" => Plain(files::mkdir);
    NICE: "nice" => Nested(wrap::nice);
    NSLOOKUP: "nslookup" => Plain(net::nslookup);
    PING: "ping" => Plain(net::ping);
    SED: "sed" => Plain(sed::sed);
    SH: "sh" => Nested(wrap::sh);
    SORT: "sort" => Plain(files::sort);
    TEE: "tee" => Plain(files::tee);
    TIMEOUT: "timeout" => Nested(wrap::timeout);
    TOUCH: "touch" => Plain(files::touch);
    UNIQ: "uniq" => Plain(files::uniq);
}
