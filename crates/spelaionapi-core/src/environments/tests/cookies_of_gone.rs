//! An environment that is made with the name of one that is gone, whose cookies nobody deleted.

use super::*;
use crate::send::{Client, CookieWritten};

fn cookie() -> CookieWritten {
    CookieWritten {
        name: "sid".into(),
        value: SECRET.into(),
        domain: "a.test".into(),
        and_below: false,
        path: "/".into(),
        secure: false,
        http_only: false,
        expires: None,
    }
}

impl Person {
    fn app(&self) -> Client {
        Client::keeping_cookies(&self.personal(), self.keychain.clone())
    }

    /// The person's own folder, and a team's.
    fn both_folders(&self) -> [EnvironmentsFolder; 2] {
        let team = self.personal().with_file_name("team/.spelaion");
        std::fs::create_dir_all(&team).unwrap();
        [
            self.folder(),
            EnvironmentsFolder::team(&team, &self.personal()),
        ]
    }
}

/// Its file goes with no word to the app, as a pull takes it.
fn lost(folder: &EnvironmentsFolder, id: &str) {
    std::fs::remove_file(folder.open(id).unwrap().beside().join(format!("{id}.toml"))).unwrap();
}

#[test]
fn a_new_one_has_no_session_of_one_that_is_gone() {
    let person = Person::with("");
    for folder in person.both_folders() {
        for is_kept in [true, false] {
            for is_copy in [true, false] {
                let client = person.app();
                assert_eq!(folder.create("Shop", &client).unwrap(), "shop");
                let key = Some(folder.key("shop"));
                if is_kept {
                    let environment = folder.open("shop").unwrap();
                    environment.keep_cookies(&client, true).unwrap();
                }
                client.write_cookie(key.clone(), None, cookie()).unwrap();
                assert_eq!(client.cookies(key.clone()).len(), 1);
                assert_eq!(person.keychain.all().is_empty(), !is_kept);
                lost(&folder, "shop");

                let made = if is_copy {
                    folder.create("Other", &client).unwrap();
                    let keychain = person.keychain.as_ref();
                    let secrets = SecretsInCopy::Left;
                    let made = folder.duplicate("other", "Shop", secrets, keychain, &client);
                    lost(&folder, "other");
                    made.unwrap()
                } else {
                    folder.create("Shop", &client).unwrap()
                };
                assert_eq!(made, "shop");
                assert!(client.cookies(key.clone()).is_empty());
                assert!(!client.cookies_kept(&key).on);
                assert!(person.keychain.all().is_empty());
                drop(client);
                let client = person.app();
                assert!(client.cookies(key.clone()).is_empty());
                lost(&folder, "shop");
            }
        }
    }
}

/// Its name is that of another then: it never starts with them.
#[test]
fn a_new_one_is_called_another_way_while_those_cookies_cannot_be_deleted() {
    let person = Person::with("");
    for folder in person.both_folders() {
        let first = person.app();
        folder.create("Shop", &first).unwrap();
        let environment = folder.open("shop").unwrap();
        environment.keep_cookies(&first, true).unwrap();
        lost(&folder, "shop");
        // Another window has the files.
        let second = person.app();
        assert_eq!(folder.create("Shop", &second).unwrap(), "shop-2");
        assert!(first.cookies_kept(&Some(folder.key("shop"))).on);
    }
}

/// With its file again it is the same one, as in another branch: nothing tells it apart.
#[test]
fn one_that_comes_back_with_its_file_has_its_cookies() {
    let person = Person::with("");
    for folder in person.both_folders() {
        let client = person.app();
        folder.create("Shop", &client).unwrap();
        let key = Some(folder.key("shop"));
        client.write_cookie(key.clone(), None, cookie()).unwrap();
        let file = folder.open("shop").unwrap().beside().join("shop.toml");
        let text = std::fs::read(&file).unwrap();
        lost(&folder, "shop");
        std::fs::write(&file, text).unwrap();
        assert_eq!(client.cookies(key).len(), 1);
    }
}
