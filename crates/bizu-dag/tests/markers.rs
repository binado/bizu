use bizu_dag::{Params, Plan, parse, plan};

fn planned(doc: &str) -> Plan {
    plan(&parse(doc).unwrap(), None, &Params::new()).unwrap()
}

fn error(doc: &str) -> String {
    parse(doc)
        .and_then(|b| plan(&b, None, &Params::new()))
        .unwrap_err()
        .to_string()
}

fn edges(plan: &Plan) -> Vec<(String, String)> {
    plan.edges()
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

fn config(plan: &Plan, id: &str) -> Option<String> {
    let (index, _) = plan.jobs().find(|(_, j)| j.id.as_str() == id).unwrap();
    plan.config(index, &[]).unwrap().map(|r| r.text)
}

const BODY: &str = "# Data\n```sh\ntrue\n```\n";

#[test]
fn labels_can_be_renamed() {
    let doc = format!(
        "---\nbizu:\n  markers:\n    depends: {{label: \"Requires:\"}}\n    config: {{label: \"Parâmetros:\"}}\n---\n{BODY}# Fit\nRequires:\n\n- [Data](#data)\n\nParâmetros:\n\n```toml\nx = 1\n```\n```sh\ntrue\n```\n"
    );
    let p = planned(&doc);
    assert_eq!(edges(&p), [("data".into(), "fit".into())]);
    assert_eq!(config(&p, "fit").as_deref(), Some("x = 1\n"));
}

#[test]
fn the_default_labels_are_prose_once_renamed() {
    let doc = format!(
        "---\nbizu: {{markers: {{depends: {{label: \"Requires:\"}}}}}}\n---\n{BODY}# Fit\nDepends on:\n\n- [Data](#data)\n\n```sh\ntrue\n```\n"
    );
    assert_eq!(edges(&planned(&doc)), Vec::<(String, String)>::new());
}

#[test]
fn marker_headings_belong_to_the_section_above() {
    let doc = format!(
        "---\nbizu:\n  markers:\n    depends: {{heading: Dependencies}}\n    config: {{heading: Parameters}}\n---\n{BODY}# Fit\n```sh\ntrue\n```\n## Dependencies\n\nWhat the fit reads:\n\n- [Data](#data)\n\n## Parameters\n\nThe values used:\n\n```json\n{{\"x\": 1}}\n```\n"
    );
    let p = planned(&doc);
    assert_eq!(edges(&p), [("data".into(), "fit".into())]);
    assert!(config(&p, "fit").unwrap().contains("\"x\": 1"));
    // Marker headings are neither jobs nor targets.
    let ids: Vec<_> = p.selectable().iter().map(ToString::to_string).collect();
    assert_eq!(ids, ["data", "fit"]);
    let book = parse(&doc).unwrap();
    assert!(plan(&book, Some("parameters"), &Params::new()).is_err());
}

#[test]
fn invalid_markers() {
    let markers = |yaml: &str| error(&format!("---\nbizu: {{markers: {yaml}}}\n---\n{BODY}"));
    for (yaml, expected) in [
        ("{depends: {label: Requires}}", "invalid marker Requires"),
        ("{depends: {label: \"Produces:\"}}", "invalid marker"),
        ("{depends: {label: \" Requires:\"}}", "invalid marker"),
        ("{depends: {label: \"Two\\nlines:\"}}", "invalid marker"),
        ("{depends: {label: \":\"}}", "invalid marker"),
        ("{config: {heading: \" \"}}", "invalid marker"),
        ("{config: {label: \"Depends on:\"}}", "invalid marker"),
        ("{skip: {label: \"Skip:\"}}", "unknown field"),
        ("{config: {title: X}}", "unknown variant"),
    ] {
        let message = markers(yaml);
        assert!(message.contains(expected), "{yaml}: {message}");
    }
}

#[test]
fn marker_heading_errors() {
    let front = "---\nbizu:\n  markers:\n    depends: {heading: Dependencies}\n    config: {heading: Parameters}\n---\n";
    for (body, expected) in [
        ("# Parameters\n```toml\nx = 1\n```\n", "needs a heading"),
        (
            "# A\n## Parameters\n- x\n",
            "Parameters heading requires a toml or json fence",
        ),
        (
            "# A\n## Dependencies\n```toml\nx = 1\n```\n",
            "Dependencies heading requires a bullet list",
        ),
        (
            "# A\n## Parameters\n```toml\nx = 1\n```\n```sh\ntrue\n```\n",
            "Parameters heading must hold one fence or list",
        ),
        (
            "# A\n## Parameters\n```toml\nx = 1\n```\n### More\n",
            "Parameters heading cannot have subheadings",
        ),
        (
            "# A\n## Parameters\n```toml\nx = 1\n```\n## Parameters\n```toml\nx = 2\n```\n",
            "repeated Parameters heading",
        ),
    ] {
        let message = error(&format!("{front}{body}"));
        assert!(
            message.starts_with("line ") && message.contains(expected),
            "{body:?}: {message}"
        );
    }
}
