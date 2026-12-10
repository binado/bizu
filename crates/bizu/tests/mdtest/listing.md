# The example paper

`methods.md`:

````md
---
bizu:
  params:
    MIN_COVERAGE: "0.80"
---

# Methods

## Preparation

Prepares the observations that every later step uses.

### Clean observations

```sh
mkdir -p data
printf '%s\n' "$MIN_COVERAGE" > data/clean.csv
```

## Fit the model

Fits one model per site using the cleaned data. Results go under `results/`.

Depends on:

- [Clean observations](#clean-observations)

```bash
for site in north central south; do
  mkdir -p "results/$site"
  cp data/clean.csv "results/$site/fit.csv"
done
```

## Diagnostics

```sh
echo ok > diagnostics.txt
```

## Figure 2

Combines the [fitted models](#fit-the-model) into the *second* figure.

Depends on:

- [Fit the model](#fit-the-model)

```sh
cat results/*/fit.csv > figure-2.csv
```

## Table 1

Depends on:

- [Fit the model](#fit-the-model)

```sh
wc -l results/*/fit.csv > table-1.csv
```

## Main results

Depends on:

- [Figure 2](#figure-2)
- [Table 1](#table-1)

```sh skip=true
exit 99
```
````

## List shows nested headings with summaries and direct dependencies

```console
$ bizu list methods.md
```

`stdout`:

```text
Methods  #methods
  ├─ Preparation  #preparation
  │  Prepares the observations that every later step uses.
  │  └─ Clean observations  #clean-observations
  │
  ├─ Fit the model  #fit-the-model
  │  Fits one model per site using the cleaned data.
  │  Depends on #clean-observations
  │
  ├─ Diagnostics  #diagnostics
  │
  ├─ Figure 2  #figure-2
  │  Combines the fitted models into the second figure.
  │  Depends on #fit-the-model
  │
  ├─ Table 1  #table-1
  │  Depends on #fit-the-model
  │
  └─ Main results  #main-results
     Depends on #figure-2, #table-1
```

## List can stop at the top heading

```console
$ bizu list methods.md -d 0
```

`stdout`:

```text
Methods  #methods
```

## List keeps dependency references below the depth limit

```console
$ bizu list methods.md --depth 1
```

`stdout`:

```text
Methods  #methods
  ├─ Preparation  #preparation
  │  Prepares the observations that every later step uses.
  │
  ├─ Fit the model  #fit-the-model
  │  Fits one model per site using the cleaned data.
  │  Depends on #clean-observations
  │
  ├─ Diagnostics  #diagnostics
  │
  ├─ Figure 2  #figure-2
  │  Combines the fitted models into the second figure.
  │  Depends on #fit-the-model
  │
  ├─ Table 1  #table-1
  │  Depends on #fit-the-model
  │
  └─ Main results  #main-results
     Depends on #figure-2, #table-1
```

## List as JSON keeps the hierarchy

```console
$ bizu list methods.md --json
```

`stdout`:

```text
[
  {
    "children": [
      {
        "children": [
          {
            "children": [],
            "dependencies": [],
            "description": null,
            "fragment": "#clean-observations",
            "title": "Clean observations"
          }
        ],
        "dependencies": [],
        "description": "Prepares the observations that every later step uses.",
        "fragment": "#preparation",
        "title": "Preparation"
      },
      {
        "children": [],
        "dependencies": [
          "#clean-observations"
        ],
        "description": "Fits one model per site using the cleaned data.",
        "fragment": "#fit-the-model",
        "title": "Fit the model"
      },
      {
        "children": [],
        "dependencies": [],
        "description": null,
        "fragment": "#diagnostics",
        "title": "Diagnostics"
      },
      {
        "children": [],
        "dependencies": [
          "#fit-the-model"
        ],
        "description": "Combines the fitted models into the second figure.",
        "fragment": "#figure-2",
        "title": "Figure 2"
      },
      {
        "children": [],
        "dependencies": [
          "#fit-the-model"
        ],
        "description": null,
        "fragment": "#table-1",
        "title": "Table 1"
      },
      {
        "children": [],
        "dependencies": [
          "#figure-2",
          "#table-1"
        ],
        "description": null,
        "fragment": "#main-results",
        "title": "Main results"
      }
    ],
    "dependencies": [],
    "description": null,
    "fragment": "#methods",
    "title": "Methods"
  }
]
```

## List as JSON can include source locations

```console
$ bizu list methods.md --json -v -d 0
```

`stdout`:

```text
[
  {
    "children": [],
    "dependencies": [],
    "description": null,
    "fragment": "#methods",
    "location": {
      "line": 7,
      "path": "methods.md"
    },
    "title": "Methods"
  }
]
```

## Help shows the description and dependencies

```console
$ bizu help methods.md#fit-the-model
```

`stdout`:

```text
Fit the model (#fit-the-model)

Fits one model per site using the cleaned data. Results go under results/.

Depends on:
  #clean-observations
```

## Help shows dependencies without a description

```console
$ bizu help methods.md#table-1
```

`stdout`:

```text
Table 1 (#table-1)

Depends on:
  #fit-the-model
```

## Help without a fragment lists the sections

```console
$ bizu help methods.md
```

`stdout`:

```text
Methods  #methods
  ├─ Preparation  #preparation
  │  Prepares the observations that every later step uses.
  │  └─ Clean observations  #clean-observations
  │
  ├─ Fit the model  #fit-the-model
  │  Fits one model per site using the cleaned data.
  │  Depends on #clean-observations
  │
  ├─ Diagnostics  #diagnostics
  │
  ├─ Figure 2  #figure-2
  │  Combines the fitted models into the second figure.
  │  Depends on #fit-the-model
  │
  ├─ Table 1  #table-1
  │  Depends on #fit-the-model
  │
  └─ Main results  #main-results
     Depends on #figure-2, #table-1
```

## Help rejects an unknown heading

```console
$ bizu help methods.md#nope
? 1
```

`stderr`:

```text
Error: methods.md

Caused by:
    unknown heading #nope
```
