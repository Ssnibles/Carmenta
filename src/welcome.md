# Heading 1

## Heading 2

### Heading 3

#### Heading 4

##### Heading 5

###### Heading 6

---

## Text Formatting & Emphasis

Here is standard paragraph text. Leave a blank line between paragraphs to separate them.  
End a line with two spaces to force a line break within the same paragraph.

* **Bold text** using double asterisks or __double underscores__.
* *Italic text* using single asterisks or _single underscores_.
* ***Bold and italic*** using triple asterisks.
* ~~Strikethrough text~~ using double tildes.
* `Inline code` wrapped in single backticks.
* ==Highlighted text== (supported in Obsidian and extended parsers) or <mark>HTML mark tag</mark>.
* Subscript and superscript via HTML: H<sub>2</sub>O and E = mc<sup>2</sup>.
* Escaping special characters with a backslash: \*not italic\* and \# not a heading.

---

## Lists

### Unordered List

* Item one
* Item two
  * Nested item 2a
  * Nested item 2b
    * Deeply nested item
* Item three

### Ordered List

1. First item
2. Second item
   1. Nested numbered item
   2. Another nested item
3. Third item

### Task List (GFM)

- [x] Completed task
- [ ] Incomplete task
- [ ] Another pending item

---

## Blockquotes & Callouts

> This is a standard blockquote.
>
> > This is a nested blockquote inside the first one.

### GitHub Alerts / Callouts

> [!NOTE]
> Useful information that users should know, even when skimming content.

> [!TIP]
> Helpful advice for doing things better or more easily.

> [!IMPORTANT]
> Key information users need to know to achieve their goal.

> [!WARNING]
> Urgent info that needs immediate user attention to avoid problems.

> [!CAUTION]
> Advises about risks or negative outcomes of certain actions.

---

## Links & Images

* **Inline link:** [Markdown Guide](https://markdownguide.org)
* **Link with hover title:** [GitHub](https://github.com "Visit GitHub")
* **Auto-linked URL:** https://commonmark.org
* **Reference-style link:** [CommonMark Spec][spec-ref]

[spec-ref]: https://commonmark.org

**Inline Image:**

![Placeholder Image](https://placehold.co/160x90.png "Optional Hover Title")

**Clickable Linked Image:**

[![Click Me](https://placehold.co/160x90.png)](https://markdownguide.org)

---

## Typst Maths

Inline maths uses single dollars: $a^2 + b^2 = c^2$ and $e^(i pi) + 1 = 0$.

Display maths sits in a block:

$$
sum_(i=1)^n i^2 = (n (n + 1) (2 n + 1)) / 6
$$

Definitions work inside a block:

$$
#let x = 10
#let sol = x + 1
#sol
$$

---

## Code Blocks

```python
def greet(name: str) -> str:
    """Return a formatted greeting."""
    return f"Hello, {name}!"
```
