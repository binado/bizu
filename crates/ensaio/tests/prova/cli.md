# Planning

`methods.md`:

````md
---
ensaio:
  params:
    MIN_COVERAGE: "0.80"
---

# Clean observations

```sh
mkdir -p data
printf '%s\n' "$MIN_COVERAGE" > data/clean.csv
```

# Fit the model

Depends on:

- [Clean observations](#clean-observations)

```sh
mkdir -p results/$MIN_COVERAGE
cp data/clean.csv results/$MIN_COVERAGE/fit.csv
```

# Figure 2 {#figure}

Depends on:

- [Fit the model](#fit-the-model)

```sh
cat results/*/fit.csv
```

# Notes

```sh skip=true
exit 99
```
````

## List shows selectable headings

```console
$ ens list methods.md
```

`stdout`:

```text
#clean-observations	Clean observations	methods.md:7	
#fit-the-model	Fit the model	methods.md:14	
#figure	Figure 2	methods.md:25	
```

## Plan selects prerequisites without running them

```console
$ ens plan methods.md#figure --set MIN_COVERAGE=0.90
```

`stdout`:

```text
param MIN_COVERAGE=0.90
job clean-observations	methods.md:7
job fit-the-model	methods.md:14
job figure	methods.md:25
clean-observations → fit-the-model
fit-the-model → figure
```

## Unknown target

```console
$ ens plan methods.md#nope
? 1
```

`stderr`:

```text
Error: methods.md

Caused by:
    unknown heading #nope
```

## Unknown parameter

```console
$ ens plan methods.md --set NOPE=1
? 1
```

`stderr`:

```text
Error: methods.md

Caused by:
    unknown parameter NOPE
```

# An invalid unselected section prevents execution

```console
$ ens run methods.md#a
? 1
```

`stderr`:

```text
Error: methods.md

Caused by:
    line 11: unknown heading #missing
```

`methods.md`:

````md
# A

```sh
echo ran
```

# Broken

Depends on:

- [Missing](#missing)
````
