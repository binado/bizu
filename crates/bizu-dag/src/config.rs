//! `Config:` fences: layers of one config tree that headings refine, merged with knf.
use crate::runbook::Params;
use knf::{InterpolationOptions, MergeOptions, PathLeaf, Value};
use knf_convert::{Emit, InputFormat, Layout, Policy};
use std::{env, fmt, path::Path};

/// The format of a `Config:` fence or file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format(InputFormat);

impl Format {
    pub(crate) fn from_lang(lang: &str) -> Option<Self> {
        match lang {
            "toml" => Some(Self(InputFormat::Toml)),
            "json" => Some(Self(InputFormat::Json)),
            _ => None,
        }
    }

    /// The file extension, `toml` or `json`.
    pub fn extension(self) -> &'static str {
        self.0.extension()
    }
}

/// The parsed body of one `Config:` fence.
#[derive(Clone, Debug)]
pub struct Layer {
    pub(crate) format: Format,
    pub(crate) value: Value,
}

impl Layer {
    pub(crate) fn parse(format: Format, text: &str) -> Result<Self, String> {
        let value = format.0.parse_document(text).map_err(|e| e.to_string())?;
        Ok(Self { format, value })
    }
}

/// A `-c` argument, merged over the document's layers.
#[derive(Clone, Debug)]
pub enum Override {
    /// A JSON or TOML file.
    File(Value),
    /// `key.path=value`, whose value is parsed in the format of the config it lands in.
    Inline(PathLeaf<String>),
}

impl Override {
    /// Read `KEY.PATH=VALUE` as an inline key, and anything else as a file path.
    pub fn from_arg(arg: &str) -> Result<Self, String> {
        if arg.contains('=') {
            return arg
                .parse()
                .map(Self::Inline)
                .map_err(|e| format!("invalid config override {arg:?}: {e}"));
        }
        let path = Path::new(arg);
        let format = InputFormat::from_path(path)
            .ok_or_else(|| format!("{arg}: expected a .toml or .json file"))?;
        format
            .load(path)
            .map(Self::File)
            .map_err(|e| format!("{arg}: {e}"))
    }
}

/// A job's config after merging and interpolation, in the format of its innermost layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub format: Format,
    pub text: String,
}

/// `${env:NAME}` sees the parameters over the process environment, as the job does.
struct ParamsEnv<'a>(&'a Params);

impl knf::Env for ParamsEnv<'_> {
    fn lookup(&self, name: &str) -> Option<String> {
        self.0.get(name).cloned().or_else(|| env::var(name).ok())
    }
}

/// Why a config could not be resolved.
#[derive(Debug)]
pub struct ConfigError(String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

/// Merge `layers`, outermost first, then `overrides`, and resolve references.
pub(crate) fn resolve(
    layers: &[Layer],
    overrides: &[Override],
    params: &Params,
) -> Result<Option<Resolved>, ConfigError> {
    let Some(innermost) = layers.last() else {
        return Ok(None);
    };
    let format = innermost.format.0;
    let parse_inline = |text| format.parse_inline(text);
    let values = layers
        .iter()
        .map(|layer| layer.value.clone())
        .chain(overrides.iter().map(|o| match o {
            Override::File(value) => value.clone(),
            Override::Inline(leaf) => leaf.clone().map_leaf(parse_inline).into(),
        }));
    let env = ParamsEnv(params);
    let interpolation = InterpolationOptions {
        context: None,
        env: &env,
        parse_inline: &parse_inline,
    };
    let merged = knf::merge_configs(values, &MergeOptions::default(), Some(interpolation))
        .map_err(|e| ConfigError(e.to_string()))?;
    let text = Emit::matching(format, Layout::Pretty)
        .emit(&merged, Policy::Strict)
        .map_err(|e| ConfigError(e.to_string()))?
        .value;
    Ok(Some(Resolved {
        format: innermost.format,
        text,
    }))
}
