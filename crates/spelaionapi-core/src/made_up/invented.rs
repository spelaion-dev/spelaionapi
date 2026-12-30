//! Somebody or something invented: the rest of Postman's names. What is in several words is put
//! together here from the ones of `lists`, and none has a quote, a brace or what an XML escapes.

use super::chance::Chance;
use super::lists::*;
use super::moment::Moment;

const HOUR: i64 = 60 * 60 * 1000;
const YEAR: i64 = 365 * 24 * HOUR;

/// Without their `$`, as they are offered.
pub(super) const NAMES: [&str; 114] = [
    "randomUUID",
    "randomFirstName",
    "randomLastName",
    "randomFullName",
    "randomNamePrefix",
    "randomNameSuffix",
    "randomEmail",
    "randomExampleEmail",
    "randomUserName",
    "randomPassword",
    "randomPhoneNumber",
    "randomPhoneNumberExt",
    "randomCity",
    "randomStreetName",
    "randomStreetAddress",
    "randomCountry",
    "randomCountryCode",
    "randomLatitude",
    "randomLongitude",
    "randomCompanyName",
    "randomCompanySuffix",
    "randomJobArea",
    "randomJobDescriptor",
    "randomJobTitle",
    "randomJobType",
    "randomAlphaNumeric",
    "randomBoolean",
    "randomColor",
    "randomHexColor",
    "randomAbbreviation",
    "randomDateFuture",
    "randomDatePast",
    "randomDateRecent",
    "randomWeekday",
    "randomMonth",
    "randomPrice",
    "randomProduct",
    "randomProductAdjective",
    "randomProductMaterial",
    "randomProductName",
    "randomDepartment",
    "randomUrl",
    "randomDomainName",
    "randomDomainSuffix",
    "randomDomainWord",
    "randomIP",
    "randomIPV6",
    "randomMACAddress",
    "randomProtocol",
    "randomLocale",
    "randomUserAgent",
    "randomSemver",
    "randomBankAccount",
    "randomBankAccountName",
    "randomBankAccountBic",
    "randomBankAccountIban",
    "randomCreditCardMask",
    "randomTransactionType",
    "randomCurrencyCode",
    "randomCurrencyName",
    "randomCurrencySymbol",
    "randomBitcoin",
    "randomBs",
    "randomBsAdjective",
    "randomBsBuzz",
    "randomBsNoun",
    "randomCatchPhrase",
    "randomCatchPhraseAdjective",
    "randomCatchPhraseDescriptor",
    "randomCatchPhraseNoun",
    "randomDatabaseColumn",
    "randomDatabaseType",
    "randomDatabaseCollation",
    "randomDatabaseEngine",
    "randomFileName",
    "randomFileType",
    "randomFileExt",
    "randomCommonFileName",
    "randomCommonFileType",
    "randomCommonFileExt",
    "randomFilePath",
    "randomDirectoryPath",
    "randomMimeType",
    "randomNoun",
    "randomVerb",
    "randomIngverb",
    "randomAdjective",
    "randomWord",
    "randomWords",
    "randomPhrase",
    "randomLoremWord",
    "randomLoremWords",
    "randomLoremSentence",
    "randomLoremSentences",
    "randomLoremParagraph",
    "randomLoremParagraphs",
    "randomLoremText",
    "randomLoremSlug",
    "randomLoremLines",
    "randomAvatarImage",
    "randomImageUrl",
    "randomAbstractImage",
    "randomAnimalsImage",
    "randomBusinessImage",
    "randomCatsImage",
    "randomCityImage",
    "randomFoodImage",
    "randomNightlifeImage",
    "randomFashionImage",
    "randomPeopleImage",
    "randomNatureImage",
    "randomSportsImage",
    "randomTransportImage",
    "randomImageDataUri",
];

/// What `name`, without its `$`, is this time.
pub(super) fn one(name: &str, by: &mut Chance, now: Moment) -> Option<String> {
    let made = match name {
        "randomUUID" => by.uuid(),
        "randomFirstName" => by.of(&FIRST_NAMES).into(),
        "randomLastName" => by.of(&LAST_NAMES).into(),
        "randomFullName" => format!("{} {}", by.of(&FIRST_NAMES), by.of(&LAST_NAMES)),
        "randomNamePrefix" => by.of(&["Mr.", "Mrs.", "Ms.", "Miss", "Dr."]).into(),
        "randomNameSuffix" => by.of(&["Jr.", "Sr.", "I", "II", "III", "MD", "PhD"]).into(),
        "randomEmail" | "randomExampleEmail" => format!("{}@{}", user_name(by), by.of(&DOMAINS)),
        "randomUserName" => user_name(by),
        "randomPassword" => by.letters_and_digits(15),
        "randomPhoneNumber" => phone(by),
        "randomPhoneNumberExt" => format!("1-{}", phone(by)),
        "randomCity" => by.of(&CITIES).into(),
        "randomStreetName" => street(by),
        "randomStreetAddress" => format!("{} {}", by.between(1, 9999), street(by)),
        "randomCountry" => by.of(&COUNTRIES).into(),
        "randomCountryCode" => by.of(&COUNTRY_CODES).into(),
        "randomLatitude" => decimal(by.between(-900_000, 900_000), 4),
        "randomLongitude" => decimal(by.between(-1_800_000, 1_800_000), 4),
        "randomCompanyName" => match by.below(3) {
            0 => format!("{} {}", by.of(&LAST_NAMES), by.of(&COMPANY_SUFFIXES)),
            1 => format!("{} - {}", by.of(&LAST_NAMES), by.of(&LAST_NAMES)),
            _ => {
                let (one, two) = (by.of(&LAST_NAMES), by.of(&LAST_NAMES));
                format!("{one}, {two} and {}", by.of(&LAST_NAMES))
            }
        },
        "randomCompanySuffix" => by.of(&COMPANY_SUFFIXES).into(),
        "randomJobArea" => by.of(&JOB_AREAS).into(),
        "randomJobDescriptor" => by.of(&JOB_DESCRIPTORS).into(),
        "randomJobTitle" => {
            let (which, area) = (by.of(&JOB_DESCRIPTORS), by.of(&JOB_AREAS));
            format!("{which} {area} {}", by.of(&JOB_TYPES))
        }
        "randomJobType" => by.of(&JOB_TYPES).into(),
        "randomAlphaNumeric" => by.from(b"0123456789abcdefghijklmnopqrstuvwxyz", 1),
        "randomBoolean" => by.is_heads().to_string(),
        "randomColor" => by.of(&COLORS).into(),
        "randomHexColor" => format!("#{}", by.hexadecimal(6)),
        "randomAbbreviation" => by.of(&ABBREVIATIONS).into(),
        "randomDateFuture" => now.after(by.between(1000, YEAR)).as_javascript(),
        "randomDatePast" => now.after(-by.between(1000, YEAR)).as_javascript(),
        "randomDateRecent" => now.after(-by.between(0, 24 * HOUR)).as_javascript(),
        "randomWeekday" => by.of(&WEEKDAYS).into(),
        "randomMonth" => by.of(&MONTHS).into(),
        "randomPrice" => decimal(by.between(0, 100_000), 2),
        "randomProduct" => by.of(&PRODUCTS).into(),
        "randomProductAdjective" => by.of(&PRODUCT_ADJECTIVES).into(),
        "randomProductMaterial" => by.of(&MATERIALS).into(),
        "randomProductName" => {
            let (which, material) = (by.of(&PRODUCT_ADJECTIVES), by.of(&MATERIALS));
            format!("{which} {material} {}", by.of(&PRODUCTS))
        }
        "randomDepartment" => by.of(&DEPARTMENTS).into(),
        "randomUrl" => format!("https://{}", domain(by)),
        "randomDomainName" => domain(by),
        "randomDomainSuffix" => by.of(&["com", "net", "org"]).into(),
        "randomDomainWord" => by.of(&DOMAIN_WORDS).into(),
        "randomIP" => {
            let (a, b) = (by.between(1, 223), by.below(256));
            format!("{a}.{b}.{}.{}", by.below(256), by.below(256))
        }
        "randomIPV6" => groups(by, 8, 4, ":"),
        // The first digits say that it is of no maker.
        "randomMACAddress" => format!("02:{}", groups(by, 5, 2, ":")),
        "randomProtocol" => by.of(&["http", "https"]).into(),
        "randomLocale" => by.of(&LOCALES).into(),
        "randomUserAgent" => by.of(&USER_AGENTS).into(),
        "randomSemver" => {
            let (major, minor) = (by.below(10), by.below(10));
            format!("{major}.{minor}.{}", by.below(10))
        }
        "randomBankAccount" => by.digits(8),
        "randomBankAccountName" => format!("{} Account", by.of(&ACCOUNTS)),
        "randomBankAccountBic" => {
            let bank = by.from(LETTERS, 4);
            let country = by.of(&COUNTRY_CODES);
            format!("{bank}{country}{}", by.from(LETTERS, 2))
        }
        "randomBankAccountIban" => iban(by),
        "randomCreditCardMask" => by.digits(4),
        "randomTransactionType" => {
            let all = ["deposit", "withdrawal", "payment", "invoice"];
            by.of(&all).into()
        }
        "randomCurrencyCode" => by.of(&CURRENCY_CODES).into(),
        "randomCurrencyName" => by.of(&CURRENCIES).into(),
        "randomCurrencySymbol" => by
            .of(&["$", "€", "£", "¥", "₹", "₩", "₺", "₽", "kr"])
            .into(),
        // It has the look of one, and is none: what it ends with does not match.
        "randomBitcoin" => {
            let letters = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
            let len = 25 + by.below(9);
            by.of(&["1", "3"]).to_owned() + &by.from(letters, len)
        }
        "randomBs" => {
            let (what, which) = (by.of(&BUZZ), by.of(&BS_ADJECTIVES));
            format!("{what} {which} {}", by.of(&BS_NOUNS))
        }
        "randomBsAdjective" => by.of(&BS_ADJECTIVES).into(),
        "randomBsBuzz" => by.of(&BUZZ).into(),
        "randomBsNoun" => by.of(&BS_NOUNS).into(),
        "randomCatchPhrase" => {
            let (which, how) = (by.of(&CATCH_ADJECTIVES), by.of(&CATCH_DESCRIPTORS));
            format!("{which} {how} {}", by.of(&CATCH_NOUNS))
        }
        "randomCatchPhraseAdjective" => by.of(&CATCH_ADJECTIVES).into(),
        "randomCatchPhraseDescriptor" => by.of(&CATCH_DESCRIPTORS).into(),
        "randomCatchPhraseNoun" => by.of(&CATCH_NOUNS).into(),
        "randomDatabaseColumn" => by.of(&COLUMNS).into(),
        "randomDatabaseType" => by.of(&COLUMN_TYPES).into(),
        "randomDatabaseCollation" => by.of(&COLLATIONS).into(),
        "randomDatabaseEngine" => by.of(&ENGINES).into(),
        "randomFileName" => file(by, &EXTENSIONS),
        "randomFileType" => by
            .of(&["application", "audio", "image", "model", "text", "video"])
            .into(),
        "randomFileExt" => by.of(&EXTENSIONS).into(),
        "randomCommonFileName" => file(by, &COMMON_EXTENSIONS),
        "randomCommonFileType" => by
            .of(&["application", "audio", "image", "text", "video"])
            .into(),
        "randomCommonFileExt" => by.of(&COMMON_EXTENSIONS).into(),
        "randomFilePath" => format!("{}/{}", by.of(&FOLDERS), file(by, &EXTENSIONS)),
        "randomDirectoryPath" => by.of(&FOLDERS).into(),
        "randomMimeType" => by.of(&MEDIA_TYPES).into(),
        "randomNoun" => by.of(&NOUNS).into(),
        "randomVerb" => by.of(&VERBS).into(),
        "randomIngverb" => by.of(&ING_VERBS).into(),
        "randomAdjective" => by.of(&ADJECTIVES).into(),
        "randomWord" => word(by).into(),
        "randomWords" => {
            let many = by.between(2, 5);
            let words: Vec<_> = (0..many).map(|_| word(by)).collect();
            words.join(" ")
        }
        "randomPhrase" => {
            let (verb, noun) = (by.of(&VERBS), by.of(&NOUNS));
            let (which, other) = (by.of(&ADJECTIVES), by.of(&NOUNS));
            let short = by.of(&ABBREVIATIONS);
            format!(
                "Try to {verb} the {short} {noun}, maybe it will {} the {which} {other}!",
                by.of(&VERBS)
            )
        }
        "randomLoremWord" => by.of(&LOREM).into(),
        "randomLoremWords" => lorem(by, 3, " "),
        "randomLoremSentence" => sentence(by),
        "randomLoremSentences" | "randomLoremText" => many(by, (2, 6), " ", sentence),
        "randomLoremParagraph" => paragraph(by),
        "randomLoremParagraphs" => many(by, (3, 3), "\n", paragraph),
        "randomLoremSlug" => lorem(by, 3, "-"),
        "randomLoremLines" => many(by, (1, 5), "\n", sentence),
        "randomAvatarImage" => image(by, "avatars", "128x128"),
        "randomImageUrl" => image(by, "any", "640x480"),
        "randomAbstractImage" => image(by, "abstract", "640x480"),
        "randomAnimalsImage" => image(by, "animals", "640x480"),
        "randomBusinessImage" => image(by, "business", "640x480"),
        "randomCatsImage" => image(by, "cats", "640x480"),
        "randomCityImage" => image(by, "city", "640x480"),
        "randomFoodImage" => image(by, "food", "640x480"),
        "randomNightlifeImage" => image(by, "nightlife", "640x480"),
        "randomFashionImage" => image(by, "fashion", "640x480"),
        "randomPeopleImage" => image(by, "people", "640x480"),
        "randomNatureImage" => image(by, "nature", "640x480"),
        "randomSportsImage" => image(by, "sports", "640x480"),
        "randomTransportImage" => image(by, "transport", "640x480"),
        // A square of a colour.
        "randomImageDataUri" => format!(
            "data:image/svg+xml;charset=UTF-8,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%20width%3D%22640%22%20height%3D%22480%22%3E%3Crect%20width%3D%22100%25%22%20height%3D%22100%25%22%20fill%3D%22%23{}%22%2F%3E%3C%2Fsvg%3E",
            by.hexadecimal(6)
        ),
        _ => return None,
    };
    Some(made)
}

const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";

fn user_name(by: &mut Chance) -> String {
    let (first, last) = (by.of(&FIRST_NAMES), by.of(&LAST_NAMES));
    format!("{first}.{last}{}", by.below(100)).to_lowercase()
}

/// Of the numbers that are kept for films: nobody has one.
fn phone(by: &mut Chance) -> String {
    format!("{}-555-01{}", by.between(201, 989), by.digits(2))
}

fn street(by: &mut Chance) -> String {
    format!("{} {}", by.of(&LAST_NAMES), by.of(&STREETS))
}

fn domain(by: &mut Chance) -> String {
    format!("{}.{}", by.of(&DOMAIN_WORDS), by.of(&DOMAINS))
}

/// `number` with so many of its digits after the point.
fn decimal(number: i64, places: u32) -> String {
    let unit = 10_u64.pow(places);
    let sign = if number < 0 { "-" } else { "" };
    let (whole, rest) = (number.unsigned_abs() / unit, number.unsigned_abs() % unit);
    format!("{sign}{whole}.{rest:0width$}", width = places as usize)
}

fn groups(by: &mut Chance, many: u64, len: u64, between: &str) -> String {
    let all: Vec<_> = (0..many).map(|_| by.hexadecimal(len)).collect();
    all.join(between)
}

/// With the digits that say that it is well written, as whoever reads one looks at.
fn iban(by: &mut Chance) -> String {
    let (country, own) = match by.below(4) {
        0 => ("DE", by.digits(18)),
        1 => ("ES", by.digits(20)),
        2 => ("NL", by.from(LETTERS, 4) + &by.digits(10)),
        _ => ("GB", by.from(LETTERS, 4) + &by.digits(14)),
    };
    let check = 98 - remainder(&format!("{own}{country}00"));
    format!("{country}{check:02}{own}")
}

/// Of dividing it by 97, where a letter is two digits: `A` is 10.
fn remainder(text: &str) -> u32 {
    text.chars().fold(0, |so_far, letter| {
        let digit = letter.to_digit(36).unwrap_or_default();
        let place = if digit < 10 { 10 } else { 100 };
        (so_far * place + digit) % 97
    })
}

fn word(by: &mut Chance) -> &'static str {
    match by.below(3) {
        0 => by.of(&NOUNS),
        1 => by.of(&VERBS),
        _ => by.of(&ADJECTIVES),
    }
}

fn file(by: &mut Chance, extensions: &[&'static str]) -> String {
    let (one, two) = (by.of(&LOREM), by.of(&LOREM));
    format!("{one}_{two}.{}", by.of(extensions))
}

fn image(by: &mut Chance, of: &str, size: &str) -> String {
    let (site, number) = (by.of(&DOMAINS), by.between(1, 9999));
    format!("https://{site}/images/{of}/{size}/{number}.jpg")
}

fn lorem(by: &mut Chance, many: i64, between: &str) -> String {
    let words: Vec<_> = (0..many).map(|_| by.of(&LOREM)).collect();
    words.join(between)
}

fn sentence(by: &mut Chance) -> String {
    let many = by.between(4, 10);
    let words = lorem(by, many, " ");
    let mut letters = words.chars();
    let first = letters.next().map(|letter| letter.to_ascii_uppercase());
    format!("{}{}.", first.unwrap_or_default(), letters.as_str())
}

fn paragraph(by: &mut Chance) -> String {
    many(by, (3, 6), " ", sentence)
}

fn many(
    by: &mut Chance,
    (least, most): (i64, i64),
    between: &str,
    one: fn(&mut Chance) -> String,
) -> String {
    let all: Vec<_> = (0..by.between(least, most)).map(|_| one(by)).collect();
    all.join(between)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn made(name: &str) -> Vec<String> {
        let (mut by, now) = (Chance::new(), Moment::from_millis(1_798_509_007_042));
        (0..200).map(|_| one(name, &mut by, now).unwrap()).collect()
    }

    #[test]
    fn every_name_gives_something_that_can_go_anywhere() {
        let once: BTreeSet<_> = NAMES.iter().collect();
        assert_eq!(once.len(), NAMES.len());
        for name in NAMES {
            for text in made(name) {
                assert!(!text.is_empty(), "{name}");
                let is_wrong = |c: char| {
                    matches!(c, '"' | '\'' | '\\' | '<' | '>' | '&' | '{' | '}')
                        || (c.is_control() && c != '\n')
                };
                assert!(!text.contains(is_wrong), "{name}: {text}");
                let has_lines = ["randomLoremParagraphs", "randomLoremLines"].contains(&name);
                assert!(has_lines || !text.contains('\n'), "{name}: {text}");
            }
        }
    }

    #[test]
    fn nobody_gets_an_invented_email_nor_visit() {
        let ends = |host: &str| {
            let is_of = |domain: &&str| host == *domain || host.ends_with(&format!(".{domain}"));
            DOMAINS.iter().any(is_of)
        };
        assert_eq!(DOMAINS, ["example.com", "example.net", "example.org"]);
        for name in NAMES {
            for text in made(name) {
                if let Some((_, host)) = text.rsplit_once('@') {
                    assert!(ends(host), "{name}: {text}");
                }
                if let Some((_, rest)) = text.split_once("://") {
                    assert!(ends(rest.split('/').next().unwrap()), "{name}: {text}");
                }
            }
        }
        assert!(made("randomDomainName").iter().all(|host| ends(host)));
        assert!(made("randomEmail").iter().all(|email| email.contains('@')));
        // A `1` is of the only country where those are nobody's.
        for number in made("randomPhoneNumberExt") {
            assert!(number.starts_with("1-") && number.len() == 14, "{number}");
        }
        for number in made("randomPhoneNumber") {
            assert!(
                number.len() == 12 && number[3..].starts_with("-555-01"),
                "{number}"
            );
        }
    }

    #[test]
    fn what_has_a_form_has_it() {
        for text in made("randomBankAccountIban") {
            // Its start goes to its end, and what is left is always 1.
            assert_eq!(
                remainder(&format!("{}{}", &text[4..], &text[..4])),
                1,
                "{text}"
            );
        }
        assert_eq!(
            remainder("WEST12345698765432GB82"),
            1,
            "the example of its standard"
        );
        assert_eq!(decimal(-5, 4), "-0.0005");
        assert_eq!(decimal(100_000, 2), "1000.00");
        for text in made("randomIP") {
            assert!(text.parse::<std::net::Ipv4Addr>().is_ok(), "{text}");
        }
        for text in made("randomIPV6") {
            assert!(text.parse::<std::net::Ipv6Addr>().is_ok(), "{text}");
        }
        for text in made("randomLatitude") {
            assert!(text.parse::<f64>().unwrap().abs() <= 90.0, "{text}");
        }
        for text in made("randomUrl").iter().chain(&made("randomCatsImage")) {
            assert!(url::Url::parse(text).is_ok(), "{text}");
        }
    }
}
