//! Each `tests/mdtest/*.md` file is one libtest case whose sections run `bizu` against inline
//! methods documents and compare its output. Set `MDTEST_UPDATE=1` to rewrite expectations.
//!
//! Each section has a home of its own, so `bizu run` starts a daemon there, which exits soon
//! after the section.

use std::path::Path;

fn bizu(path: &Path) -> datatest_stable::Result<()> {
    bizu_test::run_file(
        path,
        &bizu_test::Config {
            program: "bizu",
            bin: Path::new(env!("CARGO_BIN_EXE_bizu")),
            env: &[("VAI_DAEMON_EXIT_WHEN_IDLE", "200ms")],
        },
    )
}

datatest_stable::harness! {
    { test = bizu, root = "tests/mdtest", pattern = r"\.md$" },
}
