//! The order in which other programs show what is in a folder, as the numbers of ours (ADR-010).

use super::levels::{Folder, Request};

/// Where a program puts something in its folder.
#[derive(Debug, Clone, Default)]
pub(crate) struct Key {
    pub number: f64,
    /// What decides between two with the same number, where the program has it.
    pub id: String,
}

/// How a program shows what is in a folder.
#[derive(Clone, Copy)]
pub(crate) enum Sequence {
    /// All of it together: the lowest first, and one with no number as if it had 0. Of two with the
    /// same, first the one with the higher id.
    Together,
    /// The folders and then the requests. A folder's number is its place among the folders, where
    /// the ones with none are by name. The requests with none go last.
    FoldersFirst,
}

/// The numbers of the folders and those of the requests, each in the order that they came. All are
/// `None` when nobody gave a number to anything there.
pub(super) fn numbers(
    sequence: Sequence,
    folders: &[Folder],
    requests: &[Request],
) -> (Vec<Option<i64>>, Vec<Option<i64>>) {
    let keys: Vec<Option<&Key>> = (folders.iter().map(|one| one.key.as_ref()))
        .chain(requests.iter().map(|one| one.key.as_ref()))
        .collect();
    let mut numbers = vec![None; keys.len()];
    if keys.iter().any(Option::is_some) {
        let shown = match sequence {
            Sequence::Together => together(&keys),
            Sequence::FoldersFirst => {
                let mut shown = folders_shown(folders);
                let mut others: Vec<usize> = (folders.len()..keys.len()).collect();
                let number = |n: &usize| keys[*n].map_or(f64::INFINITY, |key| key.number);
                others.sort_by(|a, b| number(a).total_cmp(&number(b)));
                shown.append(&mut others);
                shown
            }
        };
        for (n, number) in shown.into_iter().zip((1..).map(|n: i64| n * 100)) {
            numbers[n] = Some(number);
        }
    }
    let requests = numbers.split_off(folders.len());
    (numbers, requests)
}

fn together(keys: &[Option<&Key>]) -> Vec<usize> {
    let none = Key::default();
    let key = |n: &usize| keys[*n].unwrap_or(&none);
    let mut shown: Vec<usize> = (0..keys.len()).collect();
    shown.sort_by(|a, b| {
        let (a, b) = (key(a), key(b));
        (a.number.total_cmp(&b.number)).then_with(|| b.id.cmp(&a.id))
    });
    shown
}

fn folders_shown(folders: &[Folder]) -> Vec<usize> {
    let mut by_name: Vec<usize> = (0..folders.len()).collect();
    by_name.sort_by_cached_key(|n| folders[*n].name.to_lowercase());
    let place = |n: usize| {
        let number = folders[n].key.as_ref()?.number;
        (number >= 1.0 && number.fract() == 0.0).then_some(number)
    };
    let (mut placed, others): (Vec<usize>, Vec<usize>) =
        by_name.into_iter().partition(|n| place(*n).is_some());
    placed.sort_by(|a, b| {
        place(*a)
            .partial_cmp(&place(*b))
            .unwrap_or_else(|| a.cmp(b))
    });
    // The ones that say the same place are in it together.
    let mut shown: Vec<Vec<usize>> = others.into_iter().map(|n| vec![n]).collect();
    for n in placed {
        // A place far away is the last one.
        let at = place(n).map_or(usize::MAX, |place| place as usize - 1);
        match shown.get_mut(at) {
            Some(there) if place(there[0]) == place(n) => there.push(n),
            Some(_) | None => shown.insert(at.min(shown.len()), vec![n]),
        }
    }
    shown.into_iter().flatten().collect()
}
