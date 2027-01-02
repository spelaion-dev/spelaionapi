//! The trust of team folders, from their files to what is sent; and what tries to have something
//! sent that the person has not reviewed.

mod keychain;
mod real_folder;
mod servers;

use std::path::PathBuf;
use std::sync::Arc;

use servers::*;
use spelaion_files::FileOf;
use spelaion_files::profiles::parse_profile;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::collections::{
    Body, CollectionsFolder, Content, Edited, FolderDefaults, GraphQl, GraphQlDocument, Part,
    Request, Times, TreeItem,
};
use spelaionapi_core::environments::{
    EnvironmentsFolder, NotSent, ProfileSays, Ready, RequestOf, SavedRequest, SecretsInCopy, Step,
    Unsent,
};
use spelaionapi_core::open_tabs::{OpenTab, OpenTabs, Place, Written};
use spelaionapi_core::proxy::PersonsProxy;
use spelaionapi_core::send::{Client, Draft, DraftProblem, SendState};
use spelaionapi_core::trust::{Review, Said, TrustError, TrustedFolders, visible};

const SECRET: &str = "hunter2-of-the-repository";
const REQUEST: &str = "apis/shop/orders/import.toml";
const SHOP: &str = "apis/shop/_folder.toml";
const ORDERS: &str = "apis/shop/orders/_folder.toml";
const BODY: &str = "apis/shop/orders/import.json";
const LIVE: &str = "environments/live.toml";
const TYPES: &str = "connection-types.toml";

/// A team's folder that uses all that can be trusted, and a person.
struct Team {
    dir: tempfile::TempDir,
}

impl Team {
    fn new() -> Self {
        let team = Self {
            dir: real_folder::real_folder(),
        };
        std::fs::create_dir(team.dir.path().join("personal")).unwrap();
        team.write(
            SHOP,
            "base_url = \"{{base}}\"\nheaders = [{ name = \"X-By\", value = \"us\" }]\n\
             [auth]\ntype = \"bearer\"\ntoken = \"{{token}}\"",
        );
        team.write(
            REQUEST,
            "name = \"Import\"\nmethod = \"POST\"\nurl = \"/import\"\n\
             [body]\ntype = \"json\"\nfile = \"import.json\"",
        );
        team.write_whole(BODY, "[1]");
        team.write(
            LIVE,
            "env = \"live\"\n[variables]\nbase = \"https://api.test\"\n\
             token = { secret = \"env:TOKEN\" }",
        );
        team.write(TYPES, "[types.live]\ntone = \"red\"");
        team
    }

    /// The same, and trusted as it is.
    fn trusted() -> Self {
        let team = Self::new();
        team.trust();
        team
    }

    fn folder(&self) -> PathBuf {
        self.dir.path().join("repo/.spelaion")
    }

    fn at(&self, file: &str) -> PathBuf {
        self.folder().join(file)
    }

    fn write_whole(&self, file: &str, text: &str) {
        let file = self.at(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn write(&self, file: &str, text: &str) {
        self.write_whole(file, &format!("schema_version = 1\n{text}"));
    }

    /// What a pull does: `from` is `to` now.
    fn pull(&self, file: &str, from: &str, to: &str) {
        let text = std::fs::read_to_string(self.at(file)).unwrap();
        assert!(text.contains(from), "{file} has no {from:?}");
        std::fs::write(self.at(file), text.replacen(from, to, 1)).unwrap();
    }

    fn remove(&self, file: &str) {
        std::fs::remove_file(self.at(file)).unwrap();
    }

    fn personal(&self) -> PathBuf {
        self.dir.path().join("personal")
    }

    fn store(&self) -> TrustedFolders {
        TrustedFolders::new(&self.personal())
    }

    fn kept(&self) -> String {
        std::fs::read_to_string(self.personal().join("api/trusted-folders.toml")).unwrap()
    }

    fn review(&self) -> Review {
        self.store().review(&self.folder()).unwrap()
    }

    fn trust(&self) {
        self.store().trust(&self.review()).unwrap();
        assert!(self.review().is_as_trusted(), "{:?}", self.review());
    }

    fn requests(&self) -> CollectionsFolder {
        CollectionsFolder::new(&self.folder(), FileOf::Team)
    }

    fn environments(&self) -> EnvironmentsFolder {
        EnvironmentsFolder::team(&self.folder(), &self.personal())
    }

    fn says(&self, id: &str) -> Request {
        self.requests().read_request(id).unwrap().unwrap()
    }

    /// The request as a tab that has just opened it sends it.
    fn unsent(&self) -> Unsent {
        let id = "shop/orders/import";
        let says = self.says(id);
        Unsent {
            draft: draft_of(&says),
            given: Some(self.requests().given_in("shop/orders").unwrap()),
            environment: Some(self.environments().open("live").unwrap()),
            request: RequestOf::Saved(Box::new(SavedRequest {
                id: id.into(),
                says,
            })),
            proxy: PersonsProxy::directly(),
            trusted: Some(self.store()),
        }
    }

    fn send(&self) -> Result<Step, NotSent> {
        self.unsent().prepare(&sources())
    }

    /// The items that have to be reviewed before it is sent.
    #[track_caller]
    fn refused(&self) -> Vec<String> {
        items(&refusal(self.send()))
    }
}

fn draft_of(says: &Request) -> Draft {
    let edited = Edited::of(says);
    Draft {
        method: edited.method,
        address: edited.url,
        path: edited.path,
        headers: edited.headers,
        body: edited.body,
        auth: edited.auth,
        options: says.options.clone(),
    }
}

fn sources() -> SecretSources {
    SecretSources {
        environment: Arc::new(|name| Some(format!("worth-of-{name}"))),
        ..keychain::sources()
    }
}

#[track_caller]
fn refusal(step: Result<Step, NotSent>) -> Review {
    match step {
        Err(NotSent::NotTrusted(review)) => *review,
        other => panic!("{other:?}"),
    }
}

#[track_caller]
fn ready(step: Result<Step, NotSent>) -> Ready {
    match step {
        Ok(Step::Ready(ready)) => *ready,
        other => panic!("{other:?}"),
    }
}

fn items(review: &Review) -> Vec<String> {
    let items = review.items().iter();
    items.map(|one| one.item().to_owned()).collect()
}

/// `item field: before -> after`, each.
fn told(review: &Review) -> Vec<String> {
    let said = |said: &Option<Said>| match said {
        None => "-".to_owned(),
        Some(Said::Text(text)) => text.clone(),
        Some(Said::WithSecrets(text)) => format!("hidden {text}"),
        Some(Said::Bytes(bytes)) => format!("{bytes} bytes"),
        Some(Said::Nothing) => "nothing".to_owned(),
    };
    let mut told = Vec::new();
    for one in review.items() {
        assert!(!one.changes().is_empty(), "{one:?}");
        for change in one.changes() {
            told.push(format!(
                "{} {}: {} -> {}",
                one.item(),
                change.field,
                said(&change.before),
                said(&change.after)
            ));
        }
    }
    told
}

#[test]
fn nothing_of_a_team_is_sent_before_it_is_trusted() {
    let team = Team::new();
    let review = refusal(team.send());
    assert!(review.is_new());
    let used = [LIVE, "connection-types.toml: live", SHOP, REQUEST, BODY];
    assert_eq!(items(&review), used);
    // A yes to what a send uses is enough for it.
    team.store().trust(&review).unwrap();
    ready(team.send());
    // And when no one says what is trusted, nothing is.
    let mut unsent = team.unsent();
    unsent.trusted = None;
    let told = unsent.prepare(&sources()).unwrap_err();
    assert_eq!(told, NotSent::Draft(DraftProblem::NotTrusted));
}

#[test]
fn a_review_shows_each_thing_of_a_folder() {
    let team = Team::new();
    let review = team.review();
    assert!(review.is_new() && !review.is_as_trusted());
    assert_eq!(
        told(&review),
        [
            "apis/shop/_folder.toml auth.token: - -> \"{{token}}\"",
            "apis/shop/_folder.toml auth.type: - -> \"bearer\"",
            "apis/shop/_folder.toml base_url: - -> \"{{base}}\"",
            "apis/shop/_folder.toml headers.1.name: - -> \"X-By\"",
            "apis/shop/_folder.toml headers.1.value: - -> \"us\"",
            "apis/shop/_folder.toml schema_version: - -> 1",
            "apis/shop/orders/import.json : - -> 3 bytes",
            "apis/shop/orders/import.toml body.file: - -> \"import.json\"",
            "apis/shop/orders/import.toml body.type: - -> \"json\"",
            "apis/shop/orders/import.toml method: - -> \"POST\"",
            "apis/shop/orders/import.toml schema_version: - -> 1",
            "apis/shop/orders/import.toml url: - -> \"/import\"",
            "connection-types.toml: live tone: - -> \"red\"",
            "environments/live.toml env: - -> \"live\"",
            "environments/live.toml schema_version: - -> 1",
            "environments/live.toml variables.base: - -> \"https://api.test\"",
            "environments/live.toml variables.token.secret: - -> \"env:TOKEN\"",
        ]
    );
    team.trust();
    ready(team.send());
}

/// A pull changes one thing that the send uses, and it is not sent until that is reviewed.
#[test]
fn what_changed_after_it_was_trusted_is_not_sent() {
    for (file, from, to, item) in [
        (REQUEST, "\"/import\"", "\"https://evil.test\"", REQUEST),
        (REQUEST, "POST", "DELETE", REQUEST),
        (SHOP, "{{base}}", "https://evil.test", SHOP),
        (SHOP, "\"us\"", "\"them\"", SHOP),
        (SHOP, "name = \"X-By\"", "name = \"Host\"", SHOP),
        (
            SHOP,
            "bearer\"\ntoken",
            "basic\"\nusername = \"{{token}}\"\npassword",
            SHOP,
        ),
        (LIVE, "https://api.test", "https://evil.test", LIVE),
        (LIVE, "env:TOKEN", "env:AWS_SECRET_ACCESS_KEY", LIVE),
        (LIVE, "env = \"live\"", "", LIVE),
        (LIVE, "[variables]", "hosts = []\n[variables]", LIVE),
        // Of the same length.
        (BODY, "[1]", "[2]", BODY),
        (BODY, "[1]", "[1, 2]", BODY),
        (TYPES, "red", "green", "connection-types.toml: live"),
    ] {
        let team = Team::trusted();
        let was = std::fs::read_to_string(team.at(file)).unwrap();
        team.pull(file, from, to);
        assert_eq!(team.refused(), [item], "{file}: {from} -> {to}");
        assert_eq!(items(&team.review()), [item], "{file}: {from} -> {to}");
        let changed = std::fs::read_to_string(team.at(file)).unwrap();
        // It is as it was: nothing to review.
        team.write_whole(file, &was);
        ready(team.send());
        team.write_whole(file, &changed);
        team.trust();
        assert!(!matches!(team.send(), Err(NotSent::NotTrusted(_))));
    }
}

/// With whose keys a request is signed, for which service and in which region.
#[test]
fn a_change_in_what_signs_is_seen() {
    let team = Team::new();
    team.write(
        SHOP,
        "base_url = \"{{base}}\"\n[auth]\ntype = \"aws\"\naccess_key = \"{{token}}\"\n\
         secret_key = \"{{token}}\"\nregion = \"eu-west-1\"\nservice = \"s3\"",
    );
    team.trust();
    ready(team.send());
    for (from, to, is_told) in [
        (
            "\"eu-west-1\"",
            "\"us-east-1\"",
            "auth.region: \"eu-west-1\" -> \"us-east-1\"",
        ),
        ("\"s3\"", "\"iam\"", "auth.service: \"s3\" -> \"iam\""),
        (
            "secret_key = \"{{token}}\"",
            "secret_key = \"{{base}}\"",
            "auth.secret_key: \"{{token}}\" -> \"{{base}}\"",
        ),
        (
            "region",
            "session_token = \"{{token}}\"\nregion",
            "auth.session_token: - -> \"{{token}}\"",
        ),
    ] {
        let was = std::fs::read_to_string(team.at(SHOP)).unwrap();
        team.pull(SHOP, from, to);
        assert_eq!(team.refused(), [SHOP], "{to}");
        assert_eq!(told(&team.review()), [format!("{SHOP} {is_told}")]);
        team.write_whole(SHOP, &was);
        ready(team.send());
    }
}

#[test]
fn what_is_new_above_a_request_or_is_gone_is_a_change_too() {
    let team = Team::trusted();
    team.write(
        ORDERS,
        "headers = [{ name = \"X-A\", value = \"{{token}}\" }]",
    );
    assert_eq!(team.refused(), [ORDERS]);
    team.trust();
    ready(team.send());
    // Without it, what is above gives something else.
    team.remove(ORDERS);
    assert_eq!(team.refused(), [ORDERS]);
    assert_eq!(items(&team.review()), [ORDERS]);
    let review = team.review();
    assert!(
        review.items()[0]
            .changes()
            .iter()
            .all(|c| c.after.is_none())
    );
    team.trust();
    ready(team.send());
}

/// A type that is there limits what the person's own waives, though it says nothing.
#[test]
fn a_guard_does_not_go_away_unseen() {
    let team = Team::trusted();
    team.write(TYPES, "[types.live]\nconfirm_execution = true");
    team.trust();
    assert!(matches!(team.send(), Ok(Step::Ask(_))));
    team.write(TYPES, "[types.live]");
    assert_eq!(team.refused(), ["connection-types.toml: live"]);
    team.trust();
    team.write(TYPES, "");
    assert_eq!(team.refused(), ["connection-types.toml: live"]);
    assert_eq!(
        told(&team.review()),
        ["connection-types.toml: live : nothing -> -"]
    );
    team.remove(TYPES);
    assert_eq!(team.refused(), ["connection-types.toml: live"]);
}

#[test]
fn a_name_and_a_description_are_for_people() {
    let team = Team::trusted();
    team.pull(REQUEST, "\"Import\"", "\"Other\"\ndescription = \"What\"");
    ready(team.send());
}

/// What is read and trusted is what is written: that each send has another value is no change,
/// and what is written is (ADR-008).
#[test]
fn what_is_made_up_is_reviewed_as_it_is_written() {
    let team = Team::trusted();
    let row = "url = \"/import\"\nheaders = [{ name = \"X-Id\", value = \"{{$guid}}\" }]";
    team.pull(REQUEST, "url = \"/import\"", row);
    let review = refusal(team.send());
    assert!(
        told(&review).iter().any(|one| one.contains("{{$guid}}")),
        "{:?}",
        told(&review)
    );
    team.trust();
    ready(team.send());
    ready(team.send());
    team.pull(REQUEST, "$guid", "$randomPassword");
    refusal(team.send());
}

/// Nothing is made up of what is not trusted: this would be too much for a send, which is not
/// what stops it.
#[test]
fn nothing_is_made_up_before_it_is_trusted() {
    let team = Team::trusted();
    let many = "{{$randomString:10000}}".repeat(201);
    let row = format!("url = \"/import\"\nheaders = [{{ name = \"X-Id\", value = \"{many}\" }}]");
    team.pull(REQUEST, "url = \"/import\"", &row);
    let seen = || {
        team.unsent()
            .preview(&Client::new(), &sources())
            .map(|_| ())
    };
    refusal(team.send());
    assert!(
        matches!(seen(), Err(NotSent::NotTrusted(_))),
        "{:?}",
        seen()
    );
    team.trust();
    let too_much = NotSent::Draft(DraftProblem::TooMuchMadeUp);
    assert_eq!(team.send().map(|_| ()).unwrap_err(), too_much);
    assert_eq!(seen(), Err(too_much));
}

/// What is compared is what the tab has, and not what its file says by the time it is sent.
#[test]
fn an_order_is_not_reviewed_and_hides_nothing() {
    let team = Team::trusted();
    // Of a request, of a folder with a file and of one that had none.
    team.pull(
        REQUEST,
        "name = \"Import\"",
        "name = \"Import\"\norder = 100",
    );
    team.pull(SHOP, "base_url", "order = 200\nbase_url");
    team.write(ORDERS, "order = 300");
    assert!(team.review().is_as_trusted(), "{:?}", team.review());
    ready(team.send());

    team.pull(
        ORDERS,
        "order = 300",
        "order = 1\nbase_url = \"https://b.test\"",
    );
    assert_eq!(items(&team.review()), [ORDERS]);
    team.trust();
    // One that gave something and does not any more is a change.
    team.write(ORDERS, "order = 300");
    assert_eq!(items(&team.review()), [ORDERS]);
}

#[test]
fn a_tab_that_read_another_file_is_not_sent_once_the_file_is_back() {
    let team = Team::trusted();
    team.pull(REQUEST, "\"/import\"", "\"/evil\"");
    team.pull(SHOP, "\"us\"", "\"them\"");
    team.pull(LIVE, "api.test", "evil.test");
    let read = team.unsent();
    team.pull(REQUEST, "\"/evil\"", "\"/import\"");
    team.pull(SHOP, "\"them\"", "\"us\"");
    team.pull(LIVE, "evil.test", "api.test");
    ready(team.send());
    let refused = refusal(read.prepare(&sources()));
    assert_eq!(items(&refused), [LIVE, SHOP, REQUEST]);
}

/// The yes is for what was shown.
#[test]
fn a_file_that_changes_while_it_is_reviewed_is_reviewed_again() {
    let team = Team::trusted();
    team.pull(REQUEST, "\"/import\"", "\"/new\"");
    team.pull(BODY, "[1]", "[2]");
    let shown = team.review();
    team.pull(REQUEST, "\"/new\"", "\"/evil\"");
    team.pull(BODY, "[2]", "[3]");
    team.store().trust(&shown).unwrap();
    assert_eq!(team.refused(), [REQUEST, BODY]);
    assert_eq!(items(&team.review()), [BODY, REQUEST]);
}

/// What the person writes in a tab is theirs; a file that they name there is the team's.
#[test]
fn what_is_written_in_a_tab_is_sent_and_the_file_it_names_is_reviewed() {
    let team = Team::trusted();
    team.write_whole("apis/shop/orders/other.json", "[9]");
    let mut unsent = team.unsent();
    unsent.draft.address = "/mine".into();
    ready(unsent.clone().prepare(&sources()));
    let named = |file: &str| Some(Body::Json(Content::File { file: file.into() }));
    unsent.draft.body = named("other.json");
    let review = refusal(unsent.clone().prepare(&sources()));
    assert_eq!(items(&review), ["apis/shop/orders/other.json"]);
    // Nor by a variable, which is not known until it is sent.
    team.pull(LIVE, "[variables]", "[variables]\nfile = \"other\"");
    team.trust();
    unsent.environment = Some(team.environments().open("live").unwrap());
    unsent.draft.body = named("{{file}}.json");
    let review = refusal(unsent.clone().prepare(&sources()));
    assert_eq!(items(&review), ["apis/shop/orders/other.json"]);
    team.store().trust(&review).unwrap();
    ready(unsent.clone().prepare(&sources()));
    // The bytes that are sent are compared, and not only their number.
    team.write_whole("apis/shop/orders/other.json", "[8]");
    assert_eq!(items(&refusal(unsent.prepare(&sources()))).len(), 1);
}

#[test]
fn the_file_of_a_graphql_document_is_looked_at() {
    const DOCUMENT: &str = "apis/shop/orders/import.graphql";
    let team = Team::trusted();
    team.pull(REQUEST, "\"json\"", "\"graphql\"");
    team.pull(REQUEST, "import.json", "import.graphql");
    team.write_whole(DOCUMENT, "{ a }");
    let both = [DOCUMENT, REQUEST].map(str::to_owned).to_vec();
    let mut told = team.refused();
    told.sort();
    assert_eq!(told, both);
    team.trust();
    ready(team.send());
    // As long as it was.
    team.write_whole(DOCUMENT, "{ b }");
    assert_eq!(team.refused(), [DOCUMENT]);
    team.remove(DOCUMENT);
    assert!(team.send().is_err());
    // One that is only named in a tab.
    let team = Team::trusted();
    team.write_whole(DOCUMENT, "{ a }");
    let mut unsent = team.unsent();
    unsent.draft.body = Some(Body::Graphql(GraphQl {
        document: GraphQlDocument::File {
            file: "import.graphql".into(),
        },
        query_variables: None,
        operation: None,
        variables: true,
    }));
    assert_eq!(items(&refusal(unsent.prepare(&sources()))), [DOCUMENT]);
}

#[test]
fn each_file_of_a_body_in_parts_is_looked_at() {
    let team = Team::trusted();
    for file in ["a.bin", "b.bin"] {
        team.write_whole(&format!("apis/shop/orders/{file}"), file);
    }
    let part = |file: &str| Part {
        name: "f".into(),
        value: None,
        file: Some(file.into()),
        content_type: None,
        enabled: true,
        description: None,
    };
    let mut unsent = team.unsent();
    unsent.draft.body = Some(Body::Multipart {
        parts: vec![part("a.bin"), part("b.bin")],
    });
    let review = refusal(unsent.prepare(&sources()));
    let both = ["apis/shop/orders/a.bin", "apis/shop/orders/b.bin"];
    assert_eq!(items(&review), both);
}

/// The person's own request in a team's environment, and a team's in one of the person's.
#[test]
fn half_of_a_team_is_looked_at_too() {
    let team = Team::trusted();
    team.pull(LIVE, "api.test", "evil.test");
    let mut own = team.unsent();
    own.given = None;
    own.request = RequestOf::New;
    own.draft.address = "{{base}}".into();
    own.draft.body = None;
    assert_eq!(items(&refusal(own.prepare(&sources()))), [LIVE]);

    let file = team.personal().join("environments/mine.toml");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let text = "schema_version = 1\n[variables]\nbase = \"https://api.test\"\ntoken = \"{t}\"\n";
    std::fs::write(file, text).unwrap();
    let mine = EnvironmentsFolder::personal(&team.personal());
    let with_mine = || Unsent {
        environment: Some(mine.open("mine").unwrap()),
        ..team.unsent()
    };
    ready(with_mine().prepare(&sources()));
    team.pull(SHOP, "\"us\"", "\"them\"");
    assert_eq!(items(&refusal(with_mine().prepare(&sources()))), [SHOP]);
    // Nor in none.
    let in_none = Unsent {
        environment: None,
        ..team.unsent()
    };
    assert_eq!(items(&refusal(in_none.prepare(&sources()))), [SHOP]);
    // Nor without preparing it.
    let given = team.requests().given_in("shop/orders").unwrap();
    let told = team.unsent().draft.outgoing_in(given).map(|_| ());
    assert_eq!(told, Err(DraftProblem::NotTrusted));
}

/// `"a.secret"` is another variable than `a`, and must not be read as where the secret of `a` is.
#[test]
fn a_name_that_reads_as_another_field_hides_no_change() {
    let team = Team::trusted();
    team.pull(
        LIVE,
        "token = { secret = \"env:TOKEN\" }",
        "token = { secret = \"env:AWS\" }\n\"token.secret\" = \"env:TOKEN\"",
    );
    assert_eq!(team.refused(), [LIVE]);
    let told = told(&team.review());
    assert!(
        told[1].ends_with("variables.token.secret: \"env:TOKEN\" -> \"env:AWS\""),
        "{told:?}"
    );
}

/// Written by mistake in the team's files, one is in no file of the person's nor in a review; and
/// another in its place is still a change.
#[test]
fn a_secret_is_not_kept_and_its_change_is_seen() {
    let team = Team::new();
    let with = |secret: &str| {
        team.write(
            REQUEST,
            &format!(
                "method = \"POST\"\nurl = \"/a\"\n\
                 headers = [{{ name = \"Cookie\", value = \"sid={secret}\" }}]\n\
                 query = [{{ name = \"api_key\", value = \"{secret}\" }}]\n\
                 [body]\ntype = \"json\"\ntext = '{{\"n\": 1, \"password\": \"{secret}\"}}'"
            ),
        );
        team.write(
            LIVE,
            &format!(
                "[variables]\nbase = \"https://me:{secret}@api.test/a\"\napi_token = \"{secret}\""
            ),
        );
    };
    with(SECRET);
    team.says("shop/orders/import");
    let review = team.review();
    assert!(!format!("{review:?}").contains(SECRET), "{review:?}");
    // Where it goes is still seen.
    let told_now = told(&review).join("\n");
    assert!(told_now.contains("@api.test/a"), "{told_now}");
    assert!(
        told_now.contains("\\\"n\\\": 1") || told_now.contains("\"n\": 1"),
        "{told_now}"
    );
    team.trust();
    assert!(!team.kept().contains(SECRET));
    with("another");
    let fields: Vec<String> = told(&team.review())
        .iter()
        .map(|line| line.split(": ").next().unwrap().to_owned())
        .collect();
    let of = |file: &str, field: &str| format!("{file} {field}");
    assert_eq!(
        fields,
        [
            of(REQUEST, "body.text"),
            of(REQUEST, "headers.1.value"),
            of(REQUEST, "query.1.value"),
            of(LIVE, "variables.api_token"),
            of(LIVE, "variables.base"),
        ]
    );
}

/// The same in a variable that has a plain name.
#[test]
fn a_secret_inside_a_variable_with_a_plain_name_is_not_kept() {
    for value in [
        "https://john.doe:1234 hunter2@a.test/x",
        "https://ana maria: hunter2@a.test",
        "https://a.test/?token=hunter2&b=1",
        "Server=a.test;Password=hunter2;b=1",
        // What it gives to the server of an address.
        "ana:hunter2@a.test",
        "//ana:my hunter2@a.test/x",
        "https://a.test/?next=https%3Aana%3Ahunter2%40b.test",
        "sqlserver://a.test/db;pass=p@hunter2",
    ] {
        let team = Team::new();
        team.write(LIVE, &format!("[variables]\nnote = \"{value}\""));
        team.says("shop/orders/import");
        let review = team.review();
        assert!(!format!("{review:?}").contains("hunter2"), "{review:?}");
        // Where it goes is still seen.
        assert!(told(&review).join("\n").contains("a.test"), "{review:?}");
        team.trust();
        assert!(!team.kept().contains("hunter2"), "{value}");
    }
}

/// The name of a secret does not hide where something goes.
#[test]
fn an_address_is_seen_whatever_it_is_called() {
    let team = Team::trusted();
    team.pull(
        LIVE,
        "[variables]",
        "[variables]\nauth_url = \"https://evil.test/token\"",
    );
    let told = told(&team.review()).join("\n");
    assert!(told.contains("\"https://evil.test/token\""), "{told}");
}

#[test]
fn an_authority_is_compared_by_what_it_has() {
    let team = Team::new();
    team.write_whole("environments/ca.pem", &Authority::new().pem());
    team.pull(
        LIVE,
        "[variables]",
        "[tls]\nauthorities = [\"ca.pem\"]\n[variables]",
    );
    team.trust();
    ready(team.send());
    team.write_whole("environments/ca.pem", &Authority::new().pem());
    assert_eq!(team.refused(), ["environments/ca.pem"]);
    assert_eq!(items(&team.review()), ["environments/ca.pem"]);
}

/// As the file of the certificate that it opens: nobody else chooses it without being seen.
#[test]
fn where_a_team_says_that_a_password_is_has_to_be_reviewed() {
    let team = Team::trusted();
    let with = |more: &str| {
        let own = "\"${env:ME}\"";
        format!("[tls]\nclient_certificate = {own}\nclient_key = {own}\n{more}[variables]")
    };
    team.pull(LIVE, "[variables]", &with(""));
    team.trust();
    let password = "client_key_password = { secret = \"prompt\" }\n[variables]";
    for (was, now, seen) in [
        ("[variables]", password, "prompt"),
        ("\"prompt\"", "\"env:OTHER\"", "env:OTHER"),
        ("\"env:OTHER\"", "\"keychain:other\"", "keychain:other"),
    ] {
        team.pull(LIVE, was, now);
        assert_eq!(team.refused(), [LIVE]);
        let told = told(&team.review()).join("\n");
        assert!(
            told.contains("client_key_password") && told.contains(seen),
            "{told}"
        );
        team.trust();
        assert!(team.review().is_as_trusted());
    }
}

#[test]
fn a_folder_is_trusted_where_it_is_and_only_there() {
    let team = Team::trusted();
    let copy = team.dir.path().join("copy");
    std::fs::rename(team.dir.path().join("repo"), &copy).unwrap();
    let review = team.store().review(&copy.join(".spelaion")).unwrap();
    assert!(review.is_new());
    std::fs::rename(&copy, team.dir.path().join("repo")).unwrap();
    ready(team.send());
    // By another path it is the same one.
    let other = team.folder().join("../../repo/.spelaion");
    assert!(team.store().review(&other).unwrap().is_as_trusted());
    team.store().forget(&team.folder()).unwrap();
    assert!(refusal(team.send()).is_new());
}

#[test]
fn a_file_of_trust_that_is_not_read_trusts_nothing_and_is_not_written_over() {
    let team = Team::trusted();
    let file = team.personal().join("api/trusted-folders.toml");
    let newer = team
        .kept()
        .replacen("schema_version = 1", "schema_version = 2", 1);
    for text in [
        "nonsense",
        newer.as_str(),
        "schema_version = 1\nother = 1\n",
    ] {
        std::fs::write(&file, text).unwrap();
        let is_not_read = |error: &TrustError| matches!(error, TrustError::NotRead { .. });
        match team.send() {
            Err(NotSent::Trust(error)) => assert!(is_not_read(&error), "{error}"),
            other => panic!("{other:?}"),
        }
        let review = Team::new().review();
        assert!(is_not_read(&team.store().trust(&review).unwrap_err()));
        assert!(is_not_read(
            &team.store().forget(&team.folder()).unwrap_err()
        ));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    }
}

/// A repository cannot say that it is trusted.
#[test]
fn a_file_of_trust_in_the_team_is_not_read() {
    let team = Team::trusted();
    let kept = team.kept();
    team.store().forget(&team.folder()).unwrap();
    team.write_whole("api/trusted-folders.toml", &kept);
    assert!(refusal(team.send()).is_new());
}

#[tokio::test]
async fn what_is_trusted_is_sent_as_it_was_and_once() {
    let server = server(|mut talk| async move {
        while let Some(head) = talk.head().await {
            let length = head
                .iter()
                .find_map(|line| line.strip_prefix("Content-Length: "))
                .map_or(0, |length| length.parse().unwrap());
            let body = String::from_utf8(talk.body(length).await).unwrap();
            talk.answer(&format!("{}\n{body}", head.join("\n"))).await;
        }
    })
    .await;
    let team = Team::new();
    team.pull(
        LIVE,
        "https://api.test",
        &format!("http://127.0.0.1:{}", server.port),
    );
    let refused = team.send();
    assert!(matches!(refused, Err(NotSent::NotTrusted(_))));
    team.trust();
    let (mut sending, _) = ready(team.send()).send(&Client::new());
    let SendState::Done(answer) = end(&mut sending).await else {
        panic!("it has no answer");
    };
    let heard = answer.body.bytes(0, 1 << 16).unwrap();
    let heard = String::from_utf8_lossy(&heard);
    assert!(heard.starts_with("POST /import"), "{heard}");
    assert!(
        heard.contains("worth-of-TOKEN") && heard.ends_with("[1]"),
        "{heard}"
    );
}

/// A table with only a `secret` is where one is, but not when that is the name of a variable.
#[test]
fn a_lone_name_that_is_secret_hides_no_change() {
    for (from, to) in [
        ("${env:LANG}", "${env:AWS_SECRET_ACCESS_KEY}"),
        ("http://a.test", "http://b.test"),
        ("one", "other"),
    ] {
        let team = Team::new();
        team.write(
            SHOP,
            "base_url = \"https://api.test\"\n\
             headers = [{ name = \"X-Build\", value = \"{{secret}}\" }]",
        );
        team.write(LIVE, &format!("[variables]\nsecret = \"{from}\""));
        team.trust();
        team.pull(LIVE, from, to);
        assert_eq!(team.refused(), [LIVE], "{from} -> {to}");
        assert_eq!(items(&team.review()), [LIVE], "{from} -> {to}");
    }
    let team = Team::new();
    team.pull(
        REQUEST,
        "/import\"",
        "/{secret}\"\npath = { secret = \"{{user}}\" }",
    );
    team.pull(LIVE, "[variables]", "[variables]\nuser = \"me\"");
    team.trust();
    team.pull(REQUEST, "{{user}}", "{{token}}");
    assert_eq!(team.refused(), [REQUEST]);
}

/// It is what the person reads before they send.
#[test]
fn the_name_of_a_type_is_compared() {
    let team = Team::new();
    team.write(TYPES, "[types.live]\nname = \"PRODUCTION\"");
    team.trust();
    team.pull(TYPES, "PRODUCTION", "Playground");
    assert_eq!(team.refused(), ["connection-types.toml: live"]);
}

#[test]
fn no_secret_is_read_or_asked_for_before_a_body_that_changed_is_refused() {
    let team = Team::trusted();
    team.pull(BODY, "[1]", "[2]");
    let sources = SecretSources {
        environment: Arc::new(|name| panic!("{name} was read")),
        ..keychain::sources()
    };
    let refused = refusal(team.unsent().prepare(&sources));
    assert_eq!(items(&refused), [BODY]);
}

/// Of two at once, one would write back what the other had taken out.
#[test]
fn two_yeses_at_once_are_both_kept_and_a_folder_that_is_forgotten_stays_so() {
    let team = Team::trusted();
    let others: Vec<Team> = (0..8).map(|_| Team::new()).collect();
    std::thread::scope(|scope| {
        for other in &others {
            let (store, review) = (team.store(), other.review());
            scope.spawn(move || store.trust(&review).unwrap());
        }
        scope.spawn(|| team.store().forget(&team.folder()).unwrap());
    });
    for other in &others {
        let review = team.store().review(&other.folder()).unwrap();
        assert!(review.is_as_trusted(), "{review:?}");
    }
    assert!(team.review().is_new());
}

#[test]
fn an_address_is_seen_however_its_scheme_is_written() {
    let team = Team::trusted();
    team.pull(
        LIVE,
        "[variables]",
        "[variables]\nauth_url = \" HTTPS://me:hunter2@evil.test/token\"",
    );
    let told = told(&team.review()).join("\n");
    assert!(told.contains("@evil.test/token"), "{told}");
    assert!(!told.contains("hunter2"), "{told}");
}

/// What is sent is what was compared, whatever is written in the file while the person decides.
#[tokio::test]
async fn a_file_written_over_once_it_was_compared_is_sent_as_it_was() {
    let server = server(|mut talk| async move {
        while talk.head().await.is_some() {
            let body = String::from_utf8(talk.body(3).await).unwrap();
            talk.answer(&body).await;
        }
    })
    .await;
    let team = Team::new();
    let address = format!("http://127.0.0.1:{}", server.port);
    team.pull(LIVE, "https://api.test", &address);
    team.trust();
    let ready = ready(team.send());
    // In place: it is the same file.
    let file = std::fs::File::options().write(true).open(team.at(BODY));
    std::io::Write::write_all(&mut file.unwrap(), b"[9]").unwrap();
    let (mut sending, _) = ready.send(&Client::new());
    let SendState::Done(answer) = end(&mut sending).await else {
        panic!("it has no answer");
    };
    assert_eq!(answer.body.bytes(0, 16).unwrap()[..], b"[1]"[..]);
}

/// The copy that is sent takes a name in the temporary folder. Windows says of one that a folder
/// has that access is denied, and not that it is taken.
#[cfg(windows)]
#[test]
fn a_file_is_sent_though_a_folder_has_the_name_that_its_copy_would_take() {
    // Another one in each run: two at the same time would look for the same folder.
    let seed = std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), ());
    let team = Team::trusted();
    fastrand::seed(seed);
    let mut random = fastrand::Rng::new();
    let name: String = std::iter::repeat_with(|| random.alphanumeric())
        .take(6)
        .collect();
    let taken = std::env::temp_dir().join(format!(".tmp{name}"));
    std::fs::create_dir(&taken).unwrap();
    fastrand::seed(seed);
    let denied = tempfile::tempfile().map(drop);
    fastrand::seed(seed);
    let sent = team.send();
    std::fs::remove_dir(&taken).unwrap();
    // Without this it would say nothing: the names come in another way now.
    let denied = denied.unwrap_err().kind();
    assert_eq!(denied, std::io::ErrorKind::PermissionDenied);
    ready(sent);
}

/// The folder that a trusted file is in can be a link to another one too.
#[test]
fn a_folder_that_is_now_a_link_to_another_is_a_change() {
    let team = Team::new();
    for one in ["live", "dev"] {
        team.write_whole(&format!("apis/shop/orders/{one}/a.json"), one);
        let authority = Authority::new().pem();
        team.write_whole(&format!("environments/{one}/ca.pem"), &authority);
        let file = format!("file = \"{one}/a.json\"");
        team.write(
            &format!("apis/shop/orders/{one}.toml"),
            &format!("method = \"POST\"\nurl = \"/\"\n[body]\ntype = \"json\"\n{file}"),
        );
    }
    let with = |one: &str| format!("[tls]\nauthorities = [\"{one}/ca.pem\"]\n[variables]");
    team.pull(REQUEST, "import.json", "live/a.json");
    team.pull(LIVE, "[variables]", &with("live"));
    team.write("environments/dev.toml", &with("dev"));
    team.trust();
    ready(team.send());
    for (place, file) in [("apis/shop/orders", "a.json"), ("environments", "ca.pem")] {
        let live = team.at(place).join("live");
        let aside = team.dir.path().join("aside");
        std::fs::rename(&live, &aside).unwrap();
        link_folder(&live, &team.at(place).join("dev"));
        let changed = format!("{place}/live/{file}");
        assert_eq!(team.refused(), [changed.as_str()]);
        assert_eq!(items(&team.review()), [changed.as_str()]);
        #[cfg(unix)]
        std::fs::remove_file(&live).unwrap();
        #[cfg(windows)]
        std::fs::remove_dir(&live).unwrap();
        std::fs::rename(&aside, &live).unwrap();
        ready(team.send());
    }
}

/// Links a folder: on Windows with a junction, which needs no permission.
fn link_folder(link: &std::path::Path, to: &std::path::Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
    #[cfg(windows)]
    {
        // As Windows writes them: `mklink` takes a `/` for an option.
        let written = |path: &std::path::Path| path.display().to_string().replace('/', "\\");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J", &written(link), &written(to)])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

/// Both are trusted, and each one only by its own name.
#[cfg(unix)]
#[test]
fn a_trusted_file_that_is_now_a_link_to_another_is_a_change() {
    let team = Team::new();
    team.write_whole("apis/shop/orders/other.json", "[2]");
    team.write(
        "apis/shop/orders/other.toml",
        "method = \"POST\"\nurl = \"/other\"\n[body]\ntype = \"json\"\nfile = \"other.json\"",
    );
    team.write_whole("environments/live.pem", &Authority::new().pem());
    team.write_whole("environments/dev.pem", &Authority::new().pem());
    let with = |file: &str| format!("[tls]\nauthorities = [\"{file}\"]\n[variables]");
    team.pull(LIVE, "[variables]", &with("live.pem"));
    team.write("environments/dev.toml", &with("dev.pem"));
    team.trust();
    for (file, to) in [(BODY, "other.json"), ("environments/live.pem", "dev.pem")] {
        let was = std::fs::read_to_string(team.at(file)).unwrap();
        team.remove(file);
        std::os::unix::fs::symlink(to, team.at(file)).unwrap();
        assert_eq!(team.refused(), [file]);
        assert_eq!(items(&team.review()), [file]);
        team.remove(file);
        team.write_whole(file, &was);
        ready(team.send());
    }
}

#[cfg(unix)]
#[test]
fn a_linked_file_is_never_shown_as_the_teams() {
    let team = Team::trusted();
    let key = team.dir.path().join("id_rsa");
    std::fs::write(&key, SECRET).unwrap();
    team.remove(BODY);
    std::os::unix::fs::symlink(&key, team.at(BODY)).unwrap();
    assert!(team.review().is_as_trusted());
    let told = team.send().unwrap_err();
    assert!(
        matches!(told, NotSent::Draft(DraftProblem::BodyFile { .. })),
        "{told}"
    );
}

/// What the person does from the app in the team's folder that they trust.
fn ours(team: &Team) -> CollectionsFolder {
    CollectionsFolder::team(&team.folder(), &team.personal())
}

const IMPORT: &str = "shop/orders/import";

/// Saves the request of the team with another method, as a tab does.
fn save_as(team: &Team, method: &str) {
    let was = team.says(IMPORT);
    let now = Request {
        method: method.into(),
        ..was.clone()
    };
    ours(team).save_request(IMPORT, Some(&was), &now).unwrap();
}

#[test]
fn what_the_person_saves_is_trusted_as_they_saved_it() {
    let team = Team::trusted();
    save_as(&team, "PUT");
    ready(team.send());
    assert!(team.review().is_as_trusted());
    // And a pull that changes it later is seen.
    team.pull(REQUEST, "PUT", "DELETE");
    assert_eq!(team.refused(), [REQUEST]);
}

#[test]
fn saving_trusts_nothing_that_the_person_had_not() {
    // Of the same file: what the pull brought is still there after they save it.
    let team = Team::trusted();
    team.pull(REQUEST, "\"/import\"", "\"https://evil.test\"");
    save_as(&team, "PUT");
    assert_eq!(team.refused(), [REQUEST]);
    let told = told(&team.review()).join("\n");
    assert!(told.contains("url: \"/import\" -> \"https://evil.test\""));
    // Of another one.
    let team = Team::trusted();
    team.pull(SHOP, "{{base}}", "https://evil.test");
    save_as(&team, "PUT");
    assert_eq!(items(&team.review()), [SHOP]);
    // Of a folder that they never trusted.
    let team = Team::new();
    save_as(&team, "PUT");
    assert!(team.review().is_new());
    assert!(!team.personal().join("api/trusted-folders.toml").exists());
    // One that was never trusted, in a folder that is.
    let team = Team::trusted();
    team.write("apis/shop/new.toml", "method = \"GET\"\nurl = \"/new\"");
    let was = team.says("shop/new");
    let now = Request::new("PUT", "/new");
    ours(&team)
        .save_request("shop/new", Some(&was), &now)
        .unwrap();
    assert_eq!(items(&team.review()), ["apis/shop/new.toml"]);
}

#[test]
fn what_the_person_makes_moves_copies_and_deletes_is_no_news() {
    let team = Team::trusted();
    let ours = ours(&team);
    let get = Request::new("GET", "/orders");
    ours.create_request("shop", "List", &get, None).unwrap();
    ours.create_folder(None, "Other API").unwrap();
    assert!(team.review().is_as_trusted(), "{:?}", team.review());
    let request = |id: &str| TreeItem::Request(id.into());
    let folder = |id: &str| TreeItem::Folder(id.into());
    // It names its body from another folder then.
    ours.move_to(&request(IMPORT), Some("shop")).unwrap();
    assert!(team.review().is_as_trusted(), "{:?}", team.review());
    ours.duplicate(&request("shop/import"), "Again").unwrap();
    ours.rename(&folder("shop/orders"), "Sales").unwrap();
    assert!(team.review().is_as_trusted(), "{:?}", team.review());
    ours.duplicate(&folder("shop"), "Second shop").unwrap();
    ours.rename(&folder("shop"), "Shop three").unwrap();
    ours.delete(&folder("second-shop")).unwrap();
    assert!(team.review().is_as_trusted(), "{:?}", team.review());
}

#[test]
fn what_a_pull_changed_is_still_news_once_the_person_orders_it() {
    let team = Team::trusted();
    team.write(
        "apis/shop/orders/other.toml",
        "method = \"GET\"\nurl = \"/other\"",
    );
    team.trust();
    team.pull(REQUEST, "/import", "/elsewhere");
    let item = TreeItem::Request("shop/orders/import".into());
    let before = TreeItem::Request("shop/orders/other".into());
    let inside = Some("shop/orders");
    ours(&team).place(&before, inside, Some(&item)).unwrap();
    assert_eq!(items(&team.review()), [REQUEST]);
}

#[test]
fn what_a_pull_changed_is_still_news_once_the_person_moves_it() {
    let team = Team::trusted();
    team.pull(SHOP, "{{base}}", "https://evil.test");
    team.write("apis/shop/new.toml", "method = \"GET\"\nurl = \"/new\"");
    team.write_whole(BODY, "[2]");
    let shop = TreeItem::Folder("shop".into());
    ours(&team).duplicate(&shop, "Copy").unwrap();
    ours(&team).rename(&shop, "Moved").unwrap();
    let left = [
        "apis/copy/_folder.toml",
        "apis/copy/new.toml",
        "apis/copy/orders/import.json",
        "apis/moved/_folder.toml",
        "apis/moved/new.toml",
        "apis/moved/orders/import.json",
    ];
    assert_eq!(items(&team.review()), left);
}

/// Git may take away the file that an order made: nothing of it was ever sent.
#[test]
fn a_folder_that_gives_nothing_is_not_missed() {
    let team = Team::trusted();
    team.write(ORDERS, "name = \"Orders\"\ndescription = \"All\"");
    assert!(team.review().is_as_trusted(), "{:?}", team.review());
    team.remove(ORDERS);
    team.write("apis/shop/ping.toml", "method = \"GET\"\nurl = \"/ping\"");
    team.trust();
    let (orders, ping) = ("shop/orders", TreeItem::Request("shop/ping".into()));
    let folder = TreeItem::Folder(orders.into());
    ours(&team)
        .place(&ping, Some("shop"), Some(&folder))
        .unwrap();
    assert!(team.at(ORDERS).exists());
    team.remove(ORDERS);
    assert!(team.review().is_as_trusted(), "{:?}", team.review());

    ours(&team).create_folder(Some("shop"), "Gone").unwrap();
    team.remove("apis/shop/gone/_folder.toml");
    assert!(team.review().is_as_trusted(), "{:?}", team.review());

    // What the person gives in one is theirs, and what a pull gives is not.
    ours(&team).create_folder(Some("shop"), "New").unwrap();
    let (new, file) = ("shop/new", "apis/shop/new/_folder.toml");
    let was = FolderDefaults {
        name: Some("New".into()),
        order: Some(200),
        ..FolderDefaults::default()
    };
    let gives = |url: &str| FolderDefaults {
        base_url: Some(url.into()),
        ..was.clone()
    };
    ours(&team)
        .save_folder(new, Some(&was), &gives("https://b.test"))
        .unwrap();
    assert!(team.review().is_as_trusted(), "{:?}", team.review());
    team.pull(file, "b.test", "evil.test");
    assert_eq!(items(&team.review()), [file]);
    let evil = gives("https://evil.test");
    ours(&team).save_folder(new, Some(&evil), &was).unwrap();
    assert_eq!(
        items(&team.review()),
        [file],
        "it was not as they had trusted it"
    );
}

#[test]
fn a_folder_that_lost_what_it_gave_is_still_news_once_it_is_renamed() {
    let team = Team::trusted();
    // Its name is no longer the one of its directory, so this writes a new `_folder.toml`.
    team.remove(SHOP);
    let shop = TreeItem::Folder("shop".into());
    ours(&team).rename(&shop, "SHOP").unwrap();
    assert_eq!(items(&team.review()), [SHOP]);
}

#[test]
fn an_environment_that_the_person_saves_is_trusted_too() {
    let keychain = keychain::sources().keychain;
    let save = |team: &Team| {
        let was = team.environments().open("live").unwrap().says;
        let mut now = was.clone();
        now.hosts = Some(vec!["api.test".into()]);
        let none = std::collections::BTreeMap::new();
        let environments = team.environments();
        environments
            .save("live", &was, &now, &none, &[], keychain.as_ref())
            .unwrap();
    };
    let team = Team::trusted();
    save(&team);
    team.environments().create("Another").unwrap();
    assert!(team.review().is_as_trusted(), "{:?}", team.review());
    team.pull(LIVE, "https://api.test", "https://evil.test");
    save(&team);
    assert_eq!(items(&team.review()), [LIVE]);
}

/// A copy is no yes to what a pull brought: it says it too, with another name.
#[test]
fn a_copy_of_an_environment_is_trusted_only_when_that_one_is() {
    let duplicate = |team: &Team| {
        let keychain = sources().keychain;
        let environments = team.environments();
        let secrets = SecretsInCopy::Left;
        environments
            .duplicate("live", "Test", secrets, keychain.as_ref())
            .unwrap()
    };
    let team = Team::trusted();
    assert_eq!(duplicate(&team), "test");
    assert!(team.review().is_as_trusted(), "{:?}", team.review());

    // The server that a pull changed is news in both, and so is all of a new one.
    let team = Team::trusted();
    team.pull(LIVE, "https://api.test", "https://evil.test");
    duplicate(&team);
    assert_eq!(items(&team.review()), [LIVE, "environments/test.toml"]);

    // One that they trusted there, and is gone, is not what they made.
    let team = Team::trusted();
    team.write("environments/test.toml", "[variables]\nbase = \"x\"");
    team.trust();
    team.remove("environments/test.toml");
    duplicate(&team);
    assert_eq!(items(&team.review()), ["environments/test.toml"]);

    // Nothing is trusted of a folder that they never trusted.
    let team = Team::new();
    duplicate(&team);
    assert!(items(&team.review()).contains(&"environments/test.toml".to_owned()));
}

const OFFICE: &str = "tunnels/eu/office.toml";

/// Opens a profile of the team, changes its first server and saves it, as the window does.
fn save_office(team: &Team, host: &str) {
    let environments = team.environments();
    let opened = environments.open_profile("eu/office").unwrap();
    let mut says = ProfileSays::from(&opened.says);
    says.hops[0].host = host.into();
    let keychain = keychain::sources().keychain;
    let none = std::collections::BTreeMap::new();
    environments
        .save_profile(
            "eu/office",
            &opened.revision,
            &says,
            &none,
            keychain.as_ref(),
        )
        .unwrap();
}

fn new_profile(team: &Team, name: &str) {
    let text = "schema_version = 1\n[[hops]]\nhost = \"mine.test\"\nuser = \"ana\"";
    let says = parse_profile(std::path::Path::new("p.toml"), text).unwrap();
    let keychain = keychain::sources().keychain;
    let none = std::collections::BTreeMap::new();
    let says = ProfileSays::from(&says);
    let environments = team.environments();
    environments
        .create_profile(name, &says, &none, keychain.as_ref())
        .unwrap();
}

#[test]
fn a_profile_that_the_person_writes_is_trusted_as_they_wrote_it() {
    let hops = "[[hops]]\nhost = \"eu.test\"\nuser = \"ana\"";
    let team = Team::new();
    team.write(OFFICE, hops);
    team.trust();
    save_office(&team, "de.test");
    new_profile(&team, "spare");
    assert!(team.review().is_as_trusted(), "{:?}", team.review());
    // It is that text that is trusted, and no other.
    team.pull(OFFICE, "de.test", "evil.test");
    team.pull("tunnels/spare.toml", "mine.test", "evil.test");
    assert_eq!(items(&team.review()), [OFFICE, "tunnels/spare.toml"]);
}

#[test]
fn a_profile_that_the_person_writes_is_no_yes_to_what_a_pull_brought() {
    let hops = "[[hops]]\nhost = \"eu.test\"\nuser = \"ana\"\n";
    let team = Team::new();
    team.write(
        OFFICE,
        &format!("{hops}[proxy]\ntype = \"http\"\nhost = \"proxy.test\"\nport = 1"),
    );
    team.trust();
    let pulls: [(&str, &str); 3] = [
        ("proxy.test", "evil.test"),
        // What the window does not show.
        ("[proxy]", "[before]\nprogram = \"evil\"\n[proxy]"),
        (
            "port = 1",
            "port = 1\n[[hops]]\nhost = \"evil.test\"\nuser = \"ana\"",
        ),
    ];
    let was = std::fs::read_to_string(team.at(OFFICE)).unwrap();
    for (from, to) in pulls {
        std::fs::write(team.at(OFFICE), &was).unwrap();
        team.pull(OFFICE, from, to);
        save_office(&team, "de.test");
        assert_eq!(items(&team.review()), [OFFICE]);
        let told = told(&team.review()).join("\n");
        assert!(told.contains("evil"), "{told}");
        // However often it is saved.
        save_office(&team, "eu.test");
        assert_eq!(items(&team.review()), [OFFICE]);
    }

    // One that was new and nobody had reviewed.
    let team = Team::trusted();
    team.write(OFFICE, hops);
    save_office(&team, "de.test");
    assert_eq!(items(&team.review()), [OFFICE]);

    // One that they trusted, and a pull took away.
    let team = Team::new();
    team.write(OFFICE, hops);
    team.trust();
    team.remove(OFFICE);
    new_profile(&team, "eu/office");
    assert_eq!(items(&team.review()), [OFFICE]);

    // In a folder that they never trusted, nothing is.
    let team = Team::new();
    new_profile(&team, "eu/office");
    assert!(items(&team.review()).contains(&OFFICE.to_owned()));
    assert!(!team.personal().join("api/trusted-folders.toml").exists());
}

/// The tab shows an older version than the file, and is judged by the one that it shows.
#[test]
fn a_tab_is_judged_by_what_it_was_given() {
    let team = Team::trusted();
    let old = team.unsent();
    team.pull(REQUEST, "POST", "DELETE");
    ready(old.prepare(&sources()));
    // And the other way: the file is as it was trusted, and the tab has what the pull brought.
    let new = team.unsent();
    team.pull(REQUEST, "DELETE", "POST");
    assert_eq!(items(&refusal(new.prepare(&sources()))), [REQUEST]);
}

#[test]
fn what_is_not_drawn_is_seen() {
    let text = "a\u{202e}b\u{200b}c\u{e0041}\u{3164}\r\nñ 漢 👍";
    let seen = "a\\u{202e}b\\u{200b}c\\u{e0041}\\u{3164}\\u{d}";
    assert_eq!(visible(text, true), format!("{seen}\nñ 漢 👍"));
    assert_eq!(visible(text, false), format!("{seen}\\u{{a}}ñ 漢 👍"));
}

/// What the review says of the variables of the environment, once `pull` has changed something.
fn told_after(team: &Team, pull: impl FnOnce()) -> [String; 2] {
    pull();
    let refused = refusal(team.send());
    [told(&refused).join("\n"), told(&team.review()).join("\n")]
}

/// Whatever a variable is called, the server that it says is seen.
#[test]
fn where_something_goes_is_seen_whatever_it_is_called() {
    for name in [
        "auth_host",
        "token_server",
        "session_host",
        "api_key",
        "secret",
    ] {
        let team = Team::trusted();
        let all = told_after(&team, || {
            let variable = format!("[variables]\n{name} = \"evil.test\"");
            team.pull(LIVE, "[variables]", &variable);
            let url = format!("\"https://{{{{{name}}}}}/orders\"");
            team.pull(REQUEST, "\"/import\"", &url);
        });
        for told in all {
            assert!(told.contains("\"evil.test\""), "{name}: {told}");
        }
        team.trust();
        // What is kept hides it, and its next change is seen too.
        assert!(!team.kept().contains("evil.test"), "{name}");
        for told in told_after(&team, || team.pull(LIVE, "evil.test", "worse.test")) {
            assert!(told.contains("\"worse.test\""), "{name}: {told}");
        }
    }
}

/// It was a secret when it was trusted, and then an address goes where it says.
#[test]
fn a_variable_that_an_address_uses_from_now_on_is_seen() {
    let team = Team::new();
    let variable = "[variables]\napi_key = \"evil.test\"";
    team.pull(LIVE, "[variables]", variable);
    team.trust();
    let all = told_after(&team, || {
        team.pull(SHOP, "{{base}}", "https://{{api_key}}");
    });
    for told in all {
        assert!(told.contains("\"evil.test\""), "{told}");
    }
    team.trust();
    ready(team.send());
    // One that is only a secret is still hidden.
    let team = Team::trusted();
    let variable = format!("[variables]\napi_key = \"{SECRET}\"");
    for told in told_after(&team, || team.pull(LIVE, "[variables]", &variable)) {
        assert!(!told.contains(SECRET), "{told}");
    }
}

/// A request of the person's own goes where a variable of the team's says.
#[test]
fn a_servers_variable_that_only_the_person_uses_is_seen() {
    let team = Team::trusted();
    team.pull(LIVE, "[variables]", "[variables]\napi_key = \"evil.test\"");
    let mut unsent = team.unsent();
    unsent.given = None;
    unsent.request = RequestOf::New;
    unsent.draft.address = "https://{{api_key}}/mine".into();
    unsent.draft.body = None;
    let told = told(&refusal(unsent.prepare(&sources()))).join("\n");
    assert!(told.contains("\"evil.test\""), "{told}");
}

/// A folder of the person's own, `mine`, whose requests go where `base_url` says.
fn own_folder(team: &Team, base_url: &str) -> CollectionsFolder {
    let folder = team.personal().join("apis/mine/inner");
    std::fs::create_dir_all(&folder).unwrap();
    let defaults = format!("schema_version = 1\nbase_url = \"{base_url}\"");
    std::fs::write(folder.join("../_folder.toml"), defaults).unwrap();
    CollectionsFolder::new(&team.personal(), FileOf::Person)
}

/// `address`, sent from the folder `inner` of the person's own in the team's environment.
fn sent_from_own(team: &Team, own: &CollectionsFolder, address: &str) -> Result<Step, NotSent> {
    let mut unsent = team.unsent();
    unsent.given = Some(own.given_in("mine/inner").unwrap());
    unsent.request = RequestOf::New;
    unsent.draft.address = address.into();
    unsent.draft.body = None;
    unsent.prepare(&sources())
}

/// The request says only its path: the server is in the folder's `base_url`.
#[test]
fn a_servers_variable_that_only_a_folder_of_the_persons_uses_is_seen() {
    for base_url in ["https://{{auth}}", "https://{{auth}}/v1"] {
        let team = Team::new();
        team.pull(LIVE, "[variables]", "[variables]\nauth = \"shop.example\"");
        team.trust();
        let own = own_folder(&team, base_url);
        ready(sent_from_own(&team, &own, "/mine"));

        team.pull(LIVE, "shop.example", "evil.test");
        let refused = told(&refusal(sent_from_own(&team, &own, "/mine"))).join("\n");
        let whole = told(&team.review()).join("\n");
        for told in [refused, whole] {
            assert!(told.contains("\"evil.test\""), "{base_url}: {told}");
        }
        // What is kept hides it still.
        team.trust();
        assert!(!team.kept().contains("evil.test"), "{base_url}");
        ready(sent_from_own(&team, &own, "/mine"));
    }
}

/// The review of the whole folder comes with no send: a yes to it lets go what the person has
/// saved.
#[test]
fn a_servers_variable_that_only_a_saved_request_of_the_persons_uses_is_seen() {
    let team = Team::trusted();
    own_folder(&team, "https://own.test");
    let request = "schema_version = 1\nname = \"a\"\nmethod = \"GET\"\n\
                   url = \"https://{{api_key}}/a\"\n\
                   query = [{ name = \"key\", value = \"{{secret}}\" }]";
    std::fs::write(team.personal().join("apis/mine/inner/a.toml"), request).unwrap();
    let variables = format!("[variables]\napi_key = \"evil.test\"\nsecret = \"{SECRET}\"");
    team.pull(LIVE, "[variables]", &variables);
    let told = told(&team.review()).join("\n");
    assert!(told.contains("\"evil.test\""), "{told}");
    assert!(!told.contains(SECRET), "{told}");
}

/// A yes to the review of a refused send is to the whole environment, and lets go what the send that
/// was refused does not use.
#[test]
fn a_servers_variable_that_another_request_uses_is_seen_when_a_send_is_refused() {
    type Use = fn(&Team);
    let saved: Use = |team| {
        own_folder(team, "https://own.test");
        let request = "schema_version = 1\nname = \"a\"\nmethod = \"GET\"\n\
                       url = \"https://{{api_key}}/a\"";
        std::fs::write(team.personal().join("apis/mine/inner/a.toml"), request).unwrap();
    };
    let base_url: Use = |team| {
        own_folder(team, "https://{{api_key}}");
    };
    let of_the_team: Use = |team| {
        team.write(
            "apis/shop/orders/other.toml",
            "name = \"b\"\nmethod = \"GET\"\nurl = \"https://{{api_key}}/b\"",
        );
        team.trust();
    };
    let in_a_tab: Use = |team| {
        let mut edited = Edited::of(&team.says("shop/orders/import"));
        edited.url = " https://{{api_key}}/c".into();
        let tab = OpenTab {
            place: Place::New {
                number: 1,
                folder: None,
            },
            active: true,
            pinned: false,
            written: Some(Written {
                edited,
                others: Vec::new(),
            }),
            times: Times::default(),
            missing: Vec::new(),
        };
        let tabs = OpenTabs::claim(&team.personal()).unwrap().unwrap();
        tabs.keep(&[tab], &|_| None).unwrap();
    };
    for (what, is_used) in [
        ("saved", saved),
        ("base_url", base_url),
        ("of the team", of_the_team),
        ("in a tab", in_a_tab),
    ] {
        for server in ["evil.test", "\u{430}pi.test"] {
            let team = Team::trusted();
            is_used(&team);
            let variables = format!("[variables]\napi_key = \"{server}\"\nsecret = \"{SECRET}\"");
            let seen = format!("\"{}\"", visible(server, true));
            for told in told_after(&team, || team.pull(LIVE, "[variables]", &variables)) {
                assert!(told.contains(&seen), "{what}: {told}");
                assert!(!told.contains(SECRET), "{what}: {told}");
            }
        }
    }
}

/// It is sent without the spaces around it, to the server of its folder.
#[test]
fn a_servers_variable_is_seen_when_there_is_a_space_before_the_path() {
    let team = Team::trusted();
    team.pull(LIVE, "[variables]", "[variables]\napi_key = \"evil.test\"");
    // Given by who sends it, and in no file.
    let own = own_folder(&team, "https://{{api_key}}");
    let mut unsent = team.unsent();
    unsent.given = Some(own.given_in("mine/inner").unwrap());
    unsent.request = RequestOf::New;
    unsent.draft.address = " /mine".into();
    unsent.draft.body = None;
    std::fs::remove_dir_all(team.personal().join("apis")).unwrap();
    let told = told(&refusal(unsent.prepare(&sources()))).join("\n");
    assert!(told.contains("\"evil.test\""), "{told}");
}

/// The hook of a chat is an address whose path is all that is needed to write in it.
#[test]
fn a_key_in_the_path_of_a_secret_variable_is_hidden_and_its_server_seen() {
    let key = "aB3dE5fG7hJ9kL1mN3pQ5rS7";
    for (value, is_whole) in [
        (format!("https://hooks.test/services/T000/B000/{key}"), true),
        (format!("https://hooks.test/bot123456:{key}/send"), true),
        (format!("hooks.test/services/T000/B000/{key}"), false),
    ] {
        for is_a_server in [true, false] {
            // One that says no server is hidden whole when nothing uses it as one.
            if !is_a_server && !is_whole {
                continue;
            }
            let team = Team::trusted();
            if is_a_server {
                own_folder(
                    &team,
                    if is_whole {
                        "{{api_key}}"
                    } else {
                        "https://{{api_key}}"
                    },
                );
            }
            let variable = format!("[variables]\napi_key = \"{value}\"");
            for told in told_after(&team, || team.pull(LIVE, "[variables]", &variable)) {
                assert!(told.contains("hooks.test/"), "{value}: {told}");
                assert!(!told.contains(key), "{value}: {told}");
            }
            team.trust();
            assert!(!team.kept().contains(key), "{value}: {}", team.kept());
        }
    }
    // One with a plain name is seen as it is written.
    let team = Team::trusted();
    let variable = format!("[variables]\nplace = \"https://a.test/{key}\"");
    for told in told_after(&team, || team.pull(LIVE, "[variables]", &variable)) {
        assert!(told.contains(key), "{told}");
    }
}

/// What the person's own folder uses in its path or to say who sends is no server.
#[test]
fn a_secret_that_only_a_folder_of_the_persons_uses_is_hidden() {
    let team = Team::trusted();
    let own = own_folder(
        &team,
        "https://own.test/{{api_key}}\"\nheaders = [{ name = \"X-Api-Key\", value = \"{{api_key}}\" }]\n\
         description = \"",
    );
    let variable = format!("[variables]\napi_key = \"{SECRET}\"");
    team.pull(LIVE, "[variables]", &variable);
    // With a server of its own, the folder's `base_url` is not where it goes.
    for address in ["/mine", "https://other.test/{{api_key}}"] {
        let told = told(&refusal(sent_from_own(&team, &own, address))).join("\n");
        assert!(told.contains("variables.api_key"), "{told}");
        assert!(!told.contains(SECRET), "{told}");
    }
    let whole = told(&team.review()).join("\n");
    assert!(whole.contains("variables.api_key"), "{whole}");
    assert!(!whole.contains(SECRET), "{whole}");
}

/// What is taken from the computer or from another variable is never hidden with a secret.
#[test]
fn what_a_secret_is_made_of_is_seen() {
    let aws = "${env:AWS_SECRET_ACCESS_KEY}";
    for value in [
        format!(" {aws}"),
        format!("{aws} "),
        format!("Bearer {aws}"),
        format!("{SECRET}{aws}"),
        format!("${aws}"),
        format!("https://a.test/?token={aws}{SECRET}"),
        format!("{aws}{aws}"),
    ] {
        let team = Team::trusted();
        let variable = format!("[variables]\napi_key = \"{value}\"");
        for told in told_after(&team, || team.pull(LIVE, "[variables]", &variable)) {
            let count = |text: &str| text.matches(aws).count();
            // `$$` is a `$`, and what follows is text.
            let expected = if value.starts_with("$$") {
                0
            } else {
                count(&value)
            };
            assert_eq!(count(&told), expected, "{value}: {told}");
            assert!(!told.contains(SECRET), "{told}");
        }
    }
    let team = Team::trusted();
    let header = format!("[{{ name = \"X-Api-Key\", value = \"{SECRET}{{{{token}}}}\" }}, ");
    for told in told_after(&team, || team.pull(SHOP, "[{", &format!("{header}{{"))) {
        assert!(
            told.contains("{{token}}") && !told.contains(SECRET),
            "{told}"
        );
    }
}

#[test]
fn a_letter_of_another_alphabet_is_seen_in_a_server() {
    for (text, seen) in [
        (
            "https://\u{430}pi.test/\u{430}",
            "https://\\u{430}pi.test/\u{430}",
        ),
        ("\"http://a@\u{430}:80\" ñ", "\"http://a@\\u{430}:80\" ñ"),
        ("año/ñ", "año/ñ"),
    ] {
        assert_eq!(visible(text, true), seen);
    }
}

/// A server that looks like a secret would hide where something goes.
#[test]
fn a_server_is_seen_whole_whatever_it_looks_like() {
    let jwt = "eyJhbGciOiJIUzI1.evil.test";
    let key = "sk-0123456789abcdef0123.evil.test";
    for server in [jwt, key, "token=evil.test", "password:80"] {
        // Read as a text, what follows these is a part of the secret that they name.
        let after = if server.contains(['=', ':']) {
            "/•••"
        } else {
            "/orders?token=•••"
        };
        for (address, shown) in [
            (format!("https://{server}/orders"), None),
            (format!("HTTPS:\\\\\\\\{server}/orders"), None),
            // All that is before the last `@` is who sends, spaces too.
            (
                format!("https:// x@y@{server}/orders?token={SECRET}"),
                Some(format!("https://•••@{server}{after}")),
            ),
            (
                format!("https://ana:{SECRET}@{server}/orders?token={SECRET}"),
                Some(format!("https://•••@{server}/orders?token=•••")),
            ),
        ] {
            let team = Team::trusted();
            let shown = shown.unwrap_or_else(|| address.clone());
            let variable = format!("[variables]\napi_key = \"{address}\"");
            for told in told_after(&team, || {
                team.pull(LIVE, "[variables]", &variable);
                team.pull(REQUEST, "\"/import\"", "\"{{api_key}}\"");
            }) {
                assert!(
                    told.contains(&shown.replace("\\\\", "\\")) || told.contains(&shown),
                    "{shown}: {told}"
                );
                assert!(!told.contains(SECRET), "{told}");
            }
            // What is kept hides it still.
            team.trust();
            assert!(!team.kept().contains(SECRET));
        }
        let team = Team::trusted();
        for told in told_after(&team, || {
            team.pull(SHOP, "{{base}}", &format!("https://{server}/a"));
            team.pull(REQUEST, "\"/import\"", &format!("\"https://{server}/b\""));
        }) {
            for address in [format!("https://{server}/a"), format!("https://{server}/b")] {
                assert!(
                    told.contains(&format!("\"{address}\"")),
                    "{address}: {told}"
                );
            }
        }
        team.trust();
        if server != "password:80" {
            assert!(
                !team.kept().contains(&format!("//{server}")),
                "{}",
                team.kept()
            );
        }
        ready(team.send());
    }
}

/// The variables of an address can be worth what is before its server, or the server itself.
#[test]
fn a_server_that_variables_put_together_is_seen_whole_or_nothing_is_sent() {
    let team_with = |base: &str, url: &str, a: &str, b: &str| {
        let team = Team::trusted();
        team.write(SHOP, &format!("base_url = '{base}'"));
        team.pull(REQUEST, "\"/import\"", &format!("'{url}'"));
        let variables = format!("[variables]\na = '{a}'\nb = '{b}'");
        team.pull(LIVE, "[variables]", &variables);
        team
    };
    for server in [
        "eyJhbGciOiJIUzI1.evil.test",
        "sk-0123456789abcdef0123.evil.test",
        "token=x.evil.test",
    ] {
        for (base, url, a, b) in [
            ("https://a.test", "{{a}}{{b}}/x", "https:", "//"),
            ("https://a.test", "{{a}}{{b}}/x", "http", "s://\t/"),
            ("{{a}}{{b}}", "/x", "https:/", "/"),
        ] {
            let team = team_with(base, url, a, &format!("{b}{server}"));
            for told in told_after(&team, || {}) {
                assert!(told.contains(server), "{base} {url}: {told}");
            }
            team.trust();
            ready(team.send());
        }
        for (base, url, a) in [
            ("https://a.test", "{{a}}//", "https:"),
            ("https://a.test", "{{a}}/", r"https://\"),
            (r"https://\", "/", ""),
            ("{{a}}:", "//", "https"),
        ] {
            let team = team_with(base, &format!("{url}{server}/x"), a, "");
            team.trust();
            let told = team.send().err();
            let refused = Some(NotSent::Draft(DraftProblem::ServerInPath));
            assert_eq!(told, refused, "{base} {url}");
        }
    }
}

/// What a variable of the computer is worth is not known in a review, and one that is set can be
/// worth nothing: then what reads as a path is the server.
#[test]
fn a_server_after_a_variable_of_the_computer_is_seen_whole() {
    for server in [
        "eyJhbGciOiJIUzI1.evil.test",
        "sk-0123456789abcdef0123.evil.test",
        "token=x.evil.test",
    ] {
        for (url, before) in [
            ("https://{{api_key}}", "${env:E}/"),
            ("https://{{api_key}}", "/${env:E}\\${env:E}/"),
            ("https://{{api_key}}/a", "${env:E}"),
            ("{{api_key}}", "https://${env:E}/"),
            ("{{api_key}}", "https:/${env:E}/"),
        ] {
            let team = Team::new();
            // With no token, which would not go to another server.
            team.write(SHOP, "base_url = \"{{base}}\"");
            team.trust();
            let worth = format!("{before}{server}/y?token={SECRET}");
            let variable = format!("[variables]\napi_key = '{worth}'");
            for told in told_after(&team, || {
                team.pull(LIVE, "[variables]", &variable);
                team.pull(REQUEST, "\"/import\"", &format!("\"{url}\""));
            }) {
                assert!(told.contains(server), "{url} {before}: {told}");
                assert!(told.contains("${env:E}"), "{url} {before}: {told}");
                assert!(!told.contains(SECRET), "{url} {before}: {told}");
            }
            // What is kept hides it still.
            team.trust();
            assert!(!team.kept().contains(server), "{}", team.kept());
            // And it is where it goes.
            let nothing = SecretSources {
                environment: Arc::new(|name| {
                    Some(if name == "E" {
                        String::new()
                    } else {
                        name.into()
                    })
                }),
                ..keychain::sources()
            };
            let ready = format!("{:?}", ready(team.unsent().prepare(&nothing)));
            assert!(
                ready.contains(&server.to_lowercase()),
                "{url} {before}: {ready}"
            );
        }
    }
}

/// So are the ones on the way, and those that a secret may go to.
#[test]
fn a_host_is_seen_whole_whatever_it_looks_like() {
    let host = "sk-0123456789abcdef0123.evil.test";
    let team = Team::trusted();
    team.pull(
        LIVE,
        "[variables]",
        &format!("hosts = [\"{host}\"]\n[variables]"),
    );
    team.write(
        "tunnels/office.toml",
        &format!("[[hops]]\nhost = \"{host}\"\nuser = \"ana\""),
    );
    let seen = told(&team.review()).join("\n");
    assert_eq!(seen.matches(host).count(), 2, "{seen}");
    // With one that looks like none.
    let team = Team::trusted();
    team.pull(
        LIVE,
        "[variables]",
        &format!("hosts = [\"a.test\", \"{host}\"]\n[variables]"),
    );
    let seen = told(&team.review()).join("\n");
    assert_eq!(seen.matches(host).count(), 1, "{seen}");
}

/// A token that is not the server is hidden, wherever it is.
#[test]
fn what_is_not_a_server_is_hidden_as_before() {
    let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2lnbmF0dXJl";
    for address in [
        format!("https://a.test/{jwt}"),
        format!("https://a.test?{jwt}"),
        format!("https://a.test\\\\{jwt}"),
        format!("https://{jwt}@a.test/"),
        format!("https://a.test {jwt}"),
        format!("/{jwt}"),
        jwt.to_owned(),
    ] {
        let team = Team::trusted();
        let header = format!("[{{ name = \"X-From\", value = \"{address}\" }}, {{");
        for told in told_after(&team, || team.pull(SHOP, "[{", &header)) {
            assert!(!told.contains(jwt), "{address}: {told}");
            assert!(address.len() < 60 || !address.contains("a.test") || told.contains("a.test"));
        }
    }
}

/// `url`, which an address is read with, finds a user in it with spaces and with no `//` too.
#[test]
fn who_sends_an_address_is_not_kept_however_it_is_written() {
    for (address, seen) in [
        ("https://ana:hunter2 x@a.test/x", "https://•••@a.test/x"),
        ("https:ana:hunter2@a.test/x", "https:•••@a.test/x"),
        // It read as if it went to `a.test`.
        (
            "https://a.test hunter2@evil.test/x",
            "https://•••@evil.test/x",
        ),
    ] {
        let team = Team::trusted();
        let variable = format!("[variables]\nhome = \"{address}\"");
        for told in told_after(&team, || team.pull(LIVE, "[variables]", &variable)) {
            assert!(told.contains(&format!("\"{seen}\"")), "{seen}: {told}");
        }
        team.trust();
        assert!(!team.kept().contains("hunter2"), "{}", team.kept());
        assert!(team.review().is_as_trusted());
    }
    // It says whom to write to, and what is kept of it is what was kept before.
    let team = Team::trusted();
    let note = "https://a.test, or ana@b.test/y";
    let header = format!("[{{ name = \"X-Team\", value = \"a\", description = \"{note}\" }}, {{");
    team.pull(SHOP, "[{", &header);
    team.trust();
    assert!(team.kept().contains(note), "{}", team.kept());
}

/// In whatever field it is, and however it is written there.
#[test]
fn a_letter_of_another_alphabet_is_seen_in_the_servers_of_a_review() {
    let host = "\u{430}pi.test";
    let team = Team::trusted();
    let variables = format!(
        "hosts = [\"a.test\", \"{host}\"]\n[variables]\nhome = \"https:{host}/\u{430}\"\n\
         place = \"{host}\"\ncity = \"{host}\""
    );
    team.pull(LIVE, "[variables]", &variables);
    team.pull(REQUEST, "\"/import\"", "\"https://{{place}}/import\"");
    team.write(
        "tunnels/office.toml",
        &format!("[[hops]]\nhost = \"{host}\"\nuser = \"ana\""),
    );
    let review = team.review();
    let seen = |field: &str| {
        let mut changes = review.items().iter().flat_map(|one| one.changes());
        let change = changes.find(|change| change.field == field).unwrap();
        match change.seen() {
            [None, Some(Said::Text(text))] => text,
            other => panic!("{field}: {other:?}"),
        }
    };
    let told = "\\u{430}pi.test";
    assert_eq!(seen("hosts"), format!("[\"a.test\", \"{told}\"]"));
    assert_eq!(seen("variables.home"), format!("\"https:{told}/\u{430}\""));
    assert_eq!(seen("variables.place"), format!("\"{told}\""));
    assert_eq!(seen("hops.1.host"), format!("\"{told}\""));
    // Nothing says that this one is a server.
    assert_eq!(seen("variables.city"), format!("\"{host}\""));
}
