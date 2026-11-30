use anyhow::{Context, Result, bail};
use std::{
    fs,
    io::ErrorKind,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

pub fn private_dir(dir: &Path) -> Result<PathBuf> {
    let path = dir.join(".roda");
    match fs::create_dir(&path) {
        Ok(()) => (),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e.into()),
    }
    if !fs::symlink_metadata(&path)?.is_dir() {
        bail!("expected a directory at {}", path.display());
    }
    Ok(path)
}

// Check each existing parent before moving or removing anything at this path.
fn check_parents(dir: &Path, path: &Path) -> Result<()> {
    let mut parent = dir.to_owned();
    for part in path.parent().unwrap().components() {
        parent.push(part);
        match fs::symlink_metadata(&parent) {
            Ok(m) if m.is_dir() => (),
            Ok(_) => bail!(
                "output parent {} is not a plain directory",
                parent.display()
            ),
            Err(e) if e.kind() == ErrorKind::NotFound => break,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

pub struct Outputs<'a> {
    dir: &'a Path,
    pub work: TempDir,
    // A registered entry has either been moved successfully or was absent.
    entries: Vec<(PathBuf, Option<PathBuf>)>,
}

impl<'a> Outputs<'a> {
    pub fn new(dir: &'a Path, state: &Path) -> Result<Self> {
        Ok(Self {
            dir,
            work: tempfile::Builder::new()
                .prefix("job-")
                .permissions(fs::Permissions::from_mode(0o700))
                .tempdir_in(state)?,
            entries: vec![],
        })
    }

    pub fn stage(&mut self, paths: &[PathBuf]) -> Result<()> {
        for path in paths {
            check_parents(self.dir, path)?;
            let original = self.dir.join(path);
            let backup = match fs::symlink_metadata(&original) {
                Ok(m) if m.is_file() => {
                    let backup = self
                        .work
                        .path()
                        .join(format!("original-{}", self.entries.len()));
                    fs::rename(&original, &backup)?;
                    Some(backup)
                }
                Ok(_) => bail!("output {} must be a regular file", path.display()),
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                Err(e) => return Err(e.into()),
            };
            self.entries.push((path.clone(), backup));
        }
        Ok(())
    }

    pub fn verify(&self) -> Result<()> {
        for (path, _) in &self.entries {
            check_parents(self.dir, path)?;
            if !fs::symlink_metadata(self.dir.join(path)).is_ok_and(|m| m.is_file()) {
                bail!("missing declared output file {}", path.display());
            }
        }
        Ok(())
    }

    pub fn restore(self) -> Result<()> {
        let mut failures = vec![];
        for (path, backup) in self.entries.iter().rev() {
            let result = (|| -> Result<()> {
                check_parents(self.dir, path)?;
                let dest = self.dir.join(path);
                match fs::symlink_metadata(&dest) {
                    Ok(m) if m.is_dir() => fs::remove_dir_all(&dest)?,
                    Ok(_) => fs::remove_file(&dest)?,
                    Err(e) if e.kind() == ErrorKind::NotFound => (),
                    Err(e) => return Err(e.into()),
                }
                if let Some(backup) = backup {
                    fs::create_dir_all(dest.parent().unwrap())?;
                    fs::rename(backup, &dest)
                        .with_context(|| format!("restoring {}", dest.display()))?;
                }
                Ok(())
            })();
            if let Err(e) = result {
                failures.push(format!("{}: {e:#}", path.display()));
            }
        }
        if !failures.is_empty() {
            bail!(
                "restore failed ({}); backups retained at {}",
                failures.join(", "),
                self.work.keep().display()
            );
        }
        Ok(())
    }
}
