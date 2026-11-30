use roda_core::{Params, parse, plan};
const RUN: &str = "```sh run\ntrue\n```\n";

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
        ("---\nroda: {matrix: {}}\n---", "reserved"),
        ("---\nroda: {loop: {}}\n---", "reserved"),
        ("---\nroda: {params: {X: 0.80}}\n---", "YAML string"),
        ("---\nroda: {params: {X: false}}\n---", "YAML string"),
        ("---\nroda: {params: {1X: x}}\n---", "invalid environment"),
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
    let book = parse(&format!("---\nroda: {{params: {{SITE: north, PATH: /bin}}}}\n---\n# A\nProduces:\n\n- `out/{{SITE}}`\n\n{RUN}\n# B\nProduces:\n\n- [south](out/south)\n\n{RUN}")).unwrap();
    let p = plan(&book, Some("a"), &Params::new()).unwrap();
    assert_eq!(p.jobs[0].outputs[0].to_str(), Some("out/north"));
    let overrides = Params::from([("SITE".into(), "south".into())]);
    assert!(
        plan(&book, Some("a"), &overrides)
            .unwrap_err()
            .message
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
            assert_eq!(p.jobs.len(), count);
            let edges: Vec<_> = p
                .edges
                .iter()
                .map(|(a, b)| (a.0.as_str(), b.0.as_str()))
                .collect();
            if target == "final" {
                assert_eq!(edges, [("other", "final"), ("sample-1", "final")]);
            } else {
                assert!(edges.is_empty());
            }
        }
    }
}
