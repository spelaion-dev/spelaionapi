//! Saving a TOML file again without losing what the person wrote in it: comments, order and the
//! way each unchanged value is written. Copied from SpelaionSSH's `spelaionssh-config`
//! (`a854f14`) until `spelaion-files` holds it for the three products (ADR-001).

use toml_edit::{Item, TableLike, Value};

/// Makes `old` say what `new` says, touching only what differs: a key `new` lacks is
/// removed, a new one is added at the end, a changed value is replaced keeping its comments,
/// and a table is merged key by key. `inline` says whether `old` is an inline table.
pub(crate) fn merge_tables(old: &mut dyn TableLike, new: &dyn TableLike, inline: bool) {
    let stale: Vec<String> = old
        .iter()
        .map(|(key, _)| key.to_owned())
        .filter(|key| !new.contains_key(key))
        .collect();
    for key in stale {
        old.remove(&key);
    }
    for (key, new_item) in new.iter() {
        match old.get_mut(key) {
            Some(old_item) => {
                // `[[forwards]]` tables written as `forwards = [{ … }]`: the key loses the
                // header's spacing and takes the usual one.
                let was_header = old_item.is_table() || old_item.is_array_of_tables();
                merge_item(old_item, new_item);
                let now_value = old.get(key).is_some_and(Item::is_value);
                if was_header
                    && now_value
                    && let Some(mut key) = old.key_mut(key)
                {
                    key.fmt();
                }
            }
            None => {
                let item = if inline {
                    match new_item.clone().into_value() {
                        Ok(value) => Item::Value(value),
                        Err(item) => item,
                    }
                } else {
                    new_item.clone()
                };
                old.insert(key, item);
            }
        }
    }
}

fn merge_item(old: &mut Item, new: &Item) {
    // `[[hops]]` with as many tables as before: each merged with its own, keeping its comments.
    if let (Some(old_tables), Some(new_tables)) =
        (old.as_array_of_tables_mut(), new.as_array_of_tables())
        && old_tables.len() == new_tables.len()
    {
        for (old_table, new_table) in old_tables.iter_mut().zip(new_tables.iter()) {
            merge_tables(old_table, new_table, false);
        }
        return;
    }
    if let (true, Some(new_table)) = (old.is_table_like(), new.as_table_like()) {
        let inline = old.is_inline_table();
        if let Some(old_table) = old.as_table_like_mut() {
            merge_tables(old_table, new_table, inline);
            return;
        }
    }
    match (old.as_value_mut(), new.as_value()) {
        (Some(old_value), Some(new_value)) => {
            if !same_value(old_value, new_value) {
                // The comment after the old value stays after the new one.
                let decor = old_value.decor().clone();
                *old_value = new_value.clone();
                *old_value.decor_mut() = decor;
            }
        }
        _ => *old = new.clone(),
    }
}

/// Whether two values say the same, however each is written (quotes, spacing, comments).
fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::String(a), Value::String(b)) => a.value() == b.value(),
        (Value::Integer(a), Value::Integer(b)) => a.value() == b.value(),
        (Value::Float(a), Value::Float(b)) => a.value().to_bits() == b.value().to_bits(),
        (Value::Boolean(a), Value::Boolean(b)) => a.value() == b.value(),
        (Value::Datetime(a), Value::Datetime(b)) => a.value() == b.value(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same_value(a, b))
        }
        (Value::InlineTable(a), Value::InlineTable(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| same_value(a, b)))
        }
        _ => false,
    }
}
