//! Our own files, in a zip that is opened where they go: `.spelaion/` with the collection, what
//! its bodies send and the environments. It is a team's folder: nothing in it is of one person.

use std::collections::BTreeMap;
use std::io::{Cursor, Write as _};
use std::path::Path;

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::secret_places::Cleaner;
use super::{Clean, Given, NewFile, NotExported, What};
use crate::collections::{Defaults, Folder, SaveError, as_file_name, folder_text, request_text};
use crate::environments::{Tls, authority_to_share, is_a_teams, team_text};
use crate::problem::{FileProblem, ProblemReason};

/// What is in the zip, by its path there.
type Files = BTreeMap<String, Vec<u8>>;

pub(super) fn write(clean: &mut Clean, cleaner: &Cleaner) -> Result<Vec<NewFile>, NotExported> {
    let folder = clean.folder().clone();
    let mut files = Files::new();
    add_folder(clean, cleaner, &folder, &mut Vec::new(), &mut files);
    for given in clean.environments.clone() {
        add_environment(clean, cleaner, &given, &mut files)?;
    }
    for (name, bytes) in &files {
        cleaner.check(name, bytes)?;
    }
    let no_zip = |error: zip::result::ZipError| NotExported::NoZip {
        detail: error.to_string(),
    };
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in &files {
        // With no date: the same collection is the same file.
        let options = SimpleFileOptions::DEFAULT;
        zip.start_file(name.as_str(), options).map_err(no_zip)?;
        zip.write_all(bytes).map_err(|error| no_zip(error.into()))?;
    }
    let bytes = zip.finish().map_err(no_zip)?.into_inner();
    let name = format!("{}.zip", as_file_name(folder.name()));
    Ok(vec![NewFile { name, bytes }])
}

fn add_folder(
    clean: &mut Clean,
    cleaner: &Cleaner,
    folder: &Folder,
    place: &mut Vec<String>,
    files: &mut Files,
) {
    place.push(folder.name().to_owned());
    if let Defaults::Loaded { file, says } = &folder.defaults {
        match folder_text(file, says) {
            Ok(text) => {
                let text = without_secrets(clean, cleaner, place, &text);
                files.insert(format!(".spelaion/apis/{}/_folder.toml", folder.id), text);
            }
            Err(error) => broken(clean, place, file, error),
        }
    }
    for entry in &folder.requests {
        let Ok(says) = &entry.content else {
            continue;
        };
        place.push(entry.name().to_owned());
        match request_text(&entry.file, &entry.id, says) {
            Ok(text) => {
                let text = without_secrets(clean, cleaner, place, &text);
                files.insert(format!(".spelaion/apis/{}.toml", entry.id), text);
                let sent = clean.files.get(&entry.id).into_iter().flatten();
                for (name, bytes) in sent {
                    let path = beside(&folder.id, name);
                    files.insert(format!(".spelaion/apis/{path}"), bytes.clone());
                }
            }
            Err(error) => broken(clean, place, &entry.file, error),
        }
        place.pop();
    }
    for inside in &folder.folders {
        add_folder(clean, cleaner, inside, place, files);
    }
    place.pop();
}

/// One that cannot be a team's.
fn broken(clean: &mut Clean, place: &[String], file: &Path, error: SaveError) {
    let problem = match error {
        SaveError::Invalid(problem) | SaveError::DoesNotLoad(problem) => problem,
        other => {
            let detail = other.to_string();
            FileProblem::new(file, ProblemReason::Shared { detail })
        }
    };
    clean.leave_out(place, What::Broken(Box::new(problem)));
}

/// Where the file `name` of a request in `folder` is: it stays in its collection.
fn beside(folder: &str, name: &str) -> String {
    let mut path: Vec<&str> = folder.split('/').collect();
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(path.pop()),
            part => path.push(part),
        }
    }
    path.join("/")
}

/// `text`, of a file of ours whose values are clean, with its comments clean too.
fn without_secrets(clean: &mut Clean, cleaner: &Cleaner, place: &[String], text: &str) -> Vec<u8> {
    let mut now = String::with_capacity(text.len());
    let mut from = 0;
    for (start, end) in comments(text) {
        now.push_str(&text[from..start]);
        now.push_str(&cleaner.comment(&text[start..end]));
        from = end;
    }
    now.push_str(&text[from..]);
    if now != text {
        clean.leave_out(place, What::Hidden);
    }
    now.into_bytes()
}

/// Where the comments of a TOML are: what is after a `#` that is in no string, to the end of its
/// line.
pub(super) fn comments(text: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(len) = text[at..].find(['#', '"', '\'']) {
        at += len;
        let rest = &text[at..];
        if rest.starts_with('#') {
            let end = rest.find('\n').map_or(text.len(), |len| at + len);
            found.push((at + 1, end));
            at = end;
            continue;
        }
        let quote = &rest[..1];
        let three = quote.repeat(3);
        let closes = if rest.starts_with(&three) {
            &three
        } else {
            quote
        };
        at += closes.len();
        // In one with `'`, a `\` is only that.
        let escapes = quote == "\"";
        loop {
            let rest = &text[at..];
            if rest.is_empty() {
                break;
            }
            if escapes && rest.starts_with('\\') {
                let next = rest.chars().nth(1).map_or(0, char::len_utf8);
                at += 1 + next;
            } else if rest.starts_with(closes) {
                at += closes.len();
                // `"""a""""`: one more is of what it says.
                while closes.len() == 3 && text[at..].starts_with(quote) {
                    at += 1;
                }
                break;
            } else {
                at += rest.chars().next().map_or(0, char::len_utf8);
            }
        }
    }
    found
}

/// The types that every one has: another is in a file that is not in the zip.
const TYPES: [&str; 3] = ["dev", "test", "prod"];

fn add_environment(
    clean: &mut Clean,
    cleaner: &Cleaner,
    given: &Given,
    files: &mut Files,
) -> Result<(), NotExported> {
    let place = [given.name().to_owned()];
    let mut says = given.says.clone();
    if let Some(own) = says.env.take_if(|own| !TYPES.contains(&own.as_str())) {
        clean.leave_out(&place, What::EnvironmentType(own));
    }
    if let Some(tls) = &says.tls {
        let mut now = tls.clone();
        now.verify = now.verify.filter(|verify| *verify);
        let folder = given.file.parent().unwrap_or(Path::new(""));
        now.authorities.clear();
        for file in &tls.authorities {
            let Some(bytes) = authority_to_share(folder, file) else {
                continue;
            };
            let path = beside(".spelaion/environments", file);
            if cleaner.check(&path, &bytes).is_ok() {
                files.insert(path, bytes);
                now.authorities.push(file.clone());
            }
        }
        if !is_a_teams(&now) {
            now.client_certificate = None;
            now.client_key = None;
        }
        if now != *tls {
            clean.leave_out(&place, What::Tls);
        }
        says.tls = (now != Tls::default()).then_some(now);
    }
    let text = team_text(&given.file, &says)?;
    let text = without_secrets(clean, cleaner, &place, &text);
    files.insert(format!(".spelaion/environments/{}.toml", given.id), text);
    Ok(())
}
