# ensaio-exec

Runs steps, which are sequences of commands that share one process group, with output capture, timeouts and signal forwarding. Unix only.

## Installation

Not published. Depend on it by path from within the workspace.

```toml
ensaio-exec = { path = "crates/ensaio-exec" }
```

## Features

- Describes work as a `Step`: a working directory, commands, environment, stdin, output handling and an optional timeout.
- Runs steps through a `Runner`, which can execute one step or run many on a bounded number of workers.
- Interprets scripts with a configurable `Interpreter`, such as `sh` or `bash`.
- Captures stdout and stderr or passes them through.
- Reports whether a step exited, timed out or was interrupted.
- Forwards `SIGINT`, `SIGTERM` and `SIGHUP` to the running process group and stops the group when the step ends.

See the rustdoc (`cargo doc -p ensaio-exec --open`) for the API.
