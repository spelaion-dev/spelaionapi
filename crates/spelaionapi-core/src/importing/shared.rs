//! Some collections that have the same variables and environments. Each one has a copy of them and
//! is read by itself, but what is a secret is decided with all of them at once: a token that only
//! one of them sends would be in clear in the copies of the others.

use super::levels::{Language, Theirs, as_postman};
use crate::postman::{Import, Marked, NotPostman, agree, imported, read_more};

/// Some collections of a program. They only know of each other what is a secret of what they have
/// in common.
pub(super) fn import(all: Vec<Theirs>, language: Language) -> Result<Vec<Import>, NotPostman> {
    let has_common = all.iter().any(|theirs| !theirs.shared.is_empty());
    let read = |theirs: Theirs| {
        let (says, report) = as_postman(theirs, language)?;
        let arriving = read_more(
            &says.collections,
            &says.environments,
            says.shared,
            Marked {
                sensitive: &says.sensitive,
                made_of: &says.made_of,
            },
        )?;
        Ok((arriving, report))
    };
    if !has_common {
        // Nothing but what each one is waits for the others.
        let all = all.into_iter().map(|theirs| {
            let (arriving, report) = read(theirs)?;
            Ok(report.told(imported(arriving)?))
        });
        return all.collect();
    }
    let all: Vec<_> = all.into_iter().map(read).collect::<Result<_, _>>()?;
    let (mut arriving, reports): (Vec<_>, Vec<_>) = all.into_iter().unzip();
    agree(&mut arriving)?;
    let all = arriving.into_iter().zip(reports);
    all.map(|(one, report)| Ok(report.told(imported(one)?)))
        .collect()
}
