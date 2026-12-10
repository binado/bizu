use bizu_dag::{Override, Params, Plan, Resolved, parse, plan};
use std::path::Path;

const DOC: &str = r#"---
bizu: {params: {RUN: base}}
---
# Methods

Config:

```toml
seed = 42
data_dir = "data/${env:RUN}"

[solver]
steps = 10_000
tol = 0.5
```

## Fit

### Baseline

```sh
true
```

### Pilot

Config:

```json
{"solver": {"steps": 100}}
```

```sh
true
```

# Clean

```sh
true
```
"#;

fn planned(doc: &str, overrides: &Params) -> Plan {
    plan(&parse(doc).unwrap(), None, overrides).unwrap()
}

fn config(plan: &Plan, id: &str, overrides: &[Override]) -> Option<Resolved> {
    let (index, _) = plan.jobs().find(|(_, j)| j.id.as_str() == id).unwrap();
    plan.config(index, overrides).unwrap()
}

fn text(plan: &Plan, id: &str, overrides: &[Override]) -> String {
    config(plan, id, overrides).unwrap().text
}

fn error(doc: &str) -> String {
    parse(doc)
        .and_then(|b| plan(&b, None, &Params::new()))
        .unwrap_err()
        .to_string()
}

#[test]
fn sections_inherit_and_refine_the_layers_of_their_ancestors() {
    let p = planned(DOC, &Params::new());
    assert_eq!(
        text(&p, "baseline", &[]),
        "seed = 42\ndata_dir = \"data/base\"\n\n[solver]\nsteps = 10000\ntol = 0.5\n"
    );
    // The innermost layer decides the format.
    let pilot = config(&p, "pilot", &[]).unwrap();
    assert_eq!(pilot.format.extension(), "json");
    assert!(pilot.text.contains("\"steps\": 100"), "{}", pilot.text);
    assert!(pilot.text.contains("\"tol\": 0.5"), "{}", pilot.text);
    assert_eq!(config(&p, "clean", &[]), None);
}

#[test]
fn config_paths_and_the_job_environment() {
    let p = planned(DOC, &Params::new());
    let dir = Path::new("/doc");
    let paths: Vec<_> = p.jobs().map(|(_, j)| j.config_path(dir)).collect();
    assert_eq!(
        paths,
        [
            Some("/doc/.bizu/config/baseline.toml".into()),
            Some("/doc/.bizu/config/pilot.json".into()),
            None,
        ]
    );
}

#[test]
fn overrides_merge_over_every_layer_in_order() {
    let p = planned(DOC, &Params::from([("RUN".into(), "prod".into())]));
    let file = tempfile::Builder::new().suffix(".toml").tempfile().unwrap();
    std::fs::write(file.path(), "seed = 7\n[solver]\ntol = 0.25\n").unwrap();
    let overrides = [
        Override::from_arg(file.path().to_str().unwrap()).unwrap(),
        Override::from_arg("solver.tol=0.125").unwrap(),
        Override::from_arg("name=pilot").unwrap(),
    ];
    assert_eq!(
        text(&p, "baseline", &overrides),
        "seed = 7\ndata_dir = \"data/prod\"\nname = \"pilot\"\n\n[solver]\nsteps = 10000\ntol = 0.125\n"
    );
    // An inline value parses in the job's own format.
    let pilot = text(
        &p,
        "pilot",
        &[Override::from_arg("solver.steps=[1, 2]").unwrap()],
    );
    assert!(
        pilot.contains("\"steps\": [\n      1,\n      2\n    ]"),
        "{pilot}"
    );
}

#[test]
fn invalid_overrides_and_references() {
    for (arg, expected) in [
        ("a..b=1", "empty segment"),
        ("config.yaml", "expected a .toml or .json file"),
        ("missing.toml", "missing.toml"),
    ] {
        let message = Override::from_arg(arg).unwrap_err();
        assert!(message.contains(expected), "{message}");
    }
    let p = planned(
        "# A\nConfig:\n\n```toml\nx = \"${env:BIZU_TEST_UNSET}\"\n```\n```sh\ntrue\n```\n",
        &Params::new(),
    );
    let (index, _) = p.jobs().next().unwrap();
    let error = p.config(index, &[]).unwrap_err();
    assert_eq!(error.to_string(), "config of #a");
    let cause = std::error::Error::source(&error).unwrap().to_string();
    assert!(cause.contains("BIZU_TEST_UNSET"), "{cause}");
}

#[test]
fn config_declarations() {
    for (doc, expected) in [
        ("# A\nConfig:\n\n- x\n", "requires a toml or json fence"),
        (
            "# A\nConfig:\n\n```yaml\nx: 1\n```\n",
            "requires a toml or json fence",
        ),
        ("# A\nConfig:\n", "requires a toml or json fence"),
        ("# A\nConfig:\n\n```toml\nx =\n```\n", "invalid config"),
        ("# A\nConfig:\n\n```json\n[1]\n```\n", "invalid config"),
        (
            "# A\nConfig:\n\n```toml skip=true\nx = 1\n```\n",
            "unknown fence option skip",
        ),
        (
            "# A\nConfig:\n\n```toml\nx = 1\n```\n\nConfig:\n\n```toml\nx = 2\n```\n",
            "repeated Config:",
        ),
        ("# A\ntext\nConfig:\n\n```toml\nx = 1\n```\n", "standalone"),
        ("Config:\n\n```toml\nx = 1\n```\n# A\n", "needs a heading"),
    ] {
        let message = error(doc);
        assert!(
            message.starts_with("line ") && message.contains(expected),
            "{doc:?}: {message}"
        );
    }
}

#[test]
fn unlabelled_config_fences_stay_documentation() {
    let p = planned(
        "# A\n```toml\nx = 1\n```\n```sh\ntrue\n```\n",
        &Params::new(),
    );
    assert!(p.jobs().all(|(_, j)| j.layers.is_empty()));
}
