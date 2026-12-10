//! Each `tests/prova/*.md` file is one libtest case whose sections run `ens` against inline
//! methods documents and compare its output. Set `MDTEST_UPDATE=1` to rewrite expectations.
//!
//! Each section has a home of its own, so `ens run` starts a daemon there, which exits soon
//! after the section.

use std::path::Path;

fn ens(path: &Path) -> datatest_stable::Result<()> {
    prova::run_file(
        path,
        &prova::Config {
            program: "ens",
            bin: Path::new(env!("CARGO_BIN_EXE_ens")),
            env: &[("VAI_DAEMON_EXIT_WHEN_IDLE", "200ms")],
        },
    )
}

datatest_stable::harness! {
    { test = ens, root = "tests/prova", pattern = r"\.md$" },
}
