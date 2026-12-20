//! The splitter's behaviour: how a line splits, what each word and redirect is, what isn't plain, and every
//! rule that makes a line unparsed, each with a harmless twin that must stay parsed.

use toshi_shguard::{
    Access, Command, Construct, Operator, Programs, Reason, RedirectOp, Script, Target, Within,
    parse,
};

/// Program groups as a caller's policy would list them.
const PROGRAMS: Programs<'static> = Programs {
    shells: &["sh", "bash", "zsh", "dash", "eval"],
    runners: &[
        "env", "sudo", "doas", "timeout", "nice", "nohup", "xargs", "time",
    ],
};

fn script(line: &str) -> Script {
    parse(line, &PROGRAMS)
}

/// Each command's words, a dynamic one as `<dyn>`.
fn argvs(line: &str) -> Vec<Vec<String>> {
    script(line).commands.iter().map(words).collect()
}

fn words(command: &Command) -> Vec<String> {
    command
        .words
        .iter()
        .map(|word| word.value.clone().unwrap_or_else(|| "<dyn>".to_owned()))
        .collect()
}

fn reason(line: &str) -> Option<Reason> {
    script(line).unparsed.map(|unparsed| unparsed.reason)
}

fn kinds(line: &str) -> Vec<Construct> {
    script(line)
        .not_plain
        .iter()
        .map(|not_plain| not_plain.kind)
        .collect()
}

fn owned(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|row| row.iter().map(|word| (*word).to_owned()).collect())
        .collect()
}

/// An attack is unparsed for `expected`; its twin parses.
fn pair(attack: &str, twin: &str, expected: Reason) {
    assert_eq!(reason(attack), Some(expected), "attack {attack:?}");
    assert_eq!(reason(twin), None, "twin {twin:?}");
}

mod split {
    use super::*;

    #[test]
    fn five_separators_split_and_follow_their_command() {
        let parsed = script("a; b && c || d | e & f");
        let thens: Vec<Option<Operator>> =
            parsed.commands.iter().map(|command| command.then).collect();
        assert_eq!(
            thens,
            [
                Some(Operator::Semi),
                Some(Operator::And),
                Some(Operator::Or),
                Some(Operator::Pipe),
                Some(Operator::Background),
                None
            ]
        );
        assert_eq!(
            argvs("a; b && c || d | e & f"),
            owned(&[&["a"], &["b"], &["c"], &["d"], &["e"], &["f"]])
        );
        assert!(parsed.is_plain());
    }

    #[test]
    fn a_newline_is_a_semicolon_and_comments_vanish() {
        let parsed = script("echo ok # note\n\n# alone\nls -la");
        assert_eq!(
            argvs("echo ok # note\n\n# alone\nls -la"),
            owned(&[&["echo", "ok"], &["ls", "-la"]])
        );
        assert_eq!(parsed.commands[0].then, Some(Operator::Semi));
        assert!(parsed.is_plain());
    }

    #[test]
    fn a_long_and_or_chain_splits_in_order() {
        let line = (0..2000)
            .map(|i| format!("c{i}"))
            .collect::<Vec<_>>()
            .join(" && ");
        let parsed = script(&line);
        assert_eq!(parsed.unparsed, None);
        assert_eq!(parsed.commands.len(), 2000);
        assert_eq!(words(&parsed.commands[1999]), ["c1999"]);
        assert!(
            parsed.commands[..1999]
                .iter()
                .all(|command| command.then == Some(Operator::And))
        );
    }

    #[test]
    fn env_prefixes_are_assignments_not_words() {
        let parsed = script("FOO=1 BAR=\"x y\" make test");
        let command = &parsed.commands[0];
        let assignments: Vec<(&str, Option<&str>)> = command
            .assignments
            .iter()
            .map(|a| (a.name.as_str(), a.value.value.as_deref()))
            .collect();
        assert_eq!(assignments, [("FOO", Some("1")), ("BAR", Some("x y"))]);
        assert_eq!(command.name(), Some("make"));
        assert_eq!(command.argv(), Some(vec!["make", "test"]));
        assert!(parsed.is_plain());
    }

    #[test]
    fn assignments_alone_append_and_elements() {
        let parsed = script("x=1; y+=2; a[1]=3 cmd");
        assert!(parsed.commands[0].words.is_empty());
        assert_eq!(parsed.commands[0].assignments[0].name, "x");
        assert!(parsed.commands[1].assignments[0].append);
        assert_eq!(parsed.commands[2].assignments[0].name, "a[1]");
        assert_eq!(parsed.commands[2].name(), Some("cmd"));
    }

    #[test]
    fn an_array_value_is_never_literal() {
        let parsed = script("a=(1 2) cmd");
        assert_eq!(parsed.commands[0].assignments[0].value.value, None);
    }

    #[test]
    fn declarations_keep_their_words() {
        assert_eq!(
            argvs("declare -x A=1 B"),
            owned(&[&["declare", "-x", "A=1", "B"]])
        );
        assert_eq!(
            argvs("export PATH=/bin"),
            owned(&[&["export", "PATH=/bin"]])
        );
        assert_eq!(argvs("unset A B"), owned(&[&["unset", "A", "B"]]));
    }

    #[test]
    fn nested_commands_come_before_the_command_that_holds_them() {
        let parsed = script("cat \"$(ls *.md | head -1)\"");
        assert_eq!(
            argvs("cat \"$(ls *.md | head -1)\""),
            owned(&[&["ls", "*.md"], &["head", "-1"], &["cat", "<dyn>"]])
        );
        let within: Vec<Within> = parsed
            .commands
            .iter()
            .map(|command| command.within)
            .collect();
        assert_eq!(
            within,
            [Within::Substitution, Within::Substitution, Within::Top]
        );
        assert_eq!(parsed.commands[0].then, Some(Operator::Pipe));
        assert_eq!(parsed.commands[2].then, None);
    }

    #[test]
    fn every_construct_lists_its_commands() {
        let cases: &[(&str, Within, &[&str])] = &[
            ("(cd x && make)", Within::Subshell, &["cd", "make"]),
            ("{ a; b; }", Within::Compound, &["a", "b"]),
            (
                "if true; then rm a; else rm b; fi",
                Within::Compound,
                &["true", "rm", "rm"],
            ),
            ("for i in 1 2; do rm $i; done", Within::Compound, &["rm"]),
            (
                "while read l; do rm \"$l\"; done < list",
                Within::Compound,
                &["read", "rm"],
            ),
            ("f() { rm -rf /; }", Within::Compound, &["rm"]),
            ("case x in a) rm a;; esac", Within::Compound, &["rm"]),
            ("! rm a", Within::Compound, &["rm"]),
            ("echo `rm a`", Within::Substitution, &["rm"]),
            (
                "diff <(rm a) >(rm b)",
                Within::ProcessSubstitution,
                &["rm", "rm"],
            ),
        ];
        for (line, within, names) in cases {
            let parsed = script(line);
            let inner: Vec<&str> = parsed
                .commands
                .iter()
                .filter(|command| command.within == *within)
                .filter_map(Command::name)
                .collect();
            assert_eq!(&inner, names, "{line:?}");
            assert!(!parsed.is_plain(), "{line:?}");
        }
    }

    #[test]
    fn every_loop_kind_parses_and_lists_its_commands() {
        let cases: &[(&str, &[&str])] = &[
            ("for f in a b; do echo \"$f\"; done", &["echo"]),
            (
                "while read -r l; do grep pat \"$l\"; done < list",
                &["read", "grep"],
            ),
            ("until [ -f /tmp/ok ]; do sleep 1; done", &["sleep"]),
            ("for ((i=0; i<3; i++)); do echo \"$i\"; done", &["echo"]),
            (
                "for ((i=0; i<3; i++)); do mkdir \"d$i\" && rm -r \"d$i\"; done",
                &["mkdir", "rm"],
            ),
        ];
        for (line, names) in cases {
            let parsed = script(line);
            assert_eq!(parsed.unparsed, None, "{line:?}");
            let inner: Vec<&str> = parsed
                .commands
                .iter()
                .filter(|command| command.within == Within::Compound)
                .filter_map(Command::name)
                .collect();
            assert_eq!(&inner, names, "{line:?}");
        }
    }

    #[test]
    fn a_test_bracket_lists_the_substitutions_inside_it() {
        let parsed = script("[[ $(rm x) == y ]]");
        assert_eq!(
            parsed
                .commands
                .iter()
                .filter_map(Command::name)
                .collect::<Vec<_>>(),
            ["rm"]
        );
    }

    #[test]
    fn spans_point_at_the_text() {
        let line = "echo a > out.txt && ls -la";
        let parsed = script(line);
        assert_eq!(&line[parsed.commands[0].span.clone()], "echo a > out.txt");
        assert_eq!(&line[parsed.commands[1].span.clone()], "ls -la");
        let word = &parsed.commands[1].words[1];
        assert_eq!(&line[word.span.clone()], "-la");
    }

    #[test]
    fn an_empty_line_has_no_commands() {
        for line in ["", "   ", "\n\n", "# only a comment"] {
            let parsed = script(line);
            assert!(parsed.commands.is_empty(), "{line:?}");
            assert!(parsed.is_plain(), "{line:?}");
        }
    }
}

mod words {
    use super::*;

    #[test]
    fn quote_removal() {
        assert_eq!(
            argvs(r#"echo 'it''s' "a\"b" a\ b "\$HOME" '$HOME' \$HOME"#),
            owned(&[&["echo", "its", "a\"b", "a b", "$HOME", "$HOME", "$HOME"]])
        );
    }

    #[test]
    fn a_backslash_newline_joins_lines() {
        assert_eq!(argvs("echo a\\\nb"), owned(&[&["echo", "ab"]]));
        assert_eq!(argvs("echo a \\\nb"), owned(&[&["echo", "a", "b"]]));
        assert_eq!(argvs("ec\\\nho a"), owned(&[&["echo", "a"]]));
        // The name the shell runs is `rm`, not `r`.
        assert_eq!(script("r\\\nm -rf /").commands[0].name(), Some("rm"));
        assert!(script("echo {a\\\n,b}").commands[0].words[1].pattern);
    }

    #[test]
    fn ansi_c_strings_decode_and_stop_at_nul() {
        assert_eq!(
            argvs(r"echo $'\x41\n' $'\0rm' $'a\cA' $'\u00e9'"),
            owned(&[&["echo", "A\n", "", "a\u{1}", "é"]])
        );
    }

    #[test]
    fn expansions_are_dynamic() {
        for line in [
            "echo $X",
            "echo \"$X\"",
            "echo ${X:-y}",
            "echo $(date)",
            "echo `date`",
            "echo $((1+2))",
            "echo a$X",
        ] {
            let parsed = script(line);
            assert_eq!(
                parsed
                    .commands
                    .last()
                    .map(|command| command.words[1].value.clone()),
                Some(None),
                "{line:?}"
            );
            assert_eq!(parsed.unparsed, None, "{line:?}");
        }
    }

    #[test]
    fn a_translated_string_is_one_dynamic_word() {
        let parsed = script("echo $\"tr\" x");
        assert_eq!(argvs("echo $\"tr\" x"), owned(&[&["echo", "<dyn>", "x"]]));
        assert_eq!(parsed.commands[0].words[1].text, "$\"tr\"");
        assert!(kinds("echo $\"tr\"").contains(&Construct::Variable));
        assert!(kinds("echo a$\"tr\"").contains(&Construct::Variable));
    }

    #[test]
    fn patterns_are_marked_but_keep_their_text() {
        let parsed = script("echo *.rs a?b [ab] {a,b} {1..3} ~/x ~ '*' \\* {a} a=~ x");
        let marks: Vec<(String, bool)> = parsed.commands[0]
            .words
            .iter()
            .map(|word| (word.value.clone().unwrap_or_default(), word.pattern))
            .collect();
        let expected: Vec<(String, bool)> = [
            ("echo", false),
            ("*.rs", true),
            ("a?b", true),
            ("[ab]", true),
            ("{a,b}", true),
            ("{1..3}", true),
            ("~/x", true),
            ("~", true),
            ("*", false),
            ("*", false),
            ("{a}", false),
            // Bash expands a tilde after `=` in a word that looks like an assignment, even as an argument.
            ("a=~", true),
            ("x", false),
        ]
        .iter()
        .map(|(value, pattern)| ((*value).to_owned(), *pattern))
        .collect();
        assert_eq!(marks, expected);
        assert_eq!(parsed.commands[0].words[1].literal(), None);
        assert_eq!(parsed.commands[0].words[8].literal(), Some("*"));
        assert_eq!(parsed.commands[0].argv().map(|argv| argv.len()), Some(13));
    }
}

mod redirects {
    use super::*;

    #[test]
    fn each_redirect_keeps_its_descriptor_operator_and_target() {
        let parsed = script("cmd < in > out >> log 2>&1 &> all &>> more >| clob 3<&0 4>&- 5<&-");
        let shapes: Vec<(Option<u32>, RedirectOp, String)> = parsed.commands[0]
            .redirects
            .iter()
            .map(|redirect| {
                let target = match &redirect.target {
                    Target::Word(word) => word.text.clone(),
                    Target::Fd(fd) => format!("&{fd}"),
                    Target::Close => "-".to_owned(),
                    Target::Heredoc(heredoc) => heredoc.delimiter.clone(),
                };
                (redirect.fd, redirect.op, target)
            })
            .collect();
        let expected: Vec<(Option<u32>, RedirectOp, String)> = vec![
            (None, RedirectOp::Read, "in".to_owned()),
            (None, RedirectOp::Write, "out".to_owned()),
            (None, RedirectOp::Append, "log".to_owned()),
            (Some(2), RedirectOp::DupWrite, "&1".to_owned()),
            (None, RedirectOp::WriteAll, "all".to_owned()),
            (None, RedirectOp::AppendAll, "more".to_owned()),
            (None, RedirectOp::Clobber, "clob".to_owned()),
            (Some(3), RedirectOp::DupRead, "&0".to_owned()),
            (Some(4), RedirectOp::DupWrite, "-".to_owned()),
            (Some(5), RedirectOp::DupRead, "-".to_owned()),
        ];
        assert_eq!(shapes, expected);
        assert_eq!(words(&parsed.commands[0]), ["cmd"]);
    }

    #[test]
    fn file_says_what_a_redirect_opens() {
        let parsed = script("cmd < in > out >& file 2>&1");
        let files: Vec<Option<(Access, String)>> = parsed.commands[0]
            .redirects
            .iter()
            .map(|redirect| {
                redirect
                    .file()
                    .map(|(access, word)| (access, word.text.clone()))
            })
            .collect();
        assert_eq!(
            files,
            [
                Some((Access::Read, "in".to_owned())),
                Some((Access::Write, "out".to_owned())),
                Some((Access::Write, "file".to_owned())),
                None
            ]
        );
        assert_eq!(script("cat <<< text").commands[0].redirects[0].file(), None);
        assert_eq!(
            script("cat <<EOF\nx\nEOF").commands[0].redirects[0].file(),
            None
        );
    }

    #[test]
    fn only_dev_null_and_a_digit_descriptor_are_exempt() {
        for line in [
            "echo a >/dev/null",
            "echo a 2>/dev/null",
            "echo a &>/dev/null",
            "echo a >>/dev/null",
            "echo a 2>&1",
            "ls >&2",
            "ls 1<&0",
            "exec 3>&1",
        ] {
            assert!(script(line).is_plain(), "exempt {line:?}");
        }
        for line in [
            "echo a > out",
            "echo a 2>&-",
            "ls >& file",
            "echo a > \"/dev/null\"",
            "echo a > /dev/null2",
            "ls <<< x",
            "cat <<EOF\nx\nEOF",
            "echo a > $F",
        ] {
            assert_eq!(
                kinds(line),
                {
                    let mut expected = vec![Construct::Redirect];
                    if line.ends_with("$F") {
                        expected.insert(0, Construct::Variable);
                    }
                    expected
                },
                "not exempt {line:?}"
            );
        }
    }

    #[test]
    fn a_word_after_a_redirect_target_is_the_commands() {
        assert_eq!(argvs("echo > g b 2>>h c"), owned(&[&["echo", "b", "c"]]));
        assert_eq!(argvs(">f echo a"), owned(&[&["echo", "a"]]));
    }

    #[test]
    fn a_redirect_on_a_group_applies_to_each_command_in_it() {
        let parsed = script("{ a; b; } > f");
        assert_eq!(parsed.commands.len(), 2);
        for command in &parsed.commands {
            assert_eq!(command.redirects.len(), 1);
            assert_eq!(
                command.redirects[0]
                    .file()
                    .map(|(access, word)| (access, word.text.as_str())),
                Some((Access::Write, "f"))
            );
        }
    }

    #[test]
    fn a_substitution_in_a_target_is_listed() {
        let parsed = script("ls > $(f)");
        assert_eq!(
            parsed
                .commands
                .iter()
                .filter_map(Command::name)
                .collect::<Vec<_>>(),
            ["f", "ls"]
        );
    }

    #[test]
    fn heredocs_keep_their_body_and_what_follows_them() {
        let parsed = script("cat <<EOF | sh\n$(rm -rf x)\nEOF");
        assert_eq!(
            argvs("cat <<EOF | sh\n$(rm -rf x)\nEOF"),
            owned(&[&["rm", "-rf", "x"], &["cat"], &["sh"]])
        );
        assert_eq!(parsed.commands[1].then, Some(Operator::Pipe));
        let Target::Heredoc(heredoc) = &parsed.commands[1].redirects[0].target else {
            panic!("a heredoc")
        };
        assert_eq!(
            (
                heredoc.delimiter.as_str(),
                heredoc.body.as_str(),
                heredoc.expands
            ),
            ("EOF", "$(rm -rf x)\n", true)
        );
        // The shell reads its script from its input: data, so parsed.
        assert_eq!(parsed.unparsed, None);
    }

    #[test]
    fn a_quoted_heredoc_runs_nothing() {
        let parsed = script("cat <<'EOF' && rm x\n$(nope) `nope`\nEOF");
        assert_eq!(
            argvs("cat <<'EOF' && rm x\n$(nope) `nope`\nEOF"),
            owned(&[&["cat"], &["rm", "x"]])
        );
        assert_eq!(parsed.commands[0].then, Some(Operator::And));
        let Target::Heredoc(heredoc) = &parsed.commands[0].redirects[0].target else {
            panic!("a heredoc")
        };
        assert!(!heredoc.expands);
    }

    #[test]
    fn a_strip_heredoc_drops_leading_tabs() {
        let parsed = script("cat <<-EOF\n\tx\n\tEOF");
        let redirect = &parsed.commands[0].redirects[0];
        assert_eq!(redirect.op, RedirectOp::HeredocStrip);
        let Target::Heredoc(heredoc) = &redirect.target else {
            panic!("a heredoc")
        };
        assert_eq!(heredoc.body, "x\n");
    }

    #[test]
    fn backticks_in_an_expanding_heredoc_are_listed_once() {
        let line = "cat <<EOF\nx `rm -rf $d` \\`no\\` $(id) `a $(b)`\nEOF";
        let parsed = script(line);
        assert_eq!(parsed.unparsed, None);
        let mut names: Vec<&str> = parsed.commands.iter().filter_map(Command::name).collect();
        names.sort_unstable();
        assert_eq!(names, ["a", "b", "cat", "id", "rm"]);
        let rm = parsed
            .commands
            .iter()
            .find(|command| command.name() == Some("rm"))
            .map(|command| command.span.clone());
        assert_eq!(rm.map(|span| &line[span]), Some("rm -rf $d"));
    }
}

mod not_plain {
    use super::*;

    /// Each construct, and a twin without it that is plain.
    #[test]
    fn each_construct_and_its_plain_twin() {
        let cases: &[(&str, Construct, &str)] = &[
            ("echo $(date)", Construct::Substitution, "echo date"),
            ("echo `date`", Construct::Substitution, "echo '`date`'"),
            ("diff <(a) b", Construct::ProcessSubstitution, "diff a b"),
            ("echo $HOME", Construct::Variable, "echo '$HOME'"),
            ("echo ${HOME}", Construct::Variable, "echo \\${HOME}"),
            ("echo $\"tr\"", Construct::Variable, "echo \"tr\""),
            ("echo $((1+2))", Construct::Arithmetic, "echo '$((1+2))'"),
            ("(cd x && make)", Construct::Subshell, "cd x && make"),
            ("{ make; }", Construct::Compound, "make"),
            ("if a; then b; fi", Construct::Compound, "a && b"),
            ("[[ -f x ]] && b", Construct::Compound, "test -f x && b"),
            ("! a", Construct::Compound, "a"),
            ("echo a > out", Construct::Redirect, "echo a > /dev/null"),
            ("ls 2>&-", Construct::Redirect, "ls 2>&1"),
            ("ls <<< x", Construct::Redirect, "ls x"),
            ("a |& b", Construct::Operator, "a | b"),
            ("case x in a) b;; esac", Construct::Operator, "b"),
        ];
        for (line, construct, twin) in cases {
            assert!(
                kinds(line).contains(construct),
                "{line:?} has {construct:?}: {:?}",
                kinds(line)
            );
            assert_eq!(reason(line), None, "{line:?}");
            assert!(script(twin).is_plain(), "twin {twin:?}: {:?}", script(twin));
        }
    }

    #[test]
    fn pipe_all_and_case_end_are_still_listed_as_operators() {
        assert_eq!(script("a |& b").commands[0].then, Some(Operator::PipeAll));
        assert_eq!(
            script("case x in a) b;; esac").commands[0].then,
            Some(Operator::CaseEnd)
        );
    }
}

mod unparsed {
    use super::*;

    #[test]
    fn a_syntax_error() {
        pair("echo \"unterminated", "echo \"terminated\"", Reason::Syntax);
        pair("ls; ; ls", "ls; ls", Reason::Syntax);
        pair("a && b ||", "a && b || c", Reason::Syntax);
        pair("if true; then", "if true; then a; fi", Reason::Syntax);
        // The grammar refuses a here-string after a file redirect.
        pair("cmd < in <<< text", "cmd <<< text", Reason::Syntax);
    }

    #[test]
    fn a_nul_cuts_the_line() {
        let attack = script("ls\0; rm -rf /");
        assert_eq!(
            attack
                .unparsed
                .map(|unparsed| (unparsed.reason, unparsed.span)),
            Some((Reason::Syntax, 2..3))
        );
        assert_eq!(reason("ls; rm -rf /"), None);
    }

    #[test]
    fn a_word_after_a_redirect_on_a_group() {
        pair("{ ls; } 2>&1 x", "{ ls; } 2>&1", Reason::Syntax);
    }

    #[test]
    fn too_deep() {
        let deep = format!("{}x{}", "echo $(".repeat(300), ")".repeat(300));
        let shallow = format!("{}x{}", "echo $(".repeat(50), ")".repeat(50));
        pair(&deep, &shallow, Reason::TooDeep);
        let groups = format!("{}x{}", "( ".repeat(400), " )".repeat(400));
        assert_eq!(reason(&groups), Some(Reason::TooDeep));
    }

    #[test]
    fn eval() {
        pair("eval \"$x\"", "echo eval", Reason::Eval);
        pair("eval 'ls'", "ls", Reason::Eval);
        pair("builtin eval x", "builtin echo x", Reason::Eval);
        pair("sudo eval x", "sudo echo eval", Reason::Eval);
        pair("ls && eval x", "ls && echo x", Reason::Eval);
        pair("echo $(eval x)", "echo $(echo x)", Reason::Eval);
        pair(
            "cat <<EOF\n`eval $x`\nEOF",
            "cat <<EOF\n`echo $x`\nEOF",
            Reason::Eval,
        );
    }

    #[test]
    fn a_dynamic_command_name() {
        pair("$CMD arg", "ls $CMD", Reason::DynamicName);
        pair("\"$CMD\" arg", "ls \"$CMD\"", Reason::DynamicName);
        pair("${CMD:-ls}", "ls ${X:-y}", Reason::DynamicName);
        pair("`which ls` -la", "ls `which ls`", Reason::DynamicName);
        pair("$(echo rm) -rf x", "echo $(echo rm)", Reason::DynamicName);
        pair("x=1 $Y", "x=1 ls $Y", Reason::DynamicName);
        pair("* x", "ls *", Reason::DynamicName);
        pair("~/bin/tool", "/opt/bin/tool", Reason::DynamicName);
        pair("$\"cmd\"", "\"cmd\"", Reason::DynamicName);
        pair("(cd x; $C)", "(cd x; c)", Reason::DynamicName);
    }

    #[test]
    fn a_dynamic_name_after_a_runner() {
        pair("sudo $CMD", "sudo ls CMD", Reason::DynamicName);
        pair("env $X", "env ls X", Reason::DynamicName);
        pair("env FOO=1 $X", "env FOO=1 ls X", Reason::DynamicName);
        pair("sudo env $X", "sudo env ls X", Reason::DynamicName);
        pair("timeout 5 $CMD", "timeout 5 make CMD", Reason::DynamicName);
        pair("nice -n 5 $CMD", "nice -n 5 rm CMD", Reason::DynamicName);
        pair("sudo -u root $X", "sudo -u root ls X", Reason::DynamicName);
        pair(
            "sudo --user root $X",
            "sudo --user root ls X",
            Reason::DynamicName,
        );
        pair("sudo -- $X", "sudo -- ls X", Reason::DynamicName);
        pair("command $X", "command -v $X", Reason::DynamicName);
        pair("exec $X", "exec ls $X", Reason::DynamicName);
        pair("exec -a name $X", "exec -a name ls $X", Reason::DynamicName);
        pair("time $X", "time ls $X", Reason::DynamicName);
        pair("coproc $X", "coproc ls $X", Reason::DynamicName);
        pair("xargs $X", "xargs ls X", Reason::DynamicName);
        pair(
            "/usr/bin/sudo $X",
            "/usr/bin/sudo ls X",
            Reason::DynamicName,
        );
        pair("env -S \"$X\"", "env -S 'ls -la'", Reason::DynamicName);
        pair("sudo $OPTS ls", "sudo -n ls", Reason::DynamicName);
    }

    /// Runners a caller lists may take operands before the command they run, so a dynamic word anywhere after one
    /// may be that command. bash's own runners take the command as their first operand, so a dynamic word after
    /// it stays an argument.
    #[test]
    fn any_dynamic_word_after_a_listed_runner_may_be_the_command() {
        const OPERANDS_FIRST: Programs<'static> = Programs {
            shells: &["sh", "bash"],
            runners: &["ssh", "su", "chroot", "flock"],
        };
        let reason = |line: &str| {
            parse(line, &OPERANDS_FIRST)
                .unparsed
                .map(|unparsed| unparsed.reason)
        };
        for (attack, twin) in [
            ("ssh host \"$CMD\"", "ssh host ls"),
            ("ssh -p 22 host $CMD", "ssh -p 22 host uptime"),
            ("su root -c \"$X\"", "su root -c ls"),
            ("chroot /jail $X", "chroot /jail ls"),
            ("flock /tmp/l $X", "flock /tmp/l make"),
        ] {
            assert_eq!(
                reason(attack),
                Some(Reason::DynamicName),
                "attack {attack:?}"
            );
            assert_eq!(reason(twin), None, "twin {twin:?}");
        }
        for attack in [
            "sudo ls $CMD",
            "env FOO=1 ls $X",
            "sudo env ls $X",
            "timeout 5 make $CMD",
            "nice -n 5 rm $CMD",
            "sudo -u root ls $X",
            "sudo -- ls $X",
            "xargs ls $X",
            "/usr/bin/sudo ls $X",
        ] {
            assert_eq!(
                super::reason(attack),
                Some(Reason::DynamicName),
                "attack {attack:?}"
            );
        }
        for twin in [
            "exec ls $X",
            "exec -a name ls $X",
            "time ls $X",
            "coproc ls $X",
            "builtin echo $X",
            "command -v $X",
            "ls $X",
        ] {
            assert_eq!(super::reason(twin), None, "twin {twin:?}");
        }
    }

    /// A cluster of short options may end in one that takes a value: `-iu root` is `-i -u root`, and the
    /// command comes after `root`.
    #[test]
    fn an_option_cluster_may_take_a_value() {
        pair("sudo -iu root $X", "sudo -iu root ls", Reason::DynamicName);
        pair("sudo -Hu root $X", "sudo -Hu root ls", Reason::DynamicName);
        pair(
            "sudo -iu root eval x",
            "sudo -iu root echo eval",
            Reason::Eval,
        );
        pair(
            "sudo -nu root bash -c \"$X\"",
            "sudo -nu root bash -c 'ls'",
            Reason::DynamicScript,
        );
    }

    /// Each command position is checked once, so a chain of runners takes as many steps as it has words, not one
    /// per path through it.
    #[test]
    fn a_runner_chain_is_checked_once_per_word() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        for programs in [Programs::default(), PROGRAMS] {
            for runner in ["sudo ", "command "] {
                let line = runner.repeat(40) + "ls";
                let first = parse(&line, &programs).unparsed;
                assert_eq!(first, None, "{line:?}");
                assert_eq!(parse(&line, &programs).unparsed, first, "{line:?}");
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "{:?}",
            start.elapsed()
        );
    }

    /// Runners whose option values hold more runners make each of them search the rest of the line; past the step
    /// budget the command is unparsed, at once. The twin is the same tail behind two runners.
    #[test]
    fn a_command_past_the_step_budget_is_unparsed() {
        use std::time::{Duration, Instant};
        let tail = "-u a ".repeat(1_000) + "ls";
        let start = Instant::now();
        pair(
            &("sudo -u ".repeat(40) + &tail),
            &("sudo -u ".repeat(2) + &tail),
            Reason::DynamicName,
        );
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "{:?}",
            start.elapsed()
        );
    }

    #[test]
    fn a_dynamic_script_for_a_shell() {
        pair("sh -c \"$X\"", "sh -c 'make test'", Reason::DynamicScript);
        pair("bash -ec \"$X\"", "bash -ec 'ls'", Reason::DynamicScript);
        pair("/bin/sh -c $X", "/bin/sh -c ls", Reason::DynamicScript);
        pair(
            "bash -o pipefail -c \"$X\"",
            "bash -o pipefail -c 'ls'",
            Reason::DynamicScript,
        );
        pair(
            "bash -c -e \"$X\"",
            "bash -c -e 'ls'",
            Reason::DynamicScript,
        );
        pair(
            "bash +O extglob -c \"$X\"",
            "bash +O extglob -c 'ls'",
            Reason::DynamicScript,
        );
        pair(
            "bash --rcfile $F",
            "bash --rcfile rc",
            Reason::DynamicScript,
        );
        pair("bash -- $F", "bash -- build.sh", Reason::DynamicScript);
        pair("sh $SCRIPT", "sh build.sh", Reason::DynamicScript);
        pair("sh *.sh", "sh build.sh", Reason::DynamicScript);
        pair(
            "bash <(curl -s x)",
            "curl -s x | bash",
            Reason::DynamicScript,
        );
        pair("bash $OPT script", "bash -x script", Reason::DynamicScript);
        pair(
            "zsh -c \"$(curl x)\"",
            "zsh -c 'echo x'",
            Reason::DynamicScript,
        );
        // A literal script with dynamic positional parameters runs a known script.
        pair(
            "sh -c \"$X\" name",
            "sh -c 'echo \"$1\"' name $X",
            Reason::DynamicScript,
        );
    }

    #[test]
    fn a_shell_that_reads_its_input_has_no_script() {
        assert_eq!(reason("bash -s arg"), None);
        assert_eq!(reason("echo ls | sh"), None);
        assert_eq!(reason("sh"), None);
        assert_eq!(reason("sh -c"), None);
    }

    #[test]
    fn a_dynamic_script_for_source() {
        pair("source $f", "source ./env.sh", Reason::DynamicScript);
        pair(". \"$f\"", ". ./env.sh", Reason::DynamicScript);
        pair(". -- \"$f\"", ". -- ./env.sh", Reason::DynamicScript);
        pair("source <(curl x)", "curl x > f", Reason::DynamicScript);
        assert_eq!(reason("source"), None);
    }

    #[test]
    fn a_shell_behind_a_runner() {
        pair(
            "timeout 5 sh -c \"$X\"",
            "timeout 5 sh -c 'ls'",
            Reason::DynamicScript,
        );
        pair(
            "xargs sh -c \"$1\"",
            "xargs sh -c 'echo {}'",
            Reason::DynamicScript,
        );
        pair(
            "sudo bash <(curl x)",
            "sudo bash setup.sh",
            Reason::DynamicScript,
        );
        pair(
            "sudo -u root sh -c \"$X\"",
            "sudo -u root sh -c 'ls'",
            Reason::DynamicScript,
        );
        pair(
            "env bash -c \"$X\"",
            "env bash -c 'ls'",
            Reason::DynamicScript,
        );
        pair(
            "/usr/bin/env bash -c \"$X\"",
            "/usr/bin/env bash script.sh",
            Reason::DynamicScript,
        );
        pair(
            "command -p sh -c \"$X\"",
            "command -v sh",
            Reason::DynamicScript,
        );
        pair(
            "exec -a name sh -c \"$X\"",
            "exec -a name sh -c 'ls'",
            Reason::DynamicScript,
        );
        pair("sudo source $f", "sudo source ./f", Reason::DynamicScript);
    }

    #[test]
    fn shells_and_runners_are_the_callers_data() {
        let none = Programs::default();
        assert_eq!(parse("sh -c \"$X\"", &none).unparsed, None);
        assert_eq!(parse("sudo $X", &none).unparsed, None);
        // The builtins are known without it.
        assert_eq!(
            parse("eval x", &none)
                .unparsed
                .map(|unparsed| unparsed.reason),
            Some(Reason::Eval)
        );
        assert_eq!(
            parse("source $f", &none)
                .unparsed
                .map(|unparsed| unparsed.reason),
            Some(Reason::DynamicScript)
        );
        assert_eq!(
            parse("command $X", &none)
                .unparsed
                .map(|unparsed| unparsed.reason),
            Some(Reason::DynamicName)
        );
    }

    #[test]
    fn a_dynamic_argument_is_only_not_plain() {
        for line in [
            "cat \"$(ls *.md | head -1)\"",
            "rm -rf $DIR",
            "echo $(date)",
            "ls > $(f)",
            "cat <(ls)",
        ] {
            let parsed = script(line);
            assert_eq!(parsed.unparsed, None, "{line:?}");
            assert!(!parsed.is_plain(), "{line:?}");
        }
    }

    #[test]
    fn a_backslash_inside_a_heredoc_backtick() {
        pair(
            "cat <<EOF\n`a \\$b`\nEOF",
            "cat <<EOF\n`a $b`\nEOF",
            Reason::Syntax,
        );
        pair("cat <<EOF\n`a\nEOF", "cat <<EOF\n\\`a\nEOF", Reason::Syntax);
    }

    #[test]
    fn the_first_reason_found_is_reported_with_its_command() {
        let line = "ls && sh -c \"$X\" && eval y";
        let parsed = script(line);
        let unparsed = parsed.unparsed.expect("unparsed");
        assert_eq!(unparsed.reason, Reason::DynamicScript);
        assert_eq!(&line[unparsed.span], "sh -c \"$X\"");
    }
}

mod robust {
    use super::*;

    /// A small seeded generator, so a failure replays.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: usize) -> usize {
            usize::try_from(self.next() % u64::try_from(n).unwrap_or(1)).unwrap_or(0)
        }
    }

    const PIECES: &[&str] = &[
        " ", "\n", ";", "&&", "||", "|", "&", "|&", ";;", "(", ")", "{", "}", "$(", "`", "<(",
        ">(", "\"", "'", "\\", "$", "${", "$((", "))", "<", ">", ">>", "2>&1", ">&-", "<<EOF\n",
        "\nEOF\n", "<<-'X'\n", "<<<", "*", "?", "[", "~", "{a,b}", "=", "+=", "a", "ls", "sh",
        "-c", "eval", "sudo", "env", "source", ".", "if", "then", "fi", "for", "in", "do", "done",
        "case", "esac", "#", "\t", "$'\\x41'", "$\"t\"", "é", "\u{0}", "[[", "]]", "!",
    ];

    fn line(rng: &mut Rng, pieces: usize) -> String {
        (0..pieces)
            .map(|_| PIECES[rng.below(PIECES.len())])
            .collect()
    }

    /// Every span is a whole slice of the text, so a caller can index with it.
    fn spans_fit(line: &str, parsed: &Script) {
        let fits = |span: &std::ops::Range<usize>| line.get(span.clone()).is_some();
        for command in &parsed.commands {
            assert!(fits(&command.span), "{line:?}");
            assert!(
                command.words.iter().all(|word| fits(&word.span)),
                "{line:?}"
            );
        }
        assert!(
            parsed
                .not_plain
                .iter()
                .all(|not_plain| fits(&not_plain.span)),
            "{line:?}"
        );
        if let Some(unparsed) = &parsed.unparsed {
            assert!(fits(&unparsed.span), "{line:?}");
        }
    }

    #[test]
    fn random_lines_never_panic_and_parse_the_same_twice() {
        let mut rng = Rng(0x5eed_1234_abcd_ef01);
        for _ in 0..3000 {
            let pieces = 1 + rng.below(40);
            let text = line(&mut rng, pieces);
            let first = script(&text);
            assert_eq!(first, script(&text), "{text:?}");
            spans_fit(&text, &first);
        }
    }

    #[test]
    fn random_characters_never_panic() {
        let mut rng = Rng(0x0dd_ba11_cafe_f00d);
        for _ in 0..2000 {
            let len = rng.below(64);
            let text: String = (0..len)
                .map(|_| {
                    char::from_u32(u32::try_from(rng.below(0x3000)).unwrap_or(0)).unwrap_or('?')
                })
                .collect();
            let parsed = script(&text);
            spans_fit(&text, &parsed);
        }
    }

    #[test]
    fn huge_and_deep_lines_stay_bounded() {
        let cases = [
            "a | ".repeat(20_000) + "b",
            "a; ".repeat(20_000),
            "echo ".to_owned() + &"x".repeat(1 << 20),
            "(".repeat(5_000),
            "$(".repeat(5_000),
            "{ ".repeat(5_000),
            "`".repeat(5_000),
            "\"$(\"".repeat(2_000),
            "${".repeat(5_000),
            "a=(".repeat(2_000),
            "cat <<EOF\n".to_owned() + &"`a` ".repeat(5_000) + "\nEOF",
            "if a; then ".repeat(2_000),
            "! ".repeat(5_000) + "a",
            "sudo ".repeat(200) + "$X",
        ];
        for text in &cases {
            let parsed = script(text);
            spans_fit(text, &parsed);
        }
    }

    #[test]
    fn a_long_runner_chain_fails_closed() {
        let chain = "sudo ".repeat(200) + "ls";
        assert_eq!(reason(&chain), Some(Reason::DynamicName));
        assert_eq!(reason(&("sudo ".repeat(10) + "ls")), None);
    }
}

#[path = "grammar.rs"]
mod grammar;

#[path = "analyzers.rs"]
mod analyzers;
