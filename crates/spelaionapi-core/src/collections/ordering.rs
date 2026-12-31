//! The order that a team chooses for its tree (ADR-010): a number in each file, far enough apart
//! for what is moved to change only its own.

use super::editing::{TreeItem, moved_all, moved_as, parent};
use super::model::{FolderDefaults, Request};
use super::saving::{SaveError, Written};
use super::tree::{CollectionsFolder, Sibling};

/// How far apart the numbers are when there is room.
const STEP: i64 = 100;

/// The number that something gets, and the ones that those beside it need for that.
pub(super) struct Numbers {
    pub own: i64,
    pub others: Vec<(TreeItem, i64)>,
}

impl CollectionsFolder {
    /// Puts it in the folder `inside`, before `before` or, with `None`, the last one. With
    /// `inside` `None`, among the collections. When nobody had chosen an order there, all that is
    /// there gets a number.
    pub fn place(
        &self,
        item: &TreeItem,
        inside: Option<&str>,
        before: Option<&TreeItem>,
    ) -> Result<String, SaveError> {
        let id = item.id();
        let stays = parent(id) == inside;
        let mut there = self.siblings(inside)?;
        let was_at = there.iter().position(|one| stays && one.item == *item);
        if let Some(at) = was_at {
            there.remove(at);
        }
        let at = match before {
            None => there.len(),
            // Somebody else moved it, or deleted it.
            Some(before) => there
                .iter()
                .position(|one| one.item == *before)
                .ok_or_else(|| SaveError::Changed {
                    file: before.id().into(),
                })?,
        };
        if was_at == Some(at) {
            return Ok(id.to_owned());
        }
        let Numbers { own, others } = numbers(&there, at);
        let others = others.into_iter().map(|(one, order)| (one, Some(order)));
        if was_at.is_some() {
            // First its own: when it cannot be written, no other is touched.
            let own = [(item.clone(), Some(own))];
            self.number(own.into_iter().chain(others))?;
            return Ok(id.to_owned());
        }
        let (id, whole) = moved_all(self.move_with(item, inside, Some(own)))?;
        moved_as(id, whole.and(self.number(others).map(drop)))
    }

    /// Takes the order out of all that is in the folder `inside`, or with `None` of the
    /// collections: it is alphabetical again. What is below goes on as it is.
    pub fn alphabetical(&self, inside: Option<&str>) -> Result<(), SaveError> {
        let there = self.siblings(inside)?.into_iter();
        let numbered = there.filter(|one| one.order.is_some());
        self.number(numbered.map(|one| (one.item, None))).map(drop)
    }

    /// The number of what is new in the folder `inside`: `given`, or the last one when there is an
    /// order there.
    pub(crate) fn order_of_new(
        &self,
        inside: Option<&str>,
        given: Option<i64>,
    ) -> Result<Option<i64>, SaveError> {
        if given.is_some() {
            return Ok(given);
        }
        let last = self
            .siblings(inside)?
            .into_iter()
            .filter_map(|one| one.order);
        Ok(last.max().map(|last| last.saturating_add(STEP)))
    }

    /// The number of a copy of `item`, which goes just after it; `None` when it has none.
    pub(super) fn numbers_of_copy(&self, item: &TreeItem) -> Result<Option<Numbers>, SaveError> {
        let there = self.siblings(parent(item.id()))?;
        let at = there
            .iter()
            .position(|one| one.item == *item && one.order.is_some());
        Ok(at.map(|at| numbers(&there, at + 1)))
    }

    /// Gives each its number, or takes it out, and says what puts them all back. With only some of
    /// them nothing would be in a place that somebody asked for: when one cannot be written, the ones
    /// before it are put back.
    pub(super) fn number(
        &self,
        all: impl IntoIterator<Item = (TreeItem, Option<i64>)>,
    ) -> Result<Vec<Written>, SaveError> {
        let mut written = Vec::new();
        for (item, order) in all {
            match self.set_order(&item, order) {
                Ok(one) => written.extend(one),
                Err(problem) => return Err(put_back(written, problem)),
            }
        }
        Ok(written)
    }

    /// The trust is not told: an order is no part of it, nor is a file that says nothing else.
    pub(super) fn set_order(
        &self,
        item: &TreeItem,
        order: Option<i64>,
    ) -> Result<Option<Written>, SaveError> {
        match item {
            TreeItem::Request(id) => {
                let was = self.there(id)?;
                if was.order == order {
                    return Ok(None);
                }
                let now = Request {
                    order,
                    ..was.clone()
                };
                let (_, written) = self.write_request(id, Some(&was), &now)?;
                Ok(written)
            }
            TreeItem::Folder(id) => {
                let was = self.read_folder(id)?;
                if was.as_ref().and_then(|says| says.order) == order {
                    return Ok(None);
                }
                let now = FolderDefaults {
                    order,
                    ..was.clone().unwrap_or_default()
                };
                self.write_folder(id, was.as_ref(), &now)
            }
        }
    }
}

/// Puts back what was `written` before `problem`. What to say then: also which files could not be.
pub(super) fn put_back(written: Vec<Written>, problem: SaveError) -> SaveError {
    let files = written.into_iter().filter_map(|one| one.put_back().err());
    let files: Vec<_> = files.collect();
    if files.is_empty() {
        return problem;
    }
    SaveError::OrderLeft {
        files,
        problem: problem.into(),
    }
}

/// What puts something at `at` of `there`, which is in its order. It touches the fewest files: only
/// what has no number and goes before it, or all of them when nothing has one or there is no room.
/// What does not load keeps its place at the end.
fn numbers(there: &[Sibling], at: usize) -> Numbers {
    let at = there[..at].iter().filter(|one| one.loads).count();
    let there: Vec<&Sibling> = there.iter().filter(|one| one.loads).collect();
    numbers_beside(&there, at).unwrap_or_else(|| {
        let others = there.iter().enumerate();
        Numbers {
            own: nth(at),
            others: others
                .map(|(n, one)| (one.item.clone(), nth(if n < at { n } else { n + 1 })))
                .collect(),
        }
    })
}

/// `None` when the numbers that there are give it no place.
fn numbers_beside(there: &[&Sibling], at: usize) -> Option<Numbers> {
    let mut last = there.iter().filter_map(|one| one.order).max()?;
    let mut others = Vec::new();
    let mut before = None;
    for one in &there[..at] {
        before = one.order;
        if before.is_none() {
            last = last.checked_add(STEP)?;
            before = Some(last);
            others.push((one.item.clone(), last));
        }
    }
    let after = there.get(at).and_then(|one| one.order);
    let own = match (before, after) {
        (None, None) => None,
        (None, Some(after)) => after.checked_sub(STEP),
        (Some(before), None) => before.checked_add(STEP),
        (Some(before), Some(after)) => {
            Some(before.midpoint(after)).filter(|own| before < *own && *own < after)
        }
    };
    own.map(|own| Numbers { own, others })
}

/// The number of the one at `n` of a folder that is numbered from the start.
fn nth(n: usize) -> i64 {
    i64::try_from(n)
        .unwrap_or(i64::MAX)
        .saturating_add(1)
        .saturating_mul(STEP)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(there: &[Option<i64>], at: usize) -> (i64, Vec<(String, i64)>) {
        let there: Vec<Sibling> = there
            .iter()
            .enumerate()
            .map(|(n, order)| Sibling {
                item: TreeItem::Request(n.to_string()),
                order: *order,
                loads: true,
            })
            .collect();
        let Numbers { own, others } = numbers(&there, at);
        let others = others.into_iter();
        (
            own,
            others.map(|(one, n)| (one.id().to_owned(), n)).collect(),
        )
    }

    #[test]
    fn a_file_that_somebody_else_changed_is_not_put_back_and_is_named() {
        let place = tempfile::tempdir().unwrap();
        let path = |own: &str| place.path().join("apis/c").join(own);
        std::fs::create_dir_all(path("")).unwrap();
        let text = "schema_version = 1\nmethod = \"GET\"\nurl = \"https://a.example\"";
        for own in ["a.toml", "b.toml"] {
            std::fs::write(path(own), text).unwrap();
        }
        let folder = CollectionsFolder::new(place.path(), spelaion_files::FileOf::Person);
        let one = |own: &str, order| (TreeItem::Request(format!("c/{own}")), Some(order));
        let written = folder.number([one("a", 1), one("b", 2)]).unwrap();
        let theirs = format!("order = 7\n{text}");
        std::fs::write(path("a.toml"), &theirs).unwrap();
        match put_back(written, SaveError::NoName) {
            SaveError::OrderLeft { files, problem } => {
                assert_eq!(files, [path("a.toml")]);
                assert!(matches!(*problem, SaveError::NoName));
            }
            other => panic!("{other:?}"),
        }
        let read = |own: &str| std::fs::read_to_string(path(own)).unwrap();
        assert_eq!((read("a.toml"), read("b.toml")), (theirs, text.to_owned()));
    }

    fn all(numbers: &[(usize, i64)]) -> Vec<(String, i64)> {
        numbers.iter().map(|(n, to)| (n.to_string(), *to)).collect()
    }

    #[test]
    fn what_is_moved_changes_only_its_own_number() {
        let there = [Some(100), Some(200), Some(300)];
        assert_eq!(placed(&there, 0), (0, vec![]));
        assert_eq!(placed(&there, 1), (150, vec![]));
        assert_eq!(placed(&there, 3), (400, vec![]));
        assert_eq!(placed(&[Some(-3), Some(-1)], 1), (-2, vec![]));
        assert_eq!(placed(&[Some(i64::MIN), Some(i64::MAX)], 1).1, vec![]);
    }

    #[test]
    fn with_no_room_or_no_order_all_are_numbered() {
        let again = (200, all(&[(0, 100), (1, 300)]));
        assert_eq!(placed(&[Some(7), Some(8)], 1), again);
        assert_eq!(placed(&[Some(7), Some(7)], 1), again);
        assert_eq!(placed(&[None, None], 1), again);
        assert_eq!(placed(&[], 0), (100, vec![]));
        let last = [Some(1), Some(i64::MAX)];
        assert_eq!(placed(&last, 2), (300, all(&[(0, 100), (1, 200)])));
        assert_eq!(
            placed(&[Some(i64::MIN)], 0),
            (100, all(&[(0, 200)])),
            "before the lowest that there can be"
        );
    }

    #[test]
    fn what_has_no_number_gets_one_only_when_it_goes_before() {
        let there = [Some(100), None, None];
        assert_eq!(placed(&there, 1), (200, vec![]));
        assert_eq!(placed(&there, 2), (300, all(&[(1, 200)])));
        assert_eq!(placed(&there, 3), (400, all(&[(1, 200), (2, 300)])));
    }
}
