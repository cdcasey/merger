//! Command line: Git's external three-way merge tool convention.

use std::{ffi::OsString, path::PathBuf};

use clap::{Parser, builder::OsStringValueParser, builder::TypedValueParser as _};

/// View a three-way merge.
///
/// This version is view-only: it never writes MERGED and always exits nonzero.
#[derive(Debug, Parser)]
#[command(
    version,
    override_usage = "merger <BASE> <LOCAL> <REMOTE> <MERGED>\n       \
                      merger [--base <BASE>] --local <LOCAL> --remote <REMOTE> --output <MERGED>"
)]
struct Args {
    /// BASE, LOCAL, REMOTE and MERGED, in that order
    #[arg(num_args = 4, value_names = ["BASE", "LOCAL", "REMOTE", "MERGED"], value_parser = path())]
    files: Vec<PathBuf>,

    /// Common ancestor; missing or empty means there is none
    #[arg(long, value_name = "BASE", value_parser = path(), conflicts_with = "files")]
    base: Option<PathBuf>,

    /// Our version (left pane)
    #[arg(long, value_name = "LOCAL", value_parser = path(), conflicts_with = "files", required_unless_present = "files")]
    local: Option<PathBuf>,

    /// Their version (right pane)
    #[arg(long, value_name = "REMOTE", value_parser = path(), conflicts_with = "files", required_unless_present = "files")]
    remote: Option<PathBuf>,

    /// The file being merged; its extension selects the syntax highlighting
    #[arg(long, value_name = "MERGED", value_parser = path(), conflicts_with = "files", required_unless_present = "files")]
    output: Option<PathBuf>,
}

/// Unlike clap's own `PathBuf` parser, accepts an empty value: a script may
/// pass `--base ""` when there is no base.
fn path() -> impl clap::builder::TypedValueParser<Value = PathBuf> {
    OsStringValueParser::new().map(PathBuf::from)
}

/// The four files of a merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergePaths {
    pub base: Option<PathBuf>,
    pub local: PathBuf,
    pub remote: PathBuf,
    pub merged: PathBuf,
}

impl MergePaths {
    /// Parse the arguments, program name included.
    pub fn parse(args: impl IntoIterator<Item = impl Into<OsString>>) -> Result<Self, clap::Error> {
        let args = Args::try_parse_from(args.into_iter().map(Into::into))?;
        if let Ok([base, local, remote, merged]) = <[PathBuf; 4]>::try_from(args.files) {
            return Ok(Self {
                base: Some(base),
                local,
                remote,
                merged,
            });
        }
        let named = "clap requires the named files when there are no positional ones";
        Ok(Self {
            base: args.base,
            local: args.local.expect(named),
            remote: args.remote.expect(named),
            merged: args.output.expect(named),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<MergePaths, clap::Error> {
        MergePaths::parse(std::iter::once("merger").chain(args.iter().copied()))
    }

    #[test]
    fn positional_and_named_forms_are_equivalent() {
        let positional = parse(&["b", "l", "r", "m"]).unwrap();
        let named = parse(&["--output=m", "--remote", "r", "--local", "l", "--base", "b"]).unwrap();
        assert_eq!(positional, named);
        assert_eq!(positional.base, Some("b".into()));
        assert_eq!(positional.merged, PathBuf::from("m"));
    }

    #[test]
    fn base_is_optional_when_named_and_may_be_empty() {
        let named = ["--local", "l", "--remote", "r", "--output", "m"];
        assert_eq!(parse(&named).unwrap().base, None);
        let empty = parse(&[&["--base", ""], &named[..]].concat()).unwrap();
        assert_eq!(empty.base, Some(PathBuf::new()));
        assert_eq!(
            parse(&["", "l", "r", "m"]).unwrap().base,
            Some(PathBuf::new())
        );
    }

    #[test]
    fn rejects_wrong_counts_missing_names_and_mixed_forms() {
        for args in [
            &[][..],
            &["b", "l", "r"],
            &["b", "l", "r", "m", "x"],
            &["--local", "l", "--remote", "r"],
            &["--base", "b"],
            &["b", "l", "r", "m", "--base", "b"],
            &["b", "l", "r", "m", "--output", "m"],
            &["m", "--local", "l", "--remote", "r"],
        ] {
            let error = parse(args).expect_err(&format!("accepted {args:?}"));
            assert_eq!(error.exit_code(), 2, "{args:?}");
        }
    }
}
