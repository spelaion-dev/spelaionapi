//! The text of a network profile, edited in place: its comments, its order and every line that
//! does not change stay. What is written beside a hop goes with it when it is moved, or when
//! another one comes or goes.

use std::path::Path;

use spelaion_files::edit::{inline_below, merge_tables};
use spelaion_files::profiles::{AuthMethod, ProfileFile, ProfileHop, parse_profile};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table};

use super::is_same_server;
use crate::collections::{SaveError, with_lf};

fn would_not_read_back(file: &Path, detail: impl Into<String>) -> SaveError {
    SaveError::WouldNotReadBack {
        file: file.to_path_buf(),
        detail: detail.into(),
    }
}

/// `says` as a file of its own. What it says that no product takes is in the error.
pub(super) fn check(file: &Path, says: &ProfileFile) -> Result<(), SaveError> {
    written(file, says).map(drop)
}

fn written(file: &Path, says: &ProfileFile) -> Result<DocumentMut, SaveError> {
    let text = toml::to_string(says)
        .map_err(|_| would_not_read_back(file, "it cannot be written as TOML"))?;
    parse_profile(file, &text).map_err(|problem| SaveError::Invalid(problem.into()))?;
    document(file, &text)
}

fn document(file: &Path, text: &str) -> Result<DocumentMut, SaveError> {
    // Not the reader's message: it may quote the file.
    text.parse()
        .map_err(|_| would_not_read_back(file, "it is not a TOML document"))
}

/// The text `old`, which says `was`, saying `now`.
pub(super) fn edited(
    file: &Path,
    old: &str,
    was: &ProfileFile,
    now: &ProfileFile,
) -> Result<String, SaveError> {
    // Git may have written CRLF: the file goes back as it came.
    let crlf = old.find('\n').is_some_and(|end| old[..end].ends_with('\r'));
    let old_lf = with_lf(old);
    let mut document = document(file, &old_lf)?;
    let mut fresh = written(file, now)?;
    // As the shared code writes them: a table, with nothing under a header of its own.
    for name in ["proxy", "ssm", "kubernetes", "before"] {
        if let Some(table) = fresh.get_mut(name).and_then(Item::as_table_mut) {
            inline_below(table, &[]);
        }
    }
    for hop in hops_mut(&mut fresh)
        .into_iter()
        .flat_map(|all| all.iter_mut())
    {
        inline_below(hop, &[]);
    }
    // What is new goes after what there is, wherever it was here.
    unplace(fresh.as_table_mut());
    let (was_hops, now_hops) = (was.way_as_written().hops, now.way_as_written().hops);
    place_hops(&mut document, &mut fresh, &was_hops, &now_hops);
    merge_tables(document.as_table_mut(), fresh.as_table(), false);
    let text = document.to_string();
    match parse_profile(file, &text) {
        Ok(read_back) if read_back == *now => {}
        Ok(_) => return Err(would_not_read_back(file, "a value differs")),
        Err(problem) => return Err(would_not_read_back(file, problem.message)),
    }
    Ok(if text == old_lf {
        old.to_owned()
    } else if crlf {
        text.replace('\n', "\r\n")
    } else {
        text
    })
}

fn hops_mut(document: &mut DocumentMut) -> Option<&mut ArrayOfTables> {
    document.get_mut("hops")?.as_array_of_tables_mut()
}

/// Leaves each `[[hops]]` of `document` where its server is `now`, so that the two have the same
/// ones and each is merged with its own.
fn place_hops(
    document: &mut DocumentMut,
    fresh: &mut DocumentMut,
    was: &[ProfileHop],
    now: &[ProfileHop],
) {
    let (Some(old), Some(new)) = (hops_mut(document), hops_mut(fresh)) else {
        return;
    };
    let from = where_from(was, now);
    for (from, (new, hop)) in from.iter().zip(new.iter_mut().zip(now)) {
        // What it means when it is not there is not written for that.
        let said = from.and_then(|from| old.get(from)?.get("auth"));
        if from.is_some() && said.is_none() && hop.auth == [AuthMethod::Agent] {
            new.remove("auth");
        }
    }
    let as_they_were = (0..was.len()).map(Some);
    if from.iter().copied().eq(as_they_were) {
        return;
    }
    let mut placed = ArrayOfTables::new();
    for (from, new) in from.iter().zip(new.iter()) {
        let table = from.and_then(|from| old.get(from)).unwrap_or(new);
        let mut table = table.clone();
        unplace(&mut table);
        placed.push(table);
    }
    *old = placed;
}

/// Which of the ones that there were each of the ones that there are is: the same server, or else
/// the one that was in its place, with another server now.
fn where_from(was: &[ProfileHop], now: &[ProfileHop]) -> Vec<Option<usize>> {
    let mut from: Vec<Option<usize>> = vec![None; now.len()];
    let is_free = |from: &[Option<usize>], at: usize| at < was.len() && !from.contains(&Some(at));
    for (n, hop) in now.iter().enumerate() {
        if was.get(n).is_some_and(|other| is_same_server(hop, other)) {
            from[n] = Some(n);
        }
    }
    for (n, hop) in now.iter().enumerate() {
        if from[n].is_none() {
            let is_it = |at: &usize| is_free(&from, *at) && is_same_server(hop, &was[*at]);
            from[n] = (0..was.len()).find(is_it);
        }
    }
    for n in 0..now.len() {
        if from[n].is_none() && is_free(&from, n) {
            from[n] = Some(n);
        }
    }
    from
}

/// Forgets where `table` and all in it were in their text: it is written where it is found, after
/// what is before it.
fn unplace(table: &mut Table) {
    table.set_position(None);
    for (_, item) in table.iter_mut() {
        match item {
            Item::Table(inner) => unplace(inner),
            Item::ArrayOfTables(all) => all.iter_mut().for_each(unplace),
            Item::None | Item::Value(_) => {}
        }
    }
}
