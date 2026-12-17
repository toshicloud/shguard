# toshi-shguard

Pure-Rust, `#![forbid(unsafe_code)]` tree-sitter Bash AST read-only analyzer,
command splitter, and execution risk planner.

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
- **`#![forbid(unsafe_code)]`**: zero `unsafe` code in the crate.

## Usage

Add `toshi-shguard` to `Cargo.toml`:

```toml
[dependencies]
toshi-shguard = "0.1.0"
```

Parse, classify, and plan shell commands:

```rust
use toshi_shguard::{
    CommandDomain, Programs, Reason, ShellPlan, analyze_readonly_shell, command_domain, parse,
    plan_command,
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
```

## License

Dual-licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option (`Apache-2.0 OR MIT`).
