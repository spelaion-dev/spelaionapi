//! What a certificate says that it is, to be read by a person. Nothing is decided by it: the system
//! verifies a server, and this one may be of anybody.

use std::net::IpAddr;

use super::tls_certificate::{SEQUENCE, VERSION, Value, next};

const OBJECT: u8 = 0x06;
const OCTET_STRING: u8 = 0x04;
/// In two digits: until 2049.
const UTC_TIME: u8 = 0x17;
/// Letters of two bytes.
const BMP_STRING: u8 = 0x1E;
const EXTENSIONS: u8 = 0xA3;
/// `subjectAltName`, 2.5.29.17.
const OTHER_NAMES: [u8; 3] = [0x55, 0x1D, 0x11];

/// What a certificate says of itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SaysItIs {
    /// `O=Shop, CN=api.test`, in its order.
    pub subject: String,
    pub issuer: String,
    /// The names and addresses that it is for.
    pub names: Vec<String>,
    /// In seconds since 1970.
    pub from: i64,
    pub until: i64,
}

/// `None` when it cannot be read.
pub(crate) fn says(certificate: &[u8]) -> Option<SaysItIs> {
    let mut outside = certificate;
    let mut signed = next(&mut outside)?.of(SEQUENCE)?;
    let mut inside = next(&mut signed)?.of(SEQUENCE)?;
    if inside.first() == Some(&VERSION) {
        next(&mut inside)?;
    }
    // Its number, and how it is signed.
    next(&mut inside)?;
    next(&mut inside)?;
    let issuer = name(next(&mut inside)?.of(SEQUENCE)?)?;
    let mut dates = next(&mut inside)?.of(SEQUENCE)?;
    let (from, until) = (time(&next(&mut dates)?)?, time(&next(&mut dates)?)?);
    let subject = name(next(&mut inside)?.of(SEQUENCE)?)?;
    let mut names = Vec::new();
    while let Some(more) = next(&mut inside) {
        if let Some(extensions) = more.of(EXTENSIONS) {
            names = other_names(extensions).unwrap_or_default();
        }
    }
    Some(SaysItIs {
        subject,
        issuer,
        names,
        from,
        until,
    })
}

/// `C=ES, O=Shop, CN=api.test`.
fn name(mut parts: &[u8]) -> Option<String> {
    let mut all = Vec::new();
    while !parts.is_empty() {
        let mut together = next(&mut parts)?.inside;
        while !together.is_empty() {
            let mut one = next(&mut together)?.of(SEQUENCE)?;
            let of = next(&mut one)?.of(OBJECT)?;
            let value = text(&next(&mut one)?);
            all.push(format!("{}={value}", called(of)));
        }
    }
    Some(all.join(", "))
}

/// How everybody calls a part of a name. One that has no short name, by its number.
fn called(object: &[u8]) -> String {
    let short = match object {
        [0x55, 0x04, 0x03] => "CN",
        [0x55, 0x04, 0x05] => "serialNumber",
        [0x55, 0x04, 0x06] => "C",
        [0x55, 0x04, 0x07] => "L",
        [0x55, 0x04, 0x08] => "ST",
        [0x55, 0x04, 0x0A] => "O",
        [0x55, 0x04, 0x0B] => "OU",
        [0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x09, 0x01] => "emailAddress",
        _ => return number(object),
    };
    short.to_owned()
}

/// `2.5.4.97`.
fn number(object: &[u8]) -> String {
    let mut numbers: Vec<u64> = Vec::new();
    let mut now = 0_u64;
    for byte in object {
        now = now.wrapping_mul(128) + u64::from(byte & 0x7F);
        if byte & 0x80 == 0 {
            if numbers.is_empty() {
                let first = (now / 40).min(2);
                numbers.push(first);
                now -= first * 40;
            }
            numbers.push(now);
            now = 0;
        }
    }
    let numbers: Vec<String> = numbers.iter().map(u64::to_string).collect();
    numbers.join(".")
}

/// Whoever made it chose its letters: none ends a line, nor says how the rest is drawn.
fn text(value: &Value<'_>) -> String {
    let read = if value.tag == BMP_STRING {
        let letters: Vec<u16> = value
            .inside
            .as_chunks()
            .0
            .iter()
            .map(|two| u16::from_be_bytes(*two))
            .collect();
        String::from_utf16_lossy(&letters)
    } else {
        String::from_utf8_lossy(value.inside).into_owned()
    };
    let is_drawn = |c: char| {
        !c.is_control()
            && !matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
    };
    read.chars()
        .map(|c| {
            if is_drawn(c) {
                c
            } else {
                char::REPLACEMENT_CHARACTER
            }
        })
        .collect()
}

fn other_names(extensions: &[u8]) -> Option<Vec<String>> {
    let mut extensions = extensions;
    let mut all = next(&mut extensions)?.of(SEQUENCE)?;
    while !all.is_empty() {
        let mut one = next(&mut all)?.of(SEQUENCE)?;
        if next(&mut one)?.of(OBJECT)? != OTHER_NAMES {
            continue;
        }
        // Whether it has to be understood can go before what it says.
        while let Some(value) = next(&mut one) {
            let Some(mut says) = value.of(OCTET_STRING) else {
                continue;
            };
            let mut names = Vec::new();
            let mut written = next(&mut says)?.of(SEQUENCE)?;
            while !written.is_empty() {
                let name = next(&mut written)?;
                match name.tag {
                    // An email, a name and a URI.
                    0x81 | 0x82 | 0x86 => names.push(text(&name)),
                    0x87 => names.push(address(name.inside)?.to_string()),
                    _ => {}
                }
            }
            return Some(names);
        }
    }
    None
}

fn address(bytes: &[u8]) -> Option<IpAddr> {
    if let Ok(four) = <[u8; 4]>::try_from(bytes) {
        return Some(four.into());
    }
    <[u8; 16]>::try_from(bytes).ok().map(IpAddr::from)
}

/// `260131235959Z`, or with its year whole, in seconds since 1970.
fn time(value: &Value<'_>) -> Option<i64> {
    let text = std::str::from_utf8(value.inside).ok()?;
    let (year, rest) = text.split_at_checked(if value.tag == UTC_TIME { 2 } else { 4 })?;
    let mut year: i64 = year.parse().ok()?;
    if value.tag == UTC_TIME {
        year += if year < 50 { 2000 } else { 1900 };
    }
    let two = |at: usize| -> Option<i64> { rest.get(at..at + 2)?.parse().ok() };
    let (month, day) = (two(0)?, two(2)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (hour, minute, second) = (two(4)?, two(6)?, two(8)?);
    // The days of a year that starts in March, so that the odd one is its last.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let of_year = (153 * month + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

#[cfg(test)]
mod tests {
    use rcgen::{CertificateParams, DnType, DnValue, KeyPair};

    use super::*;

    fn made(change: impl FnOnce(&mut CertificateParams)) -> Vec<u8> {
        let names = ["api.test", "*.api.test", "10.0.0.7", "::1"];
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        let mut params = CertificateParams::new(names).unwrap();
        params.distinguished_name = rcgen::DistinguishedName::new();
        change(&mut params);
        let key = KeyPair::generate().unwrap();
        params.self_signed(&key).unwrap().der().to_vec()
    }

    /// 2024-02-29 23:59:58, and 2051-01-01 00:00:01: the first is written in two digits.
    #[test]
    fn a_certificate_says_whose_it_is_and_until_when() {
        let at = |seconds| time::OffsetDateTime::from_unix_timestamp(seconds).unwrap();
        let whole = made(|params| {
            let name = &mut params.distinguished_name;
            name.push(DnType::CountryName, "ES");
            name.push(DnType::OrganizationName, "Tienda, S. L. ñ");
            name.push(DnType::CustomDnType(vec![2, 5, 4, 97]), "VATES-1");
            name.push(
                DnType::CommonName,
                DnValue::BmpString("api.test".try_into().unwrap()),
            );
            params.not_before = at(1_709_251_198);
            params.not_after = at(2_556_144_001);
        });
        let read = says(&whole).unwrap();
        assert_eq!(
            read.subject,
            "C=ES, O=Tienda, S. L. ñ, 2.5.4.97=VATES-1, CN=api.test"
        );
        assert_eq!(read.issuer, read.subject);
        assert_eq!(read.names, ["api.test", "*.api.test", "10.0.0.7", "::1"]);
        assert_eq!(read.from, 1_709_251_198);
        assert_eq!(read.until, 2_556_144_001);
    }

    #[test]
    fn a_name_cannot_end_a_line_nor_turn_the_ones_around_it() {
        let whole = made(|params| {
            let name = &mut params.distinguished_name;
            name.push(DnType::CommonName, "a\r\n> GET /\u{202E}b");
        });
        assert_eq!(
            says(&whole).unwrap().subject,
            "CN=a\u{FFFD}\u{FFFD}> GET /\u{FFFD}b"
        );
    }

    #[test]
    fn one_that_is_cut_or_changed_is_not_read_and_does_not_panic() {
        let whole = made(|_| {});
        assert!(says(&whole).is_some());
        for end in 0..whole.len() {
            let _ = says(&whole[..end]);
        }
        for at in 0..whole.len() {
            for byte in [0, 0x7F, 0x80, 0x84, 0xFF] {
                let mut changed = whole.clone();
                changed[at] = byte;
                let _ = says(&changed);
            }
        }
    }
}
