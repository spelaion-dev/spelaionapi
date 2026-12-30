# ADR-008: Values made up when a request is sent

- **Status:** Accepted (2026-12-30, by @frglez)
- **Date:** 2026-12-29
- **Work item:** API-91
- **Changes:** ADR-002, "Variables", in what a `{{` can start. The rest of ADR-002 holds

## Context
Many requests need a value that is new each time: an id that was never used, the date of today or of
in two days, a customer who does not exist. ADR-002 has no way to say so: `{{` starts a variable,
whose name has no `$`, and anything else stops the send. An imported Postman collection has them as
`{{$guid}}`, and today each one arrives as a variable with no value.

## Decision

### How they are written
**`{{$name}}`**, with a `$`, is made up by the app. With more, still with no spaces:

| | Is |
|---|---|
| `{{$guid}}` | A random UUID |
| `{{$timestamp}}`, `{{$isoTimestamp}}`, `{{$date}}` | The moment of the send: `1798509007`, `2026-12-29T01:50:07.000Z`, `2026-12-29` |
| `{{$isoTimestamp:+2d}}` | The same, moved: `+` or `-`, a number, and `s`, `m`, `h`, `d` or `w`. Of the three |
| `{{$randomInt}}`, `{{$randomInt:1:6}}` | From 0 to 1000, or between those two, both included |
| `{{$randomString:12}}` | So many letters and digits |
| `{{$randomFirstName}}`, `{{$randomCity}}`… | Somebody or something invented |
| `{{$guid.order}}` | One with a label, which is the same in the whole send |

- **The names are Postman's,** with what they mean there, so that an imported collection keeps them.
  `$date`, `$randomString`, the labels and what goes after `:` are ours. API-91 lists the names that
  are not done.
- **Written twice, they are two values.** With the same name and label, they are the same one: an id
  that goes in a header and in the body is `{{$guid.order}}` in both.
- **The time is read once for each send,** and is always UTC.
- **An invented address goes to nobody:** all emails and web pages are of `example.com`,
  `example.net` and `example.org`, which are reserved for this. It is the one thing where an
  imported collection gets something else than in Postman.
- One that does not exist, or whose options are wrong, stops the send and is named.

### Where
In the values of a request and of a folder where a variable goes, but not:

- in the server of an address: where a request goes is never left to chance;
- in the name of a file;
- as the only variable of a `token`, a `password` or a `value` of `[auth]`, which still need one of
  an environment;
- in an environment, nor in any other `[variables]`: what a variable is worth is not read again.

### When
Once, after the person sends and before a guarded environment asks, so that what is asked about is
what goes. **The history keeps the value that was sent,** and not `{{$guid}}`: a request opened from
it says the same again. A run (ADR-010) makes up new ones for each request.

### A complete example
```toml
# .spelaion/apis/shop/orders/create-new.toml
schema_version = 1
name = "Create an order for a new customer"
method = "POST"
url = "/orders"
headers = [
  { name = "Idempotency-Key", value = "{{$guid.order}}" },
]

[body]
type = "json"
text = '''
{
  "id": "{{$guid.order}}",
  "customer": { "name": "{{$randomFullName}}", "email": "{{$randomEmail}}" },
  "units": {{$randomInt:1:5}},
  "deliver_on": "{{$date:+2d}}"
}
'''
```

## An earlier version
It loads this file and shows it, but does not send it: `{{$` starts nothing for it, and it says so.
In the `url`, the file does not load. It never sends the text `{{$guid}}`.

## In a review
What is read, and what is trusted, is what is written: `{{$guid.order}}`. That each send has another
value is not a change.

## What someone would try
- **To learn something of the computer:** none says anything of it but the time, in UTC. There is
  none with the user, the system or a file, and there will not be: it would be a way around ADR-002,
  where a request cannot read the person's system.
- **To hide a change of method,** with `X-HTTP-Method-Override: {{$…}}`: a guarded environment looks
  at what is sent, with everything already replaced.
- **To have invented emails reach real people:** they are of reserved domains.

## Alternatives
- **With no `$`, as reserved names of variables.** A team's own `guid` would change meaning.
- **Always the same value in a send, for the same name.** Then two different customers in one body
  need a trick. Postman makes up one each time it is written, so an imported request would send
  something else.
- **Only in an environment's variables.** Then every environment repeats them, and what a variable
  is worth would be read again, which ADR-002 forbids so that nothing leads to another thing.
- **Functions, as `{{uuid()}}`.** What takes other values, such as a signature, needs them, and is
  API-92's to decide. Nothing here closes that way: `$` and `:` are not a call.

## Tested
- The example against today's JSON Schemas: accepted, as this ADR says. That it stops when it is
  sent was read in the code (`collections/template.rs`), and not run.
- That Postman makes up another value each time, and that it has some 117 names, was read in its
  public code (`postman-collection`, `lib/superstring`) on 2026-12-29.
- **Not tested:** that each of those names can mean the same here.

## Revisit if
- API-92 gives functions to a value: these would be some of them, written as they are.
