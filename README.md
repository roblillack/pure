# Pure

[![Build Status](https://github.com/roblillack/pure/workflows/build-lint-test/badge.svg)](https://github.com/roblillack/pure/actions)
[![Crates.io](https://img.shields.io/crates/v/pure-tui.svg)](https://crates.io/crates/pure-tui)

A modern terminal-based word processor for Markdown, HTML, and other structured text documents.

Pure brings structured document editing to the command line. Unlike traditional text editors that work with plain text, Pure works with semantic document elements—headings, lists, quotes, code blocks—allowing you to focus on content rather than formatting syntax.

![Demo](demo.gif)

> **Note**: Pure is currently in alpha. While the core functionality is stable and usable for daily work, some features are still under development and you may encounter rough edges. Please report any issues you find!

## Quick Start

```bash
# Install from crates.io
cargo install pure-tui

# Open or create a document
pure document.ftml

# Or work with Markdown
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

**Inline Styles:**

- **Bold** - Strong emphasis
- **Italic** - Emphasis
- **Underline** - Underlined text
- **Strikethrough** - Deleted or deprecated text
- **Highlight** - Highlighted text
- **Code** - Inline code or monospaced text
- **Hyperlink** - Clickable links

### Visual Editing

Pure provides an intuitive editing experience:

- **Word Wrapping**: Automatic text flow without manual line breaks
- **Mouse Support**: Click to position cursor, drag to select, double-click to select words, triple-click for paragraphs
- **Clipboard**: Cut, copy, and paste — within Pure with formatting preserved; copying reaches the system clipboard through the terminal (OSC 52), pasting from other applications works via the terminal's paste shortcut (bracketed paste)
- **Drag and Drop**: Drop a file onto the Pure window to open it (asking whether to save first if the current document has unsaved changes)
- **Reveal Codes**: Press F9 to see the underlying formatting structure (inspired by WordPerfect)
- **Menu Bar**: Press F10 (or an Alt accelerator like Alt+F) for a TurboVision-style menu bar
- **Format Menu**: Press Esc to access all formatting options
- **Real-time Rendering**: See your formatted document as you type

### Format Support

Pure is built on [tdoc](https://github.com/roblillack/tdoc) and understands a range of structured text formats — FTML, Markdown, [AsciiDoc](https://asciidoc.org/), HTML, and [Gemini](https://geminiprotocol.net/). Pure picks the format from the file extension (`.ftml`, `.md`, `.adoc`, `.html`, `.gmi`); files with any other extension, or none, are not opened.

Every document is held in tdoc's single internal representation, which no file format matches exactly. Most structure and formatting maps cleanly from one format to another, but a few formats can express things this model doesn't capture — the scripts of an HTML page, for instance. Pure keeps those when it saves a Markdown, AsciiDoc, or HTML file in the format it was opened in. When you save it in another format, they are dropped.

What that means in practice:

- **HTML** files keep everything you didn't edit exactly as it was, including the head of the page, scripts, comments, and attributes. When you edit a paragraph, only the text between its tags is written anew. Images are kept, but other markup Pure doesn't understand is lost in the paragraphs you edit. A table or definition list counts as one paragraph.
- **FTML** keeps everything except horizontal rules (dropped) and definition lists (flattened into paragraphs), which FTML has no elements for.
- **Markdown** files keep everything you didn't edit exactly as it was, including comments, HTML blocks, and other markup Pure doesn't understand. Only the paragraphs you edited are written anew, also inside of lists and quotes; a table or definition list counts as one paragraph. Images, HTML tags, comments, and footnotes in the paragraphs you edit are kept, too: the cursor steps over them, and they can only be deleted as a whole.
- **AsciiDoc** files keep everything you didn't edit exactly as it was, too, including comments, block attributes, and directives. Admonitions, sidebars, and examples show up as quotes, and included files as links.
- **Gemini** is a much simpler format: inline styles are dropped, and checklists, tables, and definition lists are flattened on save.

Unsaved changes are kept in a recovery file, and offered the next time you open the document if Pure or the terminal is gone before you save.

### Keyboard-Driven Workflow

Pure is designed for efficiency with comprehensive keyboard shortcuts:

- **Ctrl+N** - New untitled document
- **Ctrl+O** - Open document (file dialog with tab completion)
- **Ctrl+S** - Save document (asks for a name when untitled)
- **Ctrl+Q** - Quit (with save prompt)
- **Ctrl+Z / Ctrl+Y** - Undo / redo
- **Ctrl+X / Ctrl+C / Ctrl+V** - Cut / copy / paste
- **Esc** - Open context menu
- **F10** - Open the menu bar (Alt+F, Alt+E, ... open a menu directly)
- **F9** - Toggle reveal codes
- **Ctrl+P** - Create new paragraph at same level
- **Ctrl+J** - Insert line break within paragraph (useful for addresses, poetry, etc.)
- **Arrow keys** - Navigate (Ctrl+Left/Right for word jumps)
- **Context menu shortcuts** - Quick paragraph type changes (0-9)

See the [User Guide](USER-GUIDE.md) for comprehensive documentation.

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

### From Source

```bash
git clone https://github.com/roblillack/pure.git
cd pure
cargo build --release
cargo install --path .
```

### Binary Releases

Pre-built binaries for Linux, macOS, and Windows are available on the [releases page](https://github.com/roblillack/pure/releases).

## Usage

### Creating and Editing Documents

```bash
# Start a new document (the extension picks the format)
pure newfile.ftml

# Open an existing document
pure document.ftml

# Work with Markdown
pure notes.md

# Open and convert from HTML
pure webpage.html
```

### Essential Keyboard Shortcuts

**Navigation:**

- Arrow keys - Move cursor
- Ctrl+Left/Right - Jump by word
- Home/End - Start/end of line
- Ctrl+Home/End - Start/end of document
- PageUp/PageDown - Scroll by page

**Editing:**

- Enter - New paragraph
- Shift+Enter - Newline within paragraph
- Backspace/Delete - Remove text
- Ctrl+W - Delete word backward
- Ctrl+Z - Undo
- Ctrl+Y - Redo
- Ctrl+Shift+A - Select all
- Ctrl+X - Cut selection
- Ctrl+C - Copy selection
- Ctrl+V - Paste
- Ctrl+B/I/U - Bold/italic/underline (where the terminal reports Ctrl+I as Tab, use Esc, then I)
- Ctrl+F - Find and replace
- F2 - Edit the table, or insert one
- F4 - Insert or edit a footnote
- F3/Shift+F3 - Next/previous match
- Alt+Up/Down - Move the paragraph or the selected ones
- Esc, then , or . - Select the list item, list, or quote around the cursor, or go back
- Ctrl+Up/Down - Go to the previous or next paragraph

**Formatting:**

- Esc - Open context menu
- 0-9 (in menu) - Change paragraph type
- b/i/u/s (in menu) - Toggle inline styles

**File Operations:**

- Ctrl+N - New untitled document
- Ctrl+O - Open (file dialog with tab completion)
- Ctrl+S - Save (asks for a name when untitled)
- Save As... in the File menu saves under a new name
- Ctrl+Q - Quit

**Special Features:**

- F10 - Menu bar (Alt+F/E/I/O/V open a menu directly)
- F9 - Reveal codes mode
- Ctrl+G - Outline of the document, to go to a heading

## Configuration

Pure reads an optional TOML configuration file on startup, at
`~/.config/pure/config.toml` on every platform (Linux, macOS, and Windows). If
`XDG_CONFIG_HOME` is set, that directory is used instead.

The file is entirely optional — if it is missing, unreadable, or contains an
invalid setting, Pure falls back to its defaults and starts normally. Every
setting has a default, so you only need to list the ones you want to change.

```toml
# Pause the caret at inline-style and link boundaries so you can place it just
# inside vs. just outside a run — controlling whether text you type there joins
# the run. Enabled by default. Set to false to make Left/Right step across such
# boundaries in a single press instead.
caret_affinity = true
```

## What is FTML?

**FTML (Formatted Text Markup Language)** is one of the formats Pure reads and writes. It's a strict subset of HTML5, designed for simplicity and ease of processing, so every FTML file is also valid HTML that opens in any web browser.

FTML provides the essential features needed for rich text documents—such as paragraph structures, headings, lists, and inline styles—without the complexity of full HTML or Markdown. It's ideal for straightforward text content like notes, documentation, memos, and help files.

**Key features:**

- **Simple structure**: Only the most essential formatting options
- **HTML-compatible**: Valid FTML is valid HTML5
- **Diffable**: Designed to work well with version control
- **Unambiguous**: Usually only one way to express something

For the full FTML specification and the underlying library, see [tdoc](https://github.com/roblillack/tdoc).

## Architecture

Pure is built on top of [tdoc](https://github.com/roblillack/tdoc), a comprehensive Rust library for handling FTML, Markdown, AsciiDoc, HTML, and Gemini documents. The editor architecture features:

- **Efficient Rendering**: Paragraph-level caching for smooth performance with large documents
- **Visual Cursor Tracking**: Maintains cursor position across wrapping and reformatting
- **Structural Editing**: Direct manipulation of document structure, not just text
- **Reveal Codes**: Inspired by WordPerfect, showing exact formatting boundaries

See [ARCHITECTURE.md](ARCHITECTURE.md) for detailed technical documentation.

## Implementation Status

Pure is under active development. Current status:

**Core Editing:**

- [x] Text input with full Unicode support
- [x] Cursor navigation (keyboard and mouse)
- [x] Text selection (visual selection with mouse and keyboard)
- [x] Word wrapping with dynamic reflow

**Paragraph Types:**

- [x] Text paragraphs
- [x] Headings (H1 to H6)
- [x] Ordered lists with nesting
- [x] Unordered lists with nesting
- [x] Checklists with checkboxes
- [x] Block quotes with nesting
- [x] Code blocks
- [x] Definition lists (not representable in FTML — save as HTML/Markdown)
- [x] Horizontal rules (not representable in FTML — save as HTML/Markdown)

**Inline Styles:**

- [x] Bold
- [x] Italic
- [x] Underline
- [x] Strikethrough
- [x] Highlight
- [x] Inline code
- [ ] Hyperlinks (displayed but not editable yet)

**File Operations:**

- [x] FTML reading and writing
- [x] Markdown import and export
- [x] AsciiDoc import and export
- [x] HTML import and export
- [x] Gemini (Gemtext) import and export

**User Interface:**

- [x] Context menu (Esc)
- [x] Reveal codes mode (F9)
- [x] Mouse support (click, drag, select, scroll)
- [x] Status bar with document info

**Advanced Features:**

- [x] Undo/Redo (Ctrl+Z / Ctrl+Y)
- [x] Find and replace (Ctrl+F)
- [ ] Multiple documents with tabs
- [ ] System clipboard integration
- [ ] Interactive hyperlink editing

## Documentation

- **[User Guide](USER-GUIDE.md)** - Comprehensive documentation for all features
- **[Architecture](ARCHITECTURE.md)** - Technical overview of editor internals
- **[FTML Specification](https://github.com/roblillack/ftml)** - Format details
- **[tdoc Library](https://github.com/roblillack/tdoc)** - Document handling library

## Building from Source

```bash
# Clone the repository
git clone https://github.com/roblillack/pure.git
cd pure

# Build release version
cargo build --release

# Run tests
cargo test

# Run benchmarks
cargo bench

# Watch the scripted demo play out live in your terminal
cargo run --example demo

# Re-record the demo GIF and the screenshots from the same script
cargo run --release --example demo --features recorder

# The binary will be in target/release/pure
./target/release/pure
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
2. **Keyboard Efficiency**: Every feature accessible via keyboard shortcuts
3. **Visual Clarity**: See your formatted document, not raw markup (unless you want to with F9)
4. **Format Preservation**: Lossless round-trips in FTML, edits to Markdown files that leave the rest of the file untouched, and honesty about what other formats can't preserve
5. **Terminal Native**: Built for terminal use, not a web editor in disguise
6. **Git Friendly**: FTML format designed for version control

## Screenshots

A document with headings, lists and inline styles, edited in place.

![A document in Pure with a heading, a bullet list and bold, italic, underlined, highlighted, struck-through and linked text](screenshots/1-document.png)

The format menu (`Esc`) sets paragraph types and inline styles from the keyboard.

![The format menu open over a selection, listing structure, paragraph type and inline style entries with their shortcuts](screenshots/2-context-menu.png)

Turning a word into a link (`Ctrl+K`).

![The Insert Link dialog with the link text and URL filled in](screenshots/3-link.png)

Reveal Codes shows exactly where formatting starts and ends.

![The same document with Reveal Codes on, showing the tags around every styled run](screenshots/4-reveal-codes.png)

## Related Projects

- **[tdoc](https://github.com/roblillack/tdoc)** - The document handling library powering Pure
- **[ftml (Go)](https://github.com/roblillack/ftml)** - Original FTML implementation in Go

## License

MIT

## Contributing

Contributions are welcome! Pure is under active development. Please see the [issues page](https://github.com/roblillack/pure/issues) for planned features and known bugs.

Areas where contributions would be especially valuable:

- Clipboard integration
- Find and replace functionality
- Additional export formats
- Performance optimizations
- Documentation improvements

## Acknowledgments

Pure is inspired by classic word processors like WordPerfect, bringing their structured editing approach to modern terminal environments. The FTML format and document handling are powered by [tdoc](https://github.com/roblillack/tdoc).
