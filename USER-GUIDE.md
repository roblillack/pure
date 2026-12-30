# Pure User's Guide

A modern terminal-based word processor for Markdown, HTML, and other structured text documents

---

## Getting Started Documentation for Pure

Pure is a modern terminal-based word processor that brings structured document editing to the command line. Unlike traditional text editors that work with plain text, Pure works with semantic document elements—headings, lists, quotes, code blocks—allowing you to focus on content rather than formatting syntax.

### What You Need to Know

Pure reads and writes several document formats and picks one from the file extension: **Markdown** (`.md`), **AsciiDoc** (`.adoc`), **HTML** (`.html`), **Gemini** (`.gmi`), and **FTML** (`.ftml`). A document is always saved back in the format it was opened in, unless you choose a different extension with Save As. See [Document Format](#document-format) for what each of them can store.

### Documentation for Pure

This User's Guide provides comprehensive information about using Pure. The guide is organized into several sections:

#### The Basics

The Basics section introduces you to Pure's interface, fundamental concepts, and essential keyboard commands. Read this section to understand how Pure works and to learn the most important keys you'll use every day.

#### A Brief Lesson

The Brief Lesson walks you through creating, editing, and formatting a complete document. This hands-on tutorial helps you get comfortable with Pure's workflow.

#### Reference

The alphabetically-arranged, task-oriented sections in the Reference provide detailed information about specific features. Use the Reference when you need to know how to accomplish a particular task or when you want to learn more about a feature.

### Installation

Pure can be installed from Crates.io or from source. There are also binaries for Linux, macOS, and Windows on the [releases page](https://github.com/roblillack/pure/releases).

#### From Crates.io

If you have Rust installed, install Pure with:

```
cargo install pure-tui
```

#### From Source

To build and install from source:

```
git clone https://github.com/roblillack/pure.git
cd pure
cargo install --locked --path .
```

The command is called `pure`. If your shell can't find it, add Cargo's installation directory (usually `~/.cargo/bin`) to your `PATH`.

---

## The Basics

### Starting Pure

Once Pure has been installed, you are ready to start the program.

First, open your terminal. Then follow one of the procedures below:

**To edit an existing document:**

```
pure document.md
```

**To create a new document:**

```
pure newfile.md
```

**To start with a new, untitled Markdown document:**

```
pure
```

The status line shows "Untitled" until you save the document; pressing **Ctrl+S** then opens the Save As dialog so you can give it a name. The extension of that name picks the format, so it does not have to stay a Markdown document.

### The Clean Screen

When you start Pure, you see the editing screen.

```
┌────────────────────────────────────────────────────────────┐
│                                                            │
│                                                            │
│                                                            │
│     Cursor →                                               │
│                                                            │
│                                                            │
│                                                            │
│                                                            │
└────────────────────────────────────────────────────────────┘
  1:1 notes.md Text, 1 lines, 0 words      Esc:Format F10:Menu
         Status line
```

The **cursor** points to the current position in your document. It shows where text will be inserted when you type.

The **status line** displays information about your document and cursor position:

- The line and column of the cursor
- The name of the file, or "Untitled" before the document has been saved for the first time. A `*` behind it means that there are unsaved changes.
- The type of the paragraph at the cursor, what it is nested in, and its inline styles
- The number of lines and words

### Document Structure

Pure documents are made up of **paragraphs**. Each paragraph has a type:

- **Text** - Regular paragraphs for body text
- **Heading 1 to 6** - Section headings at different levels
- **Quote** - Block quotations
- **Code Block** - Preformatted code or monospaced text
- **Numbered List** - Ordered list items
- **Bullet List** - Unordered list items
- **Checklist** - Task list items with checkboxes
- **Definition List** - Terms paired with their definitions
- **Horizontal Rule** - A thematic break between sections (Insert menu)
- **Table** - Rows and columns (F2)
- **Alert** - A note, tip, important note, warning, or caution

Within paragraphs, you can apply **inline styles** to text:

- **Bold** - Strong emphasis
- **Italic** - Emphasis
- **Underline** - Underlined text
- **Strikethrough** - Deleted or deprecated text
- **Highlight** - Highlighted text
- **Code** - Inline code or monospaced text
- **Hyperlink** - Text linked to a URL, a file, or a heading
- **Image** and **Footnote** - See [Markdown Support](#markdown-support)

### Keys to Know

**Backspace**
Erases characters to the immediate left of the cursor as you type.

**Delete**
Deletes the character at the cursor position.

**Ctrl+N**
Starts a new, untitled document. If the current document has unsaved changes, Pure asks whether to save them first.

**Ctrl+O**
Opens another document. A file dialog lets you type a path — with Tab completion, like in a shell — or pick a file from the listing with the arrow keys.

**Ctrl+Q**
Exits Pure. You will be prompted to save any unsaved changes.

**Ctrl+S**
Saves the current document. An untitled document asks for a name through the Save As dialog first. To save under a different name, use Save As... in the File menu.

**Ctrl+X**, **Ctrl+C**, **Ctrl+V**
Cut, copy, and paste. Cut and copied text also reaches the system clipboard through your terminal.

**Ctrl+K**
Opens the Edit Link dialog. With the cursor inside a link it edits that link; with text selected it turns the selection into a link; otherwise it inserts a new one. Also available as "Edit Link..." in the context menu. In a code block, it edits the language instead.

**Esc** or **Ctrl+Space**
Opens the context menu, which provides quick access to formatting options and paragraph types.

**F10**
Opens the menu bar at the top of the screen. You can also open a specific menu directly with its Alt accelerator, for example **Alt+F** for the File menu.

**F9**
Toggles Reveal Codes mode, which displays the underlying formatting structure of your document.

**Arrow Keys**
Move the cursor up, down, left, and right.

**Mouse**
Pure supports mouse interaction including clicking to position the cursor, selecting text, double-clicking to select words, triple-clicking to select paragraphs, and scrolling to navigate through your document.

**Return** or **Enter**
Starts a new paragraph, or a new item in a list. After a heading or a code block, this is a text paragraph.

**Shift+Enter** or **Ctrl+Enter**
Inserts a newline within the current paragraph without creating a new paragraph.

### Function Keys

Pure uses keyboard shortcuts to access features quickly. All features can be accessed through keyboard shortcuts, keeping your hands on the keyboard for efficient editing.

For a complete list of keyboard shortcuts, see the Keyboard Shortcuts section later in this guide.

---

## Getting Help

If you need help while using Pure, several resources are available:

**README File**
The README file contains essential information about Pure, including installation instructions, basic usage, and keyboard shortcuts. View it on GitHub or in the Pure source directory.

**User's Guide**
This manual (the document you're reading now) describes how each feature works and provides step-by-step instructions for common tasks.

**Online Documentation**
Visit https://github.com/roblillack/pure for additional documentation, tutorials, and examples.

---

## A Brief Lesson

This lesson walks you through creating and formatting a simple document. Follow along to learn Pure's basic features.

### Creating the Document

After you start Pure, you are ready to start typing. If you make any mistakes, use Backspace to erase them.

When a line fills with text, the cursor automatically moves to the next line. This automatic wrapping is known as **word wrapping**.

**Type the following text without pressing Return at the end of each line:**

```
Study Abroad Program

I wanted to follow up on our discussion about starting a study abroad
program. I just returned from a conference in Illinois and I think I've
come up with an outline that will make us all very happy.
```

Notice that you didn't need to press Return at the end of each line. Pure wraps text automatically.

### Creating Headings

The first line should be a heading. Let's change its paragraph type.

1. Move the cursor to the first line (Study Abroad Program).

2. Press **Esc** to open the context menu.

3. Press **1** to change the paragraph to Heading 1.

The text is now formatted as a major heading.

### Editing the Document

You just created your first document, but you may want to make some changes.

#### Moving the Cursor

Move the cursor using the arrow keys on your keyboard:

- **Up/Down** arrows move between lines
- **Left/Right** arrows move between characters
- **Ctrl+Left/Ctrl+Right** move by words
- **Home** or **Ctrl+A** moves to the start of the line
- **End** or **Ctrl+E** moves to the end of the line

**Move the cursor to the word "very" in the last sentence.**

### Applying Inline Formatting

You can emphasize important words by applying inline styles.

#### Making Text Bold

1. Position your cursor at the beginning of the word "very".

2. Press **Esc** to open the context menu.

3. Navigate to "Bold" using the arrow keys and press **Enter**.
   (You can also press **b** directly from the context menu, or **Ctrl+B** without opening it)

4. Type **very** again. The new text appears in bold.

5. Press **Esc** and toggle bold again to turn off bold formatting.

Alternatively, you can select existing text and apply formatting to it:

1. Delete the word you just typed (we'll apply formatting to the existing word).

2. Position your cursor at the start of "very".

3. Hold **Shift** and move the cursor to the end of "very" to select it.

4. Press **Esc** and toggle bold to make the selected text bold.

### Creating Lists

Let's add a list of items to your document.

1. Move the cursor to the end of the document and press **Enter** to create a new paragraph.

2. Type: **We should consider the following locations:**

3. Press **Enter** to create a new paragraph.

4. Press **Esc**, then press **8** to change to a bullet list.

5. Type: **Italy - Focus on Renaissance art and architecture**

6. Press **Enter**. Pure automatically creates another bullet list item.

7. Type: **Japan - Study language and modern culture**

8. Press **Enter** and type: **Costa Rica - Environmental science program**

### Creating a Checklist

You can also create checklists for tasks or to-do items.

1. Press **Enter** twice to end the list.

2. Type: **Action items:**

3. Press **Enter** to create a new paragraph.

4. Press **Esc**, then press **9** to change to a checklist item.

5. Type: **Draft program proposal**

6. Press **Enter** and type: **Research partner universities**

7. Press **Enter** and type: **Prepare budget estimates**

To check off an item, position your cursor on the item and press **Esc**, then **Enter**.

### Saving Your Document

Now that you've created a document, save it:

1. Press **Ctrl+S**.

2. Since this is a new document, the Save As dialog opens to ask for a filename.

3. Type: **study-abroad.md** and press **Enter**.

Your document is saved.

### Exiting Pure

When you finish working on your document:

1. Press **Ctrl+Q**.

2. If you have unsaved changes, Pure will ask if you want to save.

3. Press **s** to save, **d** to discard the changes, or **Esc** to keep editing.

---

## Reference

The following sections provide detailed, alphabetically-arranged information about Pure's features.

### Backspace

**Purpose:** Deletes the character immediately to the left of the cursor.

**Keyboard Shortcut:** Backspace

#### To delete characters backward:

1. Position the cursor immediately after the character you want to delete.

2. Press **Backspace**.

The character is deleted and text to the right moves left to fill the space.

#### To delete a word backward:

1. Position the cursor at the end of or within the word you want to delete.

2. Press **Ctrl+W**, **Ctrl+Backspace**, or **Alt+Backspace**.

The word is deleted. If the cursor is in the middle of a word, text from the cursor to the beginning of the word is deleted.

#### Additional Information

When you delete at the beginning of a paragraph, the current paragraph merges with the previous paragraph. This removes the paragraph break.

---

### Bold, Italic, and Other Inline Styles

**Purpose:** Apply formatting to text within a paragraph to add emphasis or meaning.

**Keyboard Shortcuts:** Ctrl+B (bold), Ctrl+I (italic), Ctrl+U (underline), or Esc for the context menu with all styles

Many terminals send the same code for Ctrl+I and Tab. Pure then treats it as Tab, and the Format menu shows **Esc I** instead: press **Esc**, then **i**. Ctrl+I works in terminals that support the Kitty keyboard protocol.

#### Available Inline Styles:

- **Bold** - Strong emphasis
- **Italic** - Emphasis
- **Underline** - Underlined text
- **Strikethrough** - Deleted or crossed-out text
- **Highlight** - Highlighted or marked text
- **Code** - Inline code or monospaced text
- **Hyperlink** - Text linked to a URL (see [Links](#links))

#### To apply an inline style to new text:

1. Press **Esc** to open the context menu.

2. Navigate to the style you want to apply (e.g., "Bold").

3. Press **Enter** to activate the style.

4. Type your text. It appears with the formatting applied.

5. Press **Esc** and select the same style again to turn it off.

The status bar shows the styles that are switched on. With the shortcuts, press **Ctrl+B**, type, and press **Ctrl+B** again.

#### To apply an inline style to existing text:

1. Select the text you want to format.

2. Press **Esc** to open the context menu.

3. Navigate to the style you want to apply.

4. Press **Enter**.

The formatting is applied to the selected text, which stays selected, so that you can add another style.

#### To remove inline formatting:

Use the context menu to toggle off styles, or use the "Clear formatting" option to remove all formatting from selected text.

### Links

**Purpose:** Attach a target URL to text so it reads as a hyperlink.

**Keyboard Shortcut:** Ctrl+K (also "Edit Link..." in the context menu)

Links are shown in the editor with the link color and an underline, but they
are deliberately **not** clickable: clicking only places the cursor, so you can
edit text inside a link without accidentally following it. Opening a link is an
explicit choice in the Edit Link dialog.

The Edit Link dialog has two fields — the visible **Text** and the target
**URL** — and three buttons: **Open**, **Cancel**, and **Save**. Tab and
Shift+Tab (or the Up/Down arrows) move between the fields and the buttons, and
Space activates the focused button. **Enter** always saves your changes and
**Esc** always cancels, whichever element has focus.

#### To create a link:

1. Optionally select the text you want to link.

2. Press **Ctrl+K**. If text was selected, it pre-fills the Text field.

3. Type the target into the **URL** field (Tab moves there from the Text field).

4. Press **Enter** to save (or Tab to the **Save** button and press Space). The
   text now appears as a link.

If no text is selected and the Text field is left empty, the URL itself becomes
the visible text.

#### To edit a link:

1. Place the cursor anywhere inside the link.

2. Press **Ctrl+K**. The dialog opens with the current text and URL filled in.

3. Change either field and press **Enter**.

#### To remove a link:

Open the link with **Ctrl+K** and clear the **URL** field, then press
**Enter**. The text stays, but it is no longer a link.

#### To link to a file or a heading:

Type the path of the file, relative to the document, or **#** and the name of a heading. Pure shows what matches: **Tab** completes the target, and **Down** and **Enter** pick one from the list. Both can be combined, as in `guide.md#setup`.

#### To find broken links:

Choose **Check Links...** from the Edit menu. It lists all links and images that point to files or headings that do not exist. Select one and press **Enter** to go there. Links to other servers and those starting with a slash are not checked.

#### To open a link:

In the Edit Link dialog, Tab to the **Open** button and press **Space**. Pure
launches the URL in your system's default browser (using `xdg-open` on Linux,
`open` on macOS, or `start` on Windows). The dialog stays open so you can keep
editing or save afterwards.

#### Additional Information

You can combine multiple inline styles. For example, text can be both bold and italic simultaneously.

In Reveal Codes mode (F9), you can see the exact boundaries of styled text, making it easier to edit formatting precisely.

---

### Checklists

**Purpose:** Create interactive task lists with checkable items.

**Keyboard Shortcut:** Esc, then 9 (from context menu)

#### To create a checklist:

1. Position the cursor where you want the checklist to begin.

2. Press **Esc** to open the context menu.

3. Press **9** to change the current paragraph to a checklist item.

4. Type the text for your first task.

5. Press **Enter** to create another checklist item.

6. Repeat steps 4-5 for each item.

#### To check or uncheck an item:

1. Position the cursor on the checklist item.

2. Press **Esc** to open the context menu.

3. Select the option to toggle the item's checked state.

4. Press **Enter**.

The item's checkbox updates to reflect its new state.

#### To convert a checklist back to regular text:

1. Position the cursor on a checklist item.

2. Press **Esc**, then press **0** to convert to a text paragraph.

#### Additional Information

Each checklist item can be checked or unchecked independently. In Markdown, checked items appear as `[x]` and unchecked items as `[ ]`.

---

### Code Blocks

**Purpose:** Display preformatted code or monospaced text.

**Keyboard Shortcut:** Esc, then 6 (from context menu)

#### To create a code block:

1. Position the cursor where you want the code block.

2. Press **Esc** to open the context menu.

3. Press **6** to change to a code block.

4. Type or paste your code.

5. Press **Shift+Enter** or **Ctrl+J** to create new lines within the code block. **Enter** splits the block.

6. Press **Enter** at the end of the code block to create a new paragraph after it.

#### To convert text to a code block:

1. Position the cursor in the paragraph you want to convert.

2. Press **Esc**, then press **6**.

The paragraph becomes a code block with monospaced formatting.

#### To set the language:

1. Position the cursor in the code block.

2. Press **Ctrl+K**, or choose **Code Language...** from the Format menu.

3. Type the name of the language, such as `rust`, and press **Enter**. Clear the field to remove the language.

The language is shown in the line above the code. Only Markdown and HTML files can store it.

#### Additional Information

Code blocks preserve exact spacing and indentation. Unlike regular text paragraphs, code blocks do not wrap. Lines that are wider than the window scroll with the cursor, and show a marker where they continue.

Use code blocks for programming code, command-line examples, or any text where exact formatting must be preserved.

For inline code within a paragraph (like variable names), use the inline code style instead of a code block.

---

### Configuration

**Purpose:** Change how Pure behaves.

Pure reads its settings from `~/.config/pure/config.toml` when it starts, on all platforms. If `XDG_CONFIG_HOME` is set, that directory is used instead of `~/.config`. Start Pure with `--config <path>` to read another file instead, which has to exist. The usual file is optional. If it is missing, Pure uses the defaults. It also does if the file contains an invalid setting, and shows what is wrong in the status bar.

#### Settings:

**caret_affinity** (default: `true`) - Whether the cursor stops on both sides of the edge of a link or an inline style, so that you can choose whether the text you type there belongs to it. Set it to `false` to cross these edges with a single key press:

```toml
caret_affinity = false
```

**spell_language** (default: `"en_US"`) - The language to check the spelling in, for documents that don't have a language of their own. See Spell Checking.

**spell_dictionary** (not set by default) - The path of the Hunspell `.dic` file to use for that language, if Pure doesn't find it by itself. The `.aff` file has to be next to it.

#### Colors:

Pure adapts its colors to the background of the terminal. If it gets that wrong, set **background** to `"dark"` or `"light"`.

**theme** (default: `"default"`) - The colors to use. There are `"catppuccin"`, `"dracula"`, `"gruvbox"`, `"nord"`, `"solarized"`, and `"tokyo-night"`, which look best in a terminal that uses the same theme. You can also put your own into `~/.config/pure/themes/`, or into `/usr/local/share/pure/themes/` for all users:

```toml
theme = "gruvbox"
background = "light"
```

Single colors can be changed in the sections `[colors.dark]` and `[colors.light]`. The README lists all of them:

```toml
[colors.dark]
link = "light-cyan"
```

#### Without Color:

Use `theme = "mono"`, start Pure with `--no-color`, or set the environment variable `NO_COLOR` to turn colors off and only use ASCII characters for the lines in documents:

- The menu bar, the status bar, and the selected entry of a menu are shown in reverse video, and the open menu as a gap in the menu bar. Entries that are not available are dimmed.
- Selected and highlighted text are in reverse video, too. Highlighted text that is selected is underlined instead.
- When searching, all matches are bold and underlined, and the current one is also in reverse video.
- The table or image at the cursor is bold.

---

### Context Menu

**Purpose:** Quick access to formatting options and paragraph types.

**Keyboard Shortcut:** Esc or Ctrl+Space

#### To open the context menu:

Press **Esc** or **Ctrl+Space**.

The context menu appears, showing available formatting options and paragraph types.

#### To navigate the context menu:

- Press **Up/Down** arrow keys to move between menu items
- Press **Enter** to execute the selected action
- Press **Esc** to close the menu without making a change
- Or click an item, or outside of the menu to close it

#### Quick Paragraph Type Changes:

When the context menu is open, you can press a number key to quickly change the current paragraph's type:

- **0** - Text paragraph
- **1** - Heading 1
- **2** - Heading 2
- **3** - Heading 3
- **4** - Heading 4
- **5** - Quote
- **6** - Code block
- **7** - Numbered list
- **8** - Bullet list
- **9** - Checklist
- **Heading 5** and **Heading 6** (no number; select them with the arrow keys)
- **Definition List** - term/definition pairs (no number; select it with the arrow keys)
- **a** - Alert (opens a menu with the kinds of alerts)

#### Nesting:

Below the paragraph types the menu lists the two nesting actions:

- **>** - **Nest…**: pick a container (Quote, Numbered List, Bullet List, Checklist) to nest the paragraph or selection in
- **<** - **Unnest**: lift the paragraph or selection out of its container by one level — shown only when one container encloses the paragraph, or the whole selection
- **w** - **Unwrap**: remove the selected container, but keep what is in it (see “Selecting Blocks”)
- **,** - **Select Outer**: select the block at the cursor, or the one around the selected block
- **.** - **Select Inner**: go back to the block inside the selected one

#### Inline Styles:

- **b** - Bold
- **i** - Italic
- **u** - Underline
- **Shift+C** - Code
- **Shift+H** - Highlight
- **Shift+X** - Strikethrough
- **k** - Edit Link...
- **\\** - Clear Formatting

At the end of the menu are **Cut** (**x**), **Copy** (**c**), and **Paste** (**v**). At a table, a code block, or a checklist item, the first entry edits the table or the language, or checks the item.

#### Additional Information

The context menu is Pure's primary interface for formatting. All formatting features can be accessed through the context menu, making it easy to discover and use features without memorizing complex keyboard shortcuts.

---

### Copy, Cut, and Paste

**Purpose:** Move or duplicate text within a document, or exchange text with other applications through the system clipboard.

**Keyboard Shortcuts:** Ctrl+X (cut), Ctrl+C (copy), Ctrl+V (paste)

#### To copy or cut text:

1. Select the text with the mouse or with Shift plus the cursor keys.

2. Press **Ctrl+C** to copy, or **Ctrl+X** to cut.

The text is stored in Pure's clipboard and is also offered to the system clipboard through your terminal (using the OSC 52 escape sequence, which most modern terminal emulators support; inside tmux, `set-clipboard` must be enabled).

Cut, Copy, and Paste are also available in the Edit menu (F10) and in the context menu (Esc).

#### To paste text:

Press **Ctrl+V**.

The most recently cut or copied text is inserted at the cursor. If text is selected, the pasted text replaces it.

#### To paste text from another application:

Use your **terminal's paste shortcut** — typically Ctrl+Shift+V on Linux and Windows, or Cmd+V on macOS.

For security reasons, terminals do not let applications read the system clipboard, so Ctrl+V inside Pure only reaches text that was cut or copied in Pure itself. Your terminal's own paste shortcut inserts the system clipboard content directly (Pure enables bracketed paste, so multi-line clipboard content is inserted as a single, undoable edit).

#### Additional Information

Within Pure, the clipboard keeps the copied content as document structure, so pasting with **Ctrl+V** restores formatting: inline styles such as bold and italic, paragraph types such as headings, and list structure. The first pasted paragraph flows into the paragraph at the cursor, just like typed text; further paragraphs become paragraphs (or, inside a list, sibling entries) of their own.

Other applications receive the selection as plain text, with paragraphs separated by blank lines. The same applies in the other direction: text pasted via the terminal arrives as plain text, where blank lines become paragraph breaks and single newlines become line breaks within a paragraph.

With nothing selected, Ctrl+C is ignored and Ctrl+X only reports that there is nothing to cut. To exit Pure, use Ctrl+Q.

---

### Cursor Movement

**Purpose:** Navigate through your document efficiently.

#### Character-by-Character Movement:

**Left Arrow** - Move one character to the left
**Right Arrow** - Move one character to the right

#### Word-by-Word Movement:

**Ctrl+Left** - Move to the beginning of the previous word
**Ctrl+Right** - Move to the end of the current or next word

#### Line-by-Line Movement:

**Up Arrow** - Move to the previous line
**Down Arrow** - Move to the next line

#### Beginning and End of Line:

**Home** or **Ctrl+A** - Move to the start of the current visual line
**End** or **Ctrl+E** - Move to the end of the current visual line

#### Page-by-Page Movement:

**PageUp** - Move up one page
**PageDown** - Move down one page

#### Paragraph-by-Paragraph Movement:

**Ctrl+Up** - Move to the start of the paragraph, or of the previous one
**Ctrl+Down** - Move to the start of the next paragraph

#### Additional Information

Word-by-word movement (Ctrl+Left/Right) is especially useful for navigating and editing quickly. The cursor skips over whitespace, and stops at the beginning of a word when moving left and at its end when moving right.

Visual lines may differ from logical paragraphs. A single paragraph can span multiple visual lines due to word wrapping. Home and End move within the visual line, not the entire paragraph.

---

### Definition Lists

**Purpose:** Pair terms with their definitions — a glossary, a set of options and
what they do, a cast list.

**Keyboard Shortcut:** none. Press **Esc** for the context menu and arrow down to
**Definition List**; the digits 0-9 are already spoken for by the other paragraph
types.

#### To create a definition list:

1. Type the term as an ordinary paragraph.

2. Press **Esc**, arrow down to **Definition List**, and press **Enter**. The
   paragraph becomes the list's first term.

3. Press **End**, then **Enter**. Because the term has no definition yet, this
   opens one and moves the cursor into it.

4. Type the definition.

5. Press **Enter** to start the next term, and keep going. Enter alternates
   between the two halves, so a glossary is written straight through without
   touching the menu again.

6. Press **Enter** twice to finish: the first ends the last definition and
   leaves you on an empty term, the second leaves the list and gives you an
   ordinary paragraph below it.

#### To add a second paragraph to a definition:

Press **Ctrl+P** at the end of the definition. (Enter would move on to the next
term; Ctrl+P is the "another paragraph in the same item" key here, exactly as it
is inside a list item.) A definition holds full paragraphs, so anything can go
inside one — another list, a heading, a quote — each keeping its own type.

#### To move a line between the two halves:

**Tab** on a term makes it the last paragraph of the definition above it, and
**Shift+Tab** on a definition makes it the next term. The two are exact
opposites, so you can move a line across and back.

Both take the lines below along, so the list never gets shuffled: Shift+Tab on a
definition that has further paragraphs under it makes those paragraphs the new
term's own definition, and Tab on a term folds that term's definition into the
one above along with it.

#### To give one term several definitions, or one definition several terms:

Press **Enter** at the end of a term to add another term to the same item. For
several definitions, use **Ctrl+P** to add paragraphs to the one definition.

#### To convert a definition list back to regular text:

Position the cursor in the list, press **Esc**, and pick **Definition List**
again. The whole list is dissolved: each term and each definition paragraph
becomes a paragraph of its own, and nothing is lost.

#### To take a single entry out of the list:

Any *other* paragraph type takes that one line out rather than converting the
list. Everything around it stays put; where the cursor sits decides how much
comes with it:

- **On a term**, the term leaves as a paragraph of the type you picked. Other
  terms of the same entry stay behind and keep the definition they head. The
  definition comes out too only when there is no term left to head it — which is
  the usual case, an entry with a single term, so that entry becomes its term and
  its definition as two separate paragraphs.

- **On a definition**, only that content leaves, as a new paragraph of the chosen
  type just below the list. The term stays a term, with an empty definition for
  you to type into.

So **Esc**, **0** on the term of an ordinary entry turns that entry into two plain
paragraphs, while **Esc** and **Definition List** dissolves the entire list.

The list splits around whatever line leaves it, and joins itself back up when the
paragraph between the halves stops separating them — turn that paragraph back into
a definition list, or delete it, and the two halves become one list again.

#### Additional Information

Terms are shown in bold and their definitions are indented beneath them; a term
carries no bullet or number of its own, so the weight and the indent are what set
the two halves apart.

Selecting several paragraphs before converting turns each one into an item of a
single list. A paragraph that has no inline text of its own — a nested list, a
table, a rule — becomes an item with a definition but no term.

Definition lists survive a round trip through HTML (`<dl>`/`<dt>`/`<dd>`) and
Markdown (a term, then `: definition` on the following line). Markdown folds
consecutive term lines into one term, so a multi-term item comes back intact only
from HTML.

Save as `.md`, `.adoc`, or `.html` to keep a definition list. In the other formats,
the terms and definitions become ordinary text.

---

### Delete Text

**Purpose:** Remove characters, words, or paragraphs from your document.

#### To delete the character at the cursor:

Press **Delete**.

The character at the cursor position is removed.

#### To delete the character before the cursor:

Press **Backspace**.

The character immediately to the left is removed.

#### To delete a word forward:

1. Position the cursor at the beginning of or within the word.

2. Press **Ctrl+Delete** or **Alt+Delete**.

Text from the cursor to the end of the word is deleted.

#### To delete a word backward:

1. Position the cursor at the end of or within the word.

2. Press **Ctrl+W**, **Ctrl+Backspace**, or **Alt+Backspace**.

Text from the cursor to the beginning of the word is deleted.

#### To delete a paragraph break:

1. Position the cursor at the end of a paragraph.

2. Press **Delete**.

The paragraph break is removed and the next paragraph merges with the current one.

Alternatively:

1. Position the cursor at the beginning of a paragraph.

2. Press **Backspace**.

The current paragraph merges with the previous one.

#### Additional Information

When you delete a paragraph break between two different paragraph types (for example, merging a heading into a text paragraph), the resulting merged paragraph takes the type of the paragraph where the cursor is positioned.

If you delete text by accident, press **Ctrl+Z** to undo the deletion.

---

### Undo and Redo

**Purpose:** Revert recent edits or re-apply changes you have undone.

**Keyboard Shortcuts:** Ctrl+Z (undo), Ctrl+Y (redo)

#### To undo a change:

Press **Ctrl+Z**.

The most recent edit is reverted and the cursor returns to where the edit happened. Press **Ctrl+Z** repeatedly to step further back through your changes.

#### To redo a change:

Press **Ctrl+Y**.

The most recently undone edit is re-applied.

#### Additional Information

Undo covers all document edits: typing, deleting, paragraph breaks, indenting, paragraph type changes, inline styles, and checklist toggles. Cursor movement and scrolling are not recorded.

Consecutive typing is grouped into a single undo step, as are runs of Backspace or Delete presses. Moving the cursor between edits starts a new step.

Making a new edit after undoing discards the redo history.

---

### Document Format

**Purpose:** Know what is kept when you save a document.

Pure picks the format from the file extension, both when opening and when saving a document.

#### Markdown, AsciiDoc, and HTML

Everything you didn't edit stays exactly as it was in the file, including line breaks, comments, and markup Pure doesn't understand. Only the paragraphs you edited are written anew, also inside of lists and quotes. A table or definition list counts as one paragraph.

- **Markdown:** Markup in the paragraphs you edit is kept, too. Footnotes are numbered in the order the text refers to them. See [Markdown Support](#markdown-support).
- **AsciiDoc:** Sidebars and examples show up as quotes, and included files as links.
- **HTML:** Images are kept in the paragraphs you edit, but other markup Pure doesn't understand is lost there.

Start Pure with `--locked-blocks` to protect parts of an HTML file: elements with the attribute `contenteditable="false"`, such as `<div contenteditable="false">`, are shown in gray, and can only be moved or deleted as a whole. The one the cursor is on is highlighted. If the page starts with one, there is an empty paragraph above it to write in.

#### Other Formats

These are much simpler formats, and always written anew as a whole. Tables, definition lists, footnotes, alerts, and images are turned into plain text, quotes, or links. Headings below level 3 are saved as Heading 3, and code block languages and document properties are dropped. Gemini has no inline styles and no links within a text either.

Pure does not warn you about this, so keep the original when you convert a document.

#### To convert a document:

Choose **Save As...** from the File menu, and give the file the extension of the new format. When converting between Markdown, AsciiDoc, and HTML, only this gets lost:

- The languages of code blocks, in AsciiDoc files
- The alignment of table columns, which only Markdown files store
- Markup Pure doesn't understand

---

### Exit

**Purpose:** Close Pure and return to the terminal.

**Keyboard Shortcut:** Ctrl+Q

#### To exit Pure:

1. Press **Ctrl+Q**.

2. If you have unsaved changes, Pure asks whether to save them.

3. Press **s** to save the changes before exiting, **d** to discard them,
   or **Esc** to keep editing.

If you choose to save, you may be prompted for a filename if the document hasn't been saved before.

#### To exit without being prompted to save:

Ensure you've saved your document with Ctrl+S before exiting. If there are no unsaved changes, Pure exits immediately when you press Ctrl+Q.

#### Additional Information

If you have made changes to your document since the last save, Pure will always give you the opportunity to save before exiting. This prevents accidental loss of work.

Pure works with one document at a time.

---

### Find and Replace

**Purpose:** Find text in the document, and replace it.

**Keyboard Shortcuts:** Ctrl+F, F3 (also in the Edit menu)

#### To find text:

1. Press **Ctrl+F** and type what you are looking for. Pure highlights all matches, and selects the first one after the cursor, which has a different color.

2. Press **Ctrl+N**, **Enter** or **Down** for the next match, and **Ctrl+P** or **Up** for the previous one.

3. Press **Esc** to continue editing. The match stays selected.

**Ctrl+G** or **F3** and **Ctrl+Shift+G** or **Shift+F3** go to the next and previous match, too. The F3 keys also work later on, when the find bar is closed. Letter case only matters if you type capital letters.

#### To replace text:

1. Press **Ctrl+F**, type the text to find, press **Tab**, and type the replacement.

2. Press **Enter** to replace the selected match and go to the next one, or **Ctrl+R** to replace all of them. **Ctrl+N** and **Ctrl+P** go to the next and previous match without replacing anything, and **Ctrl+Z** and **Ctrl+Y** undo and redo replacements.

The new text gets the formatting of the old one. This works in tables, too. Text in markup that Pure does not understand is found, but not replaced.

---

### Headings

**Purpose:** Create hierarchical document structure with headings.

**Keyboard Shortcuts:**

- Esc, then 1 (Heading 1)
- Esc, then 2 (Heading 2)
- Esc, then 3 (Heading 3)
- Esc, then 4 (Heading 4)

#### To create a heading:

1. Type your heading text or position the cursor in an existing paragraph.

2. Press **Esc** to open the context menu.

3. Press **1**, **2**, **3**, or **4** for a heading of this level, or select **Heading 5** or **Heading 6** with the arrow keys.

The paragraph becomes a heading at the selected level.

#### To go to a heading:

Press **Ctrl+G**, or choose **Go to Heading...** from the View menu. It lists all headings of the document. Type to narrow the list down, select a heading with **Up** and **Down**, and press **Enter**.

#### Heading Levels:

**Heading 1** - The highest level, typically used for document titles or major sections.

**Heading 2** - Subsections within major sections.

**Heading 3** to **Heading 6** - Sub-subsections and minor headings.

#### To convert a heading back to regular text:

1. Position the cursor in the heading.

2. Press **Esc**, then press **0**.

The heading becomes a regular text paragraph.

#### Additional Information

Use headings to create a logical document structure. Headings make documents easier to scan and understand.

Headings can contain inline formatting like bold and italic text.

---

### Horizontal Rules

**Purpose:** Mark a thematic break between sections.

**Menu:** Insert > Horizontal Rule. There is no keyboard shortcut.

#### To insert a horizontal rule:

1. Position the cursor where the break belongs.

2. Press **Alt+I** (or **F10** and arrow to Insert) to open the Insert menu.

3. Arrow down to **Horizontal Rule** and press **Enter**.

The cursor continues in the block *below* the new rule, so you can keep typing.

#### To remove a horizontal rule:

Position the cursor on the rule and press **Backspace** or **Delete**. Backspace
at the start of the block below a rule, and Delete at the end of the block above
one, remove it too.

#### Additional Information

A rule is a block in its own right, not a piece of text: the cursor can rest on
it, but there is nothing in it to type into, and the paragraph types in the
context menu are disabled while it does.

The rule is always placed at the top level of the document. Inserting one from
inside a list item or a quote puts it after that whole list or quote rather than
splitting it; inserting one mid-paragraph splits the paragraph around it.

In the terminal a rule is drawn as a centered `───── • ─────` ornament. In
Markdown it is written as `---`, and in HTML as `<hr>`.

---

### Insert Text

**Purpose:** Add text to your document.

#### To insert text:

1. Position the cursor where you want to add text.

2. Type your text.

By default, Pure is in Insert mode. New text is inserted at the cursor position, and existing text moves to the right.

#### Automatic Word Wrapping:

You don't need to press Enter at the end of each line. Pure automatically wraps text to the next line when the current line fills. This is called word wrapping.

Press Enter only when you want to start a new paragraph.

#### To insert a newline within a paragraph:

Press **Shift+Enter** or **Ctrl+Enter**.

This creates a new line within the current paragraph without starting a new paragraph.

#### To indent with Tab:

**Tab** and **Shift+Tab** are dedicated to list and paragraph structure — they do
not insert whitespace. **Tab** nests a list item one level deeper, or nests a
paragraph into the container above it; **Shift+Tab** lifts a paragraph out of its
container one level. Inside a definition list the pair switches a line between
the two halves instead (see “Definition Lists”). See “Indent and Unindent
Paragraphs” and “Lists”.

#### To insert a paragraph break:

Press **Enter** or **Return**.

This creates a new paragraph, or a new item in a list.

#### To insert a paragraph into the same list item:

Press **Ctrl+P**.

This adds another paragraph to the list item, quote, or definition the cursor is in, while **Enter** starts a new list item.

#### Additional Information:

Pure always operates in Insert mode. There is no Typeover mode where new text replaces existing text.

---

### Indent and Unindent Paragraphs

**Purpose:** Restructure paragraphs by nesting them under container blocks or lifting them back to the surrounding level.

#### To indent a paragraph:

1. Position the cursor in the paragraph you want to nest.
2. Ensure the paragraph directly above is a container (quote, numbered list, bullet list, or checklist).
3. Press **Tab** or **Ctrl+]**.

The paragraph is moved under the preceding container. Quotes receive the paragraph as an additional child, and lists receive it as a new list item appended to the existing list.

#### To unindent a paragraph:

1. Position the cursor anywhere inside the paragraph you want to lift out.
2. Press **Shift+Tab**, or **Esc** followed by **<**.

The paragraph is taken out of its parent container and inserted as a sibling immediately after that container. This works for list items **and** for paragraphs inside a quote.

#### Additional Information

- Tab and Shift+Tab do nothing when the move would not be structurally valid, and the formatting menu leaves **Unnest** out altogether rather than greying it out.
- Indent and unindent work at any nesting depth, making it easy to reorganize complex hierarchies of quotes and lists without cutting and pasting content.

---

### Wrapping and Nesting

**Purpose:** Nest paragraphs inside a new container, or lift them back out.

Pure distinguishes **leaf** paragraphs (text, headings, code) from **container**
paragraphs (quotes and lists). Two entries in the formatting menu, listed directly
below the paragraph types, move a paragraph between the two:

**Nest… (Esc, then >)**

Puts the current paragraph or list item inside a **new** container you pick from a
short submenu (Quote, Numbered List, Bullet List, Checklist). If something is
selected, this is about all the paragraphs or items it is in. The inner paragraphs
keep their types, so nesting a heading in a quote gives you a quoted heading, and
nesting several paragraphs gives you one quote (or one list item) that holds them
all. A checklist gets an item for each. Checklist items can only hold text, so
**Checklist** is not available for anything but plain paragraphs.

List items stay list items: nesting the second of three in a quote splits the list
around a quote with that item in it.

**Unnest (Esc, then <)**

Takes the current paragraph, or everything that is selected, out of its container by
one level. It is the same as **Shift+Tab**, and neither does anything if the
selected paragraphs are in different containers.

#### Selecting Blocks

To do something with an entire quote, list, or list item, select it first:

- **Select Outer (Esc, then ,)** selects the paragraph or list item at the cursor. Use
  it again to select the item, list, or quote around it, and so on.
- **Select Inner (Esc, then .)** goes back down, one level at a time, until nothing is selected.
- **Ctrl+Up** and **Ctrl+Down** select the previous or next block in the same
  container.

The status bar shows the selected block in brackets, such as
`Quote > [Unordered List] > Text`. Moving the cursor ends the selection. Until then,
these are about the block as a whole:

- **Alt+Up** and **Alt+Down** move it.
- **Ctrl+X**, **Ctrl+C**, **Backspace**, and **Delete** cut, copy, or delete it.
- **Tab**, **Shift+Tab**, **Nest…**, and **Unnest** change what it is in.
- **Esc**, then **5**, **7**, **8**, or **9** turns a container into a quote, numbered
  list, bullet list, or checklist. A checklist is not available if something in there
  would be lost.
- **Unwrap (Esc, then w)** removes a container, but keeps what is in it.

#### Additional Information

- A container that holds a single line of text behaves like a leaf when you press a paragraph-type number: the type shown at the right of the status-bar breadcrumb is the one those shortcuts change.
- Repeat **Unnest** to climb out one level at a time.

---

### Lists, Ordered and Unordered

**Purpose:** Create structured lists of items.

**Keyboard Shortcuts:**

- Esc, then 7 (Numbered/Ordered list)
- Esc, then 8 (Bullet/Unordered list)

#### To create a bullet list:

1. Position the cursor where you want the list to begin.

2. Press **Esc** to open the context menu.

3. Press **8** to change to a bullet list item.

4. Type the text for your first item.

5. Press **Enter** to create another list item.

6. Repeat steps 4-5 for each item.

#### To create a numbered list:

1. Position the cursor where you want the list to begin.

2. Press **Esc** to open the context menu.

3. Press **7** to change to a numbered list item.

4. Type the text for your first item.

5. Press **Enter** to create another numbered item.

6. Repeat steps 4-5 for each item.

#### To end a list:

Press **Enter** at the end of your last list item to create a new item, and **Enter** again to turn it into a regular text paragraph.

The list ends and you can continue with regular text.

#### To convert between list types:

1. Position the cursor in any list item.

2. Press **Esc** and select the new list type (7 for numbered, 8 for bullet).

The entire list converts to the new type.

#### Additional Information:

Lists can be nested (lists within lists). Position your cursor in a list item and create nested content as needed.

List items can contain multiple paragraphs. Use **Shift+Enter** to create line breaks within an item, and **Ctrl+P** to add a paragraph to it.

Adjacent lists of the same type are automatically merged. To create separate lists, place a non-list paragraph between them.

---

### Markdown Support

**Purpose:** Import and export Markdown documents.

Pure shows Markdown files as formatted text. When you save one, only the paragraphs you edited are written anew, and the rest of the file stays exactly as it was.

#### To open a Markdown file:

```
pure document.md
```

#### To export to Markdown:

Choose **Save As...** from the File menu, and give the file the extension `.md`.

#### Supported Markdown Features:

**Headings**
`#` → Heading 1
`##` → Heading 2
`###` → Heading 3
`####` → Heading 4
`#####` → Heading 5
`######` → Heading 6

**Emphasis**
`**bold**` or `__bold__` → Bold
`*italic*` or `_italic_` → Italic

**Lists**
`- item` or `* item` → Bullet list
`1. item` → Numbered list
`- [ ] item` → Unchecked checklist item
`- [x] item` → Checked checklist item

**Code**
`` `code` `` → Inline code
` ```code block``` ` → Code block

**Quotes**
`> quoted text` → Block quote

**Links**
`[text](url)` → Hyperlink

**Other**
Tables, images, footnotes, alerts such as `> [!NOTE]`, definition lists (a term, then `: definition` on the next line), and horizontal rules (`---`)

#### To insert or edit an image:

Choose **Image...** from the Insert menu, and enter the path or URL of the image and a text that describes it. An image is shown as **▣** and its text. This also works in HTML files.

The text can be edited, selected, copied, and pasted like any other. The image is highlighted while the cursor is in it, and keeps growing when you type at its end. Press **→** once more to continue behind it. Deleting the **▣** removes the whole image.

To change the path, or to add a text to an image that has none, move the cursor to the image and press **Ctrl+K**. If the image is inside of a link, there is one position in front of the link and another one in the link, right next to the image, and the same goes for the end. The status bar shows where you are: **Ctrl+K** edits the image if it says **Link > Image**, and the link if it says just **Link**, or when you are right outside of the link. Text you type goes to that side as well. This works for all links: press **→** at the end of the text to get out of the link, or type to extend it. **End** always goes behind the link.

#### To add a footnote:

Press **F4** where the reference belongs, type the text of the footnote, and press **Enter**. **Esc** discards it. All footnotes are listed in gray below the end of the document, where the cursor can't get. They are numbered in the order the text refers to them, and the text shows these numbers, such as ¹. When you save a changed Markdown or HTML file, the footnotes in it get the same numbers and order, even if they had names before. With the cursor next to a number, **F4** shows the text of the footnote and lets you change it. Without any text, the reference is removed. This works in Markdown, AsciiDoc, and HTML files, and the text can contain markup such as `*italic*` in Markdown or `*bold*` in AsciiDoc. In HTML files, it is Markdown, too, unless the footnote contains something that only HTML has.

A footnote with several paragraphs is applied with **Ctrl+S**, as **Enter** starts a new line there.

In Markdown and HTML files, the text of new footnotes is saved in front of the next heading, or at the end of the document if there is none. If the file has all its footnotes at the end, new ones go there, too. In a file that already has footnotes, the same places are used, in the new order. A footnote is removed along with the last reference to it. One that nothing refers to in the file is kept, and is at the end of the list.

#### To make an alert:

Press **Esc**, then **a**, or choose **Alert...** from the Format menu, to turn the current paragraph or quote into a note, tip, important note, warning, or caution. The same menu changes the kind of an alert. To turn it into an ordinary quote, press **Esc**, then **5**, with the cursor in a paragraph that is not in a list. Its kind is shown as a title above the text, which is not part of the text itself, and as the color of the bar on the left. The status line shows it, too. This works in Markdown, AsciiDoc, and HTML files.

#### To edit other markup:

HTML is shown in gray and can only be selected as a whole. To change one, move the cursor next to it and choose **Edit Markup...** from the Format menu. **Ctrl+S** applies the changes, **Esc** discards them.

#### Limitations:

HTML in a Markdown file is only shown as its source. Underlined text is written as `<u>`, as Markdown has no markup for it.

The paragraphs you edit are written in Pure's own style, so their lines can be wrapped differently than before.

---

### Document Properties

**Purpose:** Edit information about a document that is not part of its text, such as its title, author, or tags.

**Location:** File menu, **Document Properties...**

Each property has a name and a value. You can use any names you like. Where they are stored depends on the format:

- **Markdown:** the YAML front matter at the top of the file
- **AsciiDoc:** the attributes in the header, for example `:lang: en`
- **HTML:** the `<title>` and `<meta name="...">` elements in the head of the page

The other formats have no place for properties, which are lost when you save a document in them.

#### To edit the properties:

1. Choose **Document Properties...** from the File menu.
2. Press **Tab** and **Shift+Tab** to move between names and values, and **Up** and **Down** to move between properties.
3. To add a property, fill in the empty row at the end. To remove one, press **Ctrl+D**.
4. Press **Enter** to apply your changes, or **Esc** to discard them.

The file itself is changed when you save the document. Properties you didn't edit stay exactly as they were, and so do comments.

#### Additional Information:

Values are plain text. In Markdown files, new values that look like a number, `true`, `false`, or a list such as `[travel, summer]` are saved as such, because most site generators expect that. A value that already was text stays text.

Some front matter uses YAML features that Pure can't edit safely. In this case, the dialog says so, and the front matter is left alone.

---

### Menu Bar

**Purpose:** Access all of Pure's commands through drop-down menus, in the style of classic DOS applications.

**Keyboard Shortcut:** F10, or Alt plus the highlighted letter of a menu

The menu bar stays hidden while you write. When activated, it appears at the top of the screen with these menus:

- **File** - New (Ctrl+N), Open... (Ctrl+O), Save (Ctrl+S), Save As..., Document Properties..., Quit (Ctrl+Q)
- **Edit** - Undo (Ctrl+Z), Redo (Ctrl+Y), Cut (Ctrl+X), Copy (Ctrl+C), Paste (Ctrl+V), Select All (Ctrl+Shift+A), Select Outer (Esc ,), Select Inner (Esc .), Move Up (Alt+Up), Move Down (Alt+Down), Find and Replace... (Ctrl+F), Find Next (F3), Check Links...
- **Insert** - Line Break (Ctrl+J), Sibling Paragraph (Ctrl+P), Horizontal Rule, Table... (F2), Image..., Footnote (F4)
- **Format** - Formatting Menu (Esc or Ctrl+Space), Bold (Ctrl+B), Italic (Ctrl+I, or Esc I), Underline (Ctrl+U), Alert... (Esc A), Code Language..., Edit Markup...
- **View** - Reveal Codes (F9), Go to Heading... (Ctrl+G)
- **Tools** - Check Spelling... (F7), Language...

#### To open the menu bar:

Press **F10**. The menu bar appears with the File menu highlighted.

Alternatively, press **Alt** plus a menu's highlighted letter (for example, **Alt+F** for File or **Alt+E** for Edit) to open that menu's drop-down directly.

#### To navigate the menus:

- Press **Left/Right** arrow keys to move between menus
- Press **Down**, **Up**, or **Enter** to open the highlighted menu
- Press **Up/Down** arrow keys to move between items in an open menu
- Press **Enter** to execute the selected item
- Press **Esc** or **F10** to close the menu bar without making a choice
- Or click a menu or an item, or anywhere else to close the menu bar

#### Additional Information

Each menu item shows its keyboard shortcut on the right, making the menu bar a convenient way to discover and learn Pure's shortcuts.

Items that are not currently available appear dimmed.

The View menu shows a checkmark next to Reveal Codes while the mode is enabled.

---

### Mouse Support

**Purpose:** Use your mouse or trackpad to navigate, select, and scroll through documents.

Pure provides comprehensive mouse support, allowing you to work with your documents using both keyboard shortcuts and mouse interactions.

#### To position the cursor with the mouse:

Click anywhere in your document. The cursor moves to the clicked position.

#### To select text with the mouse:

1. Click and hold at the starting position.

2. Drag the mouse to the end of the text you want to select.

3. Release the mouse button.

Dragging to the first row or below the last one scrolls the document. To select more text than fits on the screen, you can also click at one end, scroll, and hold **Shift** while clicking at the other end. Some terminals use Shift for their own selection and do not pass these clicks on.

The selected text is highlighted and can be formatted using the context menu.

#### To select a word:

Double-click on any word.

The entire word is selected instantly, making it easy to apply formatting or replace the word.

#### To select a paragraph:

Triple-click anywhere in a paragraph.

The entire paragraph is selected, allowing you to quickly format or replace large blocks of text.

#### To scroll through your document:

Use your mouse wheel or trackpad scrolling gestures to move up and down through your document.

Scrolling moves the viewport without changing the cursor position, allowing you to browse through your document while keeping your current editing position.

#### Working with selections:

Once text is selected, you can:

- Press **Esc** to open the context menu and apply formatting (bold, italic, etc.)
- Press **Ctrl+C** or **Ctrl+X** to copy or cut the selection to the clipboard
- Type new text or press **Ctrl+V** to replace the selection
- Press **Delete** or **Backspace** to remove the selected text
- Use arrow keys to deselect and position the cursor

#### Additional Information:

Mouse support in Pure works alongside keyboard shortcuts. You can seamlessly switch between mouse and keyboard as needed for your workflow.

Mouse support includes:

- **Click** - Position cursor
- **Click and drag** - Select text
- **Shift+click** - Extend the selection
- **Double-click** - Select word
- **Triple-click** - Select paragraph
- **Scroll** - Navigate through document

Selection boundaries respect formatting structure. When you select text, you can see exactly what will be affected by formatting changes, especially when used with Reveal Codes mode (F9).

---

### Move Paragraphs

**Purpose:** Change the order of paragraphs and list items.

**Keyboard Shortcuts:** Alt+Up, Alt+Down (also in the Edit menu)

Press **Alt+Up** or **Alt+Down** to move the paragraph at the cursor. If several paragraphs are selected, they move together. List items take their nested items along, and leave the list when they are moved past its end.

---

### New Document

**Purpose:** Start a new, untitled document.

**Keyboard Shortcut:** Ctrl+N

#### To start a new document:

1. Press **Ctrl+N**, or choose **New** from the File menu.

2. If the current document has unsaved changes, Pure asks whether to save them. Press **s** to save them first, **d** to discard them, or **Esc** to keep editing.

The new document is untitled — the status line shows "Untitled" — and is not connected to any file yet. Pressing **Ctrl+S** opens the Save As dialog to ask for a name.

#### Additional Information:

Starting Pure without a filename argument (`pure`) begins with an untitled document in the same way.

---

### Newlines and Paragraph Breaks

**Purpose:** Control document structure by inserting newlines and paragraph breaks.

Pure distinguishes between newlines (line breaks within a paragraph) and paragraph breaks (which create new paragraphs).

#### To insert a paragraph break:

Press **Enter** or **Return**.

A new paragraph is created. In a list, this is a new item, and in a quote, it is another paragraph of the quote. Press **Enter** again to leave the list or quote. After a heading or a code block, you get a text paragraph.

#### To insert a newline within a paragraph:

Press **Shift+Enter** or **Ctrl+Enter**.

A line break is inserted in the current paragraph. This moves the cursor to a new line but doesn't create a new paragraph.

Use newlines when you want to break a line in the middle of a paragraph, such as:

- Line breaks in poetry or lyrics
- Breaking long list items into multiple lines
- Formatting addresses

#### To insert a paragraph into the same list item:

Press **Ctrl+P**.

This creates a new paragraph next to the current one. If you are in a list item, **Enter** starts a new item, while **Ctrl+P** adds a paragraph to the same one.

#### Additional Information:

Understanding the difference between newlines and paragraph breaks is key to mastering Pure.

In Markdown:

- Paragraph breaks are blank lines
- Newlines are two spaces at the end of a line followed by a line break

In Reveal Codes mode (F9), you can see exactly where paragraph breaks occur in your document structure.

---

### Open a Document

**Purpose:** Load an existing document for editing.

#### To open a document when starting Pure:

```
pure filename.md
```

Pure starts and loads the specified document.

#### To open a document from within Pure:

1. Press **Ctrl+O**, or choose **Open...** from the File menu.

2. Type the path to the document. Press **Tab** to complete it like in a shell, or pick an entry from the listing with the **Up/Down** arrow keys — selecting a directory with **Enter** descends into it.

3. Press **Enter** to open the document, or **Esc** to cancel.

#### To open a document by dropping it:

Drag a file onto the terminal window and drop it. If you drop several files, Pure opens the first one. This needs a terminal that pastes the path of the file; see "Terminal Compatibility" in the README.

If the current document has unsaved changes, Pure asks whether to save them first. Press **s** to save them, **d** to discard them, or **Esc** to keep editing.

#### Supported File Types:

- **Markdown** (.md, .markdown, .mkd, .mdown, .mdtxt)
- **AsciiDoc** (.adoc, .asciidoc, .asc)
- **HTML** (.html, .htm, .xhtml)
- **Gemini** (.gmi, .gemini)
- **FTML** (.ftml), a small subset of HTML

#### Additional Information:

If the file doesn't exist, Pure creates a new empty document with the specified filename. This allows you to start a new document simply by specifying a filename that doesn't exist yet.

Pure determines the file format by the file extension (case doesn't matter). Files with any other extension, or with no extension at all, are refused with an error.

If a file's contents don't match its extension, Pure may display an error or show unexpected results.

---

### Paragraph Types

**Purpose:** Change the type and formatting of paragraphs.

Pure documents are composed of paragraphs, and each paragraph has a type that determines its structure and appearance.

#### Available Paragraph Types:

**Text** (Esc, 0) - Regular body paragraphs

**Heading 1** (Esc, 1) - Major section headings

**Heading 2** (Esc, 2) - Subsection headings

**Heading 3** (Esc, 3) - Minor headings

**Heading 4** (Esc, 4), **Heading 5**, and **Heading 6** - For even smaller sections. Only Markdown, AsciiDoc, and HTML files have them, the other formats save them as Heading 3.

**Quote** (Esc, 5) - Block quotations

**Code Block** (Esc, 6) - Preformatted code

**Numbered List** (Esc, 7) - Ordered list items

**Bullet List** (Esc, 8) - Unordered list items

**Checklist** (Esc, 9) - Task items with checkboxes

**Definition List** (Esc, then arrow down to it) - Terms paired with their
definitions. Every digit is already taken by the types above, so this one has no
number of its own; pick it from the menu instead.

#### To change a paragraph type:

1. Position the cursor in the paragraph you want to change.

2. Press **Esc** to open the context menu.

3. Press the number corresponding to the desired type (see list above).

The paragraph immediately changes to the new type.

#### Additional Information:

When you change a paragraph type, the text content is preserved but the structural formatting changes.

Some paragraph types have special behaviors:

- **Lists** automatically create new list items when you press Enter
- **Headings** typically display in larger or bold text
- **Code blocks** preserve exact spacing and use monospaced fonts
- **Quotes** may be visually indented

Changing between list types (numbered, bullet, checklist) converts the entire list, not just the current item.

Changing from a list type to a non-list type (like text or heading) may restructure nested content.

---

### Quotes

**Purpose:** Format block quotations.

**Keyboard Shortcut:** Esc, then 5

#### To create a quote:

1. Position the cursor where you want the quote.

2. Press **Esc** to open the context menu.

3. Press **5** to change to a quote paragraph.

4. Type the quoted text.

5. Press **Enter** to add another paragraph to the quote.

6. To end the quote, press **Enter** again.

#### To convert existing text to a quote:

1. Position the cursor in the paragraph you want to quote.

2. Press **Esc**, then press **5**.

The paragraph becomes a quote. Converting a heading this way turns it into a
plain quote (the heading style is dropped), the same way converting to a list
turns a heading into a plain list item. If you instead want to keep the heading
and place it *inside* a quote, use **Nest…** (see “Wrapping and Nesting”).

A quote that holds a single line of text behaves like an ordinary paragraph when
you change its type: on such a quote, **Esc 0** turns it back into plain text,
**Esc 2** into a heading, and **Esc 8** into a bullet — so the paragraph-type
shortcuts round-trip cleanly.

#### Additional Information:

Block quotes are typically used for:

- Quotations from other sources
- Excerpts from documents
- Highlighted or offset text

In Markdown, quotes appear with `>` at the beginning of each line.

Quotes can contain inline formatting (bold, italic, etc.) and can span multiple paragraphs.

---

### Reveal Codes

**Purpose:** Display the underlying structure and formatting of your document.

**Keyboard Shortcut:** F9

Reveal Codes mode shows the internal structure of your document, making formatting boundaries and styles visible. This is especially useful when you need to understand exactly where formatting begins and ends.

#### To toggle Reveal Codes:

Press **F9**.

The display changes to show formatting codes alongside your text.

Press **F9** again to return to normal editing mode.

#### What You See in Reveal Codes:

In Reveal Codes mode, inline styles appear as visible tags in your document:

- `[Bold>` and `<Bold]` - Bold formatting boundaries
- `[Italic>` and `<Italic]` - Italic formatting boundaries
- `[Underline>` and `<Underline]` - Underline boundaries
- `[Code>` and `<Code]` - Inline code boundaries
- `[Highlight>` and `<Highlight]` - Highlight boundaries
- `[Strikethrough>` and `<Strikethrough]` - Strikethrough boundaries
- `[Link>` and `<Link]` - Link boundaries
- `[Image>` and `<Image]` - Around the text of an image, or just `[Image]` if there is none

#### Using Reveal Codes:

Reveal Codes helps you:

**Understand Formatting** - See exactly where styles start and end

**Fix Formatting Problems** - Identify unwanted or incorrect formatting

**Edit Precisely** - Position your cursor exactly at formatting boundaries

#### To edit in Reveal Codes mode:

You can edit text normally while in Reveal Codes mode. The visible codes help you see exactly where you're inserting text and what formatting will apply.

To position your cursor at a specific formatting boundary, use the arrow keys to navigate to the code markers.

#### Additional Information:

Reveal Codes is inspired by WordPerfect's famous Reveal Codes feature, which allowed users to see and edit the underlying formatting codes in their documents.

The codes look the same in all file formats. They are not the markup in the file.

---

### Save a Document

**Purpose:** Write your document to disk.

**Keyboard Shortcut:** Ctrl+S

#### To save a document:

1. Press **Ctrl+S**.

2. If the document is untitled (started without a filename or via File > New), the Save As dialog opens.

3. Type a filename — **Tab** completes the path like in a shell — and press **Enter**.

The document is saved to disk.

#### To save with a new name:

1. Choose **Save As...** from the File menu (**Alt+F**).

2. Edit the suggested path in the file dialog. Press **Tab** to complete a path like in a shell, or pick a directory or file from the listing with the **Up/Down** arrow keys.

3. Press **Enter** to save, or **Esc** to cancel.

If the chosen name already belongs to another file, Pure asks you to press Enter a second time before overwriting it.

#### Filename Extensions:

The extension picks the format: `.md` for Markdown, `.adoc` for AsciiDoc, `.html` for HTML, `.gmi` for Gemini, and `.ftml` for FTML. A name with any other extension, or none, is refused and the document is not saved.

#### Additional Information:

To convert a document, save it with a different extension. See [Document Format](#document-format) for what gets lost.

If another program changed the file since you opened it, Pure asks before it overwrites these changes.

Pure saves documents with proper UTF-8 encoding, ensuring international characters are preserved correctly.

Your document is only saved when you ask for it. Every few seconds, Pure keeps unsaved changes in a recovery file, though. If Pure or your computer crashes, or the terminal is closed, it offers to recover them the next time you open the document. For untitled documents, start Pure without a filename. Recovery files are in `~/.local/state/pure/recovery` and are removed once you save or discard the changes.

---

### Tables

**Purpose:** Change or delete a table, or insert a new one.

**Keyboard Shortcut:** F2 (also in the Insert menu)

A table is highlighted while the cursor is on it. Its text cannot be typed into directly, but is edited in a dialog.

#### To edit a table:

1. Move the cursor to the table and press **F2**, or double-click it.

2. Go to a cell with **Tab**, **Shift+Tab**, **Up**, and **Down**, and edit its text at the bottom of the dialog. Styles and links are written as in Markdown, for example `**bold**`. **Tab** in the last cell adds a row.

3. Press **Ctrl+S** to apply the changes, or **Esc** to discard them.

#### To add or remove rows and columns:

**Alt+Up** / **Alt+Down** - Add a row above/below the cell

**Alt+Left** / **Alt+Right** - Add a column left/right of the cell

**Ctrl+D** - Delete the row

**Ctrl+K** - Delete the column

#### To align a column:

Press **Ctrl+L** to switch the column of the cell between no alignment, left, center, and right. The dialog shows the current one in its top right corner. This is only possible in Markdown files, as the other formats don't save the alignment.

#### To delete a table:

Move the cursor to the table and press **Delete**, or press **Backspace** at the start of the paragraph below it. A table behaves like a paragraph with a single character, so **Backspace** on the table itself deletes the last character of the paragraph above, or that paragraph if it is empty.

#### To insert a table:

Press **F2** outside of a table. At the start of a paragraph, the new table is placed above it, and at the end below it. In the middle, the paragraph is split, with the table in between. An empty paragraph is replaced.

Lists and quotes are not split: the table is placed above when the cursor is at the very start, and below otherwise.

---

### Spell Checking

**Purpose:** Find and correct misspelled words in your document.

**Keyboard Shortcut:** F7

Pure checks your document against a spelling dictionary and walks you through
every word it doesn't recognize, one at a time, from the cursor on. At the end of
the document, it goes on from the top until everything is checked. If there is a
selection, only that is checked.
American English is built in — nothing to install.

#### To check spelling:

Press **F7** (or choose **Check Spelling...** from the **Tools** menu).

Pure stops at the first word it doesn't know, selects it in your document, and
opens the Check Spelling dialog:

```
┌Check Spelling — 2 remaining─────────────────────────en_US┐
│Not in dictionary: essentails                             │
│  Pack the essentails before the long trip …              │
│──────────────────────────────────────────────────────────│
│Change to: essentials                                     │
│  essentials                                              │
│  essential                                               │
│  entails                                                 │
│  entrails                                                │
│──────────────────────────────────────────────────────────│
│[ Replace ]  [ Replace All ]  [ Add to Dictionary ]       │
│[ Ignore ]   [ Ignore All ]   [ Close ]                   │
│Enter: replace  ^R: all  ^N/^P: next/prev  Esc: close     │
└──────────────────────────────────────────────────────────┘
```

The title tells you how many flagged words are left, the second line shows the
word in its sentence, and **Change to** holds the correction that Replace will
insert — the best suggestion, preselected.

#### To choose a correction:

Press **Up** or **Down** to pick a different suggestion; the Change to field
follows your choice. To use a word the dictionary didn't suggest, simply type
or paste it: the field is a text field, with Left/Right, Home/End, Backspace, and
Delete all working as usual.

Then press **Enter** to replace the word and move on to the next one, or **Ctrl+R** to
replace all occurrences of it that are left.

To leave a word as it is, press **Ctrl+N** to go to the next one, or **Ctrl+P** to go
back to the previous one. That also gets you to words you ignored before, and to those
above the place where you started.

#### The commands:

**Replace** (Enter) - Correct this occurrence with the text in Change to.

**Replace All** (Ctrl+R) - Correct this occurrence and all others of the same word
that are left. Words you have already passed are left alone.

**Ignore** (Ctrl+N) - Leave the word as it is and move on.

**Ignore All** - Leave this word alone for the rest of the session; Pure stops
flagging it until you quit.

**Add to Dictionary** - Remember the word permanently. It is appended to your
personal word list at `~/.config/pure/dictionary.txt` (one word per line, which
you can edit by hand) and accepted in every future session.

**Close** (Esc) - Stop the pass. Everything you already corrected stays
corrected.

Press **Tab** (or **Shift+Tab**) to move between the Change to field and the
buttons; the highlighted button is the one Enter or Space activates. The mouse works,
too: click a suggestion to pick it, or a button to activate it.

Press **Ctrl+Z** to take back your last decision, whether that was a correction or a
word you ignored or added to the dictionary, and to review the word again.

When everything is checked, the dialog closes, the cursor returns to where it was, and
the status line reports what was done — for example `Spell check complete — 2 replaced,
1 ignored`.

#### What Pure does not check:

To keep the pass focused on prose, Pure skips:

- Code blocks and inline code
- HTML tags and other markup Pure doesn't understand
- URLs, e-mail addresses, file names, paths, version numbers, options such as
  `--help`, and #hashtags
- Anything with digits in it, such as 2nd or 16px
- Words in ALL CAPS (acronyms such as FTML or TUI, and several PDFs)
- Identifiers with an interior capital, like `wrapWidth`
- Single letters

#### Additional Information:

A correction keeps the formatting of the word it replaces: fixing a bold word
leaves it bold, and fixing a word inside a link leaves the link intact.

Each Replace — or Replace All, however many words it changed — is a single undo
step, so **Ctrl+Z** takes back a correction you didn't mean to make.

Tables and footnotes are checked as well. For a word in a footnote, the cursor goes to
where the text refers to it.

#### To check another language:

Choose **Language...** from the **Tools** menu, and pick the language. Type to narrow
down the list. The dictionaries you already have come first, then those Pure can
download. For these, it shows the size and the license, and asks before it goes online.
The status line shows how far the download is, and you can go on writing meanwhile.

The dictionaries come from <https://github.com/wooorm/dictionaries>, and are put in
`~/.config/pure/dictionaries/`. To remove one, delete its files there.

You can also install a Hunspell dictionary yourself, which is an `.aff` and a `.dic`
file with the same name. Put both in that directory, named after the language, for
example `de_DE.aff` and `de_DE.dic`. Dictionaries your package manager installed work,
too: Pure also looks in `$DICPATH` and in the usual system directories
(`/usr/share/hunspell`, `/usr/share/myspell`, `/opt/homebrew/share/hunspell`,
`~/Library/Spelling`, and similar).

Pure remembers the language of each document, without changing the file. For documents
you haven't picked one for, it uses the `lang` property of the document, if there is
one, or else the language in your configuration file at `~/.config/pure/config.toml`:

```toml
spell_language = "de_DE"
```

If there is no dictionary for the language yet, F7 offers to download it, or tells you
where to put one if Pure doesn't know any.

---

## Keyboard Shortcuts Reference

### Navigation

**Left** / **Right** - Move cursor character by character

**Ctrl+Left** / **Ctrl+Right** - Move cursor word by word

**Up** / **Down** - Move cursor line by line

**Home** / **Ctrl+A** - Move to start of visual line

**End** / **Ctrl+E** - Move to end of visual line

**Ctrl+Home** / **Ctrl+End** - Move to start/end of document

**Ctrl+G** - List all headings and go to one of them

**Ctrl+F** - Find and replace

**F3** / **Shift+F3** - Go to the next/previous match

**Ctrl+Shift+A** - Select everything

**PageUp** / **PageDown** - Move up/down by one page

**Ctrl+Up** / **Ctrl+Down** - Move to the previous/next paragraph, or select the previous/next block if one is selected

**Esc**, then **,** / **.** - Select the block around the cursor or the selection / go back

### Editing

**Enter** - Insert paragraph break

**Shift+Enter** / **Ctrl+Enter** - Insert newline within paragraph

**Ctrl+J** - Insert newline character

**Ctrl+P** - Insert a continuation paragraph in the current list item / quote /
definition

**Tab** / **Ctrl+]** - Indent (nest a list item deeper, or a paragraph into the container above)

**Shift+Tab** - Unindent (lift a paragraph out of its container one level)

**Alt+Up** / **Alt+Down** - Move the current or the selected paragraphs up/down

**Backspace** - Delete character before cursor

**Delete** - Delete character after cursor

**Ctrl+W** / **Ctrl+Backspace** / **Alt+Backspace** - Delete word backward

**Ctrl+Delete** / **Alt+Delete** - Delete word forward

**Ctrl+B** / **Ctrl+I** / **Ctrl+U** - Bold/italic/underline (where the terminal reports Ctrl+I as Tab, use **Esc**, then **i**)

**F2** - Edit the table, or insert one

**F4** - Insert or edit a footnote

**Ctrl+K** - Edit the link, image, or code block language at the cursor, or insert a link

**Ctrl+Z** - Undo last change

**Ctrl+Y** / **Ctrl+Shift+Z** - Redo last undone change

### File Operations

**Ctrl+N** - New untitled document

**Ctrl+O** - Open document

**Ctrl+S** - Save document

**Ctrl+Q** - Quit editor

### Context Menu

**Esc** / **Ctrl+Space** - Open/close context menu

**Up** / **Down** - Navigate menu items

**Enter** - Execute selected menu action

**>** - Nest the paragraph or selection in a new container (opens a submenu)

**<** - Unnest the paragraph or selection by one level

### Paragraph Types (from Context Menu)

**0** - Text paragraph

**1** - Heading 1

**2** - Heading 2

**3** - Heading 3

**4** - Heading 4

**5** - Quote

**6** - Code block

**7** - Numbered list

**8** - Bullet list

**9** - Checklist

**a** - Alert (opens a menu)

**Heading 5**, **Heading 6**, **Definition List** - no number; arrow down to them in the context menu

### Menu Bar

**F10** - Open/close the menu bar

**Alt+F / Alt+E / Alt+I / Alt+O / Alt+V / Alt+T** - Open the File, Edit, Insert, Format, View, or Tools menu

**Left** / **Right** - Move between menus

**Up** / **Down** - Move between menu items

**Enter** - Execute selected menu item

**Esc** - Close the menu bar

### Special Features

**F9** - Toggle Reveal Codes

**F7** - Check spelling (in the dialog: **Enter** replaces, **Ctrl+R** replaces all,
**Ctrl+N/Ctrl+P** goes to the next/previous word, **Up/Down** picks a suggestion,
**Tab** moves between the field and the buttons, **Esc** stops)

---

## About This Guide

This User's Guide was created to help you get the most out of Pure. The guide is modeled after classic word processor documentation, with a focus on clear, task-oriented instructions.

### Getting More Help

**GitHub Repository**
https://github.com/roblillack/pure

Visit the repository for:

- Latest version information
- Bug reports and feature requests
- Source code
- Contributing guidelines

### About Pure

Pure is developed by Rob Lillack and contributors. It is released under the MIT License.

Pure aims to bring the power and efficiency of structured document editing to the terminal, making it easy to create well-formatted documents without leaving the command line.

---

_This guide covers Pure version 0.8. Features and shortcuts may change in future versions._
