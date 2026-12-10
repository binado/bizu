//! One libtest trial per fixture section.

use crate::{Config, Fixture};
use libtest_mimic::{Failed, Trial};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// The trials of the fixture at `path`, or one failing trial named after the file if it does
/// not parse.
pub(crate) fn trials(path: PathBuf, config: Config<'static>, update: bool) -> Vec<Trial> {
    let fixture = match Fixture::read(&path, config.program) {
        Ok(fixture) => Arc::new(fixture),
        Err(e) => {
            let message = e.to_string();
            return vec![Trial::test(path.display().to_string(), move || {
                Err(message.into())
            })];
        }
    };
    // Trials of one file rewrite it in turn; files are rewritten in parallel.
    let file = Arc::new(Mutex::new(path));
    (0..fixture.tests().len())
        .map(|index| {
            let name = fixture.tests()[index].name().to_owned();
            let fixture = Arc::clone(&fixture);
            let file = Arc::clone(&file);
            Trial::test(name, move || {
                if update {
                    bless(&file, index, &config)
                } else {
                    check(&fixture, index, &config)
                }
            })
        })
        .collect()
}

fn check(fixture: &Fixture, index: usize, config: &Config) -> Result<(), Failed> {
    let failures = fixture.check(&fixture.tests()[index], config);
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n\n").into())
    }
}

/// Rewrites one section against the file as it is now, since other trials may have changed it.
fn bless(file: &Mutex<PathBuf>, index: usize, config: &Config) -> Result<(), Failed> {
    let path = file
        .lock()
        .map_err(|_| "another trial panicked while rewriting this file")?;
    let fixture = Fixture::read(&path, config.program).map_err(|e| e.to_string())?;
    let test = fixture
        .tests()
        .get(index)
        .ok_or("the fixture changed while it was being rewritten")?;
    let updated = fixture.bless([test], config);
    if updated != fixture.text {
        std::fs::write(&*path, updated).map_err(|e| e.to_string())?;
    }
    Ok(())
}
