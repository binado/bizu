# Each job's output is printed when it ends

`methods.md`:

````md
# Figure

```sh
echo 0.80
```

```sh
echo done
```
````

```console
$ ens run methods.md
```

`stdout`:

```text
0.80
done
```

`stderr`:

```text
figure: vai job 1
```

# Fences run in order in fresh shells

The `sh` fence exports a variable that the `bash` fence must not see. Bash runs with `pipefail`, so its `false | true` fails the job.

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
script: vai job 1
fence at line 9 failed
job script: shell exited with exit status: 1
Error: 1 job(s) failed
```

# Consecutive fences of a declared language share one process

`methods.md`:

````md
---
ensaio:
  interpreters:
    shell: [sh, -eu]
---

# Fit

```shell
fit=done
```

The value carries over to the next fence.

```shell
echo "$fit"
```

```sh
echo "${fit:-unset}"
```
````

```console
$ ens run methods.md
```

`stdout`:

```text
done
unset
```

`stderr`:

```text
fit: vai job 1
```

# A failed job skips its dependents

`methods.md`:

````md
# Data

```sh
echo partial > data.txt
exit 3
```

# Fit

Depends on:

- [Data](#data)

```sh
cat data.txt
```
````

```console
$ ens run methods.md
? 1
```

`stderr`:

```text
data: vai job 1
fence at line 3 failed
job data: shell exited with exit status: 3
skipped fit
Error: 1 job(s) failed
```
