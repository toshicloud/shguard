use super::*;

#[test]
fn bare_name_lookups_read_no_explicit_paths() {
    for line in [
        "command -v rg",
        "command -V git",
        "command -pv git",
        "command -pV git",
        "command -vp git",
        "command -Vp git",
        "command -p -v git",
        "command -p -V git",
        "command -v -- git",
        "command -v git cargo",
        "command -v git -x",
        "command -v -",
        "which rg",
        "which -a git",
        "which -s git",
        "which -as git",
        "which git -sa",
        "which --all git",
        "which -- git",
        "which -- -x",
        "which -",
    ] {
        assert_reads(line, &[]);
    }
}

#[test]
fn only_the_external_lookup_runs_directly() {
    assert_shell("command -v rg");
    assert!(!is_safe_direct_exec_read(
        "command",
        &strings(&["-v", "rg"])
    ));
    assert_direct("which -a git", "which", &["-a", "git"]);
    assert_shell("which git -x");
}

#[test]
fn compound_lookup_keeps_the_other_segments_and_reads() {
    let line = "git status --short --branch && git rev-parse --short HEAD && git rev-parse --short origin/main; command -v rg; wc -l Cargo.toml src/lib.rs";
    let analysis = analyze_readonly_shell(line).expect("a line of reads");
    assert_eq!(analysis.segments.len(), 5);
    assert_eq!(analysis.segments[3], strings(&["command", "-v", "rg"]));
    for path in ["Cargo.toml", "src/lib.rs"] {
        assert!(
            analysis.read_paths.iter().any(|read| read == path),
            "{path}"
        );
    }
}

#[test]
fn execution_or_uncertain_lookup_is_not_an_audited_read() {
    for line in [
        "command rm -rf /",
        "command rm -v /etc/passwd",
        "command -p rm -rf /",
        "command -p cat /etc/passwd",
        "command -- rm -v /etc/passwd",
        "command - -v git",
        "command",
        "command -v",
        "command -V",
        "command -v --",
        "command -v git ''",
        "command -v -V git",
        "command -vV git",
        "command -z foo",
        "command -vz foo",
        "command -v --evil foo",
        "/usr/bin/command -v git",
        "/tmp/command -v git",
        "which",
        "which -a --",
        "which git ''",
        "which -x foo",
        "which -ax foo",
        "which --all=foo git",
        "which --read-functions foo",
        "which --read-alias foo",
        "which --tty-only foo",
        "which foo -x",
        "command -v ~/.ssh/id_rsa",
        "which ~/.ssh/id_rsa",
    ] {
        assert_eq!(analyze_readonly_shell(line), None, "{line:?}");
    }
}

#[test]
fn lookup_path_operands_are_visible_to_read_policy() {
    for (line, path) in [
        ("command -v /secret/bin", "/secret/bin"),
        ("command -v ./local_bin", "./local_bin"),
        ("which /secret/bin", "/secret/bin"),
        ("which -- -dir/bin", "-dir/bin"),
    ] {
        assert_reads(line, &[path]);
    }
    for line in ["command -V git . .. dir/bin", "which . -a git .. dir/bin"] {
        assert_reads(line, &[".", "..", "dir/bin"]);
    }
}
