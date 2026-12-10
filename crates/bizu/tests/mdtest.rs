//! Each section of each `tests/mdtest/*.md` file is one test that runs `bizu` against inline
//! methods documents and compares its output. Set `MDTEST_UPDATE=1` to rewrite expectations.
//!
//! Each section has a home of its own, so `bizu run` starts a daemon there, which exits soon
//! after the section.

use std::path::Path;

fn main() {
    bizu_test::main(
        "tests/mdtest",
        bizu_test::Config {
            program: "bizu",
            bin: Path::new(env!("CARGO_BIN_EXE_bizu")),
            env: &[("VAI_DAEMON_EXIT_WHEN_IDLE", "200ms")],
        },
    )
}
