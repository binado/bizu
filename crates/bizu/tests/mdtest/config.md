# Config layers

`methods.md`:

````md
---
bizu:
  params:
    RUN: base
---

# Methods

Config:

```toml
seed = 42
data_dir = "data/${env:RUN}"

[solver]
steps = 10_000
```

## Baseline fit

```sh
basename "$KNF_CONFIG_PATH"
cat "$KNF_CONFIG_PATH"
```

## Pilot fit

Config:

```json
{"solver": {"steps": 100}}
```

```sh
cat "$KNF_CONFIG_PATH"
```

# Clean

```sh
echo "${KNF_CONFIG_PATH:-no config}"
```
````

`production.toml`:

```toml
seed = 7
```

## Config prints a job's layers merged

```console
$ bizu config methods.md#pilot-fit
```

`stdout`:

```text
{
  "seed": 42,
  "data_dir": "data/base",
  "solver": {
    "steps": 100
  }
}
```

## Files and keys merge over the document in order

```console
$ bizu config methods.md#baseline-fit -c production.toml -c solver.steps=5 --set RUN=prod
```

`stdout`:

```text
seed = 7
data_dir = "data/prod"

[solver]
steps = 5
```

## Each job reads its own config

```console
$ bizu run methods.md#baseline-fit -c seed=1
```

`stdout`:

```text
baseline-fit.toml
seed = 1
data_dir = "data/base"

[solver]
steps = 10000
```

`stderr`:

```text
baseline-fit: vai job 1
```

## A job without a config sees no path

```console
$ bizu run methods.md#clean
```

`stdout`:

```text
no config
```

`stderr`:

```text
clean: vai job 1
```

## Overrides need a job with a config

```console
$ bizu run methods.md#clean -c seed=1
? 1
```

`stderr`:

```text
Error: -c needs a selected job with a Config: fence
```

## A config that does not resolve stops the run before any job

```console
$ bizu run methods.md -c 'seed=${missing}'
? 1
```

`stderr`:

```text
Error: config of #baseline-fit

Caused by:
    unresolved reference
      --> seed: `missing`
```

## Config needs a job with a config

```console
$ bizu config methods.md#clean
? 1
```

`stderr`:

```text
Error: #clean has no config
```
