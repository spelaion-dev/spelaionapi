# Desktop UI guidelines

How SpelaionAPI's desktop app looks and behaves. Read this before any interface change. It is
SpelaionDB's and SpelaionSSH's language, so the three products look and read the same: what is
here was taken from SpelaionSSH's `docs/ui-guidelines.md` (`a854f14`) and only covers what this
app has. A component the family already has is brought from there, not drawn again. Accepted ADRs
and `AGENTS.md` take precedence.

The values live in `apps/desktop/src/styles.css`, in its `:root` and `:root[data-theme="dark"]`
blocks; this document names their roles.

## Direction
A workbench, not a dashboard: people spend hours in it reading requests and responses.

- **Calm.** Neutral surfaces and one accent. Color only carries meaning: selection, focus, the
  primary action, status, and the syntax of a body. No cards, gradients or tinted panels.
- **Clear.** Hierarchy comes from size, weight and space, in that order. Each surface has one
  obvious primary action. State is written as text, never shown by color alone.
- **Compact.** Everything fits at 1280×800. Density comes from consistent heights and spacing,
  never from text under 11px.
- **Quiet until needed.** Secondary actions appear on hover, focus or selection, and are always
  reachable from the keyboard. Say things once.
- **Honest.** Nothing is shown for what does not exist yet: no disabled buttons, "coming soon"
  or sample data.

Which environment a request goes to, and whether it is guarded, is clear at a glance: it stands
beside Send in every tab.

## Tokens
Use tokens, never literals. Outside the two token blocks, neither `styles.css` nor a component
has a color, a length, a radius, a shadow, a z-index or a duration, nor `!important` except in
the `[hidden]` rule. A missing value becomes a token named by its role, for both themes, in the
same change. Percentages, `fr`, the viewport's units, `0` and `auto` are layout and need none.

- **Spacing.** A 4px grid, `--space-2xs` (2px) to `--space-3xl` (32px): 4–8px inside a group,
  12–16px between groups, 24px between the sections of a dialog.
- **Type.** `--font-ui` is the system's font and `--font-code` the monospace stack: no web fonts.
  Each size has its line height: `--text-xs` 11px (section labels, badges), `--text-sm` 12px
  (labels, hints), `--text-md` 13px (the default), `--text-lg` 15px (titles), `--text-2xl` 24px
  (the welcome screen's title only). Two weights, 400 and 600. Sentence case everywhere;
  uppercase only for `--text-xs` section labels. Monospace for bodies, headers, URLs, methods and
  keys.
- **Color.** `--fg` and `--muted` reach 4.5:1 on every surface they appear on; `--faint` is for
  disabled text, never for information: what a field says while it is empty is `--muted`. `--line`
  divides; `--line-strong` borders a button, which its text tells apart, and `--line-field` a field,
  at 3:1. `--accent` fills only the primary button; `--accent-soft` marks what is
  selected, with `--fg` text. Status colors stand beside a text or an icon.
- **A status code** is colored by its class, beside its own number: `--success-fg` for 2xx,
  `--warning-fg` for 4xx, `--danger-fg` for 5xx and for no response, and `--fg` for the rest. A
  method is plain monospace text: color is kept for the status code and the environment's type.
- **The editor's colors.** `--code-name`, `--code-string` and `--code-literal` color a body's
  JSON or XML on `--editor-bg`, at 4.5:1 there and on a selection. `--code-variable` colors a
  `{{name}}`, in the editor and in every field that takes one, and a `{{$name}}`; without a value it is `--danger-fg`
  with a wavy line under it, and who hears the page is told.
- **Shape.** `--radius-sm` for badges, `--radius-md` for controls and list items,
  `--radius-panel` for the workspace's panels, `--radius-lg` for menus and dialogs. Only a menu,
  a dialog and a chosen segment cast a shadow.
- **Heights.** `--control-sm` 24px (icon buttons), `--control-md` 28px (buttons, fields),
  `--control-lg` 32px (the welcome screen), `--row-h` 26px (rows), `--bar-h` 36px (bars).

### Icons
One outline set, Lucide, always through `Icon` (`components/Icons.tsx`) by a name that says what
it means here, never imported in a component. No text characters as icons (`+`, `×`, `⋯`). An
icon without visible text has an accessible name and a tooltip with its name and shortcut.

### Motion
`--duration-fast` for hover and press, `--duration-overlay` for an overlay that appears. Never
animate layout, or anything while the person types. Under `prefers-reduced-motion` nothing has a
transition: every duration token is `0s` there, and a new one goes in that block too.

## The shell
- **Title bar.** The window draws its own: the search in the middle, which opens the command
  palette, and the window's buttons at the right. On macOS the system's traffic lights stay.
- **Activity bar.** One button per view of the side panel, and Settings at the bottom. The view
  shown is marked with the soft fill; its button hides the side panel. One tab stop: the arrows
  move inside it.
- **Side panel.** A header with the view's name and its actions, the last one "Hide side panel".
- **Tab strip.** One tab per open request, with a dot when its file does not have what is written
  in it. The one in front is always in sight. The pinned ones go first, with a pin in the place of
  the close button, and closing the others leaves them.
  - *Closing* asks first when no file has what is written, and names what may be secret. The last tab
    closed can be opened again, where it was, until the app closes; what may be secret does not come
    back.
  - *The app starting again* brings back the tabs, so closing the window asks only about what is not
    kept: what may be secret. A tab that comes back without something says what.
  - *Saving on its own* is a setting, off at first. It never asks: a file that changed outside and
    what may be secret wait for the person, and the tab says so.
- **Workspace.** The tab in front, a raised panel 6px from the strip and the window's edges.
  With no tab, the welcome screen stands on the window's surface.
  - *The request and its response* (`AnswerSplit`) go one below the other or side by side, as the
    person chose. In a narrow tab the response always goes below. The address is over both.
  - *The line between them* is dragged or moved with the arrows, and a double click puts it back. How
    much the response has is kept for each of the two places.
  - *One of them alone* has the whole tab until the command is given again; sending shows the
    response. The request goes first in every arrangement, so the keys keep their order.
  - In a narrow part a bar goes on in another line, and a low one scrolls: nothing is out of reach at
    the smallest window with the largest interface.

## Components
- **Buttons.** *Primary* (one per dialog or region), *secondary* (the default), *ghost* (icon
  buttons) and *danger* (only what confirms a loss). A label is a verb that names the result
  ("Close without saving"), never "OK" or "Yes".
- **Forms.** The label above its field, the help under it, and an error under the field in red,
  saying what is wrong and what is accepted, keeping what was typed.
- **Segmented controls** (`Segmented`) for two or three short exclusive options; a longer list is
  a select.
- **Selection** is a soft fill, never an accent edge.
- **Settings** is a floating dialog. A change applies and is saved as it is made: there is no
  Save button. Only what changed is saved, over the file as it is then: the person may have it open
  in an editor. What the core refuses is said at its field.
- **A newer version of the app** is said in a line over the workspace (`UpdateNotice`), which "Later"
  takes away until the app starts again, and in Settings. Installing it (`UpdateDialog`) says first what
  the person would lose, and starts only with their yes. A check that fails is said in Settings only.

### The tree of requests
The side panel's first view (`RequestTree`): collections, their folders and their requests, each
request after its method.

- **It is one tab stop.** The arrows move, open and close; Enter opens the request and goes to it; F2
  renames, Delete deletes and Shift+F10 opens the menu. A click opens and leaves the focus in the
  tree. All of it is in the palette too, on what is selected.
- **The filter** looks for every word in the name, the method, the address and the folders above,
  shows what it finds inside its folders, and says how many there are. It takes less than a frame
  with 2,000 requests: only the rows in sight are in the page.
- **Several are chosen** with Shift and a click or an arrow, or one by one with Ctrl (or Cmd) and a
  click, and are moved, put in order, duplicated or deleted together; Escape leaves one. Over the tree
  it says how many they are. What is in a chosen folder goes with it and counts once. Shift
  takes a folder only when nothing of it is left out, and none with a filter, that may hide a part
  of it. Deleting them asks once, with how many requests go in all. They are done one after another: when one cannot be, the rest stay chosen, and it says
  which were done. A request that is deleted when its examples cannot be is done, and that is said
  too. What takes more than half a second says how far it is, in the same place. What is asked for
  meanwhile is not done, and it says so. What is in a folder that is closed is no longer chosen. A
  team's whole folder is not one of them.
- **What does not load** stays in its place and says so. What is wrong with a file is said over the
  tree.
- **Moving** is a dialog with the folders where it can go; dragging is a shortcut to it.
- **The order** is the team's (ADR-010). What is dragged to the edge of a row goes beside it, with a
  line where; Alt and the up and down arrows move what is selected one place, and so do its menu and
  the palette. Going back to alphabetical asks first: what was chosen is not kept.

### A team's folder
It is a row of the tree with its repository's name and its own icon, and its collections inside.

- **Opening one** (`OpenFolderDialog`) takes the repository's folder, written or chosen in the
  system's own dialog, and shows its review. A header button, the tree's menu and the palette do it.
- **Its menu** makes a collection or an environment in it, shows its review, stops trusting it and
  closes it. It is not renamed, moved nor deleted, and nothing is dragged into it or out of it.
- **The review** (`ReviewDialog`) shows every item and field that is not as it was trusted, with
  nothing folded: what is new with what it says, what changed with what it said before beside it. A
  yes is to all that is shown, so it never says "and 12 more". What is not drawn in a text is
  written by its number, and where a secret is hidden it says that two that look the same can
  differ. The focus starts on "Not now".
- **A send that is refused** opens the review of what it uses, and goes on saying why under the
  address, with a button that opens it again. A yes sends nothing: Send is pressed again.
- **Its environments** are in the picker after the person's, each with the name of its repository.

### The request
The upper half of its tab (`RequestTab`): the method, the address and Send, then its parts one at
a time.

- **The address and its parameters** are one text seen twice, and what is sent is what the address
  says. A row writes only its own part of it, with only what has to be encoded, so the address can
  still be read. A row that is turned off leaves the address and stays in the table.
- **The path's values** are a table of their own, with a row for each `{name}` of the address.
- **Rows** (`RowsTable`). The last one is always blank and becomes a row when something is written
  in it. There is no "Add" button.
  - *Moving one*: its grip, at the start, is dragged, or takes it up and down with the arrows. It is
    seen with the pointer on the row or the focus in it.
  - *Its description* is the file's, for people: it is never sent.
  - *Several files* chosen for one part are a row each, with the same name.
- **A table as text** (`RowsText`), in the body's own editor: `name: value` on each line, `//` before
  a row that is turned off, `#` before a description and `|` before each line of a value that has
  more than one. The text and the table are the same rows, and going from one to the other loses
  nothing (`rowsText.ts`). A line is never refused. In the table, a value of more than one line is
  only read.
- **The body** says its type, which gives the `Content-Type` unless a header does. Changing the type
  keeps what was written for the others, and so does "None".
- **A file of the body** (`FileField`) is written or chosen in the system's own dialog, which the app
  opens. It is named from the request's folder when it is in the collection, and by its whole path
  when it is not. One that is missing is named before anything is sent.
- **A cURL command** pasted in the address, or in its dialog, becomes a request. What it has that the
  request has not is said over it (`PastedNotice`), one line for each. A copy hides what may be
  secret and says what it hid: showing it is asked for each time. A copy as code is the same dialog
  with the language, and also says what that language cannot send.
- **An import** (`PostmanDialog`, one for all) says what the files have, where their secrets go and what
  does not arrive, by kind and with its place, before anything is written. It only makes new
  collections and environments. The same dialog brings an OpenAPI, with what can be chosen of it
  there: folders by tag or by path, and the name of each request. The other files that it names are
  shown, and read only when the person says so.
- **Saving** (Ctrl+S) writes only what changed. The first time it asks for a name and a folder, and
  says that a password written in the tab is saved too: it names the headers and parameters whose
  credential would be in the file as text.
- **A file that changed outside** is shown at once by a tab with nothing of its own. One with
  changes says so over the request, and asks before it writes over the file.
- **What the page cannot edit** in a file, such as its options, is kept.
- **Who sends it** (`AuthSection`) is one of its parts, whose name says the type. Changing the type keeps
  what was written for the others. One that says nothing shows what its folder says, and which file
  does. A secret that is typed is not seen, and a variable is.
- **The environment** (`EnvironmentPicker`) stands between the address and Send: its name, and its
  type as a badge with its text, its color and a shield if it asks before a send. It is the same one
  for every tab. One that is gone or does not load stays there and says so, and nothing is sent.
- **The variables** that the request uses are one of its parts (`UsedVariables`), each with its value
  there or why it has none. A secret says where it is read, never its value.
- **What would be sent** (`RequestPreview`) is another: the address, every header with who gives it,
  and the body, with the variables replaced. A secret is there by the name of its variable. Under the
  headers of the request are the others that go with them. Seeing it sends nothing.
- **What is being written is completed** (`VariableField`, and `editorVariables` in the body): `{{`
  offers the environment's variables, and a header its name and what it usually says. The keys are
  the same everywhere: the arrows, Enter or Tab to take one, Escape to close the list and
  Ctrl+Space to ask for it. At most 50 are shown, with how many there are.
- **A body is laid out** by a command (Shift+Alt+F), and only the space between things changes. Where
  its JSON is wrong is marked half a second after the last letter, and said under the editor with its
  line; the command says it at once and goes there. A variable is never what is wrong. Nothing keeps
  the request from being sent: a wrong body may be what is being tried.
- **A variable is seen in its place**: the pointer on it, or Ctrl+. with the cursor in it, shows its
  value and its environment, with a way to change it. A secret is only named, and is changed in the
  environment's dialog. In a team's environment the card says that its file is what changes.
- **What is selected becomes a variable** from the field's menu or by a command
  (`MakeVariableDialog`). In a field that hides what is typed, the keychain is offered first.
- **An environment is edited** in a dialog (`EnvironmentDialog`), saved whole with Save. A secret that
  is kept is never shown: writing another replaces it. Its variables are searched, and sorted by
  the name of a column, only to be seen: the file keeps its order. A row that is being written
  neither moves nor hides, and one with no name is always there.
- **An environment is copied** (`DuplicateEnvironmentDialog`) beside the one it comes from. When that
  one has secrets, a box that starts empty asks whether they go too, and names them; without them,
  the copy opens saying which ones are missing. Of one that is written in the file it says that the
  copy's would have it in clear, in the repository when it is a team's.
- **Environments are compared** (`EnvironmentColumns`): a column for each one, a row for each variable.
  A secret says that it is kept or missing, never its value, and what one lacks is said with a text,
  not only a color.
- **What a send asks** (`SendAskDialog`) comes from the core: the secrets that only the person has, and
  whether to send at all in a guarded environment. That one says the method, the server and why it
  asks; its button says the method, and the focus starts on "Do not send". Escape sends nothing.
- **Sending** is asked for once: a key that is held down does not ask again. What is wrong is said
  under the address, and nothing is sent.

### The history
The side panel's second view (`HistoryPanel`): what was sent, by days, the last one first, each with
its method, its address, how it ended, how long it took, at what time and in which environment.

- **Opening one** shows its request and its response in a new tab, and sends nothing: only Send does.
  Over the response, a line says when it was sent and how much was kept; over the request, what may
  be secret and has to be written again.
- **Looking for something**: one field, over the list. Every word that is typed has to be in the
  address, the method, the status or the environment, in any order. The core looks for it
  (`history/store.rs`), and only in what the list shows, so a secret, which is not there, is not
  found either.
- **What one saved request sent** is asked for from its tab: its menu, the palette, or the button
  beside its response. The panel says whose they are over the list, with a cross to show them all.
- **From one response to the one before**, in the tab of a saved request: two arrows in the bar of the
  response, Ctrl+Alt+Page Up and Page Down. Nothing is sent. The response that the tab got stays
  whole at the end of the way, also when the history kept only its start.
- **How long it is kept** is chosen in the settings. Choosing deletes nothing by itself: what is too
  old goes with the next send, or when the app opens.
- **From the keyboard**, the down arrow goes from the field to the list, the arrows go through it,
  Enter opens one and Delete deletes it. Escape empties the field. Deleting all of it asks first.
- **A send that could not be kept** says so over the tabs, and why.

### The agents
The side panel's third view (`AgentsPanel`): what AI agents asked for, by days, the last one first,
each with its request, how it ended, at what time and in which environment. It only reads.

- **Opening one** shows under it all that was written of it, with why it was refused or failed. All of
  it is what the agent said, so it is drawn as text.
- **It is read** when it opens, when its command is run, when the window comes back to the front and
  when its button is pressed: another program writes it. The older ones that were read stay.
- **Setting up an agent's program** (`AgentsPage`, in the settings) shows what is added and to which
  file before its button writes it. A file that does not load has no button: it says at which line.
  Neither has a program that is not there, nor one where the person turned ours off.

### The response
Under the request that got it, in the lower half of its tab (`AnswerPanel`).

- **State.** One line says where the send is, as the core has it: "Waiting for the response",
  "200 OK". What changes many times a second stands beside it and is not read aloud. Send waits
  for the end, and Cancel stands in the response's own bar, never where Send was: a double click
  must not cancel.
- **No response.** The state says in which part it failed. Under it, why, whether the server
  received the request, what the system said, and how long each part took.
- **Its parts**: the body, the headers and the timings. The one chosen stays from one answer to the
  next, and so does how the body is shown.
- **The body** (`BodyView`) is shown laid out when it is JSON or XML, drawn when it is a picture,
  and always as it came too. One that cannot be laid out says why and is shown as it came. Any
  body is seen as bytes too, sixteen in each row beside what they say.
- **A stream** (`EventsView`), of server-sent events or of a JSON on each line, is shown while it
  comes: how many events there are, when each one came, its name and its id, and its data. The text
  that a language model says in them, joined, and the body as it came are its other two views. Who
  is at the end of the list sees the next ones come; who has gone up stays there. Cancel ends it,
  and one that was cut or stopped keeps what had come and says so: it is never asked for again on
  its own. Nothing moves when it ends.
- **What a server draws** (`DrawnBody`): an SVG is text first, and is drawn only when the person
  chooses it; a PDF is drawn first, a page at a time. They are on paper, white in both themes,
  because they do not know which one the app has. An SVG is only ever the picture that the core
  makes of it.
- **A page of HTML** is its text, and "Open the page" draws it in a window of its own, with the
  system's title bar: one that takes for ever to be drawn holds that window, and never the app's.
  After ten seconds it is closed, and the response says why. Another page takes its place. It runs
  nothing, loads nothing and its links go nowhere. No page of a server is drawn inside the app's,
  and `frame-src` stays at `'none'`.
- **A sound and a video** are shown first, with the system's own controls, and never play by
  themselves. One that the system cannot play says so. Only what came with the answer is played:
  `media-src` lets nothing but `data:`, and a list of what to play is text.
- **Its rows.** Only the ones in sight are in the page, drawn by `BodyViewer` and never through
  React. A line too long for a row goes on in the next one, with no number. The arrows, Page Up,
  Page Down, Home and End scroll it; Ctrl+F goes to its search, Enter and Shift+Enter to the next
  and previous match, round the ends.
- **A path** (`PathFilter`), beside the search of a body in JSON or XML, shows only what it finds:
  JSONPath in one and XPath in the other. Enter looks for it, and it stays from one response to the
  next until it is cleared. A path that is not well written says at which character under the bar,
  over the whole response, and takes the cursor there. The last ones of each request are offered in
  a menu, the pinned ones first. One that takes long says so and can be stopped.
- **The way to a place.** A click on a row, or a match of the search, shows under the rows the way
  to it from the root, to be copied as a path. Alt with the up and down arrows goes row by row.
- **A table** (`TableView`) is how a CSV is shown first, and another way to see a JSON whose list
  is its own or is chosen by the path. One that has no list says so, and what to write. Only the
  cells in sight are in the page, drawn by `TableViewer` and never through React: the names stay at
  the top and the number that each row came with at the left, and a value that is longer than its
  column is cut, and is whole in its title and when it is copied. A click on a name sorts by it, up,
  down and as it came; a field in the place of the search leaves only the rows with a text. The
  arrows, Page Up, Page Down, Home and End go from cell to cell, Enter on a name sorts, and Ctrl+C
  copies the cell. Copying and saving as CSV take the rows that are left, in their order.
- **Saving** opens the system's own dialog, from the app and never from the page, and writes the
  body as it came. The name it offers has nothing of what the server says.
- **Saving it as an example** (`ExampleDialog`) is another button of the bar, only for the answer
  that a saved request just got. The dialog shows what would be written, as it would be: the headers
  to tick, the body in its frame, and each thing that was hidden in it, with its line and a button
  to show it again, except a secret that the request was sent with. One that is shown and has more
  inside gives each of those its own row, hidden. A text that the person hides says in how many places
  it was, also when it is in none. Each change is asked of the core again, and Save waits for what is
  in sight to be the last one, and for a text that was written to be hidden or cleared.
- **The examples of a request** (`ExamplesSection`) are the last section of its bar, with how many
  there are. Show puts one in the place of the answer, with its name over it and no times, since
  nobody sent it; closing it brings back what the tab got.

### Menus
Every action is in the command palette; a menu is a shortcut to the ones on the thing under the
pointer. Arrows move, Escape closes and gives the focus back.

### The palette
One box (`CommandPalette`) with three modes in a segmented control: the commands, "Go to" and
"Inside requests". Each has its own key, which also changes to it when the box is open.

- **Go to** finds requests, folders and environments by any part of their name, method, address or
  folders. With nothing written it shows the last ones used. A request opens in its tab, a folder is
  shown in the tree with the focus, and an environment opens to be edited: finding one never
  switches to it.
- **Inside requests** finds what they have written, and says in which part. A secret is neither
  found nor shown.
- **Enter never opens an older answer**: it waits for the one to what is written now. When there are
  more than are shown, it says how many.

### Dialogs and confirmations
Every modal is drawn by `Dialog`: a title, at most one sentence of context, a close button that
does what Escape does, and the actions at the bottom right, Cancel before the action. A
confirmation names what would be lost, its button says what it does, and the focus starts on the
safe choice. A dialog blocks everything but the title bar: the window can always be moved,
minimised and closed.

### Empty states
An empty region says what will be there and how to get it, in at most two sentences.

## Keyboard
Everything works without a mouse. Ctrl+T opens a request with the focus in its address, and
Ctrl+Enter sends the one in front from anywhere in the window. The commands and their keys are in `src/keymap.ts`; the person
can change them, and a key the editor or the system needs cannot be taken. Tab writes inside the
editor, so Ctrl+F6 and Ctrl+Shift+F6 move the focus between the window's regions from anywhere.
The focus is always visible, never under something, and never lost: when what has it goes or is
turned off, `src/keptFocus.ts` gives it to the nearest place. A button that turns off because it was
pressed (Send) uses `aria-disabled`, which keeps the focus, and ignores the second press itself.
What has it in a response gives it to the response when it is sent again (`AnswerSplit`).

## Texts
Every text has a key in English and Spanish, written for each language rather than translated
word by word. Plain words, no jargon the person did not bring, no exclamation marks. An error
says what failed in the person's terms and what to do; the technical cause goes after it.

## App icon
Three nodes joined to one point, and that point is the caver's lamp of the family, on its
limestone tile. The sources are in `apps/desktop/src-tauri/icons`: `icon.svg` for every size, and
`icon-16.svg` and `icon-24.svg`, the mark drawn again on the pixel grid for the two sizes where
the scaled-down one blurs. After changing one, run `npm run icons`: it generates the files that
`tauri.conf.json` lists and puts the two small drawings into `icon.ico`. Look at the result at
100%, 125%, 150% and 200% before committing it.

## Verification
The build (`npm run build`) checks:

| Check | What it finds |
|---|---|
| `check-i18n.mjs` | a key missing in a language, or asked for and absent |
| `check-ui-text.mjs` | a text written in a component |
| `check-ui-tokens.mjs` | a literal outside the token blocks, or a duration that reduced motion leaves on |
| `check-commands.mjs` | a Tauri command that would not survive a panic |
| `contrast.test.mjs` | a text, icon, field border or focus ring under its contrast in either theme |

The smoke test (`npm run smoke`) drives the real app: each screen's controls have a name, with
what is written on them in it, and its texts their contrast; Tab shows where it is at each stop, and
an action never loses the focus. A new screen adds its step there. Look at its screenshots in both themes
before calling an interface change done.
