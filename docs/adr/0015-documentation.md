# ADR-015: Documentation is the `description`, in Markdown

- **Status:** Accepted (2026-12-30, by @petilolz)
- **Date:** 2026-12-29
- **Work item:** API-124
- **Builds on:** ADR-002, which has `description` in a request, a folder and an environment. No
  field is new

## Context
A team wants to write what a request is for, what each parameter means and what to look out for,
beside the request and with tables, code and pictures. The files already have a `description`, which
the app does not show, and an import from Postman already fills it. It has to be decided whether a
long text goes there or in a file beside.

## Decision
- **The documentation of a request, a folder or an environment is its `description`, and it is
  Markdown:** CommonMark, with tables. A collection's is the one of its `_folder.toml`. The
  `description` of a row is still one line of plain text.
- **A text of several lines is written between `'''`,** so that each line is a line of the file and
  of a diff. The app writes it so, and wraps nothing that the person did not.
- `{{name}}` is not replaced in it (ADR-002): it is shown as it is written.
- **It is not part of what is trusted,** as today: it changes nothing of what is sent. So what it
  shows is limited instead:

| | |
|---|---|
| HTML | Shown as text, never as HTML |
| A link | `http` and `https` alone. It shows its whole address, and opens in the browser |
| A picture of the repository | Shown if it is a PNG, JPEG, GIF or WebP inside the collection, and not through a link: the rule of a body file |
| A picture from an address | Not asked for. In its place, its address and a button that shows it that time |
| Anything that runs | Nothing does |

### A complete example
```toml
# .spelaion/apis/shop/orders/create.toml
schema_version = 1
name = "Create an order"
description = '''
Creates an order and **charges it**. Send the same `Idempotency-Key` to try again without charging twice.

| Status | Means |
|---|---|
| 201 | Created |
| 409 | That key was used with another order |

![How an order moves](../pictures/order-states.png)
'''
method = "POST"
url = "/orders"
```

## An earlier version
**It reads the file and sends the request as before:** the field is the one that it knows. It does
not show the text, as today.

## In a review
Line by line, as any text. The app's own review does not show it, since it decides nothing.

## What someone would try
- **To know who opens a collection, and from where,** with a picture on their server: it is not
  asked for.
- **To deceive with a text:** "paste your token here", or a link that says one thing and goes to
  another. The address is shown before it opens, and the text is inside the app's frame for
  documentation, never as a message of the app. A text can still lie, as any in the repository can.
- **To run something,** with HTML, a `javascript:` link or an SVG: none is taken.
- **To show a file of the person's** as a picture: only of the collection.

## Alternatives
- **An `.md` beside each request.** Editors and GitHub draw it, and it is the better place for a
  text of ten pages. But it is two files that have to move together, one more name to reserve, and a
  second place besides `description`. A long guide can be the folder's, or an `.md` of the
  repository with a link to it.
- **A new field, `docs`,** and `description` for one line. Every imported collection has its text in
  `description`, and an earlier version would refuse the file.
- **Text with format, as an editor keeps it.** It cannot be read in a review.

## Tested
- The example against today's JSON Schema: accepted. That `description` is not compared was read in
  the code (`trust/snapshots.rs`).
- **Not tested:** the library that reads the Markdown, and its licenses.

## Consequences
- A `description` that somebody wrote as plain text may show an `*` or a line break in another way.

## Revisit if
- Texts of several pages are common, and get in the way of reading the request in its file.
