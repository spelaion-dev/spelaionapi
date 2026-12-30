//! Reading an example (ADR-012), as a request is read: checked, with the line of what is wrong.

use std::path::Path;

use serde::Deserialize;

use super::{Checked, need};
use super::{
    Fields, Place, RequestProblem, Wrong, check_headers, check_version, is_reserved, with_lf,
};
use crate::collections::examples::{EXAMPLE_SCHEMA_VERSION, Example, ExampleBody, ExampleContent};
use crate::collections::model::Row;
use crate::collections::tree::works_everywhere;
use crate::problem::FileProblem;

/// Reads the text of an example. `file` only names it in the problem.
pub(in crate::collections) fn parse_example(
    file: &Path,
    text: &str,
) -> Result<Example, FileProblem> {
    let text = &with_lf(text);
    check_version(file, text, EXAMPLE_SCHEMA_VERSION)?;
    let raw: RawExample =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    let example = raw.checked().map_err(|wrong| wrong.in_file(file, text))?;
    check_example(&example).map_err(|wrong| wrong.in_file(file, text))?;
    Ok(example)
}

/// Whether an example that was not read from a file could be one.
pub(in crate::collections) fn check_new_example(
    file: &Path,
    example: &Example,
) -> Result<(), FileProblem> {
    check_example(example).map_err(|wrong| FileProblem::new(file, wrong.reason))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExample {
    schema_version: u32,
    name: Option<String>,
    description: Option<String>,
    status: u16,
    #[serde(default)]
    headers: Vec<Row>,
    body: Option<RawExampleBody>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ExampleBodyKind {
    Json,
    Xml,
    Text,
    File,
}

/// With no `variables`: `{{` is what the server said.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExampleBody {
    r#type: ExampleBodyKind,
    text: Option<String>,
    file: Option<String>,
}

impl RawExample {
    fn checked(self) -> Checked<Example> {
        Ok(Example {
            schema_version: self.schema_version,
            name: self.name,
            description: self.description,
            status: self.status,
            headers: self.headers,
            body: self.body.map(RawExampleBody::checked).transpose()?,
        })
    }
}

impl RawExampleBody {
    fn checked(self) -> Checked<ExampleBody> {
        let at = Place::of("body");
        let content: fn(ExampleContent) -> ExampleBody = match self.r#type {
            ExampleBodyKind::Json => ExampleBody::Json,
            ExampleBodyKind::Xml => ExampleBody::Xml,
            ExampleBodyKind::Text => ExampleBody::Text,
            ExampleBodyKind::File => {
                let mut fields = Fields::new(&at);
                fields.has("text", self.text.is_some());
                fields.only(&[])?;
                return Ok(ExampleBody::File {
                    file: need(&at, "file", self.file)?,
                });
            }
        };
        let (first, second) = ("text", "file");
        Ok(content(match (self.text, self.file) {
            (Some(text), None) => ExampleContent::Text {
                text: with_lf(&text),
            },
            (None, Some(file)) => ExampleContent::File { file },
            (Some(_), Some(_)) => {
                let problem = RequestProblem::Both { first, second };
                return Err(Wrong::new(at.key(second), problem));
            }
            (None, None) => {
                return Err(Wrong::new(at, RequestProblem::Neither { first, second }));
            }
        }))
    }
}

fn check_example(example: &Example) -> Checked<()> {
    if !(100..=999).contains(&example.status) {
        return Err(Wrong::new(Place::of("status"), RequestProblem::NotStatus));
    }
    check_headers(&example.headers)?;
    let Some(file) = example.body_file() else {
        return Ok(());
    };
    // It goes with the example wherever that goes, and it can be nothing else of anybody's.
    let problem = if is_reserved(file) {
        RequestProblem::ReservedFile
    } else if !works_everywhere(file) || file.starts_with('.') {
        RequestProblem::NotBesideExample
    } else {
        return Ok(());
    };
    Err(Wrong::new(Place::of("body").key("file"), problem))
}
