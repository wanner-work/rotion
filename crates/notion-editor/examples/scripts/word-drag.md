# Word/block drag proof

```sh
~/.cargo/bin/cargo build -p notion-editor --example demo
./target/debug/examples/demo --script crates/notion-editor/examples/scripts/word-drag.json --snap /tmp/word-forward.png --at mark:word-forward --size 1000x800 --scale 2
```

Change `--at` to `mark:word-anchor`, `mark:word-backward`, or
`mark:word-return` to inspect the original word, backward extension, and return
to the original word. The second press stays held throughout those moves.
`mark:block-anchor`, `mark:block-forward`, and `mark:block-backward` prove the
same gestures after a held third press select entire paragraphs as **text**,
not structural block selections. Returning to the original paragraph keeps its
full text selected. Typing, paste and Backspace replace the text; they do not
delete the selected block or change its type. Inspect `mark:triple-typed`,
`mark:triple-pasted`, and `mark:triple-deleted` for those replacement steps.

Notion browser check: on a temporary private page, triple-click selected the
full paragraph's DOM text, and typing replaced that paragraph. Ordinary
cross-paragraph dragging also produced a DOM text range, not a block selection.
The browser tools could not reliably express a held third press; the precise
triple-drag granularity is therefore an implementation choice (whole paragraphs),
not a claimed browser observation. The temporary page was moved to Trash.

Automated assertions (including German umlauts, combining marks, punctuation,
same-block reversal, empty text, actual held-click mouse dispatch, and replacement
by typing/paste/Backspace while preserving a heading block's type):

```sh
~/.cargo/bin/cargo test -p notion-editor --lib word_drag
```
