//! The pinned tree-sitter runtime loads the pinned bash grammar: a grammar built for an ABI the runtime doesn't
//! support fails `set_language`, so a bump of either crate that breaks the pair fails here, not in an analyzer.

#[test]
fn the_runtime_loads_the_bash_grammar_and_parses_a_command_line() {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_bash::LANGUAGE.into())
        .expect("the bash grammar's ABI is one the runtime supports");
    let tree = parser
        .parse("git status && ls -la", None)
        .expect("a parse tree");
    let root = tree.root_node();
    assert_eq!(root.kind(), "program");
    assert!(!root.has_error(), "{}", root.to_sexp());
}
