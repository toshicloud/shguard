use super::*;

#[test]
fn readonly_git_allows_safe_relative_pathspec_globs_after_dashdash() {
    let compound = "git log --oneline --first-parent 940dab8de..HEAD -10; \
                    git diff --stat 940dab8de HEAD -- crates/runtime/src/pack/search*";
    let analysis = analyze_readonly_shell(compound).expect("read-only git with safe pathspec glob");
    assert_eq!(
        analysis.read_paths,
        strings(&[".", "940dab8de", "HEAD", "crates/runtime/src/pack"])
    );
    assert_eq!(analysis.segments.len(), 2);

    assert_reads(
        "git status --short -- src/pack/search*.rs",
        &[".", "src/pack"],
    );
    assert_reads("git show HEAD -- src/lib?.rs", &[".", "src"]);
    assert_reads("git ls-files -- crates/*/src/lib.rs", &[".", "crates"]);
    assert_reads(
        "git grep main -- src/pack/search*",
        &[".", "main", "src/pack"],
    );
    assert_reads(
        "git blame HEAD -- src/pack/search*",
        &[".", "HEAD", "src/pack"],
    );
    assert_reads("git -C sub diff -- pack/search*", &["sub", "sub/pack"]);
    assert_reads("git -C sub diff -- search*", &["sub"]);
    assert_reads("git diff --stat HEAD -- *.rs", &[".", "HEAD"]);
    assert_reads("git stash show --stat -- src/search*", &[".", "src"]);

    // DirectExec stays unchanged: glob commands still run through Shell for glob expansion.
    assert_shell("git diff --stat 940dab8de HEAD -- crates/runtime/src/pack/search*");
    assert_shell("git status -- src/*.rs");
}

#[test]
fn readonly_git_pathspec_glob_negative_twins_fail_closed() {
    for line in [
        // Path traversal, absolute paths, home expansion, and command/variable substitution.
        "git diff -- ../secret*",
        "git diff -- a/../b*",
        "git diff -- /etc/pass*",
        "git diff -- ~/*",
        "git diff -- ~root/*",
        "git diff -- $(whoami)*",
        "git diff -- `id`*",
        "git diff -- $HOME/*",
        // Globs before `--` stay rejected.
        "git diff search*",
        "git diff search* -- src/lib.rs",
        "git status src/*",
        // Brace expansion, extglobs, character classes, and git pathspec magic stay rejected.
        "git diff -- src/{a,b}*",
        "git diff -- src/@(a|b)",
        "git diff -- src/[a-z]*",
        "git diff -- :(glob)src/*",
        // Dotfiles / credential paths stay rejected (unquoted and quoted).
        "git diff -- .env*",
        "git diff -- sub/.env*",
        "git diff -- .ssh*",
        "git diff -- .ssh/*",
        "git diff -- keys/id_rsa*",
        "git diff -- keys/id_ed25519*",
        "git diff -- keys/id_*",
        "git diff -- keys/id?*",
        "git diff -- certs/*.p12",
        "git diff -- certs/*.pfx",
        "git diff -- certs/*.p*",
        "git diff -- certs/*.p1?",
        "git diff -- '.env*'",
        "git diff -- '../secret*'",
        // Option-like globs or globs starting with wildcard after a potentially value-taking option.
        "git diff -- -o*",
        "git log -S -- *.rs",
        "git grep -e -- *.rs",
        // Non-pathspec git subcommands and non-git commands stay rejected.
        "git rev-parse -- src/*",
        "git cat-file -- src/*",
        "git branch -- feat/*",
        "cat -- src/*",
        "ls -- src/*",
        "rg main -- src/*",
    ] {
        assert_eq!(analyze_readonly_shell(line), None, "{line:?}");
    }
}
