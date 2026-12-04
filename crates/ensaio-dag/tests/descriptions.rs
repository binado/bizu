use ensaio_dag::parse;

fn descriptions(doc: &str) -> Vec<Option<String>> {
    parse(doc)
        .unwrap()
        .sections()
        .iter()
        .map(|s| s.description().map(str::to_owned))
        .collect()
}

#[test]
fn first_paragraph_under_a_heading_describes_it() {
    let doc = "# A\n\nFits the model.\n\nA second paragraph.\n\n## B\n\n## C\n\nText.\n";
    assert_eq!(
        descriptions(doc),
        [Some("Fits the model.".into()), None, Some("Text.".into())]
    );
}

#[test]
fn paragraph_after_another_node_is_not_a_description() {
    for doc in [
        "# A\n\n```sh\ntrue\n```\n\nAfter the fence.\n",
        "# A\n\n- item\n\nAfter the list.\n",
        "# A\n\n> quote\n\nAfter the quote.\n",
        "# A\n\nDepends on:\n\n- [B](#b)\n\nAfter the label.\n\n# B\n",
        "# A\n\nNote:\n\nAfter a label with nothing to annotate.\n",
    ] {
        assert_eq!(descriptions(doc)[0], None, "{doc}");
    }
}

#[test]
fn a_label_is_not_a_description() {
    let doc =
        "# A\n\nProduces:\n\n- `out`\n\n```sh\ntrue\n```\n\n# B\n\nDepends on:\n\n- [A](#a)\n";
    assert_eq!(descriptions(doc), [None, None]);
}

#[test]
fn syntax_is_rendered_as_plain_text() {
    let doc = "# A\n\nRuns `make all` on the\n*cleaned*  [data\nset](https://example.org/x), see [B](#b).\n\n# B\n";
    assert_eq!(
        descriptions(doc)[0].as_deref(),
        Some("Runs make all on the cleaned data set, see B.")
    );
}

#[test]
fn reference_links_use_definitions_from_anywhere_in_the_document() {
    let doc = "# A\n\nUses [cleaned data][data].\n\n# B\n\n[data]: https://example.org/x\n";
    assert_eq!(descriptions(doc)[0].as_deref(), Some("Uses cleaned data."));
}

#[test]
fn text_before_the_first_heading_describes_nothing() {
    assert_eq!(descriptions("Intro.\n\n# A\n"), [None]);
}
