use toshi_shguard::analyzers::{
    Analysis, CommandVerdict, Effect, HELD, MAX_DEPTH, Scope, analyze, analyze_verdict, dispatch,
};
use toshi_shguard::git_flags;

fn argv(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn held_lists_all_17_unique_core_binaries() {
    let mut names: Vec<&str> = HELD.iter().map(|h| h.binary).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        vec![
            "bash", "dig", "env", "find", "git", "host", "mkdir", "nice", "nslookup", "ping",
            "sed", "sh", "sort", "tee", "timeout", "touch", "uniq",
        ]
    );
}

#[test]
fn file_utilities_report_concrete_read_and_write_scopes() {
    assert!(matches!(
        analyze_verdict(&argv(&["sort", "a.txt", "-o", "b.txt"]), "/w"),
        CommandVerdict::Refused(_)
    ));
    let sort_v = analyze_verdict(&argv(&["/usr/bin/sort", "-o", "b.txt", "a.txt"]), "/w");
    assert_eq!(
        sort_v,
        CommandVerdict::Analyzed {
            effects: vec![Effect::Read, Effect::Write],
            scope: Some(Scope {
                read_paths: vec!["/w/a.txt".into()],
                write_paths: vec!["/w/b.txt".into()],
                hosts: vec![],
                resources: vec![],
            }),
        }
    );

    let mkdir_v = analyze_verdict(&argv(&["mkdir", "-p", "a/b/c"]), "/w");
    assert_eq!(
        mkdir_v,
        CommandVerdict::Analyzed {
            effects: vec![Effect::Write],
            scope: Some(Scope {
                read_paths: vec![],
                write_paths: vec!["/w/a".into(), "/w/a/b".into(), "/w/a/b/c".into()],
                hosts: vec![],
                resources: vec![],
            }),
        }
    );

    let tee_dash = analyze_verdict(&argv(&["tee", "-"]), "/w");
    assert_eq!(
        tee_dash,
        CommandVerdict::Analyzed {
            effects: vec![Effect::Write],
            scope: Some(Scope {
                read_paths: vec![],
                write_paths: vec!["/w/-".into()],
                hosts: vec![],
                resources: vec![],
            }),
        }
    );

    let uniq_v = analyze_verdict(&argv(&["uniq", "in.txt", "out.txt"]), "/w");
    assert_eq!(
        uniq_v,
        CommandVerdict::Analyzed {
            effects: vec![Effect::Read, Effect::Write],
            scope: Some(Scope {
                read_paths: vec!["/w/in.txt".into()],
                write_paths: vec!["/w/out.txt".into()],
                hosts: vec![],
                resources: vec![],
            }),
        }
    );

    let touch_v = analyze_verdict(&argv(&["touch", "-r", "ref.txt", "dst.txt"]), "/w");
    assert_eq!(
        touch_v,
        CommandVerdict::Analyzed {
            effects: vec![Effect::Read, Effect::Write],
            scope: Some(Scope {
                read_paths: vec!["/w/ref.txt".into()],
                write_paths: vec!["/w/dst.txt".into()],
                hosts: vec![],
                resources: vec![],
            }),
        }
    );
}

#[test]
fn find_and_sed_refuse_dangerous_actions() {
    assert_eq!(
        analyze_verdict(&argv(&["find", "src", "-name", "*.rs"]), "/w"),
        CommandVerdict::Analyzed {
            effects: vec![Effect::Read],
            scope: Some(Scope {
                read_paths: vec!["/w/src/**".into(), "/w/src".into()],
                write_paths: vec![],
                hosts: vec![],
                resources: vec![],
            }),
        }
    );
    assert!(matches!(
        analyze_verdict(&argv(&["find", ".", "-delete"]), "/w"),
        CommandVerdict::Refused(_)
    ));
    assert!(matches!(
        analyze_verdict(&argv(&["find", ".", "-exec", "rm", "{}", ";"]), "/w"),
        CommandVerdict::Refused(_)
    ));

    let sed_ok = analyze_verdict(&argv(&["sed", "-n", "1,5p", "notes.txt"]), "/w");
    assert_eq!(
        sed_ok,
        CommandVerdict::Analyzed {
            effects: vec![Effect::Read],
            scope: Some(Scope {
                read_paths: vec!["/w/notes.txt".into()],
                write_paths: vec![],
                hosts: vec![],
                resources: vec![],
            }),
        }
    );
    assert!(matches!(
        analyze_verdict(&argv(&["sed", "-i", "s/a/b/", "notes.txt"]), "/w"),
        CommandVerdict::Refused(_)
    ));
}

#[test]
fn wrappers_and_shells_compose_effects_and_enforce_max_depth() {
    let wrapped = analyze_verdict(
        &argv(&["sh", "-c", "env -C sub timeout 5 git status"]),
        "/w",
    );
    assert_eq!(
        wrapped,
        CommandVerdict::Analyzed {
            effects: vec![Effect::Read, Effect::Exec],
            scope: None,
        }
    );

    let bash_cd = analyze_verdict(&argv(&["bash", "-c", "cd sub && sort a.txt"]), "/w");
    assert_eq!(
        bash_cd,
        CommandVerdict::Analyzed {
            effects: vec![Effect::Read, Effect::Exec],
            scope: Some(Scope {
                read_paths: vec!["/w/sub".into(), "/w/sub/a.txt".into()],
                write_paths: vec![],
                hosts: vec![],
                resources: vec![],
            }),
        }
    );

    assert!(analyze(&argv(&["sh", "-c", "sort $'a'"]), "/w").is_err());
    assert!(analyze(&argv(&["bash", "-c", "sort $'a'"]), "/w").is_ok());
    assert!(analyze(&argv(&["nice", "sort", "a.txt"]), "/w").is_ok());
    assert!(dispatch(&argv(&["sort", "a.txt"]), "/w", MAX_DEPTH + 1).is_err());
    assert!(dispatch(&argv(&["/usr/bin/sort", "a.txt"]), "/w", 1).is_err());
    assert!(analyze(&argv(&["curl", "https://example.com"]), "/w").is_err());
    assert!(analyze(&[], "/w").is_err());
}

#[test]
fn network_verdicts_and_git_flags_round_trip() {
    let ping_v = analyze_verdict(&argv(&["ping", "-c", "1", "Example.COM"]), "/w");
    assert_eq!(
        ping_v,
        CommandVerdict::Analyzed {
            effects: vec![Effect::Network],
            scope: Some(Scope {
                read_paths: vec![],
                write_paths: vec![],
                hosts: vec!["example.com".into()],
                resources: vec![],
            }),
        }
    );

    let git_v = Analysis::verdict(analyze(&argv(&["git", "--no-pager", "status"]), "/w"));
    assert_eq!(
        git_v,
        CommandVerdict::Analyzed {
            effects: vec![Effect::Read],
            scope: None,
        }
    );

    assert!(git_flags::VALUED.contains(&"--git-dir"));
    assert!(git_flags::VALUED_JOINED.contains(&"--exec-path"));
    assert!(git_flags::FLAGS.contains(&"--no-pager"));
}

#[test]
fn held_outcome_rejects_mismatched_binary() {
    let git_entry = HELD.iter().find(|h| h.binary == "git").unwrap();
    assert!(git_entry.outcome(&argv(&["sort", "a.txt"]), "/w").is_err());
    assert!(matches!(
        git_entry.verdict(&argv(&["/usr/bin/git", "status"]), "/w"),
        CommandVerdict::Analyzed {
            effects,
            scope: None
        } if effects == vec![Effect::Read]
    ));
}
