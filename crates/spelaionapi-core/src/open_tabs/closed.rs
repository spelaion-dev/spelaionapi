//! The tabs that were closed, to be opened again: in memory only, and without what may be secret,
//! as those that are kept in a file are.

use super::{KeptTab, OpenTab, RestoredTab, kept, restored};
use crate::collections::Request;

/// How many of them: the oldest ones go.
const MOST: usize = 20;

/// The tabs closed since the app started, the last one at the end.
#[derive(Default)]
pub struct ClosedTabs {
    tabs: Vec<(usize, KeptTab)>,
}

/// A tab that is opened again.
#[derive(Clone)]
pub struct Reopened {
    pub tab: RestoredTab,
    /// Where it was among the others.
    pub at: usize,
}

impl ClosedTabs {
    /// Remembers `tab`, which was in the place `at` among the others.
    pub fn add(&mut self, tab: &OpenTab, at: usize, files: &impl Fn(&str) -> Option<Request>) {
        self.tabs.push((at, kept(tab, files).0));
        if self.tabs.len() > MOST {
            self.tabs.remove(0);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// Takes the last one that was closed, with the file of its request as it is now in `files`.
    /// One that only showed a file that is gone is passed over: it had nothing else.
    pub fn reopen(&mut self, files: &impl Fn(&str) -> Option<Request>) -> Option<Reopened> {
        while let Some((at, tab)) = self.tabs.pop() {
            if let Some(tab) = restored(tab, files) {
                return Some(Reopened { tab, at });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::collections::{Edited, Row, Times};
    use crate::open_tabs::{Place, RestoredPlace, Written};

    fn tab(url: &str, headers: Vec<Row>) -> OpenTab {
        OpenTab {
            place: Place::New {
                number: 1,
                folder: None,
            },
            active: true,
            pinned: true,
            written: Some(Written {
                edited: Edited {
                    method: "GET".into(),
                    url: url.into(),
                    query: Vec::new(),
                    path: BTreeMap::new(),
                    headers,
                    auth: None,
                    body: None,
                    follow_redirects: None,
                },
                others: Vec::new(),
            }),
            times: Times::default(),
            description: None,
            missing: Vec::new(),
        }
    }

    fn url_of(reopened: &Reopened) -> String {
        reopened.tab.written.as_ref().unwrap().edited.url.clone()
    }

    #[test]
    fn the_last_one_closed_comes_back_first_where_it_was() {
        let mut closed = ClosedTabs::default();
        assert!(closed.is_empty() && closed.reopen(&|_| None).is_none());
        for at in 0..25 {
            closed.add(&tab(&format!("http://a/{at}"), Vec::new()), at, &|_| None);
        }
        for at in (5..25).rev() {
            let back = closed.reopen(&|_| None).unwrap();
            assert_eq!((back.at, url_of(&back)), (at, format!("http://a/{at}")));
            assert!(back.tab.pinned);
        }
        assert!(closed.is_empty());
    }

    #[test]
    fn what_may_be_secret_is_not_even_in_memory() {
        let mut closed = ClosedTabs::default();
        let headers = vec![
            Row::new("Authorization", "Bearer hunter2"),
            Row::new("Accept", "text/plain"),
        ];
        closed.add(&tab("http://a/?token=hunter2", headers), 0, &|_| None);
        let (_, kept) = &closed.tabs[0];
        assert!(!toml::to_string(kept).unwrap().contains("hunter"));
        let back = closed.reopen(&|_| None).unwrap().tab;
        assert!(back.missing.contains(&"Authorization".to_owned()));
        let headers = back.written.unwrap().edited.headers;
        assert_eq!(headers[1], Row::new("Accept", "text/plain"));
    }

    #[test]
    fn one_that_only_showed_a_file_that_is_gone_is_passed_over() {
        let mut closed = ClosedTabs::default();
        closed.add(&tab("http://a/1", Vec::new()), 0, &|_| None);
        let shown = OpenTab {
            place: Place::Saved {
                request: "c/gone".into(),
                was: None,
            },
            written: None,
            ..tab("", Vec::new())
        };
        closed.add(&shown, 1, &|_| None);
        let back = closed.reopen(&|_| None).unwrap();
        assert!(matches!(back.tab.place, RestoredPlace::New { .. }));
        assert_eq!(url_of(&back), "http://a/1");
    }
}
