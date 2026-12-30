# Architecture

Pure is a terminal frontend for two libraries, which do most of the work on documents:

- **[tdoc](https://github.com/roblillack/tdoc)** has the document model, a tree of paragraphs and styled spans, and reads and writes all file formats.
- **[rutle](https://github.com/roblillack/rutle)** has the editor and the layout engine. It owns the document while it is open, changes it, wraps the text into lines, and keeps the cursor, the selection, and the undo history.

Pure adds everything around them: the terminal, menus, dialogs, files, and what a document needs to survive being edited and saved.

```text
 key, mouse, paste ──> App ──> rutle::Editor ──> tdoc::Document
                        │                             │
                        └── draw ──> rutle::Renderer ─┘
                                          │
                                 RatatuiDrawContext ──> ratatui ──> terminal
```

## From a Key Press to the Screen

`src/bin/pure.rs` parses the arguments, sets up the terminal, and runs the event loop. Everything else is in the library, so that tests can use it without a terminal.

1. The loop passes each event to `App::handle_event()` in `src/app.rs`. If a menu, dialog, or prompt is open, it gets the event. Otherwise, the key runs one of the editing actions.
2. The action changes the document using the `Editor`, and then calls `App::after_edit()`. This tidies up images and footnotes, records an undo step, and checks whether the document differs from the saved one.
3. `App::draw()` asks the `Renderer` to draw the visible part of the document, and draws the scrollbar, the status bar, and open menus and dialogs itself.

The loop only draws after an event, or if a tick changed something, such as a status message that disappears.

## Drawing Text in a Terminal

rutle measures and draws text through the `RenderContext` trait, in pixels. `src/ratatui_draw_context.rs` implements it for a grid of cells: a line is one unit high, and the width of a text is the number of columns it takes. Everything rutle has no notion of is drawn here as well, such as markers for lines that continue past the edge of the window.

`src/theme.rs` has the style of everything that is drawn, for dark and light terminals and without color. No other module names a color. This matters most without color, as a single one would break reverse video with `NO_COLOR`. The engine only knows colors, so it gets placeholders, which `RatatuiDrawContext` replaces with styles.

## Loading and Saving

`load_document()` picks the format from the file extension. For Markdown, AsciiDoc, and HTML, it returns a `SourceDocument` along with the document: the text of the file, and which part of it each paragraph came from.

`serialize_document()` uses it to save. tdoc compares the edited document with the original one, copies the source of everything that is still the same, and only writes the rest anew. Without a `SourceDocument`, the whole file is written anew. This is the case for the other formats, and when saving in a different one.

Some things are represented differently while a document is open:

- **Markup without an equivalent in the document model** is a span with its source attached, which the editor treats like a single character (`src/markup.rs`).
- **Images** are such markup, followed by their text and an invisible mark at the end (`src/images.rs`).
- **Footnotes** are gathered at the end of the document, and put back to where they belong in the file when saving (`src/footnotes.rs`).
- **Metadata**, such as YAML front matter, is read and written by `src/properties.rs`, except for AsciiDoc.

`src/recovery.rs` writes files, so that they are either replaced completely or not at all. It also keeps unsaved changes in a recovery file, which belongs to a crashed session if nobody holds its lock.

## Other Modules

| Module | Purpose |
| --- | --- |
| `menu_bar.rs` | The menu bar and its commands. The format menu is in `app.rs`. |
| `file_dialog.rs`, `link_dialog.rs`, `table_dialog.rs`, `markup_dialog.rs`, `properties.rs` | Dialogs |
| `picker.rs` | List of places to jump to, for the outline and broken links |
| `prompt.rs` | Questions such as whether to save changes |
| `find.rs` | Find and replace |
| `links.rs` | Completes and checks links to files and headings |
| `dropped_files.rs` | Tells dropped files from pasted text |
| `config.rs` | The configuration file |
| `theme_files.rs` | Finds themes by their name: those of the user, those installed for all users, and the built-in ones in `themes/` |

## Tests

- `src/test_harness.rs` has `TestApp`, which runs the `App` with ratatui's `TestBackend`. Tests send it keys, mouse events, and pasted text.
- `src/scenario_tests.rs` checks what a writer would expect, for example what is in a file after editing it. Tests marked with `#[ignore]` describe known problems.
- `src/snapshot_tests.rs` compares the screen with the SVG files in `src/snapshots`, which can be viewed in a browser. Review changes with `cargo insta review`.
- `tests/cursor_performance.rs` checks that moving the cursor takes the same time in short and long documents. It measures time, so it only runs when asked to.

`examples/demo` uses the same harness to record the GIF and the screenshots in the README, and the pictures of the themes in `docs/themes`.
