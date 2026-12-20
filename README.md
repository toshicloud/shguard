# toshi-shguard

Pure-Rust, `#![forbid(unsafe_code)]` tree-sitter Bash AST read-only analyzer,
command splitter, execution risk planner, and core-binary effect analyzer.

`toshi-shguard` parses a shell command line with `tree-sitter-bash`, performs
no filesystem or process I/O, and deterministically classifies commands for
permission pipelines, sandboxes, and execution planners.

## Features

- **Full Bash AST walking (`parse`)**: extracts every simple command at any
  depth — including inside subshells, compound statements, loops, function
  bodies, command/process substitutions, and expanding here-documents — in
  execution-relevant order so compound syntax cannot hide a nested command.
- **Plain-command vs. shell-syntax classification (`Script::is_plain`,
  `NotPlain`)**: detects substitutions, variables, arithmetic, subshells,
  compound constructs, non-exempt redirections, and non-separator operators.
- **Fail-closed unparsed detection (`Unparsed`, `Reason`)**: flags syntax
  errors, NUL bytes, excessive nesting depth, `eval`, dynamic command names
  (directly or through caller-configured runners such as `sudo`/`env`/`xargs`),
  and dynamic scripts passed to shells or `source`.
- **Read-only shell analysis (`analyze_readonly_shell`)**: validates audited
  read-only pipelines and command lists, extracts read path operands, and
  permits safe relative `*`/`?` pathspec globs strictly after `--` in audited
  read-only `git` subcommands while rejecting traversal, absolute paths,
  dotfiles/credential patterns, and option-like globs.
- **Direct-exec vs. shell planning (`plan_command`, `ShellPlan`)**: routes a
  single plain, literal, audited read-only command to `ShellPlan::DirectExec`
  (no `/bin/sh -c` re-parsing) and falls back to `ShellPlan::Shell` on any
  doubt.
- **High-risk binary domain classification (`command_domain`,
  `CommandDomain`)**: categorizes core binaries across filesystem mutation,
  VCS, network, privilege/runners, scripted search/transform, and package/build
  domains.
- **Pure-Rust command analyzers (`analyzers`)**: classifies 17 high-risk core
  binaries (`bash`, `dig`, `env`, `find`, `git`, `host`, `mkdir`, `nice`,
  `nslookup`, `ping`, `sed`, `sh`, `sort`, `tee`, `timeout`, `touch`, `uniq`)
  into pure-Rust `Effect` sets (`Read`, `Write`, `Network`, `Exec`) and
  concrete `Scope` values (`read_paths`, `write_paths`, `hosts`, `resources`),
  failing closed with `CommandVerdict::Refused` or `scope: None` when effects
  or paths cannot be proven from `argv` alone.
- **Canonical `git` global option tables (`git_flags`)**: exports `VALUED`,
  `VALUED_JOINED`, and `FLAGS` for normalizing top-level `git` invocations
  before subcommand matching.
- **`#![forbid(unsafe_code)]`**: zero `unsafe` code and only `tree-sitter` /
  `tree-sitter-bash` as runtime dependencies.

## Usage

Add `toshi-shguard` to `Cargo.toml`:

```toml
[dependencies]
toshi-shguard = "0.2.0"
```

Parse, classify, plan, and analyze shell commands:

```rust
use toshi_shguard::{
    CommandDomain, Programs, Reason, ShellPlan, analyze_readonly_shell,
    analyzers::{CommandVerdict, Effect, analyze_verdict},
    command_domain, git_flags, parse, plan_command,
};

let programs = Programs {
    shells: &["sh", "bash", "zsh"],
    runners: &["env", "sudo", "timeout", "xargs"],
};

// 1. Parse and inspect simple commands, syntax constructs, and fail-closed reasons.
let script = parse("git status && ls -la", &programs);
assert!(script.is_plain());
assert_eq!(script.commands.len(), 2);

let dynamic = parse("sudo $CMD", &programs);
assert_eq!(dynamic.unparsed.map(|u| u.reason), Some(Reason::DynamicName));

// 2. Plan direct execve vs. shell fallback.
let plan = plan_command("git status --short", &programs);
assert_eq!(
    plan,
    ShellPlan::DirectExec {
        program: "git".into(),
        argv: vec!["status".into(), "--short".into()],
    }
);
assert!(matches!(
    plan_command("git status | head -n 5", &programs),
    ShellPlan::Shell { .. }
));

// 3. Analyze audited read-only pipelines and extract read paths.
let readonly = analyze_readonly_shell("git diff --stat HEAD -- src/lib*.rs")
    .expect("audited read-only git command with safe relative pathspec glob");
assert_eq!(readonly.read_paths, vec![".", "HEAD", "src"]);
assert!(analyze_readonly_shell("rm -rf build").is_none());

// 4. Classify high-risk binary domains.
assert_eq!(command_domain("rm"), Some(CommandDomain::FilesystemMutation));
assert_eq!(command_domain("curl"), Some(CommandDomain::Network));

// 5. Analyze a core-binary invocation into pure-Rust effects and scope.
let argv: Vec<String> = ["sort", "-o", "out.txt", "input.txt"]
    .into_iter()
    .map(str::to_string)
    .collect();
match analyze_verdict(&argv, "/work") {
    CommandVerdict::Analyzed { effects, scope } => {
        assert_eq!(effects, vec![Effect::Read, Effect::Write]);
        let scope = scope.expect("concrete scope");
        assert_eq!(scope.read_paths, vec!["/work/input.txt"]);
        assert_eq!(scope.write_paths, vec!["/work/out.txt"]);
    }
    CommandVerdict::Refused(reason) => panic!("unexpected refusal: {reason}"),
}

// 6. Inspect canonical git global option tables.
assert!(git_flags::VALUED.contains(&"-C"));
assert!(git_flags::FLAGS.contains(&"--no-pager"));
```

## License

Dual-licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option (`Apache-2.0 OR MIT`).
