# Carmenta

A native desktop app for writing Markdown notes with Typst maths. Source on
the left, the rendered document on the right, updated as you type. Headings,
lists, quotes, callouts, tables, images and code render natively. Every
`$ ... $` formula is typeset by Typst and drawn as an SVG.

Named after the Roman goddess credited with inventing the Latin alphabet.

Built with [GPUI Kit](https://gpui-kit.com) on top of GPUI. There is no webview
and no JavaScript. Typst is compiled in-process and its SVG is decoded directly
by GPUI.

## Contents

- [Architecture](#architecture)
- [Repository map](#repository-map)
- [How things work](#how-things-work)
- [Extending](#extending)
- [Testing](#testing)
- [Limits and trade-offs](#limits-and-trade-offs)

## Requirements

- A Rust toolchain with edition 2024 support.
- On Linux: Wayland or X11, Vulkan, and the usual fontconfig/freetype stack.
  `shell.nix` provides them.

The Typst compiler is a library dependency. No `typst` binary needs to be on
`PATH`.

## Run

With Nix:

```sh
nix-shell
run     # debug build and launch
build   # release build, prints the binary path
```

Non-interactively:

```sh
nix-shell --run run
nix-shell --run build
```

Without Nix:

```sh
cargo run
cargo build --release
```

## Architecture

The app uses a small MVU (model, view, update) loop:

```text
GPUI event
    |
    v
   Msg                         model.rs
    |
    v
 Model::update  ->  [Effect]  pure transition, no GPUI or IO
    |
    v
 AppView::run                 runtime.rs
    |
    +--> editor / preview entities
    +--> bundled Typst compiler
    +--> reveal and scroll effects
```

`Model::update` decides what should happen. `AppView` in `runtime.rs` is the
only place that reads widget state, spawns tasks or calls entity methods.
`view.rs` only builds elements. The render path does not write state.

### Ownership

| thing | owns |
| --- | --- |
| `EditorState` | text buffer, selection, undo history, editor scroll |
| `Preview` | the preview pane and the seam around `TextViewState` |
| `TextViewState` | rendered Markdown blocks, preview scroll and selection |
| `Model` | source mirror, cursor, maths requests, cache, errors, scroll bookkeeping |
| `MathCache` | compiled SVGs and Typst errors, keyed by formula source and mode |
| `Compiler` | a bundled Typst engine and its reusable font book |
| `MarkdownExtensions` | maths plugins and GitHub callout surfaces |
| `AppView` | the two pane entities, the model, subscriptions and effect runtime |
| `Vim` | modal input state and key handling for Vim mode |

The editor buffer remains authoritative. The model keeps a source mirror while
an edit is being compiled, so it can extract formulas and build effects without
borrowing the editor during an update.

## Repository map

| path | responsibility | change it when |
| --- | --- | --- |
| `src/main.rs` | entry point, window, HTTP client, key binding, theme and scrollbar styling | you want different colours, window defaults or global setup |
| `src/model.rs` | `Model`, `Msg`, `Effect`, pure update transitions and scroll policy | you add app state or change an event/effect |
| `src/runtime.rs` | GPUI event adapters, effect runners and the compiler task | you wire a message, add an effect or change async work |
| `src/view.rs` | GPUI element construction, error card, callouts and resize handle | you change layout, chrome or presentation |
| `src/preview.rs` | preview pane and the seam around `TextViewState` | you change scrolling, reveal or the preview renderer |
| `src/vim/mod.rs` | modes, key dispatch, operators and edits | you add or change a modal key binding |
| `src/vim/motion.rs` | pure line, column and word geometry | you change how a motion lands |
| `src/vim/visual.rs` | visual selection ranges and multi-range edits | you change how selections are built |
| `src/math/mod.rs` | maths module facade and colour formatting | you add or re-export a maths component |
| `src/math/extract.rs` | Markdown AST walk that finds formulas | you change what counts as maths |
| `src/math/cache.rs` | compiled SVG and error cache | you change cache keys or invalidation |
| `src/math/compiler.rs` | bundled Typst engine, document wrapper and SVG export | you change Typst setup, sizes or margins |
| `src/math/plugin.rs` | Markdown block and inline maths rendering | you change how formulas are drawn |
| `src/completion.rs` | completion source, context detection and frizbee matching | you change when or how completion works |
| `src/completion/snippets.rs` | loads and resolves snippets from the data file | you change how snippets are loaded |
| `src/completion/snippets.toml` | `#` commands and Markdown snippets, with `<|>` for the caret | you add a command or snippet |
| `src/welcome.md` | the document the app opens | you want a different startup document |
| `tests/fixtures/preview.md` | parser and completion fixture | you add test cases |
| `shell.nix` | development shell with the runtime libraries | the Linux dependency set changes |
| `Cargo.toml` | dependencies and build profiles | you add a library or change release settings |

## How things work

### Editing

1. The editor emits `InputEvent::Change`.
2. `AppView` reads the source and caret, then dispatches `Msg::Edited`.
3. `Model::edited` increments a generation, extracts maths, prunes the cache,
   collects errors and returns effects in this order:
   `SetPreviewText`, `Reveal`, `Notify`, and optionally `Compile`.
4. `AppView::run` applies the effects. The preview text updates immediately.
5. After the debounce, the bundled compiler evaluates only the formulas missing
   from the cache. The font book is reused, so there is no process startup.
6. The result comes back as `Msg::MathsCompiled`. A result from an older
   generation is ignored. A current result updates the cache and asks the
   preview to re-measure inline content.

### Maths

`math::extract::expressions` parses Markdown with the same options gpui-base
uses: GFM plus flow and inline maths. Each formula becomes a `Request` with a
key like `i:x^2` or `d:sum_(i=1)^n`. The cache key includes the mode because a
formula is laid out differently inline and as a block.

`math::compiler::Compiler` owns one `TypstEngine`. It builds the font book once,
then compiles each formula into a `PagedDocument` and exports the first page
with `typst-svg`. The generated document is small:

```typst
#set page(width: auto, height: auto, margin: 4pt, fill: none)
#set text(size: 20pt, fill: rgb("#d4d4d4"))
$ sum_(i=1)^n i^2 $
```

Spaces around the body select Typst display mode. Without them the formula is
inline, so `sum` keeps its limits beside the operator. The compiler is guarded
by a mutex in the runtime because Typst compilation is not re-entrant across
the source slot.

The two `MathPlugin`s look the formula up by its key. A missing key is normal
while Typst is working, so the plugin draws the source in the meantime. Inline
images are scaled to the surrounding text and given an estimated baseline.
Display images are centred and keep their natural size.

The cache stores errors as well as successes. A broken formula is not compiled
again until its source changes.

### Preview

`Preview` in `preview.rs` wraps `TextViewState` and exposes only the operations
the app needs: set text, reveal a source line, invalidate inline layout, read
and set scroll, and install the wheel scroll handler. A different Markdown
renderer can replace it without touching the model or the event adapters.

`preview_extensions` in `view.rs` registers:

- the block and inline maths plugins
- `note`, `tip`, `important`, `warning` and `caution` callout surfaces, using
  GitHub alert syntax such as `> [!NOTE]`

The `TextView` owns ordinary Markdown rendering. Remote images use the reqwest
client installed in `main.rs`.

### Completion

The editor has a `CompletionProvider`. `complete` in `completion.rs` decides
which source applies:

- inside `$...$` or `$$...$$`: Typst maths names, `#` commands and the
  document's `#let` names
- outside maths: every Markdown snippet, wherever the cursor is

Typst maths names are generated from the bundled Typst library's `math` module,
not from a hand-maintained symbol list. This is the same namespace tinymist
exposes. `snippets.toml` keeps the short `#` command list and the Markdown
snippets, and `snippets.rs` loads it once. The math scanner is the only context
switch; Markdown snippets are not filtered by line position.

`math_mode_at` is a small scanner rather than a full parse, because completion
has to work while a formula is still open. It skips fenced code, inline code
and escaped dollars. `let_names` reads `#let name` definitions from the source.

`frizbee` ranks the candidates against the current word. The accepted item uses
a text edit, not `insert_text`, so `h1` replaces the query with `# ` and `#so`
becomes `#sol`. An empty result keeps the menu closed.

A snippet may contain `<|>` to choose where the caret lands, for example
`$$\n<|>\n$$` for a display maths block. Loading replaces it with a zero-width
marker. When the editor reports the change, `runtime.rs` removes the marker on
the next tick and puts the caret there, so the model only ever sees the clean
text. Without a marker the caret lands after the inserted text.

### Vim mode

The editor has an optional Vim-like layer in `src/vim/`. It is off by default.
The checkbox in the status bar, or `ctrl-alt-v`, turns it on. Modes are shown
in the status bar next to the line and column.

The layer supports normal, insert, visual, visual-line and visual-block modes.
It covers hjkl, `0`, `^`, `$`, `w`, `e` and `b`, `gg` and `G`, `i`/`a`/`I`/`A`,
`o`/`O`, `v`/`V`, `ctrl-v`, `x`/`X`, `d`/`y`/`c` with motions such as `dw`
and `d$`, `dd`/`yy`/`cc`, `p`, `u`, `ctrl-r`, `r`, `s`, `S`, `J` and `~`.
Counts work on motions and operators, so `20k` moves up twenty lines and `3dd`
deletes three. Visual selections can be yanked or deleted. Normal and visual
modes draw a block caret; insert mode uses the normal bar. Keys are captured
before the editor sees them; in insert mode they pass through normally.

`ctrl-v` is bound to visual block at the input context and falls back to a
normal paste outside normal and visual modes. This is deliberately a small
subset. Add a key by extending `Vim::handle_key` and the mode handlers.

### Scroll sync and caret reveal

Scroll sync is proportional, because the editor counts wrapped rows and the
preview counts laid-out blocks:

- Wheel or trackpad on the preview calls the preview's scroll handler, which
  dispatches `Msg::Scrolled` with both panes' offsets.
- Preview scrollbar dragging is caught by the preview observer.
- The editor observer sends `Msg::CursorMoved` when the caret moves. Otherwise
  it sends `Msg::Scrolled`.
- `Model::scrolled` turns progress in one pane into a scroll target for the
  other.

Two guards prevent feedback:

- `ScrollSync::pending_editor` ignores the editor notification that arrives
  before a requested offset has been applied by a layout.
- `EDIT_GRACE` stops the editor's caret reveal from dragging the preview. The
  caret reveal handles that instead.

`Preview::reveal` converts the caret's source line through
`RenderedText::range_for_source` before calling `TextViewState::reveal_range`.
The preview API indexes rendered text, not source bytes. Blank lines and
markers try a few nearby lines because they render no text to map.

### Errors

A failed formula is stored in the cache as `Err(String)`. `Model` collects
those strings for live formulas. `view::error_card` draws them in the corner.
Clicking the card dispatches `Msg::ToggleErrors`; the model flips one boolean
and returns `Notify`.

### Theme and chrome

`main.rs` installs the dark palette and the scrollbar projection. GPUI Kit's
component theme has its own copy in the Base layer, so scrollbar styling runs
after the theme. The divider indicator and error card colours are local to
`view.rs`, because they are chrome rather than semantic tokens.

## Extending

### Where to make a change

| task | file |
| --- | --- |
| add a `#` command | `src/completion/snippets.toml`, `[[typst]]` |
| add a Markdown command such as `h1` or `table` | `src/completion/snippets.toml`, `[[markdown]]` |
| change when completion opens or how it matches | `src/completion.rs` |
| add a GitHub callout type | `src/view.rs`, `preview_extensions` |
| add a Markdown plugin or custom block | `src/math/plugin.rs`, then `preview_extensions` |
| change Typst document setup, sizes or margins | `src/math/compiler.rs` |
| change cache keys or invalidation | `src/math/extract.rs` and `src/math/cache.rs`; `src/model.rs`, `edited` |
| change error text or presentation | `src/model.rs`, `errors_for`/`describe`; `src/view.rs`, `error_card` |
| add app state, messages or effects | `src/model.rs`, then `src/runtime.rs` |
| change scroll sync or reveal behaviour | `src/model.rs`, `scrolled`; `src/preview.rs`, `reveal` |
| add or change a Vim key | `src/vim/mod.rs`, `handle_key` and the mode handlers |
| change the status bar | `src/view.rs`, `status_bar` |
| change the split, pane limits or initial sizes | `src/view.rs`, `PANE_*` and the `resizable_panel` calls |
| change the theme or scrollbar look | `src/main.rs`, `install_theme` and `install_scrollbars` |
| change the startup document | `src/welcome.md` |
| change test coverage | `tests/fixtures/preview.md` |
| change the window or add a global key binding | `src/main.rs` |

### Add a completion entry

Edit `src/completion/snippets.toml`.

A `#` command needs a label and a detail. It inserts its own label:

```toml
[[typst]]
label = "#outline"
detail = "Outline"
```

A Markdown snippet also sets `insert`. `label` is what the menu shows, `filter`
(optional) is what frizbee matches, and `insert` is what replaces the query on
accept:

```toml
[[markdown]]
label = "mathblock"
insert = "$$\n<|>\n$$"
detail = "Display maths block"
```

`<|>` marks the caret after insertion and is removed from the text. Without it
the caret lands after the inserted text.

Typst maths names need no entry. They are read from the bundled Typst `math`
module when the menu first opens. Add a test in `completion.rs` if the entry
changes context or matching. The snippet tests check that the data file loads,
that labels are unique and that no snippet has more than one caret.

### Add a callout

Register a block surface in `preview_extensions` in `src/view.rs`:

```rust
.block_surface("definition", |_, cx| {
    let colour = cx.theme().info;
    callout("Definition", colour, cx)
})
```

The marker in the document is `> [!DEFINITION]`. Names are matched without
regard to ASCII case. The container draws the title; the Markdown view appends
the quoted blocks inside it.

### Add a new feature to the loop

1. Add a `Msg` variant in `src/model.rs` for the event.
2. Add fields to `Model` if the feature needs state.
3. Handle the message in `Model::update`, returning effects.
4. Add an `Effect` variant if the transition needs GPUI, IO or async work.
5. Run the effect in `AppView::run` in `src/runtime.rs`.
6. Dispatch the message from the GPUI listener or observer in `runtime.rs`.
7. Render the state from `Model` in `src/view.rs`. Do not write state in
   `render`.
8. Add a model test for the transition. The model can be tested without a
   window.

Keep async work in effects. `Model::update` should not spawn tasks or touch
widgets.

### Change the maths pipeline

`math::extract::expressions` must mirror the Markdown options gpui-base uses,
or the parser and the preview will disagree about what is maths. If you change
those options, update the comments and the fixture test.

The generated Typst document has three moving parts:

- page size and margin, for the SVG's natural bounds
- text size and colour, fixed so every formula matches the UI
- the formula itself, with spaces selecting display mode

Inline scaling is deliberately separate from the Typst size: the SVG is
compiled once and scaled to the surrounding font. If inline formulas need a
different baseline, adjust `BASELINE_FRACTION` in `math/plugin.rs` and check a
formula with descenders.

The compiler holds one `TypstEngine` and reuses its font book. Keep that engine
alive. Building a new one per formula would put font discovery back on the hot
path.

## Testing

Run:

```sh
nix-shell --run "cargo test --offline"
nix-shell --run "cargo fmt -- --check"
nix-shell --run "cargo clippy --all-targets"
```

Tests live next to the code:

- `model::tests`: transitions, stale results, errors and scroll targets
- `math::extract::tests`: formula extraction and the fixture
- `math::compiler::tests`: in-process compilation, dimensions and colours
- `completion::tests`: maths context, Markdown commands, the Typst source and the snippet data
- `vim::motion::tests`: line, word and column helpers
- `vim::visual::tests`: selection ranges

The fixture is used by the parser and completion tests. The app opens
`src/welcome.md` instead, so the two can diverge. If you add or remove maths in
`tests/fixtures/preview.md`, update the count in
`math::extract::tests::parses_the_preview_fixture`.

UI behaviour is not covered by automated tests. Run the app after changing
layout, scrolling, completion or reveal behaviour.

## Limits and trade-offs

- Compilation is in-process and serialised behind one compiler. This removes
  per-formula process startup and makes the app self-contained. A very large
  document with many formulas still compiles them one after another.
- gpui-base's `TextView` only parses appends incrementally. A mid-document edit
  re-parses the Markdown and can reset its virtualised list. `Preview` keeps the
  caret's line in view, but true block-level updates would need a range-edit API
  or a different renderer behind the `Preview` seam.
- Completion uses the Typst maths namespace plus `#let` names. Tinymist is not
  embedded: it is an LSP, and the app would need virtual Typst documents and
  offset mapping for type-aware completion, hover and diagnostics. The
  completion-provider seam is in place for that.
- The app keeps no documents on disk. The editor buffer is the only document
  state, and restarting loses it.
- Remote images need network access. Without a connection the alt text shows.
- A 200 MB resident set is normal on this stack. Most of it is the Vulkan
  driver and LLVM, not the app's heap.
- Vim mode is a small subset: no registers, macros, marks or ex commands.
  The status bar and modal state are intentionally simple.
- `gpui-kit` is pinned to an exact version because its GPUI backend moves in
  pre-release snapshots. Upgrade it deliberately.

## Notes

- `src/main.rs` installs a real HTTP client because GPUI's default client
  refuses every request.
- The preview and editor share one width range. Their initial sizes are 500 and
  600 pixels, and both scale together when the window resizes.
- Scrollbars are a round thumb with no track. The divider is a one-pixel line
  with a round indicator on hover, and the indicator does not change shape
  while dragging.
- `ctrl-alt-v`, or the checkbox in the status bar, toggles Vim mode.
- The startup document starts with headings and formatting, then lists,
  callouts, links, images, Typst maths and code. It is the quickest way to check
  a new parser or rendering change.
