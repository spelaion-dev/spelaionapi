//! Some collections with the environments that are of all of them. What each one sends, and what it
//! hides, is what it would be with all their requests in one collection.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value as Json, json};

use super::{export, named, request, with_token};
use crate::importing::tests::{Arrived, SECRET, import_of, worth_in};
use crate::postman::{Import, NotPostman, What};

/// The environments of all the collections, by their names, in each format.
fn everywhere(base: &Json, all: &[(&str, Json)]) -> [String; 2] {
    let sub = |(name, data): &(&str, Json)| json!({ "name": name, "data": data });
    let version_5 = json!({ "type": "environment.insomnia.rest/5.0", "name": "Everywhere",
        "environments": { "name": "Base", "data": base,
            "subEnvironments": all.iter().map(sub).collect::<Vec<_>>() } });
    let mut version_4 = vec![
        json!({ "_id": "g", "_type": "workspace", "name": "Everywhere", "scope": "environment" }),
        json!({ "_id": "b", "_type": "environment", "parentId": "g", "name": "Base", "data": base }),
    ];
    version_4.extend(all.iter().enumerate().map(|(n, (name, data))| {
        json!({ "_id": format!("n{n}"), "_type": "environment", "parentId": "b", "name": name,
            "data": data })
    }));
    [version_5.to_string(), export(version_4.into())]
}

fn get(name: &str, url: &str) -> Json {
    request(json!({ "name": name, "url": url }))
}

/// An environment that only one collection has.
fn own(name: &str, data: Json) -> Json {
    json!({ "_id": format!("own-{name}"), "_type": "environment", "parentId": "e", "name": name,
        "data": data })
}

fn arrived(files: &[&String]) -> Arrived {
    let texts: Vec<&str> = files.iter().map(|text| text.as_str()).collect();
    Arrived::of(&texts)
}

/// An address with its secret in the query is a server for the one that asks it. Another that
/// does not ask it says nothing against that.
#[test]
fn a_server_goes_on_being_one_when_another_collection_does_not_ask_it() {
    let hook = format!("https://a.example/hook?token={SECRET}");
    let sent = format!("GET {hook}\n");
    let told = What::SecretOfServer("hook".into());
    let one = named("One", &[get("One", "{{ _.hook }}")]);
    let others = [
        vec![],
        vec![get("One", "http://b.example")],
        vec![with_token("{{ _.other }}")],
        // It has a value of its own for it, in an environment that only it has.
        vec![own("Own", json!({ "hook": hook.replace("a.", "b.") }))],
    ];
    for others in others {
        let other = named("Other", &others);
        for all in everywhere(
            &json!({ "hook": hook, "other": "x1" }),
            &[("Night", json!({}))],
        ) {
            for files in [[&one, &other, &all], [&all, &other, &one]] {
                let arrived = arrived(&files);
                assert_eq!(arrived.sends("Night (One)", "One/One"), sent);
                arrived.tells("Night", &told);
                // Where nobody asks it, it is what it was.
                let there = arrived.worth("Night (Other)", "hook");
                assert_eq!(there, Some((hook.clone(), true)));
                if arrived.environments().contains(&"Own") {
                    let own = arrived.worth("Own", "hook").unwrap();
                    assert!(own.1, "{own:?}");
                }
            }
        }
    }
}

/// What has a secret is one, and says nothing of what else it is made of.
#[test]
fn what_is_next_to_a_secret_goes_on_being_sent() {
    let base = json!({ "base": "http://a.example/{{ _.version }}", "version": "v2",
        "link": "{{ _.base }}/r?x={{ _.plain }}", "plain": SECRET });
    let asks = get("Asks", "{{ _.base }}/orders");
    let one = named("One", &[asks.clone(), with_token("{{ _.plain }}")]);
    let other = named("Other", &[asks]);
    for all in everywhere(&base, &[("Night", json!({}))]) {
        let arrived = arrived(&[&one, &other, &all]);
        arrived.keeps(SECRET);
        for name in ["One", "Other"] {
            let environment = format!("Night ({name})");
            let sent = arrived.sends(&environment, &format!("{name}/Asks"));
            assert_eq!(sent, "GET http://a.example/v2/orders\n");
            for (variable, is_secret) in [("plain", true), ("link", true), ("version", false)] {
                let worth = arrived.worth(&environment, variable).unwrap();
                assert_eq!(worth.1, is_secret, "{variable} of {environment}");
            }
        }
    }
}

/// A collection can know that a variable is of a credential only where it is worth nothing.
#[test]
fn a_secret_is_one_in_every_environment_that_has_it() {
    let live = json!({ "plain": SECRET });
    let test = json!({ "alias": "{{ _.plain }}" });
    let one = named("One", &[with_token("{{ _.plain }}")]);
    let other = named("Other", &[with_token("{{ _.alias }}")]);
    for all in everywhere(&json!({}), &[("Live", live), ("Test", test)]) {
        for files in [[&one, &other, &all], [&other, &one, &all]] {
            let arrived = arrived(&files);
            arrived.keeps(SECRET);
            for name in ["One", "Other"] {
                let worth = arrived.worth(&format!("Live ({name})"), "plain");
                assert_eq!(worth, Some((SECRET.to_owned(), true)), "{name}");
            }
        }
    }
    // The first environment says nothing of it, or does not have it.
    let night = json!({ "alias": "{{ _.plain }}", "plain": SECRET });
    let one = named("One", &[with_token("{{ _.alias }}")]);
    for live in [json!({ "alias": "x" }), json!({})] {
        let all = [("Live", live), ("Night", night.clone())];
        for all in everywhere(&json!({}), &all) {
            arrived(&[&one, &named("Other", &[]), &all]).keeps(SECRET);
        }
    }
}

/// One that a collection keeps as a secret in an environment of its own, with a value or with one
/// that is not in the file, is a secret of all.
#[test]
fn a_secret_of_an_environment_that_only_one_has_is_one_for_all() {
    let kept = |says: Json| {
        json!({ "_id": "s", "_type": "environment", "parentId": "e", "name": "Own",
            "kvPairData": [says] })
    };
    for owns in [
        kept(json!({ "name": "plain", "value": "encrypted", "type": "secret" })),
        kept(json!({ "name": "plain", "value": "", "type": "secret" })),
        // It is one there because of what it has, which is not in the file.
        json!({ "_id": "s", "_type": "environment", "parentId": "e", "name": "Own",
            "kvPairData": [
                { "name": "mine", "value": "", "type": "secret" },
                { "name": "plain", "value": "of {{ _.vault.mine }}" },
            ] }),
        own(
            "Own",
            json!({ "plain": "ghp_0123456789abcdefghijABCDEFGHIJ456789" }),
        ),
    ] {
        let one = named("One", &[owns]);
        let other = named("Other", &[get("One", "http://a.example/{{ _.plain }}")]);
        for all in everywhere(&json!({}), &[("Live", json!({ "plain": SECRET }))]) {
            let arrived = arrived(&[&one, &other, &all]);
            arrived.keeps(SECRET);
        }
    }
}

/// In an environment that only one has, the others say what they would if they had it: with what
/// they have in none, and not of what the environment gives another value.
#[test]
fn what_the_others_say_is_so_in_an_environment_that_only_one_has() {
    // Of each collection, a variable of its own and what it sends as a token.
    type Has = (Option<&'static str>, Option<&'static str>);
    let hides = |base: Json, gives: Json, [one, other]: [Has; 2], variable: &str| {
        let says = |has: Has| has.1.map(with_token).into_iter().collect::<Vec<_>>();
        let mine = |has: Has| has.0.map(|value| ("mine", value)).into_iter().collect();
        let [mine, mine_there]: [Vec<_>; 2] = [mine(one), mine(other)];
        let own = [own("Own", gives)];
        let split = [
            with_its_own("One", &[&says(one)[..], &own].concat(), &mine),
            with_its_own("Other", &says(other), &mine_there),
        ];
        let both = [says(one), says(other), own.to_vec()].concat();
        let both = with_its_own("Both", &both, &[mine, mine_there].concat());
        let [all, _] = everywhere(&base, &[]);
        let worth = |files: &[&str]| {
            let worth = worth_in(&import_of(files).unwrap(), "Own", variable);
            worth.unwrap().1
        };
        let is_secret = worth(&[&split[0], &split[1], &all]);
        assert_eq!(is_secret, worth(&[&both, &all]), "{variable}, {both}");
        is_secret
    };

    // `link` has a value only with what the other has.
    let base = json!({ "link": "{{ _.mine }}", "plain": SECRET });
    let has = [(None, Some("{{ _.link }}")), (Some("{{ _.plain }}"), None)];
    assert!(hides(base.clone(), json!({}), has, "plain"));
    assert!(!hides(base, json!({ "link": "x1" }), has, "plain"));

    // The same, when what says that it is a secret is its name.
    let base = json!({ "api_token": "{{ _.mine }}", "plain": SECRET });
    let has = [(None, None), (Some("{{ _.plain }}"), None)];
    assert!(hides(base.clone(), json!({}), has, "plain"));
    assert!(!hides(base, json!({ "api_token": "x1" }), has, "plain"));

    // What it has in none is not so where it has another.
    let has = [(Some("{{ _.plain }}"), Some("{{ _.mine }}")), (None, None)];
    let gives = json!({ "mine": "x1" });
    assert!(!hides(json!({ "plain": SECRET }), gives, has, "plain"));
}

/// One that only a collection has is a secret in all its environments if it is in one, also when
/// it is so there for what another says.
#[test]
fn a_secret_for_what_another_says_is_one_in_the_rest() {
    let own = own("Own", json!({ "mine": SECRET }));
    let one = with_its_own("One", &[own], &[("mine", "{{ _.a }}")]);
    let other = named("Other", &[with_token("{{ _.a }}")]);
    for all in everywhere(&json!({ "a": "x1" }), &[("Night", json!({}))]) {
        arrived(&[&one, &other, &all]).keeps(SECRET);
    }
}

/// A collection can have a value of its own for one of all. What another says of one that is made
/// of that one is of the value that it has there.
#[test]
fn one_that_is_here_instead_of_one_of_all_is_another() {
    let key = "of-the-key";
    let whole = "{{ _['my name'] }}:{{ _.key }}";
    let get = |url: &str| get("One", url);
    let basic = json!({ "type": "basic", "username": "u", "password": "{{ _.whole }}" });
    let basic = request(json!({ "name": "Two", "authentication": basic }));
    let hook = format!("https://b.example/h?token={SECRET}");
    // What is of all, what the collection has instead, what it asks, and what the other does.
    for (name, here, asks, other) in [
        (
            "acme",
            "beta",
            "https://{{ _['my name'] }}.api.example/x",
            with_token("{{ _.whole }}"),
        ),
        (
            "a.example",
            "b.example",
            "https://{{ _['my name'] }}/x",
            basic,
        ),
        (
            "https://a.example/h",
            &hook,
            "{{ _['my name'] }}",
            with_token("{{ _.whole }}"),
        ),
        // Nobody says it: it is one for who sends it.
        (
            &format!("https://ana:{SECRET}@a.example"),
            &hook,
            "{{ _['my name'] }}",
            get("http://a.example"),
        ),
    ] {
        let sent = format!("GET {}\n", asks.replace("{{ _['my name'] }}", here));
        let one = with_its_own("One", &[get(asks)], &[("my name", here)]);
        let other = [other];
        let others = [
            named("Other", &other),
            // It has another too: nobody has the one of all.
            with_its_own("Other", &other, &[("my name", "c.example")]),
        ];
        // With another that has nearly the same name, it is called something else here.
        let base = json!({ "My name": "x", "my name": name, "key": key, "whole": whole });
        for other in &others {
            for (base, environments, environment) in [
                (base.clone(), vec![], "One"),
                (base.clone(), vec![("Night", json!({}))], "Night (One)"),
                (json!({}), vec![("Night", base.clone())], "Night (One)"),
            ] {
                for all in everywhere(&base, &environments) {
                    for files in [[&one, other, &all], [&all, other, &one]] {
                        let arrived = arrived(&files);
                        assert_eq!(arrived.sends(environment, "One/One"), sent);
                        if other.contains("{{ _.whole }}") {
                            arrived.keeps(key);
                        }
                    }
                }
            }
        }
    }
}

/// With a value of its own for one of all, a collection says to the others what it would say in
/// one with all the requests, and no more: in an environment that all have, in one that only
/// another has, and with none.
#[test]
fn what_is_here_instead_of_one_of_all_is_said_to_the_others() {
    let key = "of-the-key";
    let ask = |url: &str| get("R", url);
    let header = json!([{ "name": "X-Api-Key", "value": "{{ _.x }}" }]);
    let header = request(json!({ "name": "R", "headers": header }));
    let token = with_token("{{ _.x }}");
    let made_of_z = json!({ "x": "{{ _.k }}", "k": "a", "z": key });
    let password = json!({ "password": "{{ _.y }}", "y": "{{ _.k }}", "k": "a", "z": key });
    // What is of all, what one has instead and asks, the same of the other, and whether the other
    // has a variable as a secret.
    for (base, own_k, asks, own_x, other_asks, variable, is_secret) in [
        // The key that one sends is made of `z`, whether the other sends it or not.
        (&made_of_z, "{{ _.z }}", Some(&token), None, None, "z", true),
        (
            &made_of_z,
            "{{ _.z }}",
            Some(&token),
            None,
            Some(&token),
            "z",
            true,
        ),
        // Nobody sends the one of `one`.
        (
            &made_of_z,
            "{{ _.z }}",
            None,
            None,
            Some(&token),
            "z",
            false,
        ),
        // The other has no such key, but has what it is made of.
        (
            &json!({ "x": "{{ _.z }}", "k": "a", "z": key }),
            "b",
            Some(&token),
            Some("b"),
            None,
            "z",
            true,
        ),
        // It is one for its name.
        (
            &password,
            "{{ _.z }}",
            Some(&ask("http://a.example/{{ _.password }}")),
            None,
            None,
            "z",
            true,
        ),
        // One has another server, and for the other it is no server.
        (
            &json!({ "x": "{{ _.k }}", "k": key }),
            "b.example",
            Some(&ask("https://{{ _.x }}/y")),
            None,
            Some(&header),
            "k",
            true,
        ),
    ] {
        let list = |one: Option<&Json>| one.cloned().into_iter().collect::<Vec<_>>();
        let one = with_its_own("One", &list(asks), &[("k", own_k)]);
        let own_x: Vec<_> = own_x.map(|x| ("x", x)).into_iter().collect();
        let mut says = list(other_asks);
        let other = with_its_own("Other", &says, &own_x);
        says.push(own("Own", json!({})));
        let with_an_environment = with_its_own("Other", &says, &own_x);
        for (other, environments, environment) in [
            (&other, vec![], "Other"),
            (&other, vec![("Night", json!({}))], "Night (Other)"),
            (&with_an_environment, vec![], "Own"),
        ] {
            for all in everywhere(base, &environments) {
                for files in orders([&one, other, &all]) {
                    let import = import_of(&files.map(String::as_str)).unwrap();
                    let worth = worth_in(&import, environment, variable);
                    assert_eq!(
                        worth.map(|worth| worth.1),
                        Some(is_secret),
                        "{variable} in {environment}, {one}\n{other}\n{all}"
                    );
                }
            }
        }
    }
}

/// One that is a secret for what a collection has instead is so where it is made of that. In an
/// environment where it is not, it is the one of all: the others do not have it in clear.
#[test]
fn a_secret_of_what_is_here_instead_is_in_clear_in_none() {
    let address = format!("https://ana:{SECRET}@a.example");
    let asks = get("R", "http://a.example/{{ _.a }}");
    let one = with_its_own("One", &[asks], &[("b", &address)]);
    let other = named("Other", &[]);
    let environments = [("Night", json!({})), ("Day", json!({ "a": "{{ _.b }}" }))];
    let base = json!({ "a": "plain", "b": "http://b.example" });
    for all in everywhere(&base, &environments) {
        for files in orders([&one, &other, &all]) {
            let import = import_of(&files.map(String::as_str)).unwrap();
            for environment in ["Day (One)", "Night (One)", "Day (Other)", "Night (Other)"] {
                let worth = worth_in(&import, environment, "a");
                assert!(worth.is_some_and(|worth| worth.1), "{environment}");
            }
        }
    }
}

/// One of all that a collection makes of its own, wherever it has it, is another one: a secret in
/// it says nothing of the one that the others have.
#[test]
fn a_secret_that_is_made_of_its_own_everywhere_is_only_there() {
    let asks = get("R", "http://a.example/{{ _.a }}");
    let address = format!("https://ana:{SECRET}@a.example");
    let own = with_its_own("Own", std::slice::from_ref(&asks), &[("b", &address)]);
    let other = named("Other", &[asks]);
    let base = json!({ "a": "{{ _.b }}/x", "b": "word" });
    for all in everywhere(&base, &[("Night", json!({}))]) {
        for files in orders([&own, &other, &all]) {
            let import = import_of(&files.map(String::as_str)).unwrap();
            for (environment, is_secret) in [("Night (Own)", true), ("Night (Other)", false)] {
                let worth = worth_in(&import, environment, "a").unwrap();
                assert_eq!(worth.1, is_secret, "{environment}");
            }
        }
    }
}

/// One that is a secret for its value in an environment is so in the next one, and there a
/// collection makes it of its own: that one is a secret too, and what it is made of, for all.
#[test]
fn a_secret_that_is_made_of_its_own_somewhere_hides_that_too() {
    let own = with_its_own("Own", &[], &[("hook", "{{ _.plain }}")]);
    let asks = request(json!({ "name": "R", "url": "http://a.example",
        "authentication": { "type": "bearer", "token": "{{ _.b }}" } }));
    let other = named("Other", &[asks]);
    let address = format!("https://h.example/hook?token={SECRET}");
    let base = json!({ "b": "of-b", "c": address, "hook": "x", "plain": "word" });
    // The second one has a part, too, that is a secret for what the other collection asks.
    for c in ["{{ _.hook }}", "{{ _.hook }}/{{ _.b }}"] {
        let environments = [("Night", json!({})), ("Day", json!({ "c": c }))];
        for all in everywhere(&base, &environments) {
            for files in orders([&own, &other, &all]) {
                let import = import_of(&files.map(String::as_str)).unwrap();
                for environment in ["Night (Own)", "Day (Own)", "Night (Other)", "Day (Other)"] {
                    let worth = worth_in(&import, environment, "plain");
                    assert!(worth.is_some_and(|worth| worth.1), "{c} in {environment}");
                }
            }
        }
    }
}

/// A variable that is a secret in an environment of another collection is one here too, where it
/// is made of a value of its own. That says nothing of this value.
#[test]
fn what_is_made_of_its_own_is_a_secret_as_the_one_of_all() {
    let one = with_its_own("One", &[], &[("name", "bob")]);
    let own = own(
        "Own",
        json!({ "who": format!("https://ana:{SECRET}@a.example") }),
    );
    let other = named("Other", &[own]);
    let base = json!({ "who": "{{ _.name }}:x", "name": "ana" });
    for all in everywhere(&base, &[]) {
        for files in orders([&one, &other, &all]) {
            let import = import_of(&files.map(String::as_str)).unwrap();
            let hides = |name| worth_in(&import, "One", name).map(|worth| worth.1);
            assert_eq!(hides("who"), Some(true));
            assert_eq!(hides("name"), Some(false));
        }
    }
}

/// And the server that it is here is none for the others, that have it as a key.
#[test]
fn a_server_made_of_its_own_is_none_for_the_others() {
    let key = "of-the-key";
    let asks = get("R", "https://{{ _.x }}/y");
    let one = with_its_own("One", &[asks], &[("k", "b.example")]);
    let header = json!([{ "name": "X-Api-Key", "value": "{{ _.x }}" }]);
    let sends = named("Two", &[request(json!({ "name": "R", "headers": header }))]);
    let other = named("Other", &[]);
    let with_an_environment = named("Other", &[own("Own", json!({}))]);
    let base = json!({ "x": "{{ _.k }}", "k": key });
    for (other, environments, environment) in [
        (&other, vec![], "Other"),
        (&other, vec![("Night", json!({}))], "Night (Other)"),
        (&with_an_environment, vec![], "Own"),
    ] {
        for all in everywhere(&base, &environments) {
            for [a, b, c] in orders([&one, other, &sends]) {
                let import = import_of(&[a, b, c, &all]).unwrap();
                let worth = worth_in(&import, environment, "k");
                assert_eq!(worth, Some((key.to_owned(), true)), "{environment}");
            }
        }
    }
}

/// What is made of a value of its own is another too: it goes on being the server that is asked
/// when the one of all is a secret in an environment that only another collection has.
#[test]
fn a_server_made_of_its_own_goes_on_being_one() {
    let asks = get("One", "https://{{ _.server }}/x");
    let one = with_its_own("One", &[asks], &[("name", "b")]);
    let address = format!("https://ana:{SECRET}@a.example");
    let other = named("Other", &[own("Own", json!({ "server": address }))]);
    let base = json!({ "server": "{{ _.name }}.example", "name": "a" });
    for environments in [vec![], vec![("Night", json!({}))]] {
        let environment = match environments.is_empty() {
            true => "One",
            false => "Night (One)",
        };
        for all in everywhere(&base, &environments) {
            for files in [[&one, &other, &all], [&all, &other, &one]] {
                let arrived = arrived(&files);
                let sent = arrived.sends(environment, "One/One");
                assert_eq!(sent, "GET https://b.example/x\n");
                arrived.keeps(SECRET);
            }
        }
    }
}

/// An address is made of another variable, and one of them is another in some collection. For an
/// environment that gives another address, that variable is no server.
#[test]
fn what_an_environment_changes_is_not_what_it_was_made_of() {
    let key = "of-the-key";
    let own = own("Own", json!({ "address": "b.example", "name": key }));
    let ones = [
        named("One", std::slice::from_ref(&own)),
        with_its_own("One", &[own], &[("address", "d.example")]),
    ];
    let asks = get("R", "https://{{ _.address }}/x");
    let header = json!([{ "name": "X-Api-Key", "value": "{{ _.name }}" }]);
    let says = request(json!({ "name": "Two", "headers": header }));
    let other = named("Other", &[asks, says]);
    let another = with_its_own("Another", &[], &[("address", "c.example")]);
    let base = json!({ "address": "{{ _.name }}", "name": "a.example" });
    for environments in [vec![], vec![("Night", json!({}))]] {
        for all in everywhere(&base, &environments) {
            for one in &ones {
                for files in orders([one, &other, &all]) {
                    for files in [files.to_vec(), [&files[..], &[&another]].concat()] {
                        let files: Vec<_> = files.into_iter().map(String::as_str).collect();
                        let worth = worth_in(&import_of(&files).unwrap(), "Own", "name");
                        assert_eq!(worth, Some((key.to_owned(), true)), "{files:?}");
                    }
                }
            }
        }
    }
}

fn orders([a, b, c]: [&String; 3]) -> [[&String; 3]; 6] {
    [
        [a, b, c],
        [a, c, b],
        [b, a, c],
        [b, c, a],
        [c, a, b],
        [c, b, a],
    ]
}

/// What the report tells of each collection is there too when they have environments in common.
#[test]
fn each_collection_tells_what_it_leaves_out() {
    let one = |name: &str| {
        let header = json!([{ "name": "X-Id", "value": "{% uuid 'v4' %}" }]);
        named(
            name,
            &[
                request(json!({ "name": "Id", "headers": header })),
                json!({ "_id": "s", "_type": "websocket_request", "parentId": "w", "name": "Live",
                    "url": "wss://a.example" }),
            ],
        )
    };
    let alone = |name: &str| arrived(&[&one(name)]).told();
    let night = [("Night", json!({}))];
    for all in everywhere(&json!({ "plain": "x1" }), &night) {
        let together = arrived(&[&one("One"), &one("Other"), &all]).told();
        for name in ["One", "Other"] {
            let own = alone(name);
            assert!(own.len() >= 2, "{own:?}");
            for told in own {
                assert!(together.contains(&told), "{told} is not in {together:#?}");
            }
        }
    }
}

/// Numbers that are the same each time.
struct Any(u64);

impl Any {
    fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % most
    }

    fn one<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.below(all.len())]
    }
}

const NAMES: [&str; 6] = ["a", "b", "c", "hook", "plain", "mine"];

impl Any {
    /// A name of the ones of all, or the one that each collection has as its own.
    fn name(&mut self, own: &str) -> String {
        match self.one(&NAMES) {
            "mine" => own.to_owned(),
            name => name.to_owned(),
        }
    }

    /// One that can be made of `names`.
    fn value(&mut self, names: &[&str]) -> String {
        let (one, two) = (self.one(names), self.one(names));
        match self.below(12) {
            0 => "x1".to_owned(),
            1 => SECRET.to_owned(),
            2 => format!("https://h.example/hook?token={SECRET}"),
            3 => "http://a.example".to_owned(),
            4 => "b.example".to_owned(),
            5 => format!("http://a.example/{{{{ _.{one} }}}}"),
            6 => format!("{{{{ _.{one} }}}}/r?x={{{{ _.{two} }}}}"),
            7 => format!("https://ana:{SECRET}@a.example/x?token=1"),
            8 => "ghp_0123456789abcdefghijABCDEFGHIJ456789".to_owned(),
            9 => String::new(),
            _ => format!("{{{{ _.{one} }}}}"),
        }
    }

    fn values(&mut self, most: usize, names: &[&str]) -> Json {
        let many = self.below(most + 1);
        let pair = |any: &mut Self| (any.one(&NAMES[..5]).to_owned(), any.value(names).into());
        Json::Object((0..many).map(|_| pair(self)).collect::<Map<_, _>>())
    }

    fn asks(&mut self, name: &str, own: &str) -> Json {
        let (one, two) = (self.name(own), self.name(own));
        let says = match self.below(8) {
            0 => {
                json!({ "authentication": { "type": "bearer", "token": format!("{{{{ _.{one} }}}}") } })
            }
            1 => {
                json!({ "headers": [{ "name": "X-Api-Key", "value": format!("{{{{ _.{one} }}}}") }] })
            }
            2 => json!({ "url": format!("http://{{{{ _.{one} }}}}/p") }),
            3 => json!({ "url": format!("http://a.example/{{{{ _.{one} }}}}/q") }),
            4 => json!({ "url": format!("{{{{ _.{one} }}}}/{{{{ _.{two} }}}}/z") }),
            5 => {
                json!({ "headers": [{ "name": "X-Page", "value": format!("{{{{ _.{one} }}}}") }] })
            }
            _ => json!({ "url": format!("{{{{ _.{one} }}}}") }),
        };
        let mut says = request(says);
        says["name"] = name.into();
        says["_id"] = name.into();
        says
    }
}

/// `named`, with one more variable of its own.
fn with_its_own(name: &str, says: &[Json], own: &[(&str, &str)]) -> String {
    let own: String = own
        .iter()
        .map(|(name, value)| format!("{name:?}:{value:?},"))
        .collect();
    named(name, says).replace("\"data\":{\"host\"", &format!("\"data\":{{{own}\"host\""))
}

/// Two collections with the environments that are of both, and the same in one collection.
struct Same {
    texts: [String; 2],
    both: String,
    all: String,
    /// One more, that asks nothing and has others instead of some of all: in one collection it is
    /// nothing.
    third: Option<String>,
    /// The names of the requests of each.
    asks: [Vec<String>; 2],
    /// The variables that are of both.
    names: Vec<&'static str>,
    /// Whether one has an environment that the other has not.
    has_own: bool,
    /// Those of both that are another in each: the ones that it has instead, and what is made of
    /// them there.
    apart: [BTreeSet<&'static str>; 2],
    /// Where the requests of each are, in one collection.
    places: [&'static str; 2],
}

const COLLECTIONS: [&str; 2] = ["One", "Other"];
const OWN: [&str; 2] = ["mine_1", "mine_2"];

impl Same {
    fn new(seed: u64) -> Self {
        let mut any = Any(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        // One of all can be made of what only a collection has. Not of what each of them has: with
        // all in one it would have a value, and here it has none in any.
        let mut names = NAMES[..5].to_vec();
        names.push(OWN[any.below(2)]);
        let base = any.values(5, &names);
        let many = any.below(4).min(2);
        let of_all = ["Night", "Day"][..many].iter();
        let of_all: Vec<(&str, Json)> = of_all.map(|name| (*name, any.values(3, &names))).collect();
        let is_common = |name: &str| {
            let mut all = [&base].into_iter().chain(of_all.iter().map(|(_, own)| own));
            all.any(|all| all[name].is_string())
        };
        let mine = [0, 1].map(|_| any.value(&NAMES[..5]));
        let mut says: [Vec<Json>; 2] = [vec![], vec![]];
        let mut asks: [Vec<String>; 2] = [vec![], vec![]];
        let mut has_own = false;
        for (n, own_name) in OWN.into_iter().enumerate() {
            for at in 0..any.below(4) {
                asks[n].push(format!("R{n}{at}"));
                says[n].push(any.asks(&asks[n][at], own_name));
            }
            if any.below(3) == 0 {
                has_own = true;
                // What only it has is not what another has with that name.
                let mut values = any.values(3, &NAMES[..5]);
                let own_values = values.as_object_mut().unwrap();
                own_values.retain(|name, _| is_common(name));
                if any.below(3) == 0 {
                    own_values.insert(own_name.to_owned(), any.value(&NAMES[..5]).into());
                }
                says[n].push(own(&format!("Of {}", COLLECTIONS[n]), values));
            }
        }
        let mine = [0, 1].map(|n| (OWN[n], mine[n].as_str()));
        Self {
            texts: [0, 1].map(|n| with_its_own(COLLECTIONS[n], &says[n], &mine[n..=n])),
            both: with_its_own("Both", &says.concat(), &mine),
            all: everywhere(&base, &of_all)[seed as usize % 2].clone(),
            asks,
            has_own,
            apart: [BTreeSet::new(), BTreeSet::new()],
            places: ["Both", "Both"],
            third: None,
            names: NAMES[..5]
                .iter()
                .copied()
                .filter(|name| is_common(name))
                .collect(),
        }
    }

    /// The same, when they can have a value of their own for some of both: in one collection each
    /// is a folder, with what it has.
    fn with_others(seed: u64) -> Self {
        let mut any = Any(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let names = &NAMES[..5];
        let base = any.values(5, names);
        let many = any.below(3);
        let of_all = ["Night", "Day"][..many].iter();
        let of_all: Vec<(&str, Json)> = of_all.map(|name| (*name, any.values(3, names))).collect();
        let all = || [&base].into_iter().chain(of_all.iter().map(|(_, own)| own));
        let common = names.iter().copied();
        let common: Vec<&str> = common
            .filter(|name| all().any(|all| all[name].is_string()))
            .collect();
        let mut both = Vec::new();
        let (mut asks, mut has_own) = ([vec![], vec![]], false);
        let mut apart = [BTreeSet::new(), BTreeSet::new()];
        let texts = [0, 1].map(|n| {
            let mut mine = vec![(OWN[n], any.value(names))];
            for _ in 0..any.below(3) {
                if !common.is_empty() {
                    let name = any.one(&common);
                    if apart[n].insert(name) {
                        let mut others = names.to_vec();
                        others.retain(|other| *other != name);
                        mine.push((name, any.value(&others)));
                    }
                }
            }
            let mut says = Vec::new();
            for at in 0..any.below(4) {
                asks[n].push(format!("R{n}{at}"));
                says.push(any.asks(&asks[n][at], OWN[n]));
            }
            let folder = format!("f{n}");
            for one in &says {
                let mut one = one.clone();
                one["parentId"] = folder.as_str().into();
                both.push(one);
            }
            let values: Map<_, _> = mine
                .iter()
                .map(|(name, value)| ((*name).to_owned(), value.as_str().into()))
                .collect();
            both.push(
                json!({ "_id": folder, "_type": "request_group", "parentId": "w",
                "name": format!("F{n}"), "environment": values }),
            );
            let mut given = Json::Null;
            if any.below(4) == 0 {
                has_own = true;
                given = any.values(3, names);
                let own_values = given.as_object_mut().unwrap();
                own_values.retain(|name, _| {
                    common.contains(&name.as_str()) && !apart[n].contains(name.as_str())
                });
                let environment = own(&format!("Of {}", COLLECTIONS[n]), given.clone());
                says.push(environment.clone());
                both.push(environment);
            }
            // What is made of one that is another is another too.
            loop {
                let is_made = |name: &str| {
                    let is_in = |all: &Json| {
                        let value = all[name].as_str().unwrap_or_default();
                        let mut of = apart[n].iter();
                        of.any(|other| value.contains(&format!("{{{{ _.{other} }}}}")))
                    };
                    all().any(is_in) || is_in(&given)
                };
                let next = common
                    .iter()
                    .find(|name| !apart[n].contains(*name) && is_made(name));
                let Some(next) = next.copied() else {
                    break;
                };
                apart[n].insert(next);
            }
            let mine: Vec<_> = mine
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect();
            with_its_own(COLLECTIONS[n], &says, &mine)
        });
        let third = (any.below(2) == 0 && !common.is_empty()).then(|| {
            let instead = [0, 1].map(|_| (any.one(&common), "another"));
            with_its_own("Third", &[], &instead)
        });
        Self {
            texts,
            third,
            both: with_its_own("Both", &both, &[]),
            all: everywhere(&base, &of_all)[seed as usize % 2].clone(),
            asks,
            names: common,
            has_own,
            apart,
            places: ["Both/F0", "Both/F1"],
        }
    }

    fn split(&self) -> Vec<&str> {
        let texts = self.texts.iter().chain([&self.all]).chain(&self.third);
        texts.map(String::as_str).collect()
    }

    /// The environments of the collection `n` alone, each with what it is called where the two
    /// are, and in one collection with all: with an environment there is none for the base.
    fn environments(&self, n: usize) -> Vec<(String, String, Option<String>)> {
        let alone = import_of(&[&self.texts[n], &self.all]).unwrap();
        let whole = import_of(&[&self.both, &self.all]).unwrap();
        let there = |name: &str| whole.environments.iter().any(|one| one.name == name);
        let names = alone.environments.into_iter().map(|one| one.name);
        names
            .map(|name| match name.as_str() {
                "Night" | "Day" => {
                    let split = format!("{name} ({})", COLLECTIONS[n]);
                    (name.clone(), split, Some(name))
                }
                "One" | "Other" => (name.clone(), name, there("Both").then(|| "Both".to_owned())),
                _ => (name.clone(), name.clone(), Some(name)),
            })
            .collect()
    }
}

/// How many cases are compared: `MANY` says another number.
fn many(usual: u64) -> std::ops::RangeInclusive<u64> {
    let many = std::env::var("MANY").ok();
    1..=many.map_or(usual, |many| many.parse().unwrap())
}

/// The same requests in two collections hide what they hide in one and, besides, what each one
/// hides alone: no secret is in a file because there is another collection.
#[test]
fn two_collections_hide_what_one_with_all_of_it_does() {
    let (mut compared, mut are_between) = (BTreeMap::new(), 0);
    let with_others = many(400).map(Same::with_others);
    for (seed, same) in many(400)
        .zip(many(400).map(Same::new))
        .chain(many(400).zip(with_others))
    {
        let split = import_of(&same.split()).unwrap();
        let whole = import_of(&[&same.both, &same.all]).unwrap();
        let alone = [0, 1].map(|n| import_of(&[&same.texts[n], &same.all]).unwrap());
        for (n, own_name) in OWN.iter().enumerate() {
            for (own, there, both) in same.environments(n) {
                for variable in same.names.iter().chain([own_name]) {
                    let hides = |import: &Import, environment: &str| {
                        worth_in(import, environment, variable).map(|worth| worth.1)
                    };
                    let own = hides(&alone[n], &own);
                    let found = hides(&split, &there);
                    let says = || format!("seed {seed}\n{}\n{}", same.both, same.all);
                    // Another one: in one collection it has another name, when it is there.
                    if same.apart[n].contains(variable)
                        || same.places[n] != "Both" && variable == own_name
                    {
                        assert!(found >= own, "{variable} in {there}, {}", says());
                        continue;
                    }
                    let Some(both) = &both else {
                        assert!(found >= own, "{variable} in {there}, {}", says());
                        continue;
                    };
                    // One made of what only the other has is worth nothing here.
                    let expected = own.and(hides(&whole, both).max(own));
                    // One that is another for the other, where it has it, is a secret for all if it
                    // is so for that one. In one collection somebody has to use it.
                    let mut others = alone[1 - n].environments.iter();
                    let is_there = same.apart[1 - n].contains(variable)
                        && others.any(|one| hides(&alone[1 - n], &one.name) == Some(true));
                    if found != expected && is_there && found == Some(true) {
                        are_between += 1;
                        continue;
                    }
                    if same.has_own && found != expected {
                        // With all in one, what is only of a collection is in the environments that
                        // only the other has too, and can make a secret of what it is made of.
                        let is_between = (own..=expected).contains(&found);
                        assert!(is_between, "{variable} in {there}, {}", says());
                        are_between += 1;
                        continue;
                    }
                    assert_eq!(found, expected, "{variable} in {there}, {}", says());
                    *compared.entry(expected).or_insert(0) += 1;
                }
            }
        }
    }
    // It has compared some of each.
    for expected in [None, Some(false), Some(true)] {
        assert!(compared[&expected] > 100, "{compared:?}");
    }
    let all: i32 = compared.values().sum();
    assert!(are_between * 100 < all, "{are_between} of {all}");
}

/// And they send what they send in one, but for what a collection does not send alone.
#[test]
fn two_collections_send_what_one_with_all_of_it_does() {
    let mut are_sent = 0;
    let with_others = many(60).map(Same::with_others);
    for (seed, same) in many(60)
        .zip(many(60).map(Same::new))
        .chain(many(60).zip(with_others))
    {
        let split = Arrived::of(&same.split());
        let whole = Arrived::of(&[&same.both, &same.all]);
        for (n, name) in COLLECTIONS.into_iter().enumerate() {
            let alone = Arrived::of(&[&same.texts[n], &same.all]);
            for (own, there, both) in same.environments(n) {
                for asked in &same.asks[n] {
                    let own = alone.sends(&own, &format!("{name}/{asked}"));
                    let both = both.as_ref();
                    let place = same.places[n];
                    let sent = both.map(|both| whole.sends(both, &format!("{place}/{asked}")));
                    let found = split.sends(&there, &format!("{name}/{asked}"));
                    // Why one is not sent can have another name.
                    let is_not = [&found, &own].iter().all(|one| !one.starts_with("GET"));
                    assert!(
                        is_not || found == own || Some(&found) == sent.as_ref(),
                        "{asked} in {there}: {found:?}, {sent:?} with all in one, {own:?} alone, \
                         seed {seed}\n{}\n{}",
                        same.both,
                        same.all
                    );
                    are_sent += usize::from(sent == Some(own) && found.starts_with("GET"));
                }
            }
        }
    }
    assert!(are_sent > 50, "{are_sent}");
}

/// What a chain of variables has: each of `hops` is of all, and is made of one that only one
/// collection has, which is made of the next. The last is the secret.
fn chain(hops: usize, is_in: impl Fn(usize) -> usize) -> [String; 3] {
    let mut all = [Map::new(), Map::new()];
    let mut own = [vec![], vec![]];
    for n in 0..hops {
        all[is_in(n)].insert(format!("v{n}"), json!(format!("{{{{ _.a{n} }}}}")));
        all[1 - is_in(n)].insert(format!("v{n}"), json!("x"));
        own[n % 2].push((format!("a{n}"), format!("{{{{ _.v{} }}}}", n + 1)));
    }
    let base = json!({ (format!("v{hops}")): SECRET });
    let [live, test] = all.map(Json::Object);
    let [all, _] = everywhere(&base, &[("Live", live), ("Test", test)]);
    let text = |name: &str, says: &[Json], own: &[(String, String)]| {
        let own = own
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()));
        with_its_own(name, says, &own.collect::<Vec<_>>())
    };
    [
        text("One", &[with_token("{{ _.v0 }}")], &own[0]),
        text("Other", &[], &own[1]),
        all,
    ]
}

/// Each collection says what the other needs to know the next one.
#[test]
fn a_secret_that_goes_from_a_collection_to_another_is_found() {
    for hops in [1, 2, 8, 100, 1_000] {
        let files = chain(hops, |_| 0);
        let import = import_of(&files.each_ref().map(String::as_str)).unwrap();
        for environment in ["Live (One)", "Live (Other)", "Test (One)", "Test (Other)"] {
            let worth = worth_in(&import, environment, &format!("v{hops}"));
            assert_eq!(worth, Some((SECRET.to_owned(), true)), "{hops}");
        }
    }
}

/// The same, and from an environment to the other: each time that one is found, the environments
/// that have it are looked at again. Until it is too much: it is never left half done.
#[test]
fn a_secret_that_never_ends_is_refused() {
    let read = |hops: usize| {
        let mut files = chain(hops, |n| n % 2);
        // What is counted is how much is read, and this is a lot each time.
        let long = format!("\"data\":{{\"long\":{:?},", "word ".repeat(180_000));
        files[2] = files[2].replacen("\"data\":{", &long, 1);
        import_of(&files.each_ref().map(String::as_str))
    };
    let import = read(5).unwrap();
    for environment in ["Live (One)", "Live (Other)", "Test (One)", "Test (Other)"] {
        let worth = worth_in(&import, environment, "v5");
        assert_eq!(worth, Some((SECRET.to_owned(), true)));
    }
    assert_eq!(read(1_000).err(), Some(NotPostman::TooLarge));
}

/// The same, of what a collection says to the others: each of some variables is made of one that
/// only it has, and that one of many.
#[test]
fn many_variables_that_are_each_made_of_many_are_refused() {
    let read = |many: usize| {
        let made = (0..many).map(|n| (format!("v{n}"), json!("{{ _.mine }}")));
        let plain = (0..many).map(|n| (format!("w{n}"), json!("x")));
        let whole: String = (0..many).map(|n| format!("{{{{ _.w{n} }}}}")).collect();
        let one = with_its_own("One", &[], &[("mine", &whole)]);
        let other = named("Other", &[own("Own", json!({}))]);
        let all = everywhere(&Json::Object(made.chain(plain).collect()), &[]);
        all.map(|all| import_of(&[&one, &other, &all]).err())
    };
    assert_eq!(read(50), [None, None]);
    let refused = Some(NotPostman::TooLarge);
    assert_eq!(read(800), [refused.clone(), refused]);
}

/// A small file can ask for millions of variables: each environment of each collection has all of
/// the ones that are in none.
#[test]
fn many_variables_in_many_environments_are_refused() {
    let read = |variables: usize, environments: usize| {
        let base = (0..variables).map(|n| (format!("v{n}"), json!("x")));
        let names: Vec<String> = (0..environments).map(|n| format!("E{n}")).collect();
        let all: Vec<_> = names
            .iter()
            .map(|name| (name.as_str(), json!({})))
            .collect();
        everywhere(&Json::Object(base.collect()), &all).map(|all| {
            let mut files: Vec<String> = (0..50).map(|n| named(&format!("C{n}"), &[])).collect();
            files.push(all);
            let files: Vec<&str> = files.iter().map(String::as_str).collect();
            import_of(&files).err()
        })
    };
    assert_eq!(read(50, 5), [None, None]);
    let refused = Some(NotPostman::TooLarge);
    assert_eq!(read(1_200, 40), [refused.clone(), refused]);
}
