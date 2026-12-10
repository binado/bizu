//! The `bizu_test._bizu_test` extension module: reads fixtures and runs their tests for the pytest
//! plugin in `python/bizu_test`.

use pyo3::{exceptions::PyValueError, prelude::*};
use std::path::PathBuf;

/// The binary under test, as the plugin resolved it.
#[pyclass(frozen)]
struct Program {
    name: String,
    bin: PathBuf,
    env: Vec<(String, String)>,
}

#[pymethods]
impl Program {
    #[new]
    fn new(name: String, bin: PathBuf, env: Vec<(String, String)>) -> Self {
        Self { name, bin, env }
    }
}

impl Program {
    fn with_config<T>(&self, f: impl FnOnce(&bizu_test::Config) -> T) -> T {
        let env: Vec<(&str, &str)> = self
            .env
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        f(&bizu_test::Config {
            program: &self.name,
            bin: &self.bin,
            env: &env,
        })
    }
}

/// A parsed fixture file. Its tests are addressed by their index in `tests`.
#[pyclass(frozen)]
struct Fixture {
    inner: bizu_test::Fixture,
    program: Py<Program>,
}

#[pymethods]
impl Fixture {
    #[new]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "pyo3 extracts paths only by value"
    )]
    fn new(path: PathBuf, program: Py<Program>) -> PyResult<Self> {
        let inner = bizu_test::Fixture::read(&path, &program.get().name)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        Ok(Self { inner, program })
    }

    /// The heading path and line of each test.
    #[getter]
    fn tests(&self) -> Vec<(Vec<String>, usize)> {
        self.inner
            .tests()
            .iter()
            .map(|t| (t.headings().map(str::to_owned).collect(), t.line()))
            .collect()
    }

    /// Runs one test and returns its mismatches, empty when it passes.
    fn check(&self, py: Python<'_>, index: usize) -> PyResult<Vec<String>> {
        let test = self.test(index)?;
        let program = self.program.get();
        Ok(py.detach(|| program.with_config(|config| self.inner.check(test, config))))
    }

    /// Runs one test and returns the fixture text with its expected output rewritten.
    fn bless(&self, py: Python<'_>, index: usize) -> PyResult<String> {
        let test = self.test(index)?;
        let program = self.program.get();
        Ok(py.detach(|| program.with_config(|config| self.inner.bless([test], config))))
    }
}

impl Fixture {
    fn test(&self, index: usize) -> PyResult<&bizu_test::Test> {
        self.inner
            .tests()
            .get(index)
            .ok_or_else(|| PyValueError::new_err(format!("no test at index {index}")))
    }
}

#[pymodule(name = "_bizu_test")]
fn bizu_test_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Program>()?;
    m.add_class::<Fixture>()?;
    Ok(())
}
