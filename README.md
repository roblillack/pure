# Pure

[![Build Status](https://github.com/roblillack/pure/workflows/build-lint-test/badge.svg)](https://github.com/roblillack/pure/actions)
[![Crates.io](https://img.shields.io/crates/v/pure-tui.svg)](https://crates.io/crates/pure-tui)

A modern terminal-based word processor for Markdown, HTML, and other structured text documents.

Pure brings structured document editing to the command line. Unlike traditional text editors that work with plain text, Pure works with semantic document elements—headings, lists, quotes, code blocks—allowing you to focus on content rather than formatting syntax. When you save a Markdown, AsciiDoc, or HTML file, only the parts you edited are rewritten.

![Demo](demo.gif)

> **Note**: Pure is currently in alpha. While the core functionality is stable and usable for daily work, some features are still under development and you may encounter rough edges. Please report any issues you find!

## Quick Start

```bash
# Install from crates.io
cargo install pure-tui

# Open a document, or create it if it doesn't exist (the extension picks the format)
pure notes.md

# Or start with an untitled document and name it on first save
pure
```

## Features

### Document Structure

Pure documents are made up of **paragraphs**, each with a specific type:

**Paragraph Types:**

- **Text** - Regular body paragraphs
- **Headings** (H1 to H6) - Section headings at different levels
- **Quote** - Block quotations
- **Code Block** - Preformatted code or monospaced text
- **Numbered List** - Ordered list items
- **Bullet List** - Unordered list items
- **Checklist** - Task items with checkboxes (`[ ]` and `[x]`)
- **Definition List** - Terms paired with their definitions
- **Horizontal Rule** - A thematic break between sections
- **Table** - Rows and columns, edited in a dialog, with column alignment in Markdown files
- **Alert** - A note, tip, important note, warning, or caution

Paragraphs can be nested in quotes and lists, to any depth.

**Inline Styles:**

- **Bold** - Strong emphasis
- **Italic** - Emphasis
- **Underline** - Underlined text
- **Strikethrough** - Deleted or deprecated text
- **Highlight** - Highlighted text
- **Code** - Inline code or monospaced text
- **Hyperlink** - Text linked to a URL, a file, or a heading
- **Image** - Shown as `▣` and its text
- **Footnote** - Numbered, with the text at the end of the document

### Visual Editing

Pure provides an intuitive editing experience:

- **Word Wrapping**: Automatic text flow without manual line breaks
- **Mouse Support**: Click to position cursor, drag to select, Shift+click to extend the selection, double-click to select words, triple-click for paragraphs
- **Clipboard**: Cut, copy, and paste — within Pure with formatting preserved; copying reaches the system clipboard through the terminal (OSC 52), pasting from other applications works via the terminal's paste shortcut (bracketed paste)
- **Drag and Drop**: Drop a file onto the Pure window to open it (asking whether to save first if the current document has unsaved changes)
- **Find and Replace**: Highlights all matches as you type, and works in tables, too
- **Outline**: Press Ctrl+G to list all headings and go to one of them
- **Link Checking**: Completes links to files and headings while you type them, and finds those that are broken
- **Document Properties**: Edit the title, tags, and other metadata of Markdown (YAML front matter), AsciiDoc, and HTML files
- **Code Block Languages**: Shown above the code, and edited with Ctrl+K
- **Crash Recovery**: Unsaved changes are kept in a recovery file, and offered the next time you open the document if Pure or the terminal is gone before you save
- **Themes**: Colors adapt to the background of the terminal and can be [configured](#colors), with six [themes](docs/themes.md) built in; without color, Pure uses reverse video, bold, and plain ASCII (`NO_COLOR` or `--no-color`)
- **Reveal Codes**: Press F9 to see the underlying formatting structure (inspired by WordPerfect)
- **Spell Checking**: Press F7 to walk the document misspelling by misspelling, with suggestions, Replace All, and a personal dictionary — American English is built in, dictionaries for other languages can be downloaded
- **Menu Bar**: Press F10 (or an Alt accelerator like Alt+F) for a TurboVision-style menu bar
- **Format Menu**: Press Esc to access all formatting options
- **Real-time Rendering**: See your formatted document as you type

### Format Support

Pure is built on [tdoc](https://github.com/roblillack/tdoc) and picks the format from the file extension. Files with any other extension, or none, are not opened.

| Format                                | Extensions                                     |
| ------------------------------------- | ---------------------------------------------- |
| Markdown                              | `.md`, `.markdown`, `.mkd`, `.mdown`, `.mdtxt` |
| [AsciiDoc](https://asciidoc.org/)     | `.adoc`, `.asciidoc`, `.asc`                   |
| HTML                                  | `.html`, `.htm`, `.xhtml`                      |
| [Gemini](https://geminiprotocol.net/) | `.gmi`, `.gemini`                              |
| FTML, a small subset of HTML          | `.ftml`                                        |

**Markdown, AsciiDoc, and HTML** files keep everything you didn't edit exactly as it was, including comments and markup Pure doesn't understand. Only the paragraphs you edited are written anew, also inside of lists and quotes; a table or definition list counts as one paragraph.

- **Markdown**: HTML tags, comments, images, and footnotes in the paragraphs you edit are kept, too. HTML and comments can only be selected and deleted as a whole. Footnotes are renumbered in the order the text refers to them.
- **AsciiDoc**: Block attributes and directives are kept. Sidebars and examples show up as quotes, and included files as links.
- **HTML**: The head of the page, scripts, and attributes are kept. In the paragraphs you edit, images are kept, but other markup Pure doesn't understand is lost.

Save As... converts a document to the format of the new extension. Between Markdown, AsciiDoc, and HTML, little is lost: only the languages of code blocks in AsciiDoc, the alignment of table columns outside of Markdown, and markup Pure doesn't understand.

The other formats are much simpler, and always written anew as a whole. Pure does not warn you about what they cannot store, such as tables, images, footnotes, and document properties, which are turned into plain text or links, or dropped. Gemini has no inline styles and no links within a text either.

## Terminal Compatibility

A few of Pure's conveniences aren't pure Pure features — they're terminal
capabilities Pure drives through standard escape sequences, so whether they work
depends on your terminal emulator:

- **Mouse** — clicking, dragging, selecting, and scrolling rely on the terminal
  reporting mouse events (the xterm SGR mouse protocol). Supported almost
  everywhere.
- **Clipboard** — copying _out of_ Pure to the system clipboard uses the OSC 52
  escape sequence. (Pasting _into_ Pure works everywhere: it arrives as a
  bracketed paste when you use the terminal's own paste shortcut, e.g.
  Ctrl+Shift+V. Cut/copy/paste _within_ Pure never needs the terminal.)
- **Drag and drop** — dropping a file works only if the terminal delivers the
  dropped path as a _bracketed paste_, which is what Pure listens for. Terminals
  that instead inject the path as raw keystrokes type it into the document
  rather than opening the file.

| Terminal               | Mouse | Clipboard (OSC 52) | Drag & drop |
| ---------------------- | :---: | :----------------: | :---------: |
| Alacritty              |   ✓   |         ✓          |      ✓      |
| foot                   |   ✓   |         ✓          |      ✓      |
| Ghostty                |   ✓   |         ✓          |      ✓      |
| GNOME Terminal (VTE)   |   ✓   |         —          |      ✓      |
| iTerm2                 |   ✓   |        ✓ ¹         |      ✓      |
| kitty                  |   ✓   |         ✓          |      ✓      |
| Konsole                |   ✓   |         ✓          |      ✓      |
| Terminal.app (macOS)   |   ✓   |         —          |      ✓      |
| WezTerm                |   ✓   |         ✓          |      ✓      |
| Windows Terminal       |   ✓   |         ✓          |     — ²     |
| xterm                  |   ✓   |        ✓ ³         |      —      |
| tmux (multiplexer)     |   ✓   |        ✓ ⁴         |     ✓ ⁵     |

✓ = supported · — = not supported

1. iTerm2: enable _Settings → General → Selection → "Applications in terminal
   may access clipboard."_ (off by default).
2. Windows Terminal injects a dropped path as raw keystrokes rather than a
   paste, so Pure types the path instead of opening the file.
3. xterm: set `allowWindowOps: true`, or remove window ops `20`/`21` from
   `disallowedWindowOps`.
4. tmux: add `set -g set-clipboard on`, and the outer terminal must itself
   support OSC 52.
5. Through tmux, drag & drop (and mouse and clipboard) work whenever the outer
   terminal supports them — tmux relays the events to the active pane.

GNOME Terminal and macOS Terminal.app don't implement OSC 52, so copying from
Pure to the _system_ clipboard won't work there; copy and paste within Pure are
unaffected. Drag & drop is listed as supported where the terminal hands the
dropped file to applications; the handful of terminals not verified to wrap
drops in a bracketed paste will type the path rather than open it (see above).

## Installation

### From Crates.io

If you have Rust installed:

```bash
cargo install pure-tui
```

The command is called `pure`. If your shell can't find it, add Cargo's installation directory (usually `~/.cargo/bin`) to your `PATH`.

### From Source

```bash
git clone https://github.com/roblillack/pure.git
cd pure
cargo install --locked --path .
```

Or install it for all users, together with its [themes](docs/themes.md):

```bash
make && sudo make install
```

This installs to `/usr/local`, unless you set `PREFIX`.

### Binary Releases

Pre-built binaries for Linux, macOS, and Windows are available on the [releases page](https://github.com/roblillack/pure/releases).

## Usage

### Creating and Editing Documents

```bash
# Open a document, or create it if it doesn't exist
pure notes.md

# Edit the text of a web page, and leave the rest of it alone
pure webpage.html

# Don't change elements with contenteditable="false"
pure --locked-blocks webpage.html

# Use another configuration file
pure --config work.toml notes.md

# Show all options
pure --help
```

### Essential Keyboard Shortcuts

**Menus:**

- Esc or Ctrl+Space - Format menu
- F10 - Menu bar (Alt+F/E/I/O/V/T open a menu directly)
- F9 - Reveal codes

**Files:**

- Ctrl+N - New untitled document
- Ctrl+O - Open (file dialog with tab completion)
- Ctrl+S - Save (asks for a name when untitled); Save As... is in the File menu
- Ctrl+Q - Quit (asks whether to save changes)

**Navigation:**

- Arrow keys - Move cursor
- Ctrl+Left/Right - Jump by word
- Ctrl+Up/Down - Go to the previous or next paragraph
- Home/End - Start/end of line
- Ctrl+Home/End - Start/end of document
- PageUp/PageDown - Move by page
- Ctrl+G - Outline of the document, to go to a heading
- Ctrl+F - Find and replace
- F3/Shift+F3 - Next/previous match
- F7 - Check spelling

**Editing:**

- Enter - New paragraph or list item
- Shift+Enter or Ctrl+J - Line break within the paragraph (Ctrl+J works in every terminal)
- Ctrl+P - New paragraph in the same list item, quote, or definition
- Tab/Shift+Tab - Nest a list item deeper, or lift it out
- Alt+Up/Down - Move the paragraph or the selected ones
- Ctrl+W - Delete word backward
- Ctrl+Z / Ctrl+Y - Undo / redo
- Ctrl+X / Ctrl+C / Ctrl+V - Cut / copy / paste
- Ctrl+Shift+A - Select all
- Esc, then , or . - Select the list item, list, or quote around the cursor, or go back

**Formatting:**

- Ctrl+B/I/U - Bold/italic/underline (where the terminal reports Ctrl+I as Tab, use Esc, then I)
- Ctrl+K - Edit the link, image, or code block language at the cursor, or insert a link
- F2 - Edit the table, or insert one
- F4 - Insert or edit a footnote
- 0-9 (in the format menu) - Change paragraph type
- Shift+C/H/X (in the format menu) - Code, highlight, strikethrough
- \\ (in the format menu) - Clear formatting
- \> or \< (in the format menu) - Nest the paragraph in a quote or list, or unnest it

See the [User Guide](USER-GUIDE.md) for comprehensive documentation.

### Spell Checking

Press **F7** (or pick **Tools → Check Spelling…**) to go through the words the
dictionary doesn't know, from the cursor on and then from the top, or only those in
the selection. The dialog shows the word in context and the suggested corrections;
pick one with the arrow keys or the mouse, or type your own, then:

- **Replace** (Enter) — correct this occurrence
- **Replace All** (Ctrl+R) — correct all occurrences of the word that are left
- **Ignore** / **Ignore All** — leave it, once or for the rest of the session
- **Add to Dictionary** — remember the word in `~/.config/pure/dictionary.txt`

Ctrl+N and Ctrl+P go to the next and the previous word and leave the current one as it
is. Ctrl+Z takes back the last step, and Esc stops. Code, HTML tags, URLs, e-mail
addresses, file names, and acronyms are skipped, and a correction keeps the formatting
of the word it replaces.

American English is compiled into the binary. For another language, pick it with
**Tools → Language…**: Pure can download dictionaries for about 50 languages, after
asking. It also finds Hunspell dictionaries that you put into
`~/.config/pure/dictionaries/` (for example `de_DE.aff` and `de_DE.dic`) or installed
with your package manager. Pure remembers the language of each document. See
[`dictionaries/README.md`](dictionaries/README.md) for details.

## Configuration

Pure reads an optional TOML configuration file on startup, at
`~/.config/pure/config.toml` on every platform (Linux, macOS, and Windows). If
`XDG_CONFIG_HOME` is set, that directory is used instead. `--config <path>` reads another
file instead, which has to exist. Themes and dictionaries still come from the usual folders.

The file is entirely optional — if it is missing, unreadable, or contains an
invalid setting, Pure falls back to its defaults and starts normally. The status bar
shows what is wrong with it. Every
setting has a default, so you only need to list the ones you want to change.

```toml
# Pause the caret at inline-style and link boundaries so you can place it just
# inside vs. just outside a run — controlling whether text you type there joins
# the run. Enabled by default. Set to false to make Left/Right step across such
# boundaries in a single press instead.
caret_affinity = true

# Language to check the spelling in (F7), unless the document has a `lang` property or
# another one was picked for it with Tools > Language. Pure looks for
# `<tag>.aff`/`<tag>.dic` in ~/.config/pure/dictionaries, falls back to the
# bundled en_US dictionary, and finally searches $DICPATH and the system
# dictionary directories. Defaults to "en_US".
spell_language = "en_US"

# Explicit path to the Hunspell .dic file for it, skipping the search above. The matching
# .aff file is expected beside it under the same stem. Unset by default.
# spell_dictionary = "/usr/share/hunspell/en_GB.dic"

# "default", "mono" for no color, or the name of a theme, see below.
theme = "default"

# Which colors of the theme to use: "dark", "light", or "auto" to ask the terminal for
# its background.
background = "auto"
```

### Colors

| `theme` | |
| --- | --- |
| `"default"` | Mostly uses the 16 colors of the terminal, so it follows the palette you have set up there. |
| `"mono"` | No color, but reverse video, bold, dimmed, and underlined text, and lines in plain ASCII. Always used with `--no-color`, or if [`NO_COLOR`](https://no-color.org) is set. |
| `"catppuccin"`, `"dracula"`, `"gruvbox"`, `"nord"`, `"solarized"`, `"tokyo-night"` | For terminals that use the same theme. |

All of them work on dark and light terminals. See [what they look like](docs/themes.md).

For themes of your own, put a file like `mine.toml` into `~/.config/pure/themes/`, and set
`theme = "mine"`. The ones in [`themes/`](themes) are a good start. A theme can only
contain colors. Pure takes the first one with that name that it finds:

1. your own themes, in `~/.config/pure/themes/`,
2. those for all users, in `pure/themes/` within each folder of `$XDG_DATA_DIRS`, which
   are `/usr/local/share` and `/usr/share` if it is not set, or in
   `%PROGRAMDATA%\pure\themes` on Windows,
3. those that were installed along with Pure, in `share/pure/themes/` next to the `bin`
   folder it is in,
4. the built-in ones.

You can also change single colors in the configuration itself. They come before those of
the theme, and what is in neither keeps its default:

```toml
[colors.dark]
link = "light-cyan"
highlight_bg = "#fabd2f"

[colors.dark.popup]
bg = "236"
```

A color is one of the 16 of the terminal, like `red`, `light-red`, `gray`, or `dark-gray`,
a number up to `"255"` from its extended palette, `"#rrggbb"`, or `reset` for the text or
background color of the terminal. Always put it in quotes.

These go in `[colors.dark]` and `[colors.light]`:

| Setting | What it colors |
| --- | --- |
| `bar_fg`, `bar_bg`, `bar_accent` | The status bar and the menu bar; the accent is for the file name and the letters that open a menu |
| `bar_selection_fg`, `bar_selection_bg`, `bar_selection_accent` | The title of the open menu |
| `selection_fg`, `selection_bg` | Selected text |
| `highlight_fg`, `highlight_bg` | Highlighted text |
| `match_fg`, `match_bg`, `current_match_fg`, `current_match_bg` | What was found |
| `link`, `code` | Links and images, and inline code |
| `code_bg`, `object_bg` | Behind code blocks, and behind the table or image at the cursor |
| `marks` | List markers, lines below headings, the bars of quotes, and so on; a dimmed gray on dark terminals if not set |
| `checkmark` | The ticks in checklists |
| `note`, `tip`, `important`, `warning`, `caution` | The bars of alerts |
| `tag_fg`, `tag_bg` | The tags of Reveal Codes |
| `scrollbar` | The scrollbar |

These go in `[colors.dark.popup]` and `[colors.light.popup]`, for menus, dialogs, and the
find bar:

| Setting | What it colors |
| --- | --- |
| `bg`, `fg`, `border`, `title` | The menu or dialog itself |
| `separator` | The lines in it |
| `muted` | Labels, help, and entries that are not available |
| `error`, `warning` | Misspelled words, and warnings |
| `selection_fg`, `selection_bg` | The selected entry or button |
| `selection_muted` | The selected entry if it is not available |

## Architecture

Pure is built on top of [tdoc](https://github.com/roblillack/tdoc), which reads and writes the documents, and [rutle](https://github.com/roblillack/rutle), which does the editing and layout:

- **Efficient Rendering**: Paragraph-level caching for smooth performance with large documents
- **Visual Cursor Tracking**: Maintains cursor position across wrapping and reformatting
- **Structural Editing**: Direct manipulation of document structure, not just text
- **Reveal Codes**: Inspired by WordPerfect, showing exact formatting boundaries

See [ARCHITECTURE.md](ARCHITECTURE.md) for how it all fits together.

## Not There Yet

- Working on [several documents](https://github.com/roblillack/pure/issues/81) at once
- [PDF output and printing](https://github.com/roblillack/pure/issues/9)
- Pressing Enter in the middle of a code block splits it. Use Shift+Enter or Ctrl+J to add a line.

## Documentation

- **[User Guide](USER-GUIDE.md)** - Comprehensive documentation for all features
- **[Architecture](ARCHITECTURE.md)** - Technical overview of editor internals
- **[tdoc Library](https://github.com/roblillack/tdoc)** - Document handling library

## Development

```bash
# Build and run
cargo run -- document.md

# Run tests
cargo test

# Measure how fast the cursor moves through a document
cargo run --release --example bench_cursor -- USER-GUIDE.md

# Watch the scripted demo play out live in your terminal
cargo run --example demo

# Re-record the demo GIF and the screenshots from the same script
cargo run --release --example demo --features recorder
```

## Use Cases

Pure is ideal for:

- **Email Writing**: Compose rich-formatted emails with structure and style. Pure integrates seamlessly with TUI-based email clients like [Elma](https://github.com/roblillack/elma)
- **Technical Writing**: Documentation with code examples and structured content
- **Note-Taking**: Quick notes with proper formatting and organization
- **Meeting Notes**: Structured notes with checklists and action items
- **Terminal Workflows**: Document editing without leaving the command line
- **Git-Friendly Documents**: Version-controlled content with clean diffs
- **Markdown Alternative**: Structured editing instead of syntax memorization

## Philosophy

Pure embraces several design principles:

1. **Structure over Syntax**: Work with document elements, not markup syntax
2. **Keyboard Efficiency**: Every feature accessible from the keyboard
3. **Visual Clarity**: See your formatted document, not raw markup (unless you want to with F9)
4. **Format Preservation**: Edits to Markdown, AsciiDoc, and HTML files leave the rest of the file untouched
5. **Terminal Native**: Built for terminal use, not a web editor in disguise
6. **Git Friendly**: Small edits make small diffs

## Screenshots

A document with headings, lists and inline styles, edited in place.

![A document in Pure with a heading, a bullet list and bold, italic, underlined, highlighted, struck-through and linked text](screenshots/1-document.png)

The format menu (`Esc`) sets paragraph types and inline styles from the keyboard.

![The format menu open over a selection, listing paragraph type, nesting and inline style entries with their shortcuts](screenshots/2-context-menu.png)

Turning a word into a link (`Ctrl+K`).

![The Insert Link dialog with the link text and URL filled in](screenshots/3-link.png)

Reveal Codes shows exactly where formatting starts and ends.

![The same document with Reveal Codes on, showing the tags around every styled run](screenshots/4-reveal-codes.png)

## Related Projects

- **[tdoc](https://github.com/roblillack/tdoc)** - The document handling library powering Pure
- **[rutle](https://github.com/roblillack/rutle)** - The editor and layout engine powering Pure

## License

MIT.

The bundled American English spelling dictionary in `dictionaries/en_US` is
SCOWL-derived and carries its own permissive terms; see
[`dictionaries/en_US/LICENSE`](dictionaries/en_US/LICENSE).

## Contributing

Contributions are welcome! Pure is under active development. Please see the [issues page](https://github.com/roblillack/pure/issues) for planned features and known bugs.

Areas where contributions would be especially valuable:

- Anything listed under [Not There Yet](#not-there-yet)
- Testing on more terminals, for the [compatibility table](#terminal-compatibility)
- Documentation improvements

## Acknowledgments

Pure is inspired by classic word processors like WordPerfect, bringing their structured editing approach to modern terminal environments. Spell checking is powered by [spellbook](https://github.com/helix-editor/spellbook) with dictionaries derived from [SCOWL](http://wordlist.sourceforge.net).
