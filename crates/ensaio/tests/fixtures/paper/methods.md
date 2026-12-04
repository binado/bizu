---
ensaio:
  params:
    MIN_COVERAGE: "0.80"
---

# Methods

## Preparation

Prepares the observations that every later step uses.

### Clean observations

Produces:

- [Clean data](data/clean.csv)

```sh
mkdir -p data
printf '%s\n' "$MIN_COVERAGE" > data/clean.csv
```

## Fit the model

Fits one model per site using the cleaned data. Results go under `results/`.

Depends on:

- [Clean observations](#clean-observations)

Produces:

- `results/north/fit.csv`
- `results/central/fit.csv`
- `results/south/fit.csv`

```bash
for site in north central south; do
  mkdir -p "results/$site"
  cp data/clean.csv "results/$site/fit.csv"
done
```

## Diagnostics

Produces:

- `diagnostics.txt`

```sh
echo ok > diagnostics.txt
```

## Figure 2

Combines the [fitted models](#fit-the-model) into the *second* figure.

Depends on:

- [Fit the model](#fit-the-model)

Produces:

- `figure-2.csv`

```sh
cat results/*/fit.csv > figure-2.csv
```

## Table 1

Depends on:

- [Fit the model](#fit-the-model)

Produces:

- `table-1.csv`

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
