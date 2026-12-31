//! A text with many cURL commands, as a collection. A command is never run.

use serde_json::{Value, json};

use super::{MOST, item_of, title_of};
use crate::curl::{InAText, LeftOut as NotInIt, Pasted, Whose, Why, commands_in};
use crate::postman::{Import, LeftOut, NotPostman, What, for_people, put_together};

/// What the commands of `text` ask for, in a collection called `name`. `None` when it has fewer
/// than `least` of cURL's.
pub(super) fn read(
    name: &str,
    text: &str,
    whose: Whose,
    least: usize,
) -> Result<Option<Import>, NotPostman> {
    let (found, has_more) = commands_in(text, whose, MOST);
    let is_curl = |one: &&InAText| match one {
        InAText::Command(_) | InAText::NoAddress => true,
        InAText::NotUnderstood { is_curl, .. } => *is_curl,
        InAText::Other(_) => false,
    };
    if found.iter().filter(is_curl).count() < least {
        return Ok(None);
    }
    if has_more {
        return Err(NotPostman::TooManyRequests);
    }
    let mut items: Vec<Value> = Vec::new();
    let mut left_out = Vec::new();
    for one in found {
        let place = vec![for_people(name)];
        match one {
            InAText::Command(pasted) => {
                let title = title_of(&pasted.address);
                left_out.extend(not_in_it(name, &title, &pasted));
                items.push(item_of(&title, &pasted));
            }
            InAText::NoAddress => left_out.push(LeftOut {
                place,
                what: What::OtherCommand("curl".to_owned()),
            }),
            InAText::NotUnderstood { line, .. } => left_out.push(LeftOut {
                place,
                what: What::NotUnderstood(Some(line)),
            }),
            InAText::Other(program) => left_out.push(LeftOut {
                place,
                what: What::OtherCommand(for_people(&program)),
            }),
        }
    }
    let collection = json!({ "info": { "name": name }, "item": items });
    let mut import = put_together(&[collection], &[])?;
    import.left_out.extend(left_out);
    Ok(Some(import))
}

/// What the command asked for and its request does not have.
pub(crate) fn not_in_it(collection: &str, title: &str, pasted: &Pasted) -> Vec<LeftOut> {
    let one = |NotInIt { what, why }: &NotInIt| LeftOut {
        place: vec![for_people(collection), for_people(title)],
        what: match why {
            Why::Unsafe => What::VerificationOff,
            Why::NotRun => What::NotRun(for_people(what)),
            // An address can have a secret in it.
            Why::Another if what.starts_with("--") => What::Setting(what.clone()),
            Why::Another => What::OtherAddress,
            Why::Unknown | Why::NotHere | Why::Terminal | Why::LineEnds => {
                What::Setting(for_people(what))
            }
        },
    };
    pasted.left_out.iter().map(one).collect()
}
