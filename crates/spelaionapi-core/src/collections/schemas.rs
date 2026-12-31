//! The JSON Schemas of a request, of a `_folder.toml` and of an example, generated from their types,
//! for editors. The files in `schema/` are these, and a test checks it.

use schemars::{JsonSchema, Schema, SchemaGenerator};

use super::examples::Example;
use super::model::{FolderDefaults, Request};

/// Where the schemas are published.
const PUBLISHED: &str = "https://spelaion.dev/schema/api/";

pub(crate) fn schema<T: JsonSchema>(file: &str) -> Schema {
    let mut schema = SchemaGenerator::default().into_root_schema_for::<T>();
    schema.insert("$id".to_owned(), format!("{PUBLISHED}{file}").into());
    schema
}

/// Of `apis/<collection>/…/<request>.toml`.
pub fn request_schema() -> Schema {
    schema::<Request>("request.schema.json")
}

/// Of a `_folder.toml`.
pub fn folder_schema() -> Schema {
    schema::<FolderDefaults>("folder.schema.json")
}

/// Of `_examples/<request>/<example>.toml`.
pub fn example_schema() -> Schema {
    schema::<Example>("example.schema.json")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// `UPDATE_SCHEMAS=1 cargo test -p spelaionapi-core schemas` writes them.
    #[test]
    fn the_schemas_in_the_repository_are_the_ones_of_the_types() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schema");
        for (file, schema) in [
            ("request.schema.json", request_schema()),
            ("folder.schema.json", folder_schema()),
            ("example.schema.json", example_schema()),
            (
                "environment.schema.json",
                crate::environments::environment_schema(),
            ),
        ] {
            let expected = serde_json::to_string_pretty(&schema).unwrap() + "\n";
            let path = folder.join(file);
            if std::env::var_os("UPDATE_SCHEMAS").is_some() {
                std::fs::create_dir_all(&folder).unwrap();
                std::fs::write(&path, &expected).unwrap();
            }
            let written = std::fs::read_to_string(&path)
                .unwrap()
                .replace("\r\n", "\n");
            assert!(
                written == expected,
                "schema/{file} is not the types' any more: run the tests with UPDATE_SCHEMAS=1"
            );
        }
    }
}
