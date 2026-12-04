# Planning

`methods.md`:

````md
---
ensaio:
  params:
    MIN_COVERAGE: "0.80"
---

# Clean observations

Produces:

- [Clean data](data/clean.csv)

```sh
mkdir -p data
printf '%s\n' "$MIN_COVERAGE" > data/clean.csv
```

# Fit the model

Depends on:

- [Clean observations](#clean-observations)

Produces:

- `results/{MIN_COVERAGE}/fit.csv`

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
#fit-the-model	Fit the model	methods.md:18	
#figure	Figure 2	methods.md:33	
```

## Plan selects prerequisites without running them

```console
$ ens plan methods.md#figure --set MIN_COVERAGE=0.90
```

`stdout`:

```text
param MIN_COVERAGE=0.90
job clean-observations	methods.md:7
  produces data/clean.csv
job fit-the-model	methods.md:18
  produces results/0.90/fit.csv
job figure	methods.md:33
clean-observations → fit-the-model
fit-the-model → figure
```

## Run prints serial output

```console
$ ens run methods.md#figure
```

`stdout`:

```text
0.80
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

# Fences run in order in fresh shells

The `sh` fence exports a variable that the `bash` fence must not see. Bash runs with `pipefail`, so its `false | true` fails the job.

```console
$ ens run methods.md
? 1
```

`stdout`:

```text
first
```

`stderr`:

```text
fence at line 9 failed
job script: shell exited with exit status: 1
Error: 1 job(s) failed
```

`methods.md`:

````md
# Script

```sh
export ENSAIO_TEST_PRIVATE=1
echo first > order
false | true
```

```bash
test -z "${ENSAIO_TEST_PRIVATE:-}"
grep first order
echo second >> order
false | true
echo unreachable
```
````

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
