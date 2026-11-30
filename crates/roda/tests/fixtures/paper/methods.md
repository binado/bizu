---
roda:
  params:
    MIN_COVERAGE: "0.80"
---

# Methods

## Preparation

### Clean observations

Produces:

- [Clean data](data/clean.csv)

```sh run
mkdir -p data
printf '%s\n' "$MIN_COVERAGE" > data/clean.csv
```

## Fit the model

Depends on:

- [Clean observations](#clean-observations)

Produces:

- `results/north/fit.csv`
- `results/central/fit.csv`
- `results/south/fit.csv`

```bash run
for site in north central south; do
  mkdir -p "results/$site"
  cp data/clean.csv "results/$site/fit.csv"
done
```

## Diagnostics

Produces:

- `diagnostics.txt`

```sh run
echo ok > diagnostics.txt
```

## Figure 2

Depends on:

- [Fit the model](#fit-the-model)

Produces:

- `figure-2.csv`

```sh run
cat results/*/fit.csv > figure-2.csv
```

## Table 1

Depends on:

- [Fit the model](#fit-the-model)

Produces:

- `table-1.csv`

```sh run
wc -l results/*/fit.csv > table-1.csv
```

## Main results

Depends on:

- [Figure 2](#figure-2)
- [Table 1](#table-1)

```sh
exit 99
```
