use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

/// How to run a script file: `<argv…> FILE`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interpreter {
    argv: Vec<OsString>,
    extension: Option<String>,
}

impl Interpreter {
    /// # Panics
    ///
    /// Panics if `argv` is empty.
    pub fn new<S: Into<OsString>>(argv: impl IntoIterator<Item = S>) -> Self {
        let argv: Vec<OsString> = argv.into_iter().map(Into::into).collect();
        assert!(!argv.is_empty(), "an interpreter needs a program");
        Self {
            argv,
            extension: None,
        }
    }

    /// Name script files with this extension, for tools that require one.
    #[must_use]
    pub fn extension(mut self, extension: impl Into<String>) -> Self {
        self.extension = Some(extension.into());
        self
    }

    pub(crate) fn argv(&self) -> &[OsString] {
        &self.argv
    }

    pub(crate) fn file_extension(&self) -> Option<&str> {
        self.extension.as_deref()
    }
}

#[derive(Clone, Debug)]
pub enum Cmd {
    /// Run a program directly, with no shell.
    Argv(Vec<OsString>),
    /// Write `body` to a file and run it with `interpreter`. A failure names the script by
    /// `name`, such as `fence at line 12`.
    Script {
        interpreter: Interpreter,
        body: String,
        name: String,
    },
}

#[derive(Clone, Debug)]
pub enum Env {
    /// The runner's environment with these variables set over it.
    Inherit(Vec<(OsString, OsString)>),
    /// Only these variables.
    Clear(Vec<(OsString, OsString)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stdin {
    Null,
    Inherit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    Inherit,
    /// Keep stdout and stderr apart in the [`Finished`](crate::Finished) result.
    Capture,
    /// Write both streams to a log file and to stdout, each line prefixed with `label`.
    Log {
        path: PathBuf,
        label: String,
    },
}

/// Commands that run in one process group, in order, until the first failure.
#[derive(Clone, Debug)]
pub struct Step {
    pub(crate) commands: Vec<Cmd>,
    pub(crate) cwd: PathBuf,
    pub(crate) env: Env,
    pub(crate) stdin: Stdin,
    pub(crate) output: Output,
    pub(crate) timeout: Option<Duration>,
}

impl Step {
    /// A step with no commands that inherits the environment, stdin and output.
    pub fn new(cwd: impl Into<PathBuf>) -> Self {
        Self {
            commands: vec![],
            cwd: cwd.into(),
            env: Env::Inherit(vec![]),
            stdin: Stdin::Inherit,
            output: Output::Inherit,
            timeout: None,
        }
    }

    #[must_use]
    pub fn command(mut self, command: Cmd) -> Self {
        self.commands.push(command);
        self
    }

    #[must_use]
    pub fn env(mut self, env: Env) -> Self {
        self.env = env;
        self
    }

    #[must_use]
    pub fn stdin(mut self, stdin: Stdin) -> Self {
        self.stdin = stdin;
        self
    }

    #[must_use]
    pub fn output(mut self, output: Output) -> Self {
        self.output = output;
        self
    }

    /// Stop the step's process group after this long, as for an interrupt.
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    /// The variables the step runs with: [`Env::Inherit`] reads this process's environment.
    pub fn environment(&self) -> BTreeMap<OsString, OsString> {
        match &self.env {
            Env::Inherit(vars) => std::env::vars_os().chain(vars.iter().cloned()).collect(),
            Env::Clear(vars) => vars.iter().cloned().collect(),
        }
    }
}
