use super::*;

#[path = "tests_globs.rs"]
mod tests_globs;
#[path = "tests_lookup.rs"]
mod tests_lookup;

/// Program groups as a caller's policy would list them.
const PROGRAMS: Programs<'static> = Programs {
    shells: &["sh", "bash", "zsh", "dash", "eval"],
    runners: &[
        "env", "sudo", "doas", "timeout", "nice", "nohup", "xargs", "time",
    ],
};

fn plan(line: &str) -> ShellPlan {
    plan_command(line, &PROGRAMS)
}

#[track_caller]
fn assert_direct(line: &str, program: &str, argv: &[&str]) {
    let expected = ShellPlan::DirectExec {
        program: program.to_owned(),
        argv: argv.iter().map(|arg| (*arg).to_owned()).collect(),
    };
    assert_eq!(plan(line), expected, "{line:?}");
}

#[track_caller]
fn assert_shell(line: &str) {
    let expected = ShellPlan::Shell {
        command: line.to_owned(),
    };
    assert_eq!(plan(line), expected, "{line:?}");
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

#[test]
fn a_plain_audited_read_runs_directly_with_its_literal_argv() {
    assert_direct("ls -la", "ls", &["-la"]);
    assert_direct("pwd", "pwd", &[]);
    assert_direct("echo hello world", "echo", &["hello", "world"]);
    assert_direct("cat README.md", "cat", &["README.md"]);
    assert_direct("head -n 20 src/lib.rs", "head", &["-n", "20", "src/lib.rs"]);
    assert_direct("tail -n 5 build.log", "tail", &["-n", "5", "build.log"]);
    assert_direct("wc -l src/lib.rs", "wc", &["-l", "src/lib.rs"]);
    assert_direct("du -sh .", "du", &["-sh", "."]);
    assert_direct("diff a.txt b.txt", "diff", &["a.txt", "b.txt"]);
    assert_direct("file -b README.md", "file", &["-b", "README.md"]);
    assert_direct("rg -n main src", "rg", &["-n", "main", "src"]);
    assert_direct("grep -rn main src", "grep", &["-rn", "main", "src"]);
    assert_direct("ls -R", "ls", &["-R"]);
    assert_direct("ls -L", "ls", &["-L"]);
    assert_direct("/bin/cat README.md", "/bin/cat", &["README.md"]);
}

#[test]
fn quoting_is_removed_and_each_quoted_word_stays_one_argument() {
    assert_direct("cat 'my file.txt'", "cat", &["my file.txt"]);
    assert_direct(
        "grep -n \"fn main\" src/lib.rs",
        "grep",
        &["-n", "fn main", "src/lib.rs"],
    );
    assert_direct("echo 'a|b;c>d'", "echo", &["a|b;c>d"]);
    assert_direct("echo '$HOME' '*.rs'", "echo", &["$HOME", "*.rs"]);
    assert_direct("printf '%s\\n' hello", "printf", &["%s\\n", "hello"]);
    assert_direct(
        "git log --format='%H %s' -5",
        "git",
        &["log", "--format=%H %s", "-5"],
    );
}

#[test]
fn git_reads_run_directly() {
    assert_direct("git status --short", "git", &["status", "--short"]);
    assert_direct(
        "git -C /repo log --oneline -5",
        "git",
        &["-C", "/repo", "log", "--oneline", "-5"],
    );
    assert_direct(
        "git --no-pager diff HEAD~1",
        "git",
        &["--no-pager", "diff", "HEAD~1"],
    );
    assert_direct("git rev-parse HEAD", "git", &["rev-parse", "HEAD"]);
    assert_direct("git branch", "git", &["branch"]);
    assert_direct("git branch -a", "git", &["branch", "-a"]);
    assert_direct("git branch -vv", "git", &["branch", "-vv"]);
    assert_direct(
        "git branch --show-current",
        "git",
        &["branch", "--show-current"],
    );
    assert_direct("git branch -r", "git", &["branch", "-r"]);
    assert_direct("git branch --list", "git", &["branch", "--list"]);
    assert_direct(
        "git branch --format='%(refname:short)'",
        "git",
        &["branch", "--format=%(refname:short)"],
    );
    assert_direct("git stash list", "git", &["stash", "list"]);
    assert_direct("git stash show -p", "git", &["stash", "show", "-p"]);
}

/// ParseGap: a program that writes a file named in its arguments.
#[test]
fn a_program_that_writes_its_operand_or_an_output_file_runs_in_a_shell() {
    for line in [
        "uniq input output",
        "uniq input",
        "/usr/bin/uniq input output",
        "sort -o out.txt in.txt",
        "sort --compress-program=sh big.txt",
        "sort in.txt",
        "base64 -o out.b64 in.bin",
        "tree -o out.txt",
        "tee out.txt",
        "touch new.txt",
        "rm -rf build",
        "cp a b",
        "mv a b",
        "dd if=a of=b",
    ] {
        assert_shell(line);
    }
}

/// ParseGap: a program that runs a script or another program.
#[test]
fn a_scripted_search_or_transform_runs_in_a_shell() {
    for line in [
        "find . -exec rm {} ;",
        "find . -delete",
        "find . -fprint out.txt",
        "find . -name x",
        "sed -i s/a/b/ f.txt",
        "sed -n 1p f.txt",
        "awk '{print}' f.txt",
        "gawk 1 f.txt",
        "jq . f.json",
        "python -c 'print(1)'",
        "node -e 1",
        "cargo build",
        "make all",
        "npm test",
    ] {
        assert_shell(line);
    }
}

#[test]
fn rg_and_grep_that_run_preprocessors_read_pattern_files_or_follow_links_run_in_a_shell() {
    for line in [
        "rg --pre cat main",
        "rg --pre=cat main",
        "rg --pre-glob '*.gz' main",
        "rg -L main",
        "rg --follow main",
        "rg -f pats.txt",
        "rg -nf pats.txt",
        "rg --file=pats.txt",
        "rg --ignore-file .ignore main",
        "rg --hostname-bin=/bin/sh main",
        "rg -z main",
        "rg -nz main",
        "rg --search-zip main",
        "rg --search-zip=yes main",
        "grep -R main .",
        "grep -nR main .",
        "grep --dereference-recursive main .",
        "grep -f pats.txt src",
        "grep --file=pats.txt src",
        "grep --exclude-from=list main .",
    ] {
        assert_shell(line);
    }
    // A word after `--` that looks like a refused option is refused too: `--` may be an option's value.
    assert_shell("rg -- --pre .");
    assert_shell("rg -- -z .");
    assert_shell("grep -- -f src");
    assert_direct("rg -- main .", "rg", &["--", "main", "."]);
    assert_direct("grep -- main src", "grep", &["--", "main", "src"]);
}

/// ParseGap: an option that takes `--` as its value keeps the program parsing options, so a dangerous flag
/// after `--` still counts.
#[test]
fn a_dangerous_flag_after_a_dashdash_option_value_runs_in_a_shell() {
    for line in [
        "rg -e -- --pre=sh touch s.sh",
        "git grep -e -- '-Osh;'",
        "file -F -- -C -m m.magic",
        "git cat-file --path -- --filters HEAD:f.txt",
        "diff -r --label --no-dereference a b",
        "diff -r --no-dereference a b",
        "diff --rec a b",
        "diff -qr a b",
        "diff --label -- --from-file=a b",
        "tail -n -- +5f build.log",
        "ls -R -- -L",
        "printf -- -v",
    ] {
        assert_shell(line);
    }
    assert_direct("rg -e -- main .", "rg", &["-e", "--", "main", "."]);
    assert_direct("diff -q a b", "diff", &["-q", "a", "b"]);
}

/// ParseGap: `git branch` with an operand, or with an option whose value is the next word, creates a branch.
#[test]
fn git_branch_with_an_operand_or_a_separate_option_value_runs_in_a_shell() {
    for line in [
        "git branch --format -r newb",
        "git branch --sort -a newb2",
        "git branch --format --list newb3",
        "git branch newb",
        "git branch --list 'feat/*'",
        "git branch -a newb",
        "git branch --merged newb",
        "git branch --contains newb",
        "git branch --points-at HEAD",
        "git branch --sho",
        "git branch -- newb",
    ] {
        assert_shell(line);
    }
    assert_direct("git branch", "git", &["branch"]);
    assert_direct("git branch --list", "git", &["branch", "--list"]);
    assert_direct("git branch -a", "git", &["branch", "-a"]);
    assert_direct("git branch -r", "git", &["branch", "-r"]);
    assert_direct(
        "git branch --show-current",
        "git",
        &["branch", "--show-current"],
    );
    assert_direct(
        "git branch --format='%(refname:short)'",
        "git",
        &["branch", "--format=%(refname:short)"],
    );
    assert_direct(
        "git branch --merged=main -v",
        "git",
        &["branch", "--merged=main", "-v"],
    );
}

#[test]
fn file_that_compiles_reads_lists_or_decompresses_runs_in_a_shell() {
    for line in [
        "file -C",
        "file -f list.txt",
        "file --files-from=list.txt",
        "file -m magic x",
        "file --magic-file=magic x",
        "file -z x.gz",
        "file -bZ x.gz",
        "file --uncompress x.gz",
    ] {
        assert_shell(line);
    }
}

#[test]
fn git_cat_file_filters_runs_in_a_shell() {
    assert_shell("git cat-file --filters HEAD:README.md");
    assert_shell("git cat-file --filters=HEAD:README.md");
    assert_direct(
        "git cat-file -p HEAD:README.md",
        "git",
        &["cat-file", "-p", "HEAD:README.md"],
    );
}

#[test]
fn an_absolute_program_outside_a_trusted_bin_folder_runs_in_a_shell() {
    for line in [
        "/tmp/cat /repo/a",
        "/repo/cat /repo/a",
        "/var/tmp/alice/bin/cat /repo/a",
        "/usr/bin/sub/cat /repo/a",
        "/usr/bin/../../tmp/cat /repo/a",
        "/usr/bin/.. /repo/a",
        "//usr/bin/cat /repo/a",
        "/usr/bin/ /repo/a",
    ] {
        assert_shell(line);
    }
    assert_direct("cat /repo/a", "cat", &["/repo/a"]);
    assert_direct("/usr/bin/cat /repo/a", "/usr/bin/cat", &["/repo/a"]);
    assert_direct("/bin/cat /repo/a", "/bin/cat", &["/repo/a"]);
    assert_direct(
        "/usr/local/bin/rg main /repo",
        "/usr/local/bin/rg",
        &["main", "/repo"],
    );
    assert_direct(
        "/opt/homebrew/bin/git status",
        "/opt/homebrew/bin/git",
        &["status"],
    );
}

#[test]
fn printf_v_assigns_and_runs_in_a_shell_even_after_dashdash() {
    assert_shell("printf -v x hi");
    assert_shell("printf -vx hi");
    assert_shell("printf -- -v");
    assert_direct("printf -- hi", "printf", &["--", "hi"]);
}

#[test]
fn ls_du_diff_and_tail_that_follow_links_read_lists_or_never_end_run_in_a_shell() {
    for line in [
        "ls -RL",
        "ls -R -L",
        "ls -lRH .",
        "ls --recursive --dereference",
        "du -L .",
        "du -sLh .",
        "du -X pats .",
        "du --exclude-from=pats .",
        "du --files0-from=list",
        "wc --files0-from=list",
        "diff -r a b",
        "diff --recursive a b",
        "diff --from-file=a b",
        "diff --to-file a b",
        "tail -f build.log",
        "tail -F build.log",
        "tail -nf build.log",
        "tail --follow=name build.log",
        "tail --fol build.log",
        "tail +5f build.log",
    ] {
        assert_shell(line);
    }
}

#[test]
fn git_with_config_paths_writes_or_mutating_subcommands_runs_in_a_shell() {
    for line in [
        "git",
        "git -C",
        "git -C '' status",
        "git -Crepo status",
        "git -c core.pager=sh log",
        "git --config-env=core.pager=X log",
        "git --exec-path=/var/tmp/alice status",
        "git --git-dir=/var/tmp/alice/.git status",
        "git --work-tree=/var/tmp/alice status",
        "git --namespace=x log",
        "git -p log",
        "git --paginate log",
        "git --bare log",
        "git diff --output=/var/tmp/alice/out",
        "git diff --outp=/var/tmp/alice/out",
        "git log -o out",
        "git diff -Oorder.txt",
        "git diff --ext-diff",
        "git log --textconv",
        "git grep -O vim main",
        "git grep --open-files-in-pager=vim main",
        "git branch new-name",
        "git branch -v new-name",
        "git branch -D main",
        "git branch -m old new",
        "git branch --set-upstream-to=origin/main",
        "git branch -u origin/main",
        "git stash",
        "git stash drop",
        "git stash pop",
        "git stash show --output=/var/tmp/alice/out",
        "git push",
        "git commit -m x",
        "git checkout main",
        "git config user.name x",
    ] {
        assert_shell(line);
    }
}

#[test]
fn shell_syntax_runs_in_a_shell() {
    for line in [
        "ls | wc -l",
        "ls && pwd",
        "ls; pwd",
        "ls\npwd",
        "ls &",
        "ls 2>&1",
        "ls >/dev/null",
        "ls > out.txt",
        "cat < in.txt",
        "ls *.rs",
        "cat src/*.rs",
        "echo {a,b}",
        "cat ~/notes.txt",
        "echo $HOME",
        "echo ${HOME}",
        "cat \"$FILE\"",
        "echo $(id)",
        "echo `id`",
        "echo $((1 + 2))",
        "(ls)",
        "{ ls; }",
        "FOO=1 ls",
        "diff <(ls a) <(ls b)",
    ] {
        assert_shell(line);
    }
}

#[test]
fn runners_shells_builtins_and_relative_paths_run_in_a_shell() {
    for line in [
        "env ls",
        "sudo cat /etc/shadow",
        "xargs cat",
        "timeout 5 cat x",
        "nice ls",
        "sh -c ls",
        "bash -c 'cat x'",
        "eval ls",
        "exec ls",
        "command ls",
        "builtin echo hi",
        "time ls",
        "cd /repo",
        "source env.sh",
        ". env.sh",
        "test -f x",
        "./cat x",
        "bin/cat x",
        "'cat;rm' x",
        "curl https://example.com",
        "ssh host ls",
    ] {
        assert_shell(line);
    }
}

#[test]
fn script_plan_matches_plan_command() {
    let line = "cat 'my file.txt'";
    assert_eq!(parse(line, &PROGRAMS).plan(line), plan(line));
    assert_eq!(
        plan(line).direct_exec(),
        Some(("cat", strings(&["my file.txt"]).as_slice()))
    );
    assert!(plan(line).is_direct_exec());
    assert_eq!(plan(line).shell_command(), None);
    assert_eq!(plan("ls | wc").shell_command(), Some("ls | wc"));
    assert_eq!(plan("ls | wc").direct_exec(), None);
}

#[test]
fn the_read_predicate_refuses_unlisted_programs_and_matches_by_basename() {
    assert!(is_safe_direct_exec_read("/usr/bin/cat", &strings(&["x"])));
    assert!(!is_safe_direct_exec_read(
        "/usr/bin/uniq",
        &strings(&["a", "b"])
    ));
    assert!(!is_safe_direct_exec_read("", &[]));
    assert!(!is_safe_direct_exec_read("git", &[]));
    assert!(is_safe_direct_exec_read("git", &strings(&["status"])));
}

#[test]
fn every_high_risk_core_binary_has_one_domain_and_is_no_bare_read() {
    for (index, (binary, domain)) in HIGH_RISK_CORE_BINARIES.iter().enumerate() {
        assert!(
            HIGH_RISK_CORE_BINARIES[index + 1..]
                .iter()
                .all(|(other, _)| other != binary),
            "{binary} listed twice"
        );
        assert_eq!(command_domain(binary), Some(*domain), "{binary}");
        assert!(!is_safe_direct_exec_read(binary, &[]), "{binary}");
    }
    assert_eq!(
        command_domain("/usr/bin/uniq"),
        Some(CommandDomain::FilesystemMutation)
    );
    assert_eq!(command_domain("git"), Some(CommandDomain::Vcs));
    assert_eq!(command_domain("curl"), Some(CommandDomain::Network));
    assert_eq!(
        command_domain("sudo"),
        Some(CommandDomain::PrivilegeAndRunners)
    );
    assert_eq!(
        command_domain("sed"),
        Some(CommandDomain::ScriptedSearchAndTransform)
    );
    assert_eq!(
        command_domain("cargo"),
        Some(CommandDomain::PackageAndBuild)
    );
    assert_eq!(command_domain("cat"), None);
    assert!(is_high_risk_core_binary("/bin/rm"));
    assert!(!is_high_risk_core_binary("ls"));
}

#[test]
fn host_and_process_queries_run_directly() {
    assert_direct("uname -a", "uname", &["-a"]);
    assert_direct("whoami", "whoami", &[]);
    assert_direct("id -u", "id", &["-u"]);
    assert_direct("arch", "arch", &[]);
    assert_direct("nproc --all", "nproc", &["--all"]);
    assert_direct("hostname", "hostname", &[]);
    assert_direct("hostname -f", "hostname", &["-f"]);
    assert_direct("hostname --short", "hostname", &["--short"]);
    assert_direct("date", "date", &[]);
    assert_direct("date +%s", "date", &["+%s"]);
    assert_direct("date -u '+%Y-%m-%d'", "date", &["-u", "+%Y-%m-%d"]);
    assert_direct("date -d yesterday", "date", &["-d", "yesterday"]);
    assert_direct(
        "date --date '1 day ago' +%F",
        "date",
        &["--date", "1 day ago", "+%F"],
    );
    assert_direct("date --date=now", "date", &["--date=now"]);
    assert_direct("date --rfc-3339=date", "date", &["--rfc-3339=date"]);
    assert_direct("date --iso-8601=minutes", "date", &["--iso-8601=minutes"]);
    assert_direct("date -I", "date", &["-I"]);
    assert_direct("date -R --utc", "date", &["-R", "--utc"]);
}

/// ParseGap: `date` and `hostname` set the clock or the host name given an operand or a setting option.
#[test]
fn date_or_hostname_that_sets_something_runs_in_a_shell() {
    for line in [
        "date -s 2026-01-01",
        "date --set=2026-01-01",
        "date --set 2026-01-01",
        "date --se=2026-01-01",
        "date -us 2026-01-01",
        "date 01010000",
        "date -u 01010000",
        "date -- 01010000",
        "date -f /etc/shadow",
        "date --file=/etc/shadow",
        "date -r /etc/shadow",
        "date --reference=/etc/shadow",
        "date -d",
        "date -x",
        "date --bogus",
        "hostname evil",
        "hostname -s evil",
        "hostname -F /etc/hostname",
        "hostname --file /etc/hostname",
        "hostname -b",
        "hostname --boot",
        "hostname -- evil",
        "hostname -sf",
    ] {
        assert_shell(line);
    }
    assert!(!is_safe_direct_exec_read("hostname", &strings(&["evil"])));
    assert!(!is_safe_direct_exec_read("date", &strings(&["01010000"])));
    assert!(is_safe_direct_exec_read("date", &strings(&["+%s"])));
}

#[test]
fn a_single_literal_command_splits_into_its_argv_with_static_quotes_removed() {
    let argv = |line: &str| parse_single_command_argv(line);
    assert_eq!(
        argv("git log --format=\"%h %s\""),
        Some(strings(&["git", "log", "--format=%h %s"]))
    );
    assert_eq!(
        argv("rg \"fn main\" src"),
        Some(strings(&["rg", "fn main", "src"]))
    );
    assert_eq!(argv("cat 'a b'"), Some(strings(&["cat", "a b"])));
    assert_eq!(
        argv("git  status --short"),
        Some(strings(&["git", "status", "--short"]))
    );
    assert_eq!(argv("rm -rf x"), Some(strings(&["rm", "-rf", "x"])));
    for line in [
        "",
        "ls | wc -l",
        "a; b",
        "a && b",
        "echo $HOME",
        "echo $(id)",
        "echo \x60id\x60",
        "rm *.txt",
        "ls {a,b}",
        "cat ~/.ssh/id_rsa",
        "cat < x",
        "cat x > y",
        "ls 2>/dev/null",
        "FOO=1 ls",
        "(ls)",
        "ls &",
        "'' x",
    ] {
        assert_eq!(argv(line), None, "{line:?}");
    }
}

#[track_caller]
fn assert_reads(line: &str, paths: &[&str]) {
    assert_eq!(
        analyze_readonly_shell(line).map(|analysis| analysis.read_paths),
        Some(strings(paths)),
        "{line:?}"
    );
}

#[test]
fn a_line_of_audited_reads_keeps_each_commands_argv() {
    let analysis = analyze_readonly_shell("/usr/bin/git log -n 5 | head -n 2").expect("a read");
    assert_eq!(
        analysis.segments,
        vec![
            strings(&["/usr/bin/git", "log", "-n", "5"]),
            strings(&["head", "-n", "2"])
        ]
    );
}

/// `arch` with arguments runs a program on macOS, and the other system queries take only printing options.
#[test]
fn a_system_query_with_an_argument_that_runs_or_sets_something_is_no_read() {
    for (program, args) in [
        ("arch", &["-arm64", "/usr/bin/true"][..]),
        ("arch", &["-x86_64"][..]),
        ("whoami", &["--help"][..]),
        ("nproc", &["--ignore=x"][..]),
        ("nproc", &["--ignore"][..]),
        ("uname", &["-S"][..]),
        ("uname", &["evil"][..]),
        ("id", &["--", "-u"][..]),
        ("id", &["a", "b"][..]),
        ("id", &["-x"][..]),
    ] {
        assert!(
            !is_safe_direct_exec_read(program, &strings(args)),
            "{program} {args:?}"
        );
        let line = format!("{program} {}", args.join(" "));
        assert_eq!(analyze_readonly_shell(&line), None, "{line}");
    }
    for (program, args) in [
        ("arch", &[][..]),
        ("whoami", &[][..]),
        ("nproc", &["--all", "--ignore=2"][..]),
        ("uname", &["-a", "--machine"][..]),
        ("id", &["-un", "--groups", "root"][..]),
    ] {
        assert!(
            is_safe_direct_exec_read(program, &strings(args)),
            "{program} {args:?}"
        );
    }
}

#[test]
fn a_line_of_audited_reads_names_the_paths_it_reads() {
    assert_reads("ls -la", &["."]);
    assert_reads("cat README.md | head -n 20", &["README.md"]);
    assert_reads("rg \"fn main\" src", &["src"]);
    assert_reads("rg \"fn main\"", &["."]);
    assert_reads("pwd && ls -la", &["."]);
    assert_reads("hostname; uname -a; whoami; date", &[]);
    assert_reads("git log --format=\"%h %s\"", &["."]);
    assert_reads("cat 'a b'", &["a b"]);
    assert_reads("ls -la src || ls -w 80 docs", &["src", "docs"]);
    assert_reads(
        "head -n 20 a.rs; tail -n20 b.rs; tail -5 c.rs",
        &["a.rs", "b.rs", "c.rs"],
    );
    assert_reads("cut -d , -f 1 data.csv", &["data.csv"]);
    assert_reads(
        "rg -t rust -g pat -A 2 -B 2 -C 2 -m 5 -e main src",
        &["src"],
    );
    assert_reads("rg -e main", &["."]);
    assert_reads("rg --files src", &["src"]);
    assert_reads("grep -e pat -A 2 -B 2 -C 2 -m 5 a.txt", &["a.txt"]);
    assert_reads("grep -rn main src", &["src"]);
    assert_reads("grep -rn main", &["."]);
    assert_reads("du -d 2 target", &["target"]);
    assert_reads("du -sh", &["."]);
    assert_reads("diff -U 3 a.txt b.txt", &["a.txt", "b.txt"]);
    assert_reads("cmp a.bin b.bin 10 20", &["a.bin", "b.bin"]);
    assert_reads("echo hi | cat - | wc -l", &[]);
    assert_reads("stat -c %s f; realpath g; file -b h", &["f", "g", "h"]);
    assert_reads("git -C sub status -- a /abs", &["sub", "sub/a", "/abs"]);
    assert_reads("git log -n 5 HEAD~3 | head", &["."]);
    assert_reads("git -C sub log -n 5 -- src", &["sub", "sub/src"]);
    assert_reads("git diff a.txt b.txt", &[".", "a.txt", "b.txt"]);
    assert_reads("git blame README.md", &[".", "README.md"]);
    assert_reads(
        "git -C sub blame -L 1,5 README.md",
        &["sub", "sub/1,5", "sub/README.md"],
    );
    assert_reads("grep -r -- -e", &["."]);
    assert_reads("rg -- -e", &["."]);
    assert_reads("rg -- --files", &["."]);
    assert_reads("rg -- -e src", &["src"]);
    assert_reads("grep -e x -- -e", &["-e"]);
    assert_reads("uname -sr; id -un; nproc --all; arch; whoami", &[]);
    assert_reads("cat a && cat a", &["a"]);
}

#[test]
fn a_line_with_anything_but_audited_reads_has_no_analysis() {
    for line in [
        "",
        "pwd && rm -rf x",
        "cat README.md > out.txt",
        "cat < x",
        "ls 2>/dev/null",
        "echo $(id)",
        "echo \x60id\x60",
        "echo $HOME",
        "echo $((1+1))",
        "cat <(ls)",
        "cat *.txt",
        "ls {a,b}",
        "cat ~/.ssh/id_rsa",
        "cat '~/x'",
        "(ls)",
        "{ ls; }",
        "if true; then ls; fi",
        "ls &",
        "ls |& cat",
        "FOO=1 ls",
        "./ls",
        "bin/cat x",
        "/tmp/cat /etc/passwd",
        "find . -exec id \\;",
        "awk 'BEGIN{system(\"id\")}'",
        "sed 's/a/b/e'",
        "git -c core.pager=sh log",
        "git -C a -C b log",
        "git log -- ':(exclude)x'",
        "git diff --no-index /etc/passwd x",
        "git blame --contents /etc/passwd f",
        "git blame -S /etc/revs f",
        "git grep -f /etc/patterns",
        "git ls-files -X /etc/excludes",
        "git log --orderfile=/etc/order",
        "date -s 2026-01-01",
        "hostname evil",
        "cd /tmp && ls",
        "eval ls",
        "ls --bogus src",
        "ls --all-fake",
        "rg --unknown pat src",
        "rg -Q pat",
        "grep --colo pat f",
        "head -n",
        "tail +5 build.log",
        "file -p x",
        "diff -l a b",
        "diff -X list a b",
        "cat a; rm a",
    ] {
        assert_eq!(analyze_readonly_shell(line), None, "{line:?}");
    }
}
