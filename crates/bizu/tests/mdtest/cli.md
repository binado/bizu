# Planning

`methods.md`:

````md
---
bizu:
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
$ bizu list methods.md
```

`stdout`:

```text
Clean observations  #clean-observations

Fit the model  #fit-the-model
  Depends on #clean-observations

Figure 2  #figure
  Depends on #fit-the-model
```

## List can include source locations

```console
$ bizu list methods.md --verbose
```

`stdout`:

```text
Clean observations  #clean-observations  methods.md:7

Fit the model  #fit-the-model  methods.md:14
  Depends on #clean-observations

Figure 2  #figure  methods.md:25
  Depends on #fit-the-model
```

## Plan selects prerequisites without running them

```console
$ bizu plan methods.md#figure --set MIN_COVERAGE=0.90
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
$ bizu plan methods.md#nope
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
$ bizu plan methods.md --set NOPE=1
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
$ bizu run methods.md#a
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

# A root heading scopes tasks

`README.md`:

````md
---
bizu:
  root: tasks
---

# My project

Install it first.

```sh
curl https://example.com/install.sh | sh
```

# Tasks

## Build

Compiles the project.

```sh
echo build
```

## Test

Depends on:

- [Build](#build)

```sh
echo test
```
````

## List shows only headings under the root

```console
$ bizu list README.md
```

`stdout`:

```text
Tasks  #tasks
  ├─ Build  #build
  │  Compiles the project.
  │
  └─ Test  #test
     Depends on #build
```

## A file target plans only tasks under the root

```console
$ bizu plan README.md
```

`stdout`:

```text
job build	README.md:16
job test	README.md:24
build → test
```
