use ensaio_core::{Params, parse, plan};
const RUN: &str = "```sh\ntrue\n```\n";

fn error(doc: &str) -> String {
    parse(doc)
        .and_then(|b| plan(&b, None, &Params::new()))
        .unwrap_err()
        .to_string()
}

#[test]
fn declarations_and_invalid_graphs() {
    for (doc, expected) in [
        ("# A\ntext\nDepends on:\n", "standalone"),
        ("# A\nDepends on:\n\n1. [x](#x)", "bullet list"),
        ("# A\nDepends on:\n\n- `x`", "invalid Depends on:"),
        ("# A\nProduces:\n\n- [x](a) extra", "one link"),
        ("# A\nProduces:\n\n- `a`\n\nProduces:\n\n- `b`", "repeated"),
        ("# A\nProduces:\n\n- `a`", "requires a run fence"),
        ("# A\nFor each:\n", "reserved"),
        ("---\nensaio: {matrix: {}}\n---", "reserved"),
        ("---\nensaio: {loop: {}}\n---", "reserved"),
        ("---\nensaio: {params: {X: 0.80}}\n---", "YAML string"),
        ("---\nensaio: {params: {X: false}}\n---", "YAML string"),
        ("---\nensaio: {params: {1X: x}}\n---", "invalid environment"),
        ("# A\nDepends on:\n\n- [B](#b)", "unknown heading"),
        (
            "# A\nDepends on:\n\n- [B](#b)\n\n# B\nDepends on:\n\n- [A](#a)",
            "cycle",
        ),
        ("# A\n## B\nDepends on:\n\n- [A](#a)", "enclosing"),
        (&format!("# A\n{RUN}\n## B\n{RUN}"), "descendants"),
        (
            &format!("# A\nDepends on:\n\n- [B](#b)\n\n## B\n{RUN}"),
            "structural group",
        ),
        (&format!("# A\nProduces:\n\n- `../a`\n\n{RUN}"), "outside"),
        (
            &format!("# A\nProduces:\n\n- `{{X}}`\n\n{RUN}"),
            "unknown parameter",
        ),
    ] {
        let message = error(doc);
        assert!(
            message.starts_with("line ") && message.contains(expected),
            "{message}"
        );
    }
}

#[test]
fn parameters_and_collisions() {
    let book = parse(&format!("---\nensaio: {{params: {{SITE: north, PATH: /bin}}}}\n---\n# A\nProduces:\n\n- `out/{{SITE}}`\n\n{RUN}\n# B\nProduces:\n\n- [south](out/south)\n\n{RUN}")).unwrap();
    let p = plan(&book, Some("a"), &Params::new()).unwrap();
    assert_eq!(
        p.jobs().next().unwrap().1.outputs[0].to_string(),
        "out/north"
    );
    let overrides = Params::from([("SITE".into(), "south".into())]);
    assert!(
        plan(&book, Some("a"), &overrides)
            .unwrap_err()
            .to_string()
            .contains("already declared")
    );
}

#[test]
fn nested_targets_duplicates_and_order() {
    let job = |name| format!("### {name}\n{RUN}\n");
    let a = job("Sample");
    let b = job("Other!");
    for children in [format!("{a}{b}"), format!("{b}{a}")] {
        let book = parse(&format!(
            "# Sample\n\n## Group\n{children}# Final\nDepends on:\n\n- [all](#group)\n\n{RUN}"
        ))
        .unwrap();
        for (target, count) in [("group", 2), ("sample-1", 1), ("final", 3)] {
            let p = plan(&book, Some(target), &Params::new()).unwrap();
            assert_eq!(p.jobs().count(), count);
            let edges: Vec<_> = p
                .edges()
                .into_iter()
                .map(|(a, b)| (a.as_str(), b.as_str()))
                .collect();
            if target == "final" {
                assert_eq!(edges, [("other", "final"), ("sample-1", "final")]);
            } else {
                assert!(edges.is_empty());
            }
        }
    }
}

#[test]
fn thematic_breaks_are_not_frontmatter() {
    let book = parse(&format!(
        "---\nensaio: {{params: {{X: kept}}}}\n---\n# A\n{RUN}\n---\ntitle: z\n---\n\n---\n# B\n---\n{RUN}"
    ))
    .unwrap();
    let p = plan(&book, None, &Params::new()).unwrap();
    assert_eq!(p.params()["X"], "kept");
    let jobs: Vec<_> = p
        .jobs()
        .map(|(_, j)| (j.id.as_str(), j.line.number()))
        .collect();
    assert_eq!(jobs, [("a", 4), ("b", 14)]);
}

#[test]
fn opening_thematic_break_without_frontmatter() {
    for doc in [
        format!("---\n\n# A\n{RUN}\n---\n"),
        format!("---\n# A\n{RUN}"),
    ] {
        let book = parse(&doc).unwrap();
        assert_eq!(book.sections()[0].id().as_str(), "a");
    }
    let crlf = parse("---\r\nensaio: {params: {X: a}}\r\n---\r\n# A\r\n").unwrap();
    assert_eq!(crlf.sections()[0].line().number(), 4);
}

#[test]
fn command_line_errors_have_no_document_line() {
    let book = parse(&format!("# A\n{RUN}")).unwrap();
    let overrides = Params::from([("X".into(), "1".into())]);
    for (fragment, params, expected) in [
        (None, &overrides, "unknown parameter X"),
        (Some("nope"), &Params::new(), "unknown heading #nope"),
    ] {
        let e = plan(&book, fragment, params).unwrap_err();
        assert_eq!(e.to_string(), expected);
    }
}

#[test]
fn thematic_breaks_keep_every_section_and_fence() {
    for (doc, expected) in [
        (
            format!("# A\n{RUN}\n---\n# B\n{RUN}\n---\n# C\n{RUN}"),
            vec![("a", 1), ("b", 7), ("c", 13)],
        ),
        // A block that does not open at byte 0 is not frontmatter.
        (format!("\n---\n# A\n{RUN}\n---\n"), vec![("a", 3)]),
        // A fence marker inside the YAML does not open a fence in the body.
        (
            format!("---\nnote: |\n  ```\n---\n# A\n{RUN}"),
            vec![("a", 5)],
        ),
    ] {
        let book = parse(&doc).unwrap();
        let p = plan(&book, None, &Params::new()).unwrap();
        let jobs: Vec<_> = p
            .jobs()
            .map(|(_, j)| (j.id.as_str(), j.line.number()))
            .collect();
        assert_eq!(jobs, expected, "{doc}");
    }
}

#[test]
fn yaml_scalars_and_keys() {
    let book = parse("---\nensaio: {params: {X: yes, Z: on}}\n---").unwrap();
    let p = plan(&book, None, &Params::new()).unwrap();
    assert_eq!((&*p.params()["X"], &*p.params()["Z"]), ("yes", "on"));

    for (yaml, expected) in [
        ("{X: 0755}", "YAML string"),
        ("{Y: 1}", "Y requires a YAML string"),
        ("{1: x}", "invalid environment parameter \"1\""),
        ("{\"\": x}", "invalid environment"),
    ] {
        let message = error(&format!("---\nensaio: {{params: {yaml}}}\n---"));
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn malformed_yaml_is_reported_on_one_line() {
    let message = error("---\nensaio: [\n---\n# A\n");
    assert!(
        message.starts_with("line 1: ") && message.contains("column"),
        "{message}"
    );
    assert!(!message.contains('\n'), "{message}");
}

#[test]
fn empty_frontmatter_declares_no_parameters() {
    for doc in ["---\n---\n", "---\n# comment\n---\n"] {
        let book = parse(&format!("{doc}# A\n{RUN}")).unwrap();
        let p = plan(&book, None, &Params::new()).unwrap();
        assert!(p.params().is_empty(), "{doc}");
        assert_eq!(p.jobs().count(), 1, "{doc}");
    }
}

#[test]
fn fence_header_options() {
    let book = parse(
        "```sh skip=true\nignored\n```\n\n# A\n```sh skip=false\ntrue\n```\n\n# B\n```bash skip=true\nfalse\n```\n\n# C\n```python\nprint(1)\n```\n",
    )
    .unwrap();
    let p = plan(&book, None, &Params::new()).unwrap();
    let ids: Vec<_> = p.jobs().map(|(_, j)| j.id.as_str()).collect();
    assert_eq!(ids, ["a"]);

    for (header, expected) in [
        ("sh run", "invalid fence option run"),
        ("sh skip=yes", "invalid fence option skip=yes"),
        ("bash foo=bar", "unknown fence option foo"),
        ("sh skip=true skip=false", "repeated fence option skip"),
    ] {
        let message = error(&format!("# A\n```{header}\ntrue\n```\n"));
        assert!(message.contains(expected), "{header}: {message}");
    }
}
