//! Each `tests/prova/*.md` file is one libtest case whose sections run `ens` against inline
//! methods documents and compare its output. Set `MDTEST_UPDATE=1` to rewrite expectations.

use std::path::Path;

fn ens(path: &Path) -> datatest_stable::Result<()> {
    prova::run_file(
        path,
        &prova::Config {
            program: "ens",
            bin: Path::new(env!("CARGO_BIN_EXE_ens")),
        },
    )
}

datatest_stable::harness! {
    { test = ens, root = "tests/prova", pattern = r"\.md$" },
}
