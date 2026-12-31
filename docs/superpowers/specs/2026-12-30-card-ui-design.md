# Card interface

Date: 2026-12-30 · Status: built on 2026-12-31, not checked on Windows

## Goal

Every page that lists things shows them as small cards, as the Services page did in 0.3 and 0.4. Each card says what it is and how it is doing, and has its own buttons. Nothing has to be selected first.

This replaces the list on the left with the chosen item large on the right (0.5).

## What stays

- The sidebar with its 11 entries, the window size (860×650 at least, 1040×690 at first), the three languages.
- One background that follows only light or dark mode. The theme colour is only for buttons and what is chosen. The one exception is the green card on top of the Services page.
- What the program does. This is about layout; no feature is added or removed.

## Cards

| Part | Decision |
|---|---|
| Grid | Cards are equally wide, at least 268px, 12px apart. As many beside each other as fit: 2 in the smallest window, 3 at first, 4 at 1440px |
| Contents | Sign, name and one line about it on top; a value (port, version) and the buttons at the bottom |
| Surface | Plain, and the same for every card whatever its state: white with a thin grey border and a soft shadow; in dark mode one grey a little lighter than the page. No tint |
| Running, installed or global | The sign is in the program's own colour, otherwise grey. The state is always written too, never shown by colour alone |
| Main button | One per card. Pale theme colour if it starts, installs or opens something; grey if it stops something |
| Less used actions | Behind "…". What deletes something comes last, below a line |
| At work | The status takes the place of the line of text. Where progress is known, a bar and "Cancel" take the place of the buttons |

The page title is 26px, with the page's own buttons at the right end of its line. At most one of those is in the theme colour. The Services page has the card described below in place of a title.

## Pages

| Page | On the card | Buttons on the card | Behind "…" | Beside the title |
|---|---|---|---|---|
| Services | Name, status, port | Start or Stop, Restart, Open for those with a page | Copy MCP configuration (TaskBoard), folder, configuration, logs | None; the top card has Data folder, Start all, Stop all |
| Websites | Domain; note, other domains or protocol; port and PHP version | Open, Edit | Folder, Nginx configuration, rewrite rules, logs, Delete | Search, Add website |
| Software | Name, what it is for (up to 3 lines), version | Install, or the newer version to upgrade to; Open for programs with a window | Extensions (PHP), folder, Uninstall | Check for updates, Install from file |
| Node.js, Python, Java | Version, large; "LTS Jod" or where it came from | Make global | Folder, Uninstall | Install a version; for Python also "uv commands" |
| This computer | Servers as under Services. Programs on a flatter card (64px high, at least 316px wide): name, version, description | Servers as under Services; programs only the newer version, if there is one | Folder, configuration, Uninstall | Check for updates, Scan again |
| Custom programs | Name, kind and note, path of the program | Open (tools), Edit | Remove | Add program |

### The top card of the Services page

The card of 0.3 and 0.4, with its colours, sizes and words:

| State | Card | Text | Buttons |
|---|---|---|---|
| Something runs | Green gradient, light green border | "5/9 Services running"; below it the port of everything that runs. Nginx's port opens the local page | Data folder; Stop all in the theme colour |
| Nothing runs | Grey gradient | "All services stopped"; "Click Start all or start any service below" | Data folder; Start all in the theme colour |
| Nothing is installed | Grey gradient | "Services"; "Nginx, PHP, MySQL and Redis on your own computer" | Data folder |

What differs from then:

- A grey "Start all" stands before "Stop all" while some services run and others do not. 0.4 did not have it, today's version does. Both appear under the same conditions as today, and act on the services chosen in the settings.
- Ports of servers that were on this computer before are listed too, since they count.
- Many ports go on to a second line, and the card grows with them. In a narrow window they get a line of their own below the buttons, and "Data folder" is only its picture.
- With nothing running, 0.4 could show port 80 as a link to a page that did not load. Now the hint is always there.
- In dark mode the gradient ends in today's grey instead of the blue-grey of then.
- The card is equally high with one line of ports and with the hint, so that the cards below do not move when the first service starts.

It scrolls with the page. The notice of the Windows service, and the panel with "Choose software" when nothing is installed, stand below it.

### Details

- **Services:** the running count is made of every card on the page, so also the servers that were on this computer before; the number in the sidebar becomes the same one. Today both leave those out.
- **Servers from elsewhere** also say where they came from: "Running · Homebrew · 16.6".
- **An upgrade for such a server** is the first entry behind "…" on This computer, "Upgrade to 16.7", since its main button starts and stops it.
- **Software** keeps its descriptions, because they include things like "user root, password root".
- **Node.js, Python, Java:** below the cards come the notices, the projects with a version of their own, and uv and conda, all as today. The sentence that says which command is the global version goes; the notice still appears when terminals do *not* follow the choice. Conda environments are a group of their own, with "New environment" on the line of its title.
- **uv commands** open in a dialog instead of taking the place of the page.
- **This computer** keeps its categories. They fold as today, and what was folded stays folded.
- **Tools** becomes one panel with three rows: sign, name, what it does, button.
- **Settings** keeps its sections, in a narrow list with a grey selection, so that only the sidebar has a blue one. The title stands where it does on other pages.
- **About** stays as it is.
- **Empty pages** show the sign, one sentence and the main button in the middle, with the texts of today.
- **The Windows service at work:** the notice stands between the top card and the services, and the buttons on MServer's own services are off, as today.

## Fixes that come along

| Now | Then |
|---|---|
| In light mode, fields that can be edited are grey and fixed ones are white | Editable: background of the page and a border. Fixed: grey, no border |
| "Delete" in a confirmation looks like "Cancel" with red text | A filled red button |
| "Ports in use" has no column titles | Port, address, process ID, program |
| The tabs in dialogs are 36px high beside 32px buttons | Both 32px |
| The Extensions dialog has a blank area at the bottom | As high as its contents, up to today's height |
| "Delete website" is cut off in the smallest window; uninstalling sits in different places; titles start at different heights; two blue selections side by side | Gone with the new layout |

## Keyboard

Each grid is one stop for Tab.

- The arrow keys move a ring from card to card, and the page scrolls along. Home and End go to the first and last card.
- Space or Return presses the main button of the card with the ring.
- Tab goes on to the buttons of that card, then to the next grid. The buttons of other cards are passed over.
- The first key only shows the ring, so that no key stops a service by surprise. The ring goes away when the grid loses the keyboard or when the number of cards changes; the next key then only shows it again.

Every button has a name for screen readers, also those with only a picture.

## Motion

The colour of a sign fades in when something starts and out when it stops. The border and shadow of a card answer the mouse. The sidebar, buttons, dialogs and the message at the bottom keep the motion they have. Nothing moves when a page opens. With reduced motion in the system, Slint leaves the animations out by itself, as today.

## In the code

- **New `ui/cards.slint`:** `Page`, `PageHead`, `PartHead`, `Grid`, `Card`, `CardHead`. They know nothing about services or versions. Each page file keeps the card of its own kind.
- **`ui/services.slint`:** the top card and the card of a service.
- **Cards beyond the window** are not drawn on This computer and Websites, where there may be hundreds: each one costs time in every frame of scrolling. The one the keys are at stays.
- **`ui/widgets.slint`:** `Button` gets a form in the pale theme colour and a filled red one; `Lamp` is used for the signs; `Input` and `Editor` get the new look.
- **`ui/split.slint`:** the list and the large item go (`Side`, `SideList`, `Item`, `Hero`, `Number` and their parts). What About, Settings and the language pages still use stays.
- **`src`:** the running count covers both kinds of servers. What only kept track of the selection goes: the `*-at` properties, `local-current` and its companions, `app::follow` and `app::place`, with their tests.
- **`lang`:** the new texts in Chinese and French.
- **`README.md`:** two sentences that say where to click (TaskBoard's configuration, uv commands).
- The MIT notices of Lucian UX/UI Prompt stay with every part that is still there.

A trap found while drawing: Slint 1.19.1 crashes while compiling when the repeated element for a category computes a property from the rows inside it. With a component of its own for the category it compiles.

## Order of work

1. New branch `card-ui` from version 0.5.5, which has the earlier changes to eight files in `ui/`.
2. Shared parts and Services, with the running count.
3. Websites and Software.
4. Node.js, Python and Java.
5. This computer, Custom programs, Tools and Settings.
6. Dialogs, then remove what is no longer used.
7. Checks.

`main` is not touched, and nothing is pushed.

## Checks

- Tests, written first: a key does nothing until the ring is seen; Space acts on the card with the ring; arrows stay within the grid; the buttons of other cards are not Tab stops; a disabled card cannot be started by key; the count includes both kinds of servers; the top card has the right buttons with all, some, none and nothing installed (its words are checked in the pictures); of 300 programs, those far down work by mouse and by key.
- The tests there are, among them the one that every text is translated.
- Pictures of every page and dialog: light and dark, three languages, 860×650, 1040×690 and 1440×900, sidebar folded, empty, at work, very long names, 300 programs and 80 websites.
- Scrolling with 300 programs in the program itself, started with a data folder of its own, so that the installed MServer and its services are left alone.
- Not possible here: Windows. The notice of the Windows service is only checked as a picture.

## Not part of this

- A new feature such as searching or sorting cards.
- A new version number or a release.
