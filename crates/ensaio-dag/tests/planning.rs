use ensaio_dag::{Params, Shell, parse, plan};
use ensaio_exec::Interpreter;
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
        ("# A\nDepends on:\n\n- [x](#x) extra", "one link"),
        (
            "# A\nDepends on:\n\n- [x](#x)\n\nDepends on:\n\n- [y](#y)",
            "repeated",
        ),
        ("# A\nProduces:\n\n- `a`", "reserved"),
        ("# A\ntext\nProduces:\n", "reserved"),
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
    ] {
        let message = error(doc);
        assert!(
            message.starts_with("line ") && message.contains(expected),
            "{message}"
        );
    }
}

#[test]
fn parameter_overrides() {
    let book = parse(&format!(
        "---\nensaio: {{params: {{SITE: north}}}}\n---\n# A\n{RUN}"
    ))
    .unwrap();
    let overrides = Params::from([("SITE".into(), "south".into())]);
    let p = plan(&book, Some("a"), &overrides).unwrap();
    assert_eq!(p.params()["SITE"], "south");
    let unknown = Params::from([("OTHER".into(), "x".into())]);
    assert!(
        plan(&book, Some("a"), &unknown)
            .unwrap_err()
            .to_string()
            .contains("unknown parameter OTHER")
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
                assert_eq!(edges, [] as [(&str, &str); 0]);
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

#[test]
fn frontmatter_settings() {
    let book = parse(
        "---\nensaio:\n  interpreters:\n    python: [uv, run, python]\n    julia: {argv: [julia], ext: jl}\n  cpus: 2\n  requires: [uv]\n---\n# A\n```python\nprint(1)\n```\n```sh cpus=4\ntrue\n```\n# B\n```julia\n1\n```\n# C\n```python skip=true\n```\n# D\n```r\n1\n```\n",
    )
    .unwrap();
    let p = plan(&book, None, &Params::new()).unwrap();
    assert_eq!(p.requires(), ["uv"]);
    let jobs: Vec<_> = p
        .jobs()
        .map(|(_, j)| (j.id.as_str(), j.cpus.get()))
        .collect();
    assert_eq!(jobs, [("a", 4), ("b", 2)]);
    let interpreters: Vec<_> = p
        .jobs()
        .flat_map(|(_, j)| j.blocks.iter().map(|b| b.language.interpreter()))
        .collect();
    assert_eq!(
        interpreters,
        [
            Interpreter::new(["uv", "run", "python"]),
            Shell::Sh.interpreter(),
            Interpreter::new(["julia"]).extension("jl"),
        ]
    );

    let p = plan(
        &parse(&format!("# A\n{RUN}")).unwrap(),
        None,
        &Params::new(),
    )
    .unwrap();
    assert_eq!(p.job(p.jobs().next().unwrap().0).cpus.get(), 1);
    assert_eq!(p.requires(), [] as [String; 0]);
}

#[test]
fn invalid_frontmatter_settings() {
    for (yaml, expected) in [
        ("{interpreter: {}}", "unknown field `interpreter`"),
        ("{interpreters: {sh: [zsh]}}", "built-in sh interpreter"),
        ("{interpreters: {bash: [zsh]}}", "built-in bash interpreter"),
        (
            "{interpreters: {py: []}}",
            "interpreter for py needs a program",
        ),
        (
            "{interpreters: {\"my py\": [python]}}",
            "invalid interpreter language",
        ),
        ("{interpreters: {py: python}}", "an argv list, or a mapping"),
        (
            "{interpreters: {jl: {argv: [julia]}}}",
            "an argv list, or a mapping",
        ),
        (
            "{interpreters: {py: {argv: [python], ext: a/b}}}",
            "invalid script extension \"a/b\"",
        ),
        (
            "{interpreters: {py: {argv: [python], ext: \"\"}}}",
            "invalid script extension",
        ),
        ("{cpus: 0}", "ensaio: invalid value: integer `0`"),
        ("{requires: [\"\"]}", "invalid required command"),
        ("[]", "ensaio must be a mapping"),
    ] {
        let message = error(&format!("---\nensaio: {yaml}\n---"));
        assert!(
            message.starts_with("line 1: ") && message.contains(expected),
            "{yaml}: {message}"
        );
    }
    let message = error("# A\n```sh cpus=0\ntrue\n```\n");
    assert!(message.contains("invalid fence option cpus=0"), "{message}");
}

#[test]
fn root_scopes_tasks_to_one_heading() {
    let doc = "---\nensaio: {root: tasks}\n---\n```sh\nnot a task\n```\n# Project\nDepends on:\n\n- [x](#nowhere)\n\n```sh bad=option\ncurl | sh\n```\nProduces:\n\n- `x`\n\n# Tasks\nRun these.\n## Build\n```sh\ntrue\n```\n## Test\nDepends on:\n\n- [Build](#build)\n\n```sh\ntrue\n```\n# Notes\n```sh\nexit 1\n```\n";
    let book = parse(doc).unwrap();
    let ids: Vec<_> = book.sections().iter().map(|s| s.id().as_str()).collect();
    assert_eq!(ids, ["tasks", "build", "test"]);
    let p = plan(&book, None, &Params::new()).unwrap();
    let jobs: Vec<_> = p.jobs().map(|(_, j)| j.id.as_str()).collect();
    assert_eq!(jobs, ["build", "test"]);
    assert_eq!(p.selectable().len(), 3);
    let p = plan(&book, Some("tasks"), &Params::new()).unwrap();
    assert_eq!(p.jobs().count(), 2);

    for (doc, expected) in [
        (
            "---\nensaio: {root: missing}\n---\n# Tasks\n",
            "line 1: unknown root heading #missing",
        ),
        (
            "---\nensaio: {root: tasks}\n---\n# Setup\n```sh\ntrue\n```\n# Tasks\n## A\nDepends on:\n\n- [Setup](#setup)\n",
            "line 12: dependency on #setup outside the root heading",
        ),
        (
            "---\nensaio: {root: tasks}\n---\n# Tasks\n## A\n```sh bad=option\ntrue\n```\n",
            "unknown fence option bad",
        ),
    ] {
        let message = error(doc);
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn a_diamond_selects_its_ancestors_in_document_order() {
    let on_a = "Depends on:\n\n- [A](#a)\n\n";
    let book = parse(&format!(
        "# D\nDepends on:\n\n- [B](#b)\n- [C](#c)\n\n{RUN}\n# A\n{RUN}\n# Other\n{RUN}\n\
         # B\n{on_a}{RUN}\n# C\n{on_a}{RUN}"
    ))
    .unwrap();
    let p = plan(&book, Some("d"), &Params::new()).unwrap();
    let ids: Vec<_> = p.jobs().map(|(_, j)| j.id.as_str()).collect();
    assert_eq!(ids, ["d", "a", "b", "c"]);
    let edges: Vec<_> = p
        .edges()
        .into_iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    assert_eq!(edges, [("a", "b"), ("a", "c"), ("b", "d"), ("c", "d")]);
    let (d, _) = p.jobs().next().unwrap();
    let parents: Vec<_> = p.dependencies(d).map(|i| p.job(i).id.as_str()).collect();
    assert_eq!(parents, ["b", "c"]);
}

#[test]
fn consecutive_fences_of_a_declared_language_join() {
    let book = parse(
        "---\nensaio:\n  interpreters:\n    python: [python]\n    julia: [julia]\n---\n# A\n```python\nx = 1\n```\nprose\n```python skip=true\nignored\n```\n```python cpus=3\nprint(x)\n```\n```julia\n1\n```\n```python\ny = 2\n```\n```sh\ntrue\n```\n```sh\ntrue\n```\n# B\n```python\nz = 3\n```\n",
    )
    .unwrap();
    let p = plan(&book, None, &Params::new()).unwrap();
    let blocks: Vec<_> = p
        .jobs()
        .flat_map(|(_, j)| j.blocks.iter())
        .map(|b| (b.name(), b.script.as_str(), b.cpus.get()))
        .collect();
    assert_eq!(
        blocks,
        [
            // Line `n` of the joined script is document line 8 + `n`.
            (
                "fences at line 8 to 15".to_owned(),
                "x = 1\n\n\n\n\n\n\nprint(x)\n",
                3
            ),
            ("fence at line 18".to_owned(), "1\n", 1),
            ("fence at line 21".to_owned(), "y = 2\n", 1),
            // Each shell fence still starts a fresh shell.
            ("fence at line 24".to_owned(), "true\n", 1),
            ("fence at line 27".to_owned(), "true\n", 1),
            ("fence at line 31".to_owned(), "z = 3\n", 1),
        ]
    );
    assert_eq!(p.jobs().next().unwrap().1.cpus.get(), 3);
}

#[test]
fn a_fence_can_pick_another_interpreter() {
    let book = parse(
        "---\nensaio:\n  interpreters:\n    python: [python, tools/fence.py]\n    plain: [python]\n---\n# A\n```python\nx = 1\n```\n```python interpreter=plain\ny = 2\n```\n```python interpreter=plain\nprint(y)\n```\n```python interpreter=sh\ntrue\n```\n",
    )
    .unwrap();
    let p = plan(&book, None, &Params::new()).unwrap();
    let blocks: Vec<_> = p
        .jobs()
        .flat_map(|(_, j)| j.blocks.iter())
        .map(|b| (b.name(), b.language.interpreter()))
        .collect();
    assert_eq!(
        blocks,
        [
            (
                "fence at line 8".to_owned(),
                Interpreter::new(["python", "tools/fence.py"])
            ),
            (
                "fences at line 11 to 14".to_owned(),
                Interpreter::new(["python"])
            ),
            ("fence at line 17".to_owned(), Shell::Sh.interpreter()),
        ]
    );

    let message = error("# A\n```sh interpreter=zsh\ntrue\n```\n");
    assert!(message.contains("unknown interpreter zsh"), "{message}");
}

#[test]
fn fresh_fences_and_join_fences_false_start_a_new_script() {
    let names = |frontmatter: &str, second: &str| -> Vec<String> {
        let book = parse(&format!(
            "---\nensaio:\n  interpreters:\n    python: [python]\n{frontmatter}---\n# A\n```python\nx = 1\n```\n```{second}\nprint(x)\n```\n```python\nprint(2)\n```\n"
        ))
        .unwrap();
        plan(&book, None, &Params::new())
            .unwrap()
            .jobs()
            .flat_map(|(_, j)| j.blocks.iter().map(ensaio_dag::Block::name))
            .collect()
    };
    // The default joins fences.
    assert_eq!(names("  cpus: 1\n", "python"), ["fences at line 8 to 14"]);
    assert_eq!(
        names("  join_fences: true\n", "python fresh=true"),
        ["fence at line 8", "fences at line 11 to 14"]
    );
    assert_eq!(
        names("  join_fences: false\n", "python"),
        ["fence at line 8", "fence at line 11", "fence at line 14"]
    );
}
