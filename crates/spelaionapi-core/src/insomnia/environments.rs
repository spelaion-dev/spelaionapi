//! The variables of Insomnia's environments. One can have others inside: here each of them is
//! one, `a.b`.

use std::collections::BTreeSet;

use serde_json::Value;

use super::templates::part_of_name;
use crate::importing::{Flat, INSIDE, Variables};
use crate::postman::{NotPostman, What, for_people, is_true, list, text_of};

/// Where the secrets are that it encrypted. Nothing here can read them.
const VAULT: &str = "__insomnia_vault";

/// The variables of `says`: an environment, or what a folder has as one.
pub(super) fn variables(says: &Value, left_out: &mut Vec<What>) -> Result<Variables, NotPostman> {
    let data = says.get("data").or_else(|| says.get("environment"));
    let pairs = list(says, "kvPairData");
    let name_of = |pair: &Value| pair.get("name").map(text_of).unwrap_or_default();
    let is_a_secret = |pair: &Value| {
        pair.get("type").and_then(Value::as_str) == Some("secret")
            || is_true(pair, "isConfidential")
    };
    let keys = list(says, "confidentialKeys").iter();
    let mut secrets: BTreeSet<String> = keys.map(text_of).collect();
    for pair in pairs {
        if pair.get("enabled").and_then(Value::as_bool) == Some(false) {
            left_out.push(What::VariableOff(for_people(&name_of(pair))));
        }
        // Also where it is off: something else can give it a value.
        if is_a_secret(pair) {
            secrets.insert(name_of(pair));
        }
    }

    let mut found = Flat::new(INSIDE, part_of_name, false);
    for name in &secrets {
        found.keep_secret(part_of_name(name))?;
    }
    let has_any = |says: &Value| says.as_object().is_some_and(|own| !own.is_empty());
    if let Some(Value::Object(own)) = data.filter(|data| has_any(data)) {
        for (name, value) in own {
            if name == VAULT {
                let inside = value.as_object().into_iter().flatten();
                for (name, _) in inside {
                    let name = format!("vault{INSIDE}{}", part_of_name(name));
                    found.keep_secret(name.clone())?;
                    found.add(name, String::new())?;
                }
                continue;
            }
            found.flatten(part_of_name(name), value)?;
        }
        return Ok(found.variables);
    }
    for pair in pairs {
        if pair.get("enabled").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let name = part_of_name(&name_of(pair));
        let value = pair.get("value").map(text_of).unwrap_or_default();
        match pair.get("type").and_then(Value::as_str) {
            // It is encrypted.
            Some("secret") => {
                let name = format!("vault{INSIDE}{name}");
                found.keep_secret(name.clone())?;
                found.add(name, String::new())?;
            }
            Some("json") => {
                let says = serde_json::from_str(&value).unwrap_or(Value::String(value));
                found.flatten(name, &says)?;
            }
            Some(_) | None => found.add(name, value)?,
        }
    }
    Ok(found.variables)
}
