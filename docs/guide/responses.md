# Responses

Its status, its time and its size are over it. **Body**, **Headers** and **Timings** are its parts.
**Save the body to a file** saves it as it came.

`Ctrl+Alt+L` puts it beside the request, or below it. `Ctrl+Alt+M` shows only the response, and
`Ctrl+Alt+R` only the request; again, both.

## How the body is shown
| | |
|---|---|
| **Formatted** | JSON or XML, laid out |
| **Raw** | As it came |
| **Table** | A list of objects, or a CSV |
| **Bytes** | Each byte |
| **Image**, **PDF**, **Sound**, **Video** | When it is one |
| **Events**, **Text** | A stream, while it comes. In **Text**, what a language model writes is joined |

A page in HTML is opened with **Open the page**, in a window of its own that asks for nothing else.

## Taking a part of it
**Search the response** finds a text. The field with **Path, such as $.items[*].id** shows only what a path
finds: a JSONPath in a JSON, and an XPath in an XML.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/response-path-dark.png">
  <img alt="The customers of the orders that are not paid, taken from a response with a path" src="images/response-path-light.png">
</picture>

The path is of the response, and not of the request: the next response is shown with it too, and nothing
that is sent changes.

## As a table
Click the name of a column to put the rows in its order. **Filter the rows** leaves the ones that have a text, and
**Copy as CSV** or **Save as CSV…** take what is left. If the list is inside something else, write its path.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/response-table-dark.png">
  <img alt="A list of orders as a table" src="images/response-table-light.png">
</picture>

## How long it took
**Timings** has how long each part took, whether the connection was open already, and **Went by**: directly,
by which proxy or by which network profile. With redirects, each one is there.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/response-timings-dark.png">
  <img alt="How long each part of a send took, and the way that it went" src="images/response-timings-light.png">
</picture>

## The ones before
`Ctrl+Alt+PageUp` and `Ctrl+Alt+PageDown` go through what this request got before. They come from
[the history](history.md): nothing is sent again.
